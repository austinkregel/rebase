//! The thread that talks to the server, so the window never waits. It reports what the server
//! says as `Event`s and takes `Command`s. It connects again by itself, however often that takes.

mod requests;

use std::time::{Duration, Instant};

use iced::futures::Stream;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use serde::Deserialize;
use sunday_kit::account::Access;
use sunday_kit::link::{ConnectError, Link, Mailbox, Next, Said, Sender, mailbox};
use sunday_kit::server::Machine;
use sunday_kit::threads::{AbortOnPanic, Backoff};

use crate::machines::{Alerts, Report};

pub use requests::{Answer, Change, Command, NotChanged};
use requests::{Out, Requests};

/// The longest wait between tries, in seconds. Somebody may be looking at the window.
const LONGEST_WAIT: u64 = 8;
/// How often to look whether the person has signed in again on Home.
const SIGNED_IN_YET: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub enum Event {
    Ready(Handle),
    State(State),
    Machines(Vec<Machine>),
    Report(String, Report),
    Alerts(String, Alerts),
    /// To a `Command`.
    Answer(Answer),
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
            let mut connection = Connection { access, commands, events, requests: Requests::default() };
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
    requests: Requests,
}

/// The server's messages that matter here, besides those about files. The others are for its
/// own pages.
enum About {
    Machines(Vec<Machine>),
    Report(String, Report),
    Alerts(String, Alerts),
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
        self.lost("The connection was lost");
        while let Some(command) = self.commands.wait(until) {
            self.requests.ask(command, Instant::now());
            self.lost("There is no connection");
        }
    }

    fn lost(&mut self, why: &str) {
        for answer in self.requests.lost(why) {
            self.tell(Event::Answer(answer));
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
        while let Some(command) = self.commands.take() {
            let out = self.requests.ask(command, Instant::now());
            self.carry(link, out)?;
        }
        let until = self.requests.until();
        let next = if self.requests.has_more() { link.next_or_room(&self.commands, until)? } else { Some(link.next(&self.commands, until)?) };
        let now = Instant::now();
        match next {
            Some(Next::Time) => {
                let late = self.requests.late(now, self.access.server.host());
                self.carry(link, late)
            }
            Some(Next::Woken) => Ok(()),
            None => {
                let more = self.requests.more(now);
                self.carry(link, more)
            }
            Some(Next::Said(said)) => match self.requests.hear(&said, now) {
                Ok(Some(out)) => self.carry(link, out),
                Ok(None) => {
                    match About::read(&said) {
                        Ok(about) => self.hear(about),
                        Err(why) => log::error!("{why}"),
                    }
                    Ok(())
                }
                // One message that makes no sense is no reason to do without the others.
                Err(why) => {
                    log::error!("{why}");
                    Ok(())
                }
            },
        }
    }

    fn carry(&self, link: &mut Link, out: Vec<Out>) -> Result<(), String> {
        for it in out {
            match it {
                Out::Send(event, data) => link.send(event, data)?,
                Out::Tell(answer) => self.tell(Event::Answer(answer)),
            }
        }
        Ok(())
    }

    fn hear(&mut self, about: About) {
        match about {
            About::Machines(machines) => {
                let there: Vec<&str> = machines.iter().filter(|machine| machine.connected).map(Machine::id).collect();
                for answer in self.requests.gone(&there) {
                    self.tell(Event::Answer(answer));
                }
                self.tell(Event::Machines(machines));
            }
            About::Report(machine, report) => self.tell(Event::Report(machine, report)),
            About::Alerts(machine, alerts) => self.tell(Event::Alerts(machine, alerts)),
            About::Other => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};

    use iced::futures::StreamExt;
    use serde_json::{Value, json};
    use sunday_kit::account::Account;
    use sunday_kit::server::Server;
    use sunday_kit::testing::temporary_directory;
    use tungstenite::handshake::server::{ErrorResponse, Request, Response};
    use tungstenite::{Message, WebSocket};

    use super::*;
    use crate::document::{Edit, Patch, Saved};
    use crate::files::Listing;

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

        fn listed(&mut self) -> (String, Result<Listing, String>) {
            loop {
                match self.next() {
                    Event::Answer(Answer::Listed { path, answer, .. }) => return (path, answer),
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
        assert!(matches!(heard.next(), Event::Alerts(_, Alerts { count: 2, has_critical: false, .. })));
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
        assert_eq!((path.as_str(), entries.expect("a listing").entries.len()), ("/a", 1));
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
        assert!(start.elapsed() < Duration::from_secs(7));
        // One that was passed on has longer.
        list(&handle, "/b");
        let request = hear(&mut socket);
        say(&mut socket, "dir_list_dispatched", json!({ "requestId": request["data"]["requestId"] }));
        std::thread::sleep(Duration::from_secs(6));
        say(&mut socket, "dir_list_response", json!({ "requestId": request["data"]["requestId"], "entries": null }));
        assert_eq!(heard.listed(), ("/b".into(), Ok(Listing::default())));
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
    fn saving_much_holds_up_nothing_else() {
        let stand = Stand::new("much");
        let (mut heard, handle) = Heard::new(&stand.access);
        let mut socket = stand.accept().expect("the cookie is good");
        let edits = vec![Edit { offset: 0, remove: 0, insert: vec![b'x'; 32 << 20] }];
        let patch = Patch { version: "v".into(), edits, force: false };
        handle.send(Command::Patch { id: 1, machine: "m".into(), path: "/a".into(), patch });
        let request = hear(&mut socket)["data"]["requestId"].clone();
        say(&mut socket, "file_patch_ready", json!({ "requestId": request }));
        let mut events = vec![hear(&mut socket)["event"].clone()];
        // It takes what the network holds, and then waits for this side to read.
        std::thread::sleep(Duration::from_millis(500));
        list(&handle, "/b");
        while events.last().is_some_and(|event| event != "file_patch_finish") {
            events.push(hear(&mut socket)["event"].clone());
        }
        assert_eq!(events.iter().filter(|event| *event == "file_patch_chunk").count(), 128);
        let place = events.iter().position(|event| event == "dir_list_request").expect("it was asked");
        assert!(place < 100, "{place}");
        say(&mut socket, "file_patch_result", json!({ "requestId": request, "ok": true, "size": 5, "version": "w" }));
        loop {
            if let Event::Answer(answer) = heard.next() {
                assert_eq!(answer, Answer::Patched { id: 1, answer: Ok(Saved { size: 5, version: "w".into() }) });
                break;
            }
        }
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
