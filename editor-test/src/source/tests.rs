use std::fs;

use super::*;

/// A folder for one test, which is gone after it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("editor-test-{}-{name}", std::process::id()));
        fs::create_dir(&path).expect("a new folder");
        Self(path)
    }

    fn file(&self, text: &[u8]) -> Source {
        let path = self.0.join("file");
        fs::write(&path, text).expect("to write it");
        Source { path, delay: Duration::ZERO }
    }

    fn names(&self) -> Vec<OsString> {
        fs::read_dir(&self.0).expect("the folder").map(|it| it.expect("a name").file_name()).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn edit(offset: u64, remove: u64, insert: &str) -> Edit {
    Edit { offset, remove, insert: insert.into() }
}

#[test]
fn pieces_are_read_and_put_together() {
    let folder = Folder::new("read");
    let source = folder.file(b"0123456789");
    let read = source.read(&[Piece::File(2..4), Piece::New(b"new".into()), Piece::File(8..20)]).expect("a file");
    assert_eq!((read.bytes.as_slice(), read.size), (&b"23new89"[..], 10));
    assert!(source.read(&[]).expect("a file").bytes.is_empty());
    assert!(Source { path: folder.0.clone(), delay: Duration::ZERO }.read(&[]).is_err());
}

#[test]
fn parts_of_a_file_are_changed() {
    let folder = Folder::new("patch");
    let source = folder.file(b"0123456789");
    fs::set_permissions(&source.path, PermissionsExt::from_mode(0o640)).expect("my file");
    let link = folder.0.join("link");
    std::os::unix::fs::symlink(&source.path, &link).expect("a link");
    let source = Source { path: link.clone(), ..source };

    let version = source.read(&[]).expect("a file").version;
    let edits = vec![edit(0, 1, "a"), edit(3, 0, "new"), edit(5, 2, ""), edit(10, 0, "end")];
    let saved = source.patch(&Patch { version: version.clone(), edits }).expect("saved");
    assert_eq!(fs::read(&link).expect("a file"), b"a12new34789end");
    assert!(fs::symlink_metadata(&link).expect("a link").is_symlink());
    assert_eq!(fs::metadata(&link).expect("a file").mode() & 0o777, 0o640);

    let read = source.read(&[]).expect("a file");
    assert_eq!((read.size, &read.version), (saved.size, &saved.version), "one can go on with it");
    let old = source.patch(&Patch { version, edits: vec![edit(0, 0, "b")] });
    assert_eq!(old.expect_err("another version"), NotSaved::Stale);
    assert_eq!(fs::read(&link).expect("a file"), b"a12new34789end");
    assert_eq!(folder.names().len(), 2, "nothing is left beside it");
}

#[test]
fn what_can_not_be_replaced_is_refused() {
    let folder = Folder::new("refused");
    let source = folder.file(b"0123456789");
    let patch = |edits| Patch { version: source.read(&[]).expect("a file").version, edits };
    let is_refused = |patch: Patch, why: &str| {
        let Err(NotSaved::Failed(says)) = source.patch(&patch) else { panic!("it was saved") };
        assert!(says.contains(why), "{says}");
        assert_eq!(fs::read(&source.path).expect("a file"), b"0123456789");
    };
    is_refused(patch(vec![edit(11, 0, "x")]), "shorter");
    is_refused(patch(vec![edit(0, 0, &"x".repeat(MOST + 1))]), "32 MB");
    assert_eq!(folder.names(), ["file"], "nothing is left beside it");

    fs::hard_link(&source.path, folder.0.join("other")).expect("another name");
    is_refused(patch(vec![edit(0, 0, "x")]), "hard links");
    fs::remove_file(folder.0.join("other")).expect("my file");
    fs::set_permissions(&source.path, PermissionsExt::from_mode(0o440)).expect("my file");
    is_refused(patch(vec![edit(0, 0, "x")]), "denied");
}

#[test]
fn what_changed_while_it_was_written_is_left_alone() {
    let folder = Folder::new("meanwhile");
    let source = folder.file(b"old");
    let before = source.read(&[]).expect("a file").version;
    let beside = folder.0.join("beside");
    fs::write(&beside, b"ours").expect("to write it");

    fs::write(&source.path, b"someone else's").expect("to write it");
    assert_eq!(put_in_place(&beside, &source.path, &before).expect("both are there"), Err(NotSaved::Stale));
    assert_eq!(fs::read(&source.path).expect("a file"), b"someone else's");

    let now = source.read(&[]).expect("a file").version;
    assert_eq!(put_in_place(&beside, &source.path, &now).expect("both are there"), Ok(()));
    assert_eq!(fs::read(&source.path).expect("a file"), b"ours");
}
