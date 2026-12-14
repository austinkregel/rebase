use std::collections::{BTreeMap, VecDeque};

use super::*;
use crate::document::Edit;

/// The server and a machine behind it, as far as files go. A folder ends with `/`.
#[derive(Default)]
struct Machine {
    files: BTreeMap<String, Vec<u8>>,
    /// Names the state of all files.
    changes: u64,
    patches: HashMap<String, (Value, Vec<u8>)>,
    puts: HashMap<String, String>,
    said: VecDeque<(&'static str, Value)>,
    /// What was asked of it, without what is sent after it.
    heard: Vec<(&'static str, Value)>,
}

impl Machine {
    fn new(files: &[(&str, &str)]) -> Machine {
        let files = files.iter().map(|(path, text)| ((*path).to_owned(), text.as_bytes().to_vec())).collect();
        Machine { files, ..Machine::default() }
    }

    fn version(&self) -> String {
        format!("v{}", self.changes)
    }

    fn has(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.files.contains_key(&format!("{path}/"))
    }

    fn say(&mut self, event: &'static str, request: &str, mut data: Value) {
        data["requestId"] = request.into();
        self.said.push_back((event, data));
    }

    /// What the agent does before it changes something.
    fn check(data: &Value) -> Result<(), Value> {
        let is_protected = ["path", "newPath"].iter().any(|key| data[key].as_str().is_some_and(|path| path.starts_with("/etc")));
        if is_protected && data["force"] != true { Err(json!({ "ok": false, "error": IS_PROTECTED })) } else { Ok(()) }
    }

    fn take(&mut self, event: &'static str, data: Value) {
        let request = data["requestId"].as_str().expect("an id").to_owned();
        let path = data["path"].as_str().unwrap_or_default().to_owned();
        if !event.ends_with("_chunk") && !event.ends_with("_finish") {
            assert_eq!(data["clientId"], "m");
            self.heard.push((event, data.clone()));
            let passed_on = match event {
                "dir_list_request" => "dir_list_dispatched",
                "file_get_request" => "file_get_dispatched",
                "file_patch_start" => "file_patch_dispatched",
                "file_put_start" => "file_put_dispatched",
                "file_mkdir_request" => "file_mkdir_dispatched",
                "file_rename_request" => "file_rename_dispatched",
                "file_delete_request" => "file_delete_dispatched",
                other => panic!("{other}"),
            };
            self.say(passed_on, &request, json!({}));
        }
        let result = match event {
            "dir_list_request" => {
                let names = self.files.keys().filter(|it| paths::parent(it.trim_end_matches('/')) == Some(&path));
                let entry = |it: &String| json!({ "name": it.trim_end_matches('/').rsplit('/').next(), "type": if it.ends_with('/') { "dir" } else { "file" } });
                let entries: Vec<Value> = names.map(entry).collect();
                self.say("dir_list_response", &request, json!({ "entries": entries }));
                return;
            }
            "file_get_request" => {
                let Some(file) = self.files.get(&path).cloned() else {
                    self.say("file_get_result", &request, json!({ "ok": false, "error": "no such file" }));
                    return;
                };
                let (offset, length) = (data["offset"].as_u64().unwrap() as usize, data["length"].as_u64().unwrap() as usize);
                assert!(offset > 0 || length > 0, "that would be all of it");
                let part = &file[offset.min(file.len())..file.len().min(offset + length)];
                for (i, chunk) in part.chunks(CHUNK).enumerate() {
                    self.say("file_get_chunk", &request, json!({ "offset": offset + i * CHUNK, "data": BASE64.encode(chunk) }));
                }
                let result = json!({ "ok": true, "size": file.len(), "version": self.version(), "returned": part.len(), "eof": offset + length >= file.len() });
                self.say("file_get_result", &request, result);
                return;
            }
            "file_patch_start" => {
                if let Err(mut refused) = Self::check(&data) {
                    refused["errorCode"] = "force_required".into();
                    self.say("file_patch_result", &request, refused);
                } else if data["version"] != self.version() {
                    self.say("file_patch_result", &request, json!({ "ok": false, "error": "it changed", "errorCode": "stale" }));
                } else {
                    self.patches.insert(request.clone(), (data, Vec::new()));
                    self.say("file_patch_ready", &request, json!({}));
                }
                return;
            }
            "file_patch_chunk" => {
                let (_, text) = self.patches.get_mut(&request).expect("it was started");
                assert_eq!(data["offset"], text.len());
                let bytes = BASE64.decode(data["data"].as_str().unwrap()).expect("base64");
                assert!(bytes.len() <= CHUNK);
                text.extend(bytes);
                return;
            }
            "file_patch_finish" => {
                let (start, text) = self.patches.remove(&request).expect("it was started");
                let file = self.files.get_mut(start["path"].as_str().unwrap()).expect("it is there");
                let (mut text, mut made, mut at) = (text.as_slice(), Vec::new(), 0);
                for edit in start["edits"].as_array().unwrap() {
                    let number = |key: &str| edit[key].as_u64().unwrap() as usize;
                    made.extend_from_slice(&file[at..number("offset")]);
                    let (new, rest) = text.split_at(number("insertLen"));
                    made.extend_from_slice(new);
                    (text, at) = (rest, number("offset") + number("removeLen"));
                }
                assert!(text.is_empty());
                made.extend_from_slice(&file[at..]);
                *file = made;
                let size = file.len();
                self.changes += 1;
                self.say("file_patch_result", &request, json!({ "ok": true, "size": size, "version": self.version() }));
                return;
            }
            "file_put_start" if Self::check(&data).is_ok() && self.has(&path) => ("file_put_result", json!({ "ok": false, "error": "it exists", "errorCode": "exists" })),
            "file_put_start" => {
                assert_eq!((&data["size"], &data["overwrite"]), (&json!(0), &json!(false)));
                let accept = Self::check(&data).map(|()| self.puts.insert(request.clone(), path));
                ("file_put_result", accept.map_or_else(|refused| refused, |_| json!({ "ok": true })))
            }
            "file_put_finish" => {
                let path = self.puts.remove(&request).expect("it was started");
                self.files.insert(path, Vec::new());
                ("file_put_result", json!({ "ok": true, "size": 0, "version": self.version() }))
            }
            "file_mkdir_request" => {
                let made = Self::check(&data).map(|()| self.files.insert(format!("{path}/"), Vec::new()));
                ("file_mkdir_result", made.map_or_else(|refused| refused, |_| json!({ "ok": true })))
            }
            "file_rename_request" => {
                let to = data["newPath"].as_str().unwrap().to_owned();
                let result = match Self::check(&data) {
                    Err(refused) => refused,
                    Ok(()) if self.has(&to) && data["force"] != true => json!({ "ok": false, "error": format!("destination exists: {to}") }),
                    Ok(()) => {
                        let file = self.files.remove(&path).expect("it is there");
                        self.files.insert(to, file);
                        json!({ "ok": true })
                    }
                };
                ("file_rename_result", result)
            }
            "file_delete_request" => {
                let (folder, all) = (format!("{path}/"), data["recursive"] == true);
                let result = match Self::check(&data) {
                    Err(refused) => refused,
                    Ok(()) if all && data["force"] != true => json!({ "ok": false, "error": "recursive delete requires force=true" }),
                    Ok(()) if !all && self.files.keys().any(|it| it.starts_with(&folder) && *it != folder) => json!({ "ok": false, "error": IS_NOT_EMPTY }),
                    Ok(()) => {
                        self.files.retain(|it, _| !it.starts_with(&folder) && *it != path);
                        json!({ "ok": true })
                    }
                };
                ("file_delete_result", result)
            }
            other => panic!("{other}"),
        };
        self.say(result.0, &request, result.1);
    }
}

fn said(event: &str, data: &Value) -> Said {
    serde_json::from_str(&json!({ "event": event, "data": data }).to_string()).expect("a message")
}

fn hear(requests: &mut Requests, event: &str, data: &Value) -> Vec<Out> {
    requests.hear(&said(event, data), Instant::now()).expect("it makes sense").expect("it is about files")
}

/// Lets them talk until there is nothing left to say.
fn talk(requests: &mut Requests, machine: &mut Machine, mut out: Vec<Out>) -> Vec<Answer> {
    let mut answers = Vec::new();
    loop {
        for it in out {
            match it {
                Out::Send(event, data) => machine.take(event, data),
                Out::Tell(answer) => answers.push(answer),
            }
        }
        out = match machine.said.pop_front() {
            Some((event, data)) => hear(requests, event, &data),
            None if requests.has_more() => requests.more(Instant::now()),
            None => break,
        };
    }
    assert_eq!(requests.until(), None, "nothing is left over");
    answers
}

fn ask(machine: &mut Machine, command: Command) -> Answer {
    let mut requests = Requests::default();
    let out = requests.ask(command, Instant::now());
    let mut answers = talk(&mut requests, machine, out);
    assert_eq!(answers.len(), 1, "{answers:?}");
    answers.remove(0)
}

fn read(path: &str, pieces: Vec<Piece>) -> Command {
    Command::Read { id: 7, machine: "m".into(), path: path.into(), pieces }
}

fn patch(path: &str, version: &str, edits: Vec<Edit>, force: bool) -> Command {
    Command::Patch { id: 7, machine: "m".into(), path: path.into(), patch: Patch { version: version.into(), edits, force } }
}

fn change(machine: &mut Machine, change: Change, force: bool) -> Result<(), NotChanged> {
    match ask(machine, Command::Change { id: 7, machine: "m".into(), change, force }) {
        Answer::Changed { id: 7, answer } => answer,
        other => panic!("{other:?}"),
    }
}

fn failed<T>(why: &str) -> Result<T, NotChanged> {
    Err(NotChanged::Failed(why.into()))
}

#[test]
fn a_file_is_read_in_pieces_with_new_text_between_them() {
    let text: String = (0..600_000).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
    let mut machine = Machine::new(&[("/a", &text)]);
    let of = |range: Range<usize>| text[range].to_owned();
    for (pieces, should, asked) in [
        (vec![Piece::File(0..600_000)], of(0..600_000), vec![(0, 600_000)]),
        (vec![Piece::File(0..700_000)], of(0..600_000), vec![(0, 700_000)]),
        (vec![Piece::File(650_000..700_000)], String::new(), vec![(650_000, 50_000)]),
        (vec![Piece::File(5..10), Piece::New(b"new".into()), Piece::File(12..20)], of(5..10) + "new" + &of(12..20), vec![(5, 15)]),
        (vec![Piece::File(5..10), Piece::File(300_000..300_010)], of(5..10) + &of(300_000..300_010), vec![(5, 5), (300_000, 10)]),
        (vec![Piece::New(b"only".into())], "only".into(), vec![(0, 1)]),
        (vec![Piece::File(599_990..600_010), Piece::New(b"end".into())], of(599_990..600_000) + "end", vec![(599_990, 20)]),
    ] {
        machine.heard.clear();
        let Answer::Read { id: 7, answer } = ask(&mut machine, read("/a", pieces)) else { panic!() };
        assert_eq!(answer, Ok(Read { bytes: should.into_bytes(), size: 600_000, version: "v0".into() }));
        let spans: Vec<(u64, u64)> = machine.heard.iter().map(|(_, it)| (it["offset"].as_u64().unwrap(), it["length"].as_u64().unwrap())).collect();
        assert_eq!(spans, asked);
    }
    assert_eq!(ask(&mut machine, read("/b", vec![Piece::File(0..5)])), Answer::Read { id: 7, answer: Err("no such file".into()) });
    machine.files.insert("/empty".into(), Vec::new());
    let Answer::Read { answer, .. } = ask(&mut machine, read("/empty", vec![Piece::File(0..5)])) else { panic!() };
    assert_eq!(answer, Ok(Read { bytes: Vec::new(), size: 0, version: "v0".into() }));
}

/// Asks for two stretches of a file that changes after each answer, `changes` times.
fn read_changing(changes: u64) -> Result<Read, String> {
    let (mut requests, mut left) = (Requests::default(), changes);
    let mut machine = Machine::new(&[("/a", &"x".repeat(300_000))]);
    let mut out = requests.ask(read("/a", vec![Piece::File(0..1), Piece::File(200_000..200_002)]), Instant::now());
    loop {
        match out.pop() {
            Some(Out::Tell(Answer::Read { answer, .. })) => return answer,
            Some(Out::Send(event, data)) => machine.take(event, data),
            _ => {}
        }
        let (event, data) = machine.said.pop_front().expect("it goes on");
        out = hear(&mut requests, event, &data);
        if event == "file_get_result" && left > 0 {
            left -= 1;
            machine.changes += 1;
        }
    }
}

#[test]
fn all_that_is_read_is_of_one_state_of_the_file() {
    assert_eq!(read_changing(0).expect("it is read").version, "v0");
    assert_eq!(read_changing(1).expect("it is read again").version, "v1");
    assert_eq!(read_changing(100), Err("The file keeps changing while it is read".into()));
}

#[test]
fn what_gets_lost_on_the_way_is_noticed() {
    let data = BASE64.encode("abcd");
    let result = json!({ "ok": true, "size": 10, "version": "v", "returned": 4 });
    for (chunks, why) in [
        (vec![(2, data.as_str())], "The machine sent another part of the file than it was asked for"),
        (vec![(0, data.as_str()), (0, data.as_str())], "The machine sent another part of the file than it was asked for"),
        (vec![(0, data.as_str()), (4, data.as_str())], "The machine sent another part of the file than it was asked for"),
        (vec![(0, "?")], "What the machine sent can't be read: Invalid symbol 63, offset 0."),
        (vec![], "Only 0 of 4 bytes arrived"),
    ] {
        let mut requests = Requests::default();
        let out = requests.ask(read("/a", vec![Piece::File(0..6)]), Instant::now());
        let [Out::Send(_, request)] = &out[..] else { panic!() };
        let id = &request["requestId"];
        let mut answers = Vec::new();
        for (offset, data) in chunks {
            answers.extend(hear(&mut requests, "file_get_chunk", &json!({ "requestId": id, "offset": offset, "data": data })));
        }
        let mut result = result.clone();
        result["requestId"] = id.clone();
        answers.extend(hear(&mut requests, "file_get_result", &result));
        assert_eq!(answers, [Out::Tell(Answer::Read { id: 7, answer: Err(why.into()) })]);
    }
}

#[test]
fn only_new_text_is_sent_and_put_where_it_belongs() {
    let mut machine = Machine::new(&[("/a", "one two three")]);
    let long = "汉".repeat(200_000);
    let edits = vec![
        Edit { offset: 0, remove: 3, insert: long.clone().into() },
        Edit { offset: 7, remove: 0, insert: b"!".into() },
        Edit { offset: 8, remove: 5, insert: Vec::new() },
    ];
    let Answer::Patched { id: 7, answer } = ask(&mut machine, patch("/a", "v0", edits, false)) else { panic!() };
    assert_eq!(answer, Ok(Saved { size: 600_006, version: "v1".into() }));
    assert!(machine.files["/a"] == (long + " two! ").into_bytes());
    // There may be nothing new at all.
    let edits = vec![Edit { offset: 1, remove: 600_005, insert: Vec::new() }];
    assert!(matches!(ask(&mut machine, patch("/a", "v1", edits, false)), Answer::Patched { answer: Ok(Saved { size: 1, .. }), .. }));
}

#[test]
fn why_a_file_is_not_saved() {
    let mut machine = Machine::new(&[("/a", "one"), ("/etc/a", "one")]);
    let edit = || vec![Edit { offset: 0, remove: 1, insert: b"O".into() }];
    let mut save = |path, version, force| match ask(&mut machine, patch(path, version, edit(), force)) {
        Answer::Patched { answer, .. } => answer.map(|_| ()),
        other => panic!("{other:?}"),
    };
    assert_eq!(save("/a", "old", false), Err(NotSaved::Stale));
    assert_eq!(save("/etc/a", "v0", false), Err(NotSaved::Protected));
    assert_eq!(save("/etc/a", "v0", true), Ok(()));
    // Too much to say where the changes are.
    let edits = (0..40_000).map(|i| Edit { offset: i * 10, remove: 1, insert: Vec::new() }).collect();
    let Answer::Patched { answer, .. } = ask(&mut machine, patch("/a", "v1", edits, false)) else { panic!() };
    assert_eq!(answer, Err(NotSaved::Failed("The changes are in too many places to be saved in one go".into())));
}

/// How far a patch has come when something happens.
fn patching(steps: usize) -> Requests {
    let mut requests = Requests::default();
    let mut machine = Machine::new(&[("/a", "one")]);
    let insert = vec![b'x'; 2 * CHUNK];
    let mut out = requests.ask(patch("/a", "v0", vec![Edit { offset: 0, remove: 0, insert }], false), Instant::now());
    for _ in 0..steps {
        for it in out {
            let Out::Send(event, data) = it else { panic!("it is over") };
            machine.take(event, data);
        }
        out = match machine.said.pop_front() {
            Some((event, data)) => hear(&mut requests, event, &data),
            None => requests.more(Instant::now()),
        };
    }
    requests
}

#[test]
fn a_connection_that_breaks_says_whether_the_file_can_have_changed() {
    // Passed on, ready, two pieces of text, and then the end.
    for (steps, is_known) in [(0, true), (1, true), (2, true), (4, true), (5, false)] {
        let mut requests = patching(steps);
        let [Answer::Patched { answer: Err(NotSaved::Failed(why)), .. }] = &requests.lost("The connection was lost")[..] else { panic!() };
        assert_eq!(why == "The connection was lost", is_known, "{steps}: {why}");
        assert!(why.ends_with("it isn't known whether the file was saved") != is_known, "{steps}: {why}");
        assert!(requests.until().is_none() && !requests.has_more());
    }
}

#[test]
fn how_long_to_wait_depends_on_what_for() {
    let now = Instant::now();
    let left = |steps: usize| patching(steps).until().expect("it waits") - now;
    for (steps, within) in [(0, PASSED_ON_WITHIN), (1, ANSWERED_WITHIN), (2, SENT_WITHIN), (4, SENT_WITHIN), (5, WRITTEN_WITHIN)] {
        let left = left(steps);
        assert!(left >= within && left < within + Duration::from_secs(4), "{steps}: {left:?}");
    }
    let mut requests = patching(1);
    assert_eq!(requests.late(now, "host"), []);
    let [Out::Tell(Answer::Patched { answer: Err(NotSaved::Failed(why)), .. })] = &requests.late(now + Duration::from_secs(30), "host")[..] else { panic!() };
    assert_eq!(why, "The machine didn't answer in time");
    let late = patching(0).late(now + Duration::from_secs(10), "host");
    let [Out::Tell(Answer::Patched { answer: Err(NotSaved::Failed(why)), .. })] = &late[..] else { panic!() };
    assert_eq!(why, "host can't change files. It needs a newer compute-agent-server.");
}

#[test]
fn other_requests_go_in_between_the_text() {
    let mut requests = patching(3);
    assert!(requests.has_more());
    let out = requests.ask(Command::List { machine: "m".into(), path: "/".into() }, Instant::now());
    assert!(matches!(&out[..], [Out::Send("dir_list_request", _)]));
    assert!(matches!(&requests.more(Instant::now())[..], [Out::Send("file_patch_chunk", _)]));
}

#[test]
fn files_and_folders_are_made_and_never_replace_anything() {
    let mut machine = Machine::new(&[("/a", "one")]);
    assert_eq!(change(&mut machine, Change::NewFile { path: "/b".into() }, false), Ok(()));
    assert_eq!(change(&mut machine, Change::NewFile { path: "/a".into() }, false), failed("it exists"));
    assert_eq!(change(&mut machine, Change::NewFolder { path: "/c".into() }, false), Ok(()));
    assert_eq!(change(&mut machine, Change::Rename { from: "/b".into(), to: "/d".into() }, false), Ok(()));
    assert_eq!(change(&mut machine, Change::Rename { from: "/d".into(), to: "/a".into() }, false), failed("destination exists: /a"));
    assert_eq!(machine.files.keys().collect::<Vec<_>>(), ["/a", "/c/", "/d"]);
    assert_eq!(machine.files["/a"], b"one");
}

#[test]
fn a_protected_place_is_only_changed_when_asked_twice() {
    let mut machine = Machine::new(&[("/etc/a", "one"), ("/etc/b", "two"), ("/etc/d/", ""), ("/etc/d/x", "")]);
    let rename = |to: &str| Change::Rename { from: "/etc/a".into(), to: to.into() };
    for what in [
        Change::NewFile { path: "/etc/n".into() },
        Change::NewFolder { path: "/etc/n".into() },
        rename("/etc/c"),
        Change::Delete { path: "/etc/a".into() },
        Change::Delete { path: "/etc/d".into() },
    ] {
        assert_eq!(change(&mut machine, what, false), Err(NotChanged::Protected));
    }
    assert_eq!(machine.files.len(), 4);
    // The agent itself would replace it now.
    assert_eq!(change(&mut machine, rename("/etc/b"), true), failed("b is there already"));
    assert_eq!(change(&mut machine, rename("/etc/B"), true), failed("b is there already"), "on some systems that is the same");
    assert_eq!(machine.files["/etc/b"], b"two");
    assert_eq!(change(&mut machine, rename("/etc/c"), true), Ok(()));
    assert_eq!(change(&mut machine, Change::Delete { path: "/etc/d".into() }, true), Ok(()));
    assert_eq!(change(&mut machine, Change::NewFile { path: "/etc/n".into() }, true), Ok(()));
    assert_eq!(machine.files.keys().collect::<Vec<_>>(), ["/etc/b", "/etc/c", "/etc/n"]);
}

#[test]
fn a_folder_goes_with_what_is_in_it() {
    let mut machine = Machine::new(&[("/a/", ""), ("/a/x", ""), ("/ab", ""), ("/e/", "")]);
    assert_eq!(change(&mut machine, Change::Delete { path: "/a".into() }, false), Ok(()));
    assert_eq!(change(&mut machine, Change::Delete { path: "/e".into() }, false), Ok(()));
    assert_eq!(machine.files.keys().collect::<Vec<_>>(), ["/ab"]);
    // An empty one never needs more than the harmless request.
    assert_eq!(machine.heard.iter().map(|(_, it)| it["recursive"] == true).collect::<Vec<_>>(), [false, true, false]);
}

#[test]
fn an_answer_without_a_number_is_for_the_first_that_waits() {
    let mut requests = Requests::default();
    let now = Instant::now();
    for (id, name) in [(1, "/a"), (2, "/b")] {
        requests.ask(Command::Change { id, machine: "m".into(), change: Change::NewFolder { path: name.into() }, force: false }, now);
    }
    let answer = hear(&mut requests, "file_mkdir_result", &json!({ "ok": false, "error": "client offline" }));
    assert_eq!(answer, [Out::Tell(Answer::Changed { id: 1, answer: failed("The machine isn't connected") })]);
    // One of another kind, and one that nobody here asked for.
    assert_eq!(hear(&mut requests, "file_rename_result", &json!({ "ok": false, "error": "client offline" })), []);
    assert_eq!(hear(&mut requests, "file_mkdir_result", &json!({ "requestId": "other", "ok": true })), []);
    assert_eq!(requests.gone(&["n"]), [Answer::Changed { id: 2, answer: failed("The machine isn't connected") }]);
}

#[test]
fn only_what_was_refused_is_over() {
    let mut requests = Requests::default();
    let now = Instant::now();
    requests.ask(Command::List { machine: "m".into(), path: "/".into() }, now);
    requests.ask(read("/a", vec![Piece::File(0..5)]), now);
    let refused = json!({ "event": "file_get_request", "error": "forbidden: admin role required" });
    assert_eq!(hear(&mut requests, "error", &refused), [Out::Tell(Answer::Read { id: 7, answer: Err("The server refused: forbidden: admin role required".into()) })]);
    assert_eq!(hear(&mut requests, "error", &json!({ "event": "shell_start", "error": "no" })), []);
    assert!(requests.until().is_some(), "the folder is still to come");
    // What has nothing to do with files is somebody else's.
    assert!(requests.hear(&said("stats", &json!({})), now).expect("it makes sense").is_none());
}

#[test]
fn git_is_asked_about_a_folder() {
    let mut requests = Requests::default();
    let place = || Place { machine: "m".into(), folder: "/srv/app".into() };
    let mut answer = |mut says: Value| {
        let mut out = requests.ask(Command::Git(place()), Instant::now());
        let Some(Out::Send("exec_request", data)) = out.pop() else { panic!("{out:?}") };
        assert_eq!((&data["clientId"], &data["command"], &data["cwd"]), (&json!("m"), &json!(git::COMMAND), &json!("/srv/app")));
        says["requestId"] = data["requestId"].clone();
        assert_eq!(hear(&mut requests, "exec_dispatched", &json!({ "requestId": data["requestId"] })), []);
        let left = requests.until().expect("it waits") - Instant::now();
        assert!(left > Duration::from_secs(GIT_WITHIN), "the agent gives up first: {left:?}");
        let mut out = hear(&mut requests, "exec_result", &says);
        let Some(Out::Tell(Answer::Git(it, said))) = out.pop() else { panic!("{out:?}") };
        assert_eq!((it, requests.until()), (place(), None));
        said
    };
    let said = answer(json!({ "ok": true, "code": 0, "stdout": "## main\n M a.rs\n", "stderr": "" }));
    assert_eq!(said, Ok(Some(git::Status { branch: Some("main".into()), changed: 1 })));
    let none = json!({ "ok": false, "code": 128, "stdout": "", "stderr": "fatal: not a git repository: .git", "error": "exit status 128" });
    assert_eq!(answer(none), Ok(None));
    assert_eq!(answer(json!({ "ok": false, "error": "client offline" })), Err("The machine isn't connected".into()));
}
