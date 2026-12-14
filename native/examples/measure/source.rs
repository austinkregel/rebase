//! Reads ranges of a file on this computer, the way the agent does on its machine.

use std::fs::{File, Metadata};
use std::io::{self, Read as _, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use rebase::document::{Document, HEAD, Piece, Read, WHOLE};
use rebase::{tabs, viewers};

#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
}

fn version(about: &Metadata) -> String {
    format!("{:x}-{:x}-{:x}", about.size(), i128::from(about.mtime()) * 1_000_000_000 + i128::from(about.mtime_nsec()), about.ino())
}

impl Source {
    /// Reads its start, or all of it when it is small, and opens it.
    pub fn open(&self) -> Result<Document, String> {
        let mut start = self.read(&[Piece::File(0..HEAD)])?;
        if start.size <= WHOLE && start.size > HEAD {
            start = self.read(&[Piece::File(0..WHOLE)])?;
        }
        if viewers::is_binary(&start.bytes) {
            return Err(format!("{}: this is not a text file", self.path.display()));
        }
        Ok(Document::open(start, &tabs::syntax(&self.path.to_string_lossy())))
    }

    /// Reads some pieces of the file, and puts the new ones where they belong.
    pub fn read(&self, pieces: &[Piece]) -> Result<Read, String> {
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
}
