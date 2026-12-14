//! What is remembered between starts, as files in the state directory.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Why a file can't be used.
#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// It made no sense, and was put aside as `<name>.damaged` for whoever wants to know what
    /// was in it.
    Damaged,
    /// It is there, with whatever is in it.
    Unread(String),
}

/// What was saved last, if anything was.
pub fn load<T: DeserializeOwned>(folder: &Path, file: &str) -> Result<Option<T>, Problem> {
    let path = folder.join(file);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Problem::Unread(e.to_string())),
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|e| {
        log::error!("{} is damaged: {e}", path.display());
        match fs::rename(&path, folder.join(format!("{file}.damaged"))) {
            Ok(()) => Problem::Damaged,
            Err(aside) => Problem::Unread(format!("{e}, and it can't be put aside: {aside}")),
        }
    })
}

/// Replaces the file in one step, so a power cut leaves the old or the new one.
pub fn save(folder: &Path, file: &str, what: &impl Serialize) -> std::io::Result<()> {
    let new = folder.join(format!("{file}.new"));
    fs::write(&new, serde_json::to_vec(what)?)?;
    fs::rename(&new, folder.join(file))
}

#[cfg(test)]
mod tests {
    use sunday_kit::testing::temporary_directory;

    use super::*;

    #[test]
    fn what_was_saved_comes_back() {
        let folder = temporary_directory("kept");
        assert_eq!(load::<Vec<u8>>(&folder, "it.json"), Ok(None));
        save(&folder, "it.json", &[1, 2]).expect("it can be saved");
        assert_eq!(load(&folder, "it.json"), Ok(Some(vec![1, 2])));
        fs::write(folder.join("it.json"), "{").expect("it can be written");
        assert_eq!(load::<Vec<u8>>(&folder, "it.json"), Err(Problem::Damaged));
        assert_eq!(fs::read(folder.join("it.json.damaged")).expect("it was kept"), b"{");
        assert_eq!(load::<Vec<u8>>(&folder, "it.json"), Ok(None), "it is said once");
        fs::create_dir(folder.join("folder")).expect("it can be made");
        assert!(matches!(load::<Vec<u8>>(&folder, "folder"), Err(Problem::Unread(_))));
        assert!(save(Path::new("/nowhere"), "it.json", &1).is_err());
    }
}
