//! Paths on other machines. The standard library's are for the system this runs on, and a
//! machine can be a Windows one.

/// Whether it starts with a drive letter. A backslash says nothing: elsewhere it can be part
/// of a name.
fn is_windows(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Where to start on a machine, going by the system it says it has.
pub fn start(platform: &str) -> &'static str {
    if platform.to_lowercase().contains("windows") { "C:\\" } else { "/" }
}

pub fn join(folder: &str, name: &str) -> String {
    let separator = if is_windows(folder) { '\\' } else { '/' };
    if folder.ends_with(separator) { format!("{folder}{name}") } else { format!("{folder}{separator}{name}") }
}

/// What a person typed, without what makes two spellings of one path. `None` if it isn't a
/// whole path.
pub fn tidy(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if is_windows(typed) {
        let (drive, rest) = typed.split_at(2);
        let names: Vec<&str> = rest.split(['\\', '/']).filter(|name| !name.is_empty()).collect();
        return Some(format!("{}\\{}", drive.to_uppercase(), names.join("\\")));
    }
    let names: Vec<&str> = typed.strip_prefix('/')?.split('/').filter(|name| !name.is_empty()).collect();
    Some(format!("/{}", names.join("/")))
}

/// The folder that this is in, or `None` at the top.
pub fn parent(path: &str) -> Option<&str> {
    let (separator, top) = if is_windows(path) { ('\\', 3) } else { ('/', 1) };
    if path.len() <= top {
        return None;
    }
    let end = path.rfind(separator)?;
    Some(&path[..end.max(top)])
}

/// The last part of a path: all of it at the top.
pub fn name(path: &str) -> &str {
    let name = parent(path).map_or(path, |folder| path[folder.len()..].trim_start_matches(if is_windows(path) { '\\' } else { '/' }));
    if name.is_empty() { path } else { name }
}

/// Whether this is somewhere in that folder, however deep.
pub fn is_within(path: &str, folder: &str) -> bool {
    std::iter::successors(parent(path), |path| parent(path)).any(|it| it == folder)
}

/// Where something is after `from` has become `to`, if that has anything to do with it.
pub fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    (path == from || is_within(path, from)).then(|| format!("{to}{}", &path[from.len()..]))
}

/// Whether something in this folder can have that name.
pub fn check_name(folder: &str, name: &str) -> Result<(), String> {
    let separators: &[char] = if is_windows(folder) { &['/', '\\'] } else { &['/'] };
    match name.chars().find(|it| separators.contains(it)) {
        Some(separator) => Err(format!("A name can't have a {separator} in it")),
        None if name == "." || name == ".." => Err(format!("{name} always means a folder that is there already")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_with_a_folder() {
        for (path, from, to, now) in [
            ("/srv/www/a", "/srv/www", "/srv/web", Some("/srv/web/a")),
            ("/srv/www", "/srv/www", "/srv/web", Some("/srv/web")),
            ("/srv/www2/a", "/srv/www", "/srv/web", None),
            ("/srv", "/srv/www", "/srv/web", None),
            ("C:\\old\\a", "C:\\old", "C:\\new", Some("C:\\new\\a")),
        ] {
            assert_eq!(moved(path, from, to).as_deref(), now, "{path}");
        }
        assert!(is_within("/a", "/") && !is_within("/", "/"));
    }

    #[test]
    fn what_can_be_a_name() {
        for (folder, name, is_one) in [("/", "a b.txt", true), ("/", "a/b", false), ("/", "a\\b", true), ("C:\\", "a\\b", false), ("/", "..", false), ("/", "..a", true)] {
            assert_eq!(check_name(folder, name).is_ok(), is_one, "{name}");
        }
    }

    #[test]
    fn down_and_up_again() {
        for (folder, name, path) in [
            ("/", "etc", "/etc"),
            ("/etc", "ssh", "/etc/ssh"),
            ("/a", "b\\c", "/a/b\\c"),
            ("C:\\", "Users", "C:\\Users"),
            ("C:\\Users", "ada", "C:\\Users\\ada"),
        ] {
            assert_eq!(join(folder, name), path);
            assert_eq!(parent(path), Some(folder), "{path}");
            assert_eq!(super::name(path), name);
        }
        assert_eq!((parent("/"), parent("C:\\")), (None, None));
        assert_eq!((super::name("/"), super::name("C:\\")), ("/", "C:\\"));
    }

    #[test]
    fn what_is_typed() {
        for (typed, path) in [
            (" /srv//www/ ", Some("/srv/www")),
            ("/", Some("/")),
            ("c:/Users\\ada\\", Some("C:\\Users\\ada")),
            ("C:", Some("C:\\")),
            ("srv", None),
            ("~/notes", None),
            ("", None),
        ] {
            assert_eq!(tidy(typed).as_deref(), path, "{typed:?}");
        }
        assert_eq!((start("ubuntu"), start("darwin"), start("Microsoft Windows 11")), ("/", "/", "C:\\"));
    }
}
