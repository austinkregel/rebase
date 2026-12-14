//! What the window asks of machines about their files, and of git there, and what came of it. This knows the
//! messages (docs/PROTOCOL-RANGED-IO.md in this repository, docs/PROTOCOL.md in compute-agent),
//! and `connection` carries them.
//!
//! Every `Command` gets exactly one `Answer`, whatever happens.

use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Deserialize;
use serde_json::{Value, json};
use sunday_kit::link::Said;

use crate::document::{NotSaved, Patch, Piece, Read, Saved};
use crate::files::{Entry, Listing};
use crate::git::{self, Place, Ran};
use crate::paths;

/// The server says at once that it passes a request on.
const PASSED_ON_WITHIN: Duration = Duration::from_secs(5);
/// An agent gives up on a folder after 15 seconds. Everything else is quicker, or says
/// something in between.
const ANSWERED_WITHIN: Duration = Duration::from_secs(20);
/// After so many seconds an agent ends git, and can still say so.
const GIT_WITHIN: u64 = 15;
/// Changing a file means writing all of it, and a machine can have slow disks.
const WRITTEN_WITHIN: Duration = Duration::from_secs(300);
/// How long a connection may take over one piece of the text.
const SENT_WITHIN: Duration = Duration::from_secs(60);
/// What an agent sends and takes at a time.
const CHUNK: usize = 256 << 10;
/// Neither the server nor an agent takes a message over 1 MiB, with what is around this.
const LONGEST: usize = 1_000_000;
/// Reading this much for nothing is quicker than asking twice.
const GAP: u64 = 64 << 10;
/// How often to read a file that changes while it is read.
const TRIES: usize = 3;

/// What the server answers by itself.
const IS_OFFLINE: &str = "client offline";
/// The answers of agents that have no code of their own (compute-agent, pkg/fileops).
const IS_PROTECTED: &str = "operation requires force=true for this path";
const IS_NOT_EMPTY: &str = "cannot delete non-empty directory without recursive=true";

#[derive(Debug, Clone)]
pub enum Command {
    /// Ask what is in a folder.
    List { machine: String, path: String },
    /// Read stretches of a file, and put new text between them.
    Read { id: u64, machine: String, path: String, pieces: Vec<Piece> },
    Patch { id: u64, machine: String, path: String, patch: Patch },
    /// `force` is for someone who was told that the place is protected, and wants it anyway.
    Change { id: u64, machine: String, change: Change, force: bool },
    /// Ask what git says about a folder.
    Git(Place),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// An empty one, where there is nothing of that name.
    NewFile { path: String },
    NewFolder { path: String },
    /// Never takes the place of something else.
    Rename { from: String, to: String },
    /// A folder goes with everything in it.
    Delete { path: String },
}

impl Change {
    /// What it is about. For a new name, that is the old one.
    pub fn path(&self) -> &str {
        match self {
            Change::NewFile { path } | Change::NewFolder { path } | Change::Delete { path } | Change::Rename { from: path, .. } => path,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Listed { machine: String, path: String, answer: Result<Listing, String> },
    Read { id: u64, answer: Result<Read, String> },
    Patched { id: u64, answer: Result<Saved, NotSaved> },
    Changed { id: u64, answer: Result<(), NotChanged> },
    Git(Place, git::Said),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotChanged {
    /// The agent wants to be asked twice about this place.
    Protected,
    Failed(String),
}

#[derive(Debug, PartialEq)]
pub enum Out {
    Send(&'static str, Value),
    Tell(Answer),
}

#[derive(Debug, Default)]
pub struct Requests {
    asked: HashMap<String, Asked>,
    /// Counts up, to tell which was first.
    count: u64,
}

#[derive(Debug)]
struct Asked {
    count: u64,
    machine: String,
    /// The message that asked.
    event: &'static str,
    what: What,
    passed_on: bool,
    until: Instant,
}

#[derive(Debug)]
enum What {
    List { machine: String, path: String },
    Read(Reading),
    Patch { id: u64, text: Vec<u8>, sent: usize, stage: Stage },
    NewFile { id: u64, is_finished: bool },
    /// Looks whether the new name is taken. Asked to ignore that a place is protected, an agent
    /// also ignores that.
    LookFor { id: u64, from: String, to: String },
    /// A folder is deleted with what is in it only once it has turned out that there is something.
    Delete { id: u64, path: String },
    Other { id: u64 },
    Git(Place),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// The agent looks whether it can be done.
    Asked,
    Sending,
    /// The file may be a new one from here on.
    Finished,
}

#[derive(Debug)]
struct Reading {
    id: u64,
    path: String,
    pieces: Vec<Piece>,
    /// The stretches to ask for, and what has come of each. The last of those is on its way.
    spans: Vec<Range<u64>>,
    got: Vec<Vec<u8>>,
    version: String,
    tries: usize,
}

/// What agents and the server say about a request. Each message has some of it.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Says {
    /// Not there when the server answers by itself that a machine is away.
    request_id: Option<String>,
    ok: bool,
    error: String,
    error_code: String,
    entries: Option<Vec<Entry>>,
    truncated: bool,
    size: u64,
    version: String,
    returned: u64,
    offset: u64,
    data: String,
    /// What was refused.
    event: String,
    /// What a program printed, and how it ended.
    stdout: String,
    stderr: String,
    code: i64,
}

impl Says {
    fn is_offline(&self) -> bool {
        self.error == IS_OFFLINE
    }

    fn why(&self) -> String {
        match self.error.as_str() {
            "" => "The machine gave no reason".into(),
            IS_OFFLINE => "The machine isn't connected".into(),
            why => why.into(),
        }
    }

    fn change(&self) -> Result<(), NotChanged> {
        if self.ok {
            Ok(())
        } else if self.error == IS_PROTECTED || self.error_code == "force_required" {
            Err(NotChanged::Protected)
        } else {
            Err(NotChanged::Failed(self.why()))
        }
    }
}

/// The request that a message answers.
fn question(answer: &str) -> Option<&'static str> {
    Some(match answer {
        "dir_list_dispatched" | "dir_list_response" => "dir_list_request",
        "file_get_dispatched" | "file_get_chunk" | "file_get_result" => "file_get_request",
        "file_patch_dispatched" | "file_patch_ready" | "file_patch_result" => "file_patch_start",
        "file_put_dispatched" | "file_put_result" => "file_put_start",
        "file_mkdir_dispatched" | "file_mkdir_result" => "file_mkdir_request",
        "file_rename_dispatched" | "file_rename_result" => "file_rename_request",
        "file_delete_dispatched" | "file_delete_result" => "file_delete_request",
        "exec_dispatched" | "exec_result" => "exec_request",
        _ => return None,
    })
}

impl Requests {
    pub fn ask(&mut self, command: Command, now: Instant) -> Vec<Out> {
        let (machine, what, event, data) = match command {
            Command::List { machine, path } => {
                let data = listing(&path);
                (machine.clone(), What::List { machine, path }, "dir_list_request", data)
            }
            Command::Read { id, machine, path, pieces } => {
                let spans = spans(&pieces);
                return self.read(machine, Reading { id, path, pieces, spans, got: Vec::new(), version: String::new(), tries: 1 }, now);
            }
            Command::Patch { id, machine, path, patch: Patch { version, edits, force } } => {
                let places = edits.iter().map(|it| json!({ "offset": it.offset, "removeLen": it.remove, "insertLen": it.insert.len() }));
                let data = json!({ "path": path, "version": version, "edits": places.collect::<Vec<_>>(), "force": force });
                let text = edits.into_iter().flat_map(|it| it.insert).collect();
                (machine, What::Patch { id, text, sent: 0, stage: Stage::Asked }, "file_patch_start", data)
            }
            Command::Change { id, machine, change, force } => {
                let (what, event, data) = match change {
                    Change::NewFile { path } => {
                        let data = json!({ "path": path, "size": 0, "overwrite": false, "force": force });
                        (What::NewFile { id, is_finished: false }, "file_put_start", data)
                    }
                    Change::NewFolder { path } => (What::Other { id }, "file_mkdir_request", json!({ "path": path, "force": force })),
                    Change::Rename { from, to } if force => match paths::parent(&to).map(listing) {
                        Some(data) => (What::LookFor { id, from, to }, "dir_list_request", data),
                        None => return vec![changed(id, Err(NotChanged::Failed(format!("{to} can't be a new name"))))],
                    },
                    Change::Rename { from, to } => (What::Other { id }, "file_rename_request", json!({ "path": from, "newPath": to, "force": false })),
                    // Deleting what is in it takes `force`. Whether the place is protected only
                    // shows without it.
                    Change::Delete { path } => {
                        let data = json!({ "path": path, "recursive": force, "force": force });
                        (What::Delete { id, path }, "file_delete_request", data)
                    }
                };
                (machine, what, event, data)
            }
            Command::Git(place) => {
                let data = json!({ "command": git::COMMAND, "cwd": place.folder, "timeoutSec": GIT_WITHIN });
                (place.machine.clone(), What::Git(place), "exec_request", data)
            }
        };
        self.send(machine, what, event, data, now)
    }

    fn send(&mut self, machine: String, what: What, event: &'static str, mut data: Value, now: Instant) -> Vec<Out> {
        let request = uuid::Uuid::new_v4().to_string();
        let fields = data.as_object_mut().expect("requests are objects");
        fields.insert("clientId".into(), machine.clone().into());
        fields.insert("requestId".into(), request.clone().into());
        if data.to_string().len() > LONGEST {
            return vec![Out::Tell(what.fail("The changes are in too many places to be saved in one go".into()))];
        }
        self.count += 1;
        self.asked.insert(request, Asked { count: self.count, machine, event, what, passed_on: false, until: now + PASSED_ON_WITHIN });
        vec![Out::Send(event, data)]
    }

    /// Asks for the next stretch.
    fn read(&mut self, machine: String, mut reading: Reading, now: Instant) -> Vec<Out> {
        let span = &reading.spans[reading.got.len()];
        let data = json!({ "path": reading.path, "offset": span.start, "length": span.end - span.start });
        reading.got.push(Vec::new());
        self.send(machine, What::Read(reading), "file_get_request", data, now)
    }

    /// When something has to happen if nobody says anything.
    pub fn until(&self) -> Option<Instant> {
        self.asked.values().map(|asked| asked.until).min()
    }

    /// Gives up on what took too long.
    pub fn late(&mut self, now: Instant, host: &str) -> Vec<Out> {
        let answers = self.give_up(
            |asked| asked.until <= now,
            |asked| {
                if asked.passed_on {
                    return "The machine didn't answer in time".into();
                }
                let what = match asked.what {
                    What::List { .. } | What::LookFor { .. } => "list folders",
                    What::Read(_) => "read files",
                    What::Git(_) => "run git",
                    _ => "change files",
                };
                format!("{host} can't {what}. It needs a newer compute-agent-server.")
            },
        );
        answers.into_iter().map(Out::Tell).collect()
    }

    /// The connection is gone, and with it everything that was asked.
    pub fn lost(&mut self, why: &str) -> Vec<Answer> {
        self.give_up(|_| true, |_| why.to_owned())
    }

    /// Only these machines are there. The others won't answer any more.
    pub fn gone(&mut self, there: &[&str]) -> Vec<Answer> {
        self.give_up(|asked| !there.contains(&asked.machine.as_str()), |_| "The machine isn't connected".into())
    }

    fn give_up(&mut self, which: impl Fn(&Asked) -> bool, why: impl Fn(&Asked) -> String) -> Vec<Answer> {
        let mut over: Vec<Asked> = self.asked.extract_if(|_, asked| which(asked)).map(|(_, asked)| asked).collect();
        over.sort_by_key(|asked| asked.count);
        over.into_iter()
            .map(|asked| {
                let why = why(&asked);
                asked.what.fail(why)
            })
            .collect()
    }

    /// Whether there is text to send as soon as the connection has room.
    pub fn has_more(&self) -> bool {
        self.asked.values().any(|asked| asked.what.is_sending())
    }

    /// The next piece of it, of what was asked first.
    pub fn more(&mut self, now: Instant) -> Vec<Out> {
        let first = self.asked.iter_mut().filter(|(_, asked)| asked.what.is_sending()).min_by_key(|(_, asked)| asked.count);
        let Some((request, Asked { what: What::Patch { text, sent, stage, .. }, until, .. })) = first else { return Vec::new() };
        if *sent == text.len() {
            *stage = Stage::Finished;
            *until = now + WRITTEN_WITHIN;
            return vec![Out::Send("file_patch_finish", json!({ "requestId": request }))];
        }
        let end = text.len().min(*sent + CHUNK);
        let data = json!({ "requestId": request, "offset": *sent, "data": BASE64.encode(&text[*sent..end]) });
        *sent = end;
        *until = now + SENT_WITHIN;
        vec![Out::Send("file_patch_chunk", data)]
    }

    /// Takes a message, if it is about files. An error is one that makes no sense.
    pub fn hear(&mut self, said: &Said, now: Instant) -> Result<Option<Vec<Out>>, String> {
        let event = said.event.as_str();
        if event == "error" {
            // It doesn't say which request it was. All of them are refused for the same reason.
            let Says { event, error, .. } = said.read()?;
            let refused = self.give_up(|asked| !asked.passed_on && asked.event == event, |_| format!("The server refused: {error}"));
            return Ok(Some(refused.into_iter().map(Out::Tell).collect()));
        }
        let Some(question) = question(event) else { return Ok(None) };
        let says: Says = said.read()?;
        let request = says.request_id.clone().or_else(|| {
            let waiting = self.asked.iter().filter(|(_, asked)| asked.event == question && !asked.passed_on);
            waiting.min_by_key(|(_, asked)| asked.count).map(|(request, _)| request.clone())
        });
        // Older servers send every answer to everyone.
        let Some((request, mut asked)) = request.and_then(|it| self.asked.remove_entry(&it)) else { return Ok(Some(Vec::new())) };
        if asked.event != question {
            let wrong = format!("the server answered {} with {event}", asked.event);
            self.asked.insert(request, asked);
            return Err(wrong);
        }
        if event.ends_with("_dispatched") {
            asked.passed_on = true;
            asked.until = now + ANSWERED_WITHIN;
            self.asked.insert(request, asked);
            return Ok(Some(Vec::new()));
        }
        Ok(Some(self.answered(event, request, asked, says, now)))
    }

    fn answered(&mut self, event: &str, request: String, mut asked: Asked, says: Says, now: Instant) -> Vec<Out> {
        // Whatever a machine says, the server has passed the request on.
        asked.passed_on = true;
        let machine = asked.machine.clone();
        match (asked.what, event) {
            (What::List { machine, path }, _) => {
                let answer = if says.error.is_empty() {
                    Ok(Listing { entries: says.entries.unwrap_or_default(), is_cut: says.truncated })
                } else {
                    Err(says.why())
                };
                vec![Out::Tell(Answer::Listed { machine, path, answer })]
            }
            (What::LookFor { id, from, to }, _) => {
                let taken = says.entries.iter().flatten().find(|entry| paths::join(paths::parent(&to).unwrap_or_default(), &entry.name).to_lowercase() == to.to_lowercase());
                let refused = if !says.error.is_empty() {
                    says.why()
                } else if let Some(entry) = taken {
                    format!("{} is there already", entry.name)
                } else if says.truncated {
                    "The folder is too full to tell whether the name is free".into()
                } else {
                    let data = json!({ "path": from, "newPath": to, "force": true });
                    return self.send(machine, What::Other { id }, "file_rename_request", data, now);
                };
                vec![changed(id, Err(NotChanged::Failed(refused)))]
            }
            (What::Read(mut reading), "file_get_chunk") => {
                if let Err(why) = reading.add(&says) {
                    return vec![Out::Tell(What::Read(reading).fail(why))];
                }
                asked.what = What::Read(reading);
                asked.until = now + ANSWERED_WITHIN;
                self.asked.insert(request, asked);
                Vec::new()
            }
            (What::Read(reading), _) => self.read_on(machine, reading, says, now),
            (What::Patch { id, text, .. }, "file_patch_ready") => {
                asked.what = What::Patch { id, text, sent: 0, stage: Stage::Sending };
                asked.until = now + SENT_WITHIN;
                self.asked.insert(request, asked);
                Vec::new()
            }
            (What::Patch { id, .. }, _) => {
                let answer = match says.error_code.as_str() {
                    _ if says.ok => Ok(Saved { size: says.size, version: says.version }),
                    "stale" => Err(NotSaved::Stale),
                    "force_required" => Err(NotSaved::Protected),
                    _ => Err(NotSaved::Failed(says.why())),
                };
                vec![Out::Tell(Answer::Patched { id, answer })]
            }
            // The first one only says that it can be done.
            (What::NewFile { id, is_finished: false }, _) if says.ok => {
                asked.what = What::NewFile { id, is_finished: true };
                asked.until = now + ANSWERED_WITHIN;
                let finish = Out::Send("file_put_finish", json!({ "requestId": request }));
                self.asked.insert(request, asked);
                vec![finish]
            }
            (What::Delete { id, path }, _) if says.error == IS_NOT_EMPTY => {
                let data = json!({ "path": path, "recursive": true, "force": true });
                self.send(machine, What::Other { id }, "file_delete_request", data, now)
            }
            (What::Git(place), _) => {
                let ran = Ran { code: says.code, out: &says.stdout, complaint: &says.stderr, error: &says.error };
                // The server answers for a machine that is away, and nothing ran.
                let said = if says.is_offline() { Err(says.why()) } else { ran.read() };
                vec![Out::Tell(Answer::Git(place, said))]
            }
            (What::NewFile { id, .. } | What::Delete { id, .. } | What::Other { id }, _) => vec![changed(id, says.change())],
        }
    }

    /// Goes on with the next stretch, or is done.
    fn read_on(&mut self, machine: String, mut reading: Reading, says: Says, now: Instant) -> Vec<Out> {
        let got = reading.got.last().map_or(0, Vec::len) as u64;
        let why = if !says.ok {
            says.why()
        } else if got != says.returned {
            format!("Only {got} of {} bytes arrived", says.returned)
        } else if says.truncated {
            "The machine sent less than it was asked for".into()
        } else if reading.got.len() > 1 && says.version != reading.version {
            // The stretches have to be of the same state of the file.
            if reading.tries < TRIES {
                reading.tries += 1;
                reading.got.clear();
                return self.read(machine, reading, now);
            }
            "The file keeps changing while it is read".into()
        } else {
            reading.version = says.version;
            if reading.got.len() < reading.spans.len() {
                return self.read(machine, reading, now);
            }
            return vec![Out::Tell(Answer::Read { id: reading.id, answer: Ok(reading.done(says.size)) })];
        };
        vec![Out::Tell(What::Read(reading).fail(why))]
    }
}

impl What {
    fn is_sending(&self) -> bool {
        matches!(self, What::Patch { stage: Stage::Sending, .. })
    }

    fn fail(self, why: String) -> Answer {
        match self {
            What::List { machine, path } => Answer::Listed { machine, path, answer: Err(why) },
            What::Read(Reading { id, .. }) => Answer::Read { id, answer: Err(why) },
            What::Patch { id, stage: Stage::Finished, .. } => {
                let why = format!("{why}, so it isn't known whether the file was saved");
                Answer::Patched { id, answer: Err(NotSaved::Failed(why)) }
            }
            What::Patch { id, .. } => Answer::Patched { id, answer: Err(NotSaved::Failed(why)) },
            What::NewFile { id, .. } | What::LookFor { id, .. } | What::Delete { id, .. } | What::Other { id } => {
                Answer::Changed { id, answer: Err(NotChanged::Failed(why)) }
            }
            What::Git(place) => Answer::Git(place, Err(why)),
        }
    }
}

fn changed(id: u64, answer: Result<(), NotChanged>) -> Out {
    Out::Tell(Answer::Changed { id, answer })
}

fn listing(path: &str) -> Value {
    json!({ "mode": "local", "path": path })
}

/// The stretches of the file that the pieces are in, those close together as one.
fn spans(pieces: &[Piece]) -> Vec<Range<u64>> {
    let mut spans: Vec<Range<u64>> = Vec::new();
    for piece in pieces {
        let Piece::File(range) = piece else { continue };
        match spans.last_mut() {
            Some(last) if range.start <= last.end + GAP => last.end = range.end,
            _ => spans.push(range.clone()),
        }
    }
    if spans.is_empty() {
        // What state the file is in is wanted too.
        spans.push(0..1);
    }
    spans
}

impl Reading {
    fn add(&mut self, says: &Says) -> Result<(), String> {
        let span = &self.spans[self.got.len() - 1];
        let got = self.got.last_mut().expect("one is on its way");
        let bytes = BASE64.decode(&says.data).map_err(|e| format!("What the machine sent can't be read: {e}"))?;
        let at = span.start + got.len() as u64;
        if says.offset != at || at + bytes.len() as u64 > span.end {
            return Err("The machine sent another part of the file than it was asked for".into());
        }
        got.extend(bytes);
        Ok(())
    }

    /// Puts the pieces together. There is less of them if the file ends before.
    fn done(self, size: u64) -> Read {
        let mut bytes = Vec::new();
        for piece in &self.pieces {
            match piece {
                Piece::New(new) => bytes.extend_from_slice(new),
                Piece::File(range) => {
                    let at = self.spans.partition_point(|span| span.end < range.end);
                    let (span, got) = (&self.spans[at], &self.got[at]);
                    let within = |offset: u64| got.len().min((offset - span.start) as usize);
                    bytes.extend_from_slice(&got[within(range.start)..within(range.end)]);
                }
            }
        }
        Read { bytes, size, version: self.version }
    }
}

#[cfg(test)]
mod tests;
