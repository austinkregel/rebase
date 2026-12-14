//! What is read from a file and written to it, as the agent does that
//! (docs/PROTOCOL-RANGED-IO.md): what is read names the state the file was in, and changes are
//! only made to that one.

use super::Edit;

/// What a read gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub bytes: Vec<u8>,
    /// The size of the whole file at that time.
    pub size: u64,
    /// Another one after every change of the file. Empty from an agent that is too old.
    pub version: String,
}

/// What to change in a file, and which state of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Patch {
    pub version: String,
    pub edits: Vec<Edit>,
    /// The person wants it also if the file is `Protected`.
    pub force: bool,
}

/// The state of the file once it was changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub size: u64,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSaved {
    /// The file is not the one that was read any more.
    Stale,
    /// The agent wants to be asked twice about files in this place.
    Protected,
    Failed(String),
}
