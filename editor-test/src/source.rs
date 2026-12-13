//! Reads ranges of a file and changes parts of it, the way Rebase's agent does
//! (docs/PROTOCOL-RANGED-IO.md): what is read names the state the file was in, and changes are
//! only made to that one.

use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read as _, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::channel::oneshot;

use crate::document::{Edit, Piece};

/// The most new text in one patch, as in the agent.
const MOST: usize = 32 << 20;

/// What a read gave.
#[derive(Debug, Clone)]
pub struct Read {
    pub bytes: Vec<u8>,
    /// The size of the whole file at that time.
    pub size: u64,
    /// Another one after every change of the file.
    pub version: String,
}

/// What to change in a file, and which state of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Patch {
    pub version: String,
    pub edits: Vec<Edit>,
}

impl Patch {
    /// How much new text it has, in bytes.
    pub fn size(&self) -> usize {
        self.edits.iter().map(|edit| edit.insert.len()).sum()
    }
}

/// The state of the file once it was changed.
#[derive(Debug, Clone)]
pub struct Saved {
    pub size: u64,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NotSaved {
    /// The file is not the one that was read any more.
    Stale,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    /// How much longer each read takes, to try what a slow connection is like.
    pub delay: Duration,
}

fn version(about: &Metadata) -> String {
    format!("{:x}-{:x}-{:x}", about.size(), i128::from(about.mtime()) * 1_000_000_000 + i128::from(about.mtime_nsec()), about.ino())
}

impl Source {
    /// Reads some pieces of the file, and puts the new ones where they belong.
    pub fn read(&self, pieces: &[Piece]) -> Result<Read, String> {
        std::thread::sleep(self.delay);
        let failed = |e: io::Error| format!("{}: {e}", self.path.display());
        let mut file = File::open(&self.path).map_err(failed)?;
        let about = file.metadata().map_err(failed)?;
        if !about.is_file() {
            return Err(format!("{} is not a regular file", self.path.display()));
        }
        let mut bytes = Vec::new();
        for piece in pieces {
            match piece {
                Piece::New(new) => bytes.extend_from_slice(new),
                Piece::File(range) => {
                    file.seek(SeekFrom::Start(range.start)).map_err(failed)?;
                    (&file).take(range.end - range.start).read_to_end(&mut bytes).map_err(failed)?;
                }
            }
        }
        Ok(Read { bytes, size: about.len(), version: version(&about) })
    }

    /// The same on a thread of its own.
    pub async fn fetch(self, pieces: Vec<Piece>) -> Result<Read, String> {
        in_background(move || self.read(&pieces)).await?
    }

    /// Changes the file: writes a new one beside it, and puts that in its place.
    ///
    /// Unlike the agent it doesn't keep extended attributes. It refuses a file that belongs to
    /// someone else, or that has other names.
    pub fn patch(&self, patch: &Patch) -> Result<Saved, NotSaved> {
        std::thread::sleep(self.delay);
        let failed = |e: io::Error| NotSaved::Failed(format!("{}: {e}", self.path.display()));
        let refused = |why: &str| NotSaved::Failed(format!("{} {why}", self.path.display()));
        if patch.size() > MOST {
            return Err(refused("has over 32 MB of new text, which can't be saved at once"));
        }
        let path = self.path.canonicalize().map_err(failed)?;
        // Writing isn't needed, but must be allowed.
        let old = OpenOptions::new().read(true).write(true).open(&path).map_err(failed)?;
        let about = old.metadata().map_err(failed)?;
        if version(&about) != patch.version {
            return Err(NotSaved::Stale);
        }
        if about.nlink() > 1 {
            return Err(refused("has other names (hard links), which would keep the old text"));
        }
        let mut name = OsString::from(".");
        name.push(path.file_name().unwrap_or_default());
        name.push(format!(".saving-{}", std::process::id()));
        let beside = path.with_file_name(name);
        let new = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&beside).map_err(failed)?;
        let saved = write(&old, new, &about, &patch.edits).map_err(failed).and_then(|new| {
            if (new.uid(), new.gid()) != (about.uid(), about.gid()) {
                return Err(refused("belongs to someone else"));
            }
            put_in_place(&beside, &path, &patch.version).map_err(failed)??;
            File::open(path.parent().unwrap_or(Path::new("/"))).and_then(|folder| folder.sync_all()).map_err(failed)?;
            Ok(Saved { size: new.len(), version: version(&new) })
        });
        if saved.is_err() && beside.exists() {
            std::fs::remove_file(&beside).map_err(failed)?;
        }
        saved
    }

    /// The same on a thread of its own.
    pub async fn save(self, patch: Patch) -> Result<Saved, NotSaved> {
        in_background(move || self.patch(&patch)).await.map_err(NotSaved::Failed)?
    }
}

/// Writing takes a while, in which something else can change the file too.
fn put_in_place(beside: &Path, path: &Path, expected: &str) -> io::Result<Result<(), NotSaved>> {
    if version(&path.metadata()?) != expected {
        return Ok(Err(NotSaved::Stale));
    }
    std::fs::rename(beside, path).map(Ok)
}

/// Writes the changed text, with the permissions of the old file.
fn write(mut old: &File, mut new: File, about: &Metadata, edits: &[Edit]) -> io::Result<Metadata> {
    for edit in edits {
        let until = edit.offset - old.stream_position()?;
        copy(old, &mut new, until)?;
        new.write_all(&edit.insert)?;
        old.seek(SeekFrom::Current(edit.remove as i64))?;
    }
    copy(old, &mut new, about.len() - old.stream_position()?)?;
    new.set_permissions(PermissionsExt::from_mode(about.mode()))?;
    new.sync_all()?;
    new.metadata()
}

fn copy(old: &File, new: &mut File, length: u64) -> io::Result<()> {
    let copied = io::copy(&mut old.take(length), new)?;
    if copied < length {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the file got shorter"));
    }
    Ok(())
}

/// Waits without keeping anything else waiting.
pub async fn pause(time: Duration) {
    // It only ends early when the program does.
    let _ = in_background(move || std::thread::sleep(time)).await;
}

async fn in_background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || sender.send(work()));
    receiver.await.map_err(|_| "the thread for reading and writing stopped".into())
}

#[cfg(test)]
mod tests;
