//! Reads ranges of a file, the way Rebase's agent does (docs/PROTOCOL-RANGED-IO.md): each
//! answer has the file's whole size, and a read past the end gives nothing.

use std::fs::File;
use std::io::{Read as _, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::Duration;

use futures::channel::oneshot;

/// What a read gave.
#[derive(Debug, Clone)]
pub struct Read {
    pub bytes: Vec<u8>,
    /// The size of the whole file at that time.
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    /// How much longer each read takes, to try what a slow connection is like.
    pub delay: Duration,
}

impl Source {
    /// Reads up to `length` bytes from `offset` on.
    pub fn read(&self, offset: u64, length: u64) -> Result<Read, String> {
        std::thread::sleep(self.delay);
        let failed = |e: std::io::Error| format!("{}: {e}", self.path.display());
        let mut file = File::open(&self.path).map_err(failed)?;
        let about = file.metadata().map_err(failed)?;
        if !about.is_file() {
            return Err(format!("{} is not a regular file", self.path.display()));
        }
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(offset)).map_err(failed)?;
        file.take(length).read_to_end(&mut bytes).map_err(failed)?;
        Ok(Read { bytes, size: about.len() })
    }

    /// The same on a thread of its own.
    pub async fn fetch(self, offset: u64, length: u64) -> Result<Read, String> {
        in_background(move || self.read(offset, length)).await?
    }
}

/// Waits without keeping anything else waiting.
pub async fn pause(time: Duration) {
    // It only ends early when the program does.
    let _ = in_background(move || std::thread::sleep(time)).await;
}

async fn in_background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || sender.send(work()));
    receiver.await.map_err(|_| "the thread that was reading stopped".into())
}
