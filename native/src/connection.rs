//! The thread that talks to the server, so the window never waits. It reports what the server
//! says as `Event`s and takes `Command`s. It connects again by itself, however often that takes.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use iced::futures::Stream;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use serde::Deserialize;
use serde_json::json;
use sunday_kit::account::Access;
use sunday_kit::link::{ConnectError, Link, Mailbox, Next, Said, Sender, mailbox};
use sunday_kit::server::Machine;
use sunday_kit::threads::{AbortOnPanic, Backoff};

use crate::files::Entry;
use crate::machines::{Alerts, Report};

/// The longest wait between tries, in seconds. Somebody may be looking at the window.
const LONGEST_WAIT: u64 = 8;
/// How often to look whether the person has signed in again on Home.
const SIGNED_IN_YET: Duration = Duration::from_secs(1);
/// The server says at once that it passes a request on.
const PASSED_ON_WITHIN: Duration = Duration::from_secs(5);
/// An agent gives up on a folder after 15 seconds.
const ANSWERED_WITHIN: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub enum Command {
    /// Ask what is in a folder. There is always one `Event::Listed` for it.
    List { machine: String, path: String },
}

#[derive(Debug, Clone)]
pub enum Event {
    Ready(Handle),
    State(State),
    Machines(Vec<Machine>),
    Report(String, Report),
    Alerts(String, Alerts),
    Listed { machine: String, path: String, answer: Result<Vec<Entry>, String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Connecting,
    Connected,
    /// It is tried again and again.
    Lost(String),
    /// Until the person signs in again on Home.
    SignedOut,
}

#[derive(Debug, Clone)]
pub struct Handle(Sender<Command>);

impl Handle {
    pub fn send(&self, command: Command) {
        self.0.send(command);
    }
}

/// A handle with nothing behind it but the other end of its queue.
#[cfg(test)]
pub fn test_handle() -> (Handle, Mailbox<Command>) {
    let (sender, mailbox) = mailbox();
    (Handle(sender), mailbox)
}

/// Starts the thread and returns its events.
pub fn start(access: &Access) -> impl Stream<Item = Event> + use<> {
    let (events, stream) = unbounded();
    let access = access.clone();
    std::thread::Builder::new()
        .name("connection".into())
        .spawn(move || {
            let _guard = AbortOnPanic;
            let (sender, commands) = mailbox();
            let mut connection = Connection { access, commands, events, asked: HashMap::new() };
            connection.tell(Event::Ready(Handle(sender)));
            connection.run();
        })
        .expect("cannot start the connection's thread");
    stream
}

struct Connection {
    access: Access,
    commands: Mailbox<Command>,
    events: UnboundedSender<Event>,
    /// Requests without an answer, by their id.
    asked: HashMap<String, Asked>,
}

struct Asked {
    machine: String,
    path: String,
    passed_on: bool,
    until: Instant,
}

/// The server's messages that matter here. The others are for its own pages.
enum About {
    Machines(Vec<Machine>),
    Report(String, Report),
    Alerts(String, Alerts),
    PassedOn(String),
    Listed { request: String, answer: Result<Vec<Entry>, String> },
    /// The person isn't allowed to do this.
    Forbidden(String),
    Other,
}

impl About {
    fn read(said: &Said) -> Result<About, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Machines {
            client_ids: Vec<Machine>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Of<T> {
            client_id: String,
            data: T,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct PassedOn {
            request_id: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Listed {
            request_id: String,
            entries: Option<Vec<Entry>>,
            #[serde(default)]
            error: String,
        }
        #[derive(Deserialize)]
        struct Forbidden {
            #[serde(default)]
            event: String,
            error: String,
        }
        Ok(match said.event.as_str() {
            "client_list" => About::Machines(said.read::<Machines>()?.client_ids),
            "stats" => {
                let Of { client_id, data } = said.read()?;
                About::Report(client_id, data)
            }
            "alerts" => {
                let Of { client_id, data } = said.read()?;
                About::Alerts(client_id, data)
            }
            "dir_list_dispatched" => About::PassedOn(said.read::<PassedOn>()?.request_id),
            "dir_list_response" => {
                let Listed { request_id, entries, error } = said.read()?;
                let answer = if error.is_empty() { Ok(entries.unwrap_or_default()) } else { Err(error) };
                About::Listed { request: request_id, answer }
            }
            "error" => {
                let Forbidden { event, error } = said.read()?;
                if event == "dir_list_request" { About::Forbidden(error) } else { About::Other }
            }
            _ => About::Other,
        })
    }
}

impl Connection {
    /// Without a window there is nobody to tell, and the program ends.
    fn tell(&self, event: Event) {
        let _ = self.events.unbounded_send(event);
    }

    fn run(&mut self) -> ! {
        let mut backoff = Backoff::up_to(LONGEST_WAIT);
        loop {
            let Some(cookie) = self.access.cookie() else {
                self.wait_for_sign_in(None);
                continue;
            };
            let why = match Link::connect(&self.access.server, &cookie) {
                Err(ConnectError::SignedOut) => {
                    self.wait_for_sign_in(Some(&cookie));
                    continue;
                }
                Err(ConnectError::Failed(why)) => why,
                Ok(mut link) => {
                    backoff.reset();
                    self.tell(Event::State(State::Connected));
                    self.follow(&mut link)
                }
            };
            log::warn!("{}: {why}", self.access.server.host());
            self.tell(Event::State(State::Lost(why)));
            self.refuse_until(Instant::now() + backoff.wait());
            self.tell(Event::State(State::Connecting));
        }
    }

    fn wait_for_sign_in(&mut self, refused: Option<&str>) {
        self.tell(Event::State(State::SignedOut));
        while self.access.cookie().as_deref() == refused || self.access.cookie().is_none() {
            self.refuse_until(Instant::now() + SIGNED_IN_YET);
        }
        self.tell(Event::State(State::Connecting));
    }

    /// Nobody can be asked anything now, and nobody will answer what was asked before.
    fn refuse_until(&mut self, until: Instant) {
        self.give_up(|_| true, "The connection was lost");
        while let Some(Command::List { machine, path }) = self.commands.wait(until) {
            self.tell(Event::Listed { machine, path, answer: Err("There is no connection".into()) });
        }
    }

    fn give_up(&mut self, which: impl Fn(&Asked) -> bool, why: &str) {
        let (over, asked) = std::mem::take(&mut self.asked).into_iter().partition(|(_, asked)| which(asked));
        self.asked = asked;
        for Asked { machine, path, .. } in HashMap::into_values(over) {
            self.tell(Event::Listed { machine, path, answer: Err(why.to_owned()) });
        }
    }

    /// Returns why the connection is over.
    fn follow(&mut self, link: &mut Link) -> String {
        loop {
            if let Err(why) = self.turn(link) {
                return why;
            }
        }
    }

    fn turn(&mut self, link: &mut Link) -> Result<(), String> {
        let until = self.asked.values().map(|asked| asked.until).min();
        match link.next(&self.commands, until)? {
            Next::Time => {
                let now = Instant::now();
                let host = self.access.server.host().to_owned();
                let is_late = |asked: &Asked| asked.until <= now;
                self.give_up(|asked| is_late(asked) && !asked.passed_on, &format!("{host} can't list folders. It needs a newer compute-agent-server."));
                self.give_up(is_late, "The machine didn't answer in time");
            }
            Next::Woken => {
                while let Some(Command::List { machine, path }) = self.commands.take() {
                    let id = uuid::Uuid::new_v4().to_string();
                    link.send("dir_list_request", json!({ "clientId": machine, "requestId": id, "mode": "local", "path": path }))?;
                    self.asked.insert(id, Asked { machine, path, passed_on: false, until: Instant::now() + PASSED_ON_WITHIN });
                }
            }
            Next::Said(said) => match About::read(&said) {
                Ok(about) => self.hear(about),
                // One message that makes no sense is no reason to do without the others.
                Err(why) => log::error!("{why}"),
            },
        }
        Ok(())
    }

    fn hear(&mut self, about: About) {
        match about {
            About::Machines(machines) => self.tell(Event::Machines(machines)),
            About::Report(machine, report) => self.tell(Event::Report(machine, report)),
            About::Alerts(machine, alerts) => self.tell(Event::Alerts(machine, alerts)),
            About::PassedOn(request) => {
                if let Some(asked) = self.asked.get_mut(&request) {
                    asked.passed_on = true;
                    asked.until = Instant::now() + ANSWERED_WITHIN;
                }
            }
            About::Listed { request, answer } => {
                // Older servers send every answer to everyone.
                if let Some(Asked { machine, path, .. }) = self.asked.remove(&request) {
                    self.tell(Event::Listed { machine, path, answer });
                }
            }
            // It doesn't say which request it was. All of them are refused for the same reason.
            About::Forbidden(why) => self.give_up(|asked| !asked.passed_on, &format!("The server refused: {why}")),
            About::Other => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};

    use iced::futures::StreamExt;
    use serde_json::Value;
    use sunday_kit::account::Account;
    use sunday_kit::server::Server;
    use sunday_kit::testing::temporary_directory;
    use tungstenite::handshake::server::{ErrorResponse, Request, Response};
    use tungstenite::{Message, WebSocket};

    use super::*;

    /// A server that does what the test says.
    struct Stand {
        listener: TcpListener,
        access: Access,
    }

    impl Stand {
        fn new(name: &str) -> Stand {
            let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
            let address = format!("http://localhost:{}", listener.local_addr().expect("an address").port());
            let access = Access { server: Server::parse(&address).expect("an address"), state_directory: temporary_directory(name) };
            let stand = Stand { listener, access };
            stand.sign_in("good");
            stand
        }

        fn sign_in(&self, cookie: &str) {
            let mut account = Account::load(&self.access.state_directory, &self.access.server.origin()).expect("an account");
            account.set_session(Some(cookie.into()));
        }

        /// Takes a connection with the cookie `good`, and refuses others. `None` for those.
        #[allow(clippy::result_large_err)]
        fn accept(&self) -> Option<WebSocket<TcpStream>> {
            let (stream, _) = self.listener.accept().expect("a connection");
            let check = |request: &Request, response: Response| {
                assert_eq!(request.uri().path(), "/ws/dashboard");
                if request.headers().get("cookie").is_some_and(|cookie| cookie == "session=good") {
                    return Ok(response);
                }
                let mut refused = ErrorResponse::new(None);
                *refused.status_mut() = tungstenite::http::StatusCode::UNAUTHORIZED;
                Err(refused)
            };
            tungstenite::accept_hdr(stream, check).ok()
        }
    }

    fn say(socket: &mut WebSocket<TcpStream>, event: &str, data: Value) {
        socket.send(Message::text(json!({ "event": event, "data": data }).to_string())).expect("it listens");
    }

    /// The next request.
    fn hear(socket: &mut WebSocket<TcpStream>) -> Value {
        loop {
            if let Message::Text(text) = socket.read().expect("it talks") {
                return serde_json::from_str(&text).expect("JSON");
            }
        }
    }

    struct Heard(std::pin::Pin<Box<dyn Stream<Item = Event> + Send>>);

    impl Heard {
        fn new(access: &Access) -> (Heard, Handle) {
            let mut heard = Heard(Box::pin(start(access)));
            let Event::Ready(handle) = heard.next() else { panic!("the handle comes first") };
            (heard, handle)
        }

        fn next(&mut self) -> Event {
            futures::executor::block_on(self.0.next()).expect("the thread goes on")
        }

        fn state(&mut self) -> State {
            match self.next() {
                Event::State(state) => state,
                other => panic!("{other:?}"),
            }
        }

        fn listed(&mut self) -> (String, Result<Vec<Entry>, String>) {
            loop {
                match self.next() {
                    Event::Listed { path, answer, .. } => return (path, answer),
                    Event::State(_) => {}
                    other => panic!("{other:?}"),
                }
            }
        }
    }

    fn list(handle: &Handle, path: &str) {
        handle.send(Command::List { machine: "m".into(), path: path.into() });
    }

    #[test]
    fn passes_on_what_the_server_says() {
        let stand = Stand::new("says");
        let (mut heard, _handle) = Heard::new(&stand.access);
        let mut socket = stand.accept().expect("the cookie is good");
        assert_eq!(heard.state(), State::Connected);
        say(&mut socket, "client_list", json!({ "clientIds": [{ "clientId": "m", "connected": true, "lastPong": 1, "pingRttMs": 3 }], "timestamp": "" }));
        let Event::Machines(machines) = heard.next() else { panic!() };
        assert_eq!((machines[0].id(), machines[0].round_trip), ("m", Some(3)));
        // Neither what isn't for this nor what makes no sense stops it.
        say(&mut socket, "stats_history", json!({ "clientId": "m", "samples": [] }));
        say(&mut socket, "stats", json!({ "clientId": 5 }));
        say(&mut socket, "stats", json!({ "clientId": "m", "data": { "cpu": 5 } }));
        assert!(matches!(heard.next(), Event::Report(machine, _) if machine == "m"));
        say(&mut socket, "alerts", json!({ "clientId": "m", "data": { "alerts": null, "totalCount": 2, "hasCritical": false } }));
        assert!(matches!(heard.next(), Event::Alerts(_, Alerts { count: 2, has_critical: false })));
    }

    #[test]
    fn every_folder_gets_its_own_answer() {
        let stand = Stand::new("folders");
        let (mut heard, handle) = Heard::new(&stand.access);
        let mut socket = stand.accept().expect("the cookie is good");
        list(&handle, "/a");
        list(&handle, "/b");
        let (a, b) = (hear(&mut socket), hear(&mut socket));
        assert_eq!((&a["event"], &a["data"]["path"], &a["data"]["clientId"], &a["data"]["mode"]), (&json!("dir_list_request"), &json!("/a"), &json!("m"), &json!("local")));
        assert_ne!(a["data"]["requestId"], b["data"]["requestId"]);
        let answer = |request: &Value, more: Value| {
            let mut data = json!({ "requestId": request["data"]["requestId"], "clientId": "m" });
            data.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            data
        };
        // Somebody else's, the second one first, and one twice.
        say(&mut socket, "dir_list_response", json!({ "requestId": "other", "entries": [] }));
        say(&mut socket, "dir_list_response", answer(&b, json!({ "entries": [], "error": "permission denied" })));
        say(&mut socket, "dir_list_response", answer(&b, json!({ "entries": [] })));
        say(&mut socket, "dir_list_response", answer(&a, json!({ "entries": [{ "name": "x", "type": "file" }] })));
        assert_eq!(heard.listed(), ("/b".into(), Err("permission denied".into())));
        let (path, entries) = heard.listed();
        assert_eq!((path.as_str(), entries.expect("entries").len()), ("/a", 1));
    }

    #[test]
    fn a_server_that_drops_requests_is_found_out() {
        let stand = Stand::new("old");
        let (mut heard, handle) = Heard::new(&stand.access);
        let mut socket = stand.accept().expect("the cookie is good");
        list(&handle, "/a");
        hear(&mut socket);
        let start = Instant::now();
        let (_, answer) = heard.listed();
        assert!(answer.clone().unwrap_err().contains("needs a newer compute-agent-server"), "{answer:?}");
        assert!(start.elapsed() < PASSED_ON_WITHIN + Duration::from_secs(2));
        // One that was passed on has longer.
        list(&handle, "/b");
        let request = hear(&mut socket);
        say(&mut socket, "dir_list_dispatched", json!({ "requestId": request["data"]["requestId"] }));
        std::thread::sleep(PASSED_ON_WITHIN + Duration::from_secs(1));
        say(&mut socket, "dir_list_response", json!({ "requestId": request["data"]["requestId"], "entries": null }));
        assert_eq!(heard.listed(), ("/b".into(), Ok(vec![])));
    }

    #[test]
    fn a_refusal_is_the_answer() {
        let stand = Stand::new("refused");
        let (mut heard, handle) = Heard::new(&stand.access);
        let mut socket = stand.accept().expect("the cookie is good");
        list(&handle, "/a");
        hear(&mut socket);
        say(&mut socket, "error", json!({ "event": "shell_start", "error": "no" }));
        say(&mut socket, "error", json!({ "event": "dir_list_request", "error": "forbidden: admin role required" }));
        assert_eq!(heard.listed(), ("/a".into(), Err("The server refused: forbidden: admin role required".into())));
    }

    #[test]
    fn comes_back_after_an_interruption() {
        let stand = Stand::new("interrupted");
        let (mut heard, handle) = Heard::new(&stand.access);
        let mut socket = stand.accept().expect("the cookie is good");
        assert_eq!(heard.state(), State::Connected);
        list(&handle, "/a");
        hear(&mut socket);
        drop(socket);
        assert!(matches!(heard.state(), State::Lost(_)));
        assert_eq!(heard.listed(), ("/a".into(), Err("The connection was lost".into())));
        list(&handle, "/b");
        assert_eq!(heard.listed(), ("/b".into(), Err("There is no connection".into())));
        let _socket = stand.accept().expect("it comes again");
        assert_eq!((heard.state(), heard.state()), (State::Connecting, State::Connected));
    }

    #[test]
    fn waits_for_the_person_to_sign_in_again() {
        let stand = Stand::new("signed-out");
        stand.sign_in("old");
        let (mut heard, _handle) = Heard::new(&stand.access);
        assert!(stand.accept().is_none());
        assert_eq!(heard.state(), State::SignedOut);
        stand.sign_in("good");
        let _socket = stand.accept().expect("it comes with the new cookie");
        assert_eq!((heard.state(), heard.state()), (State::Connecting, State::Connected));
    }
}
