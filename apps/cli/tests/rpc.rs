//! `lum rpc`, exercised as a client would drive it.
//!
//! This is the path for every client that cannot link Rust, and it shares the CLI's command
//! surface rather than restating it. Both claims are only worth anything if
//! the protocol is driven end to end, so these tests spawn the real server and talk to it.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};

/// A server, and the requests to feed it.
struct Rpc {
    profile: tempfile::TempDir,
}

impl Rpc {
    fn new() -> Self {
        Self { profile: tempfile::tempdir().unwrap() }
    }

    fn spawn(&self) -> Child {
        Command::new(env!("CARGO_BIN_EXE_lum"))
            .arg("rpc")
            .env("LUMENNA_PROFILE", self.profile.path())
            .env("LUMENNA_BACKUP_DIR", self.profile.path().join("backups"))
            .env("NO_COLOR", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the server should start")
    }

    /// Sends newline-delimited requests, then reads everything the server said.
    fn talk(&self, requests: &[&str]) -> String {
        let mut server = self.spawn();
        {
            let stdin = server.stdin.as_mut().expect("stdin");
            for request in requests {
                writeln!(stdin, "{request}").unwrap();
            }
        }
        server.stdin.take();
        let mut out = String::new();
        server.stdout.as_mut().unwrap().read_to_string(&mut out).unwrap();
        server.wait().unwrap();
        out
    }

    /// Runs a plain `lum` command against the same profile, as a second process would.
    fn cli(&self, args: &[&str]) {
        let status = Command::new(env!("CARGO_BIN_EXE_lum"))
            .args(args)
            .env("LUMENNA_PROFILE", self.profile.path())
            .env("LUMENNA_BACKUP_DIR", self.profile.path().join("backups"))
            .env("NO_COLOR", "1")
            .stdout(Stdio::null())
            .status()
            .expect("the binary should run");
        assert!(status.success(), "`lum {}` failed", args.join(" "));
    }
}

#[test]
fn initialize_names_the_contract_and_every_method() {
    // The JSON shapes are a compatibility contract. A client that cannot ask which
    // version it is talking to has to guess, and guessing is how a contract stops being one.
    let rpc = Rpc::new();
    let out = rpc.talk(&[r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#]);
    assert!(out.contains(r#""result":"server""#), "{out}");
    assert!(out.contains(r#""contract":1"#), "{out}");
    assert!(out.contains(r#""name":"lumenna""#), "{out}");
    assert!(out.contains(r#""task.add""#), "{out}");
    assert!(out.contains(r#""app.send""#), "{out}");
}

#[test]
fn a_method_reaches_the_same_surface_the_command_line_does() {
    // One typed command surface, two ways in. A method builds the same `Command` and
    // gets the same `Response`, so the two cannot drift.
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"task.add","params":{"text":"review PR tomorrow p1"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"task.list"}"#,
    ]);
    assert!(out.contains(r#""result":"change""#), "{out}");
    assert!(out.contains(r#""title":"review PR""#), "{out}");
    assert!(out.contains(r#""priority":1"#), "{out}");
    assert!(out.contains(r#""result":"rows""#), "{out}");
    assert!(out.contains(r#""count":1"#), "{out}");
}

#[test]
fn a_write_from_another_process_is_pushed_without_being_asked_for() {
    // This is the whole reason to speak a protocol rather than shell out per command.
    let rpc = Rpc::new();
    let mut live = Live::start(&rpc);
    // The server's first answer comes before anything else touches the store, so what
    // follows is news to it rather than something it read on the way in.
    live.send(r#"{"jsonrpc":"2.0","id":1,"method":"task.list"}"#);
    live.wait_for(r#""id":1"#);
    rpc.cli(&["task", "add", "from another process", "--quiet"]);
    // Within the one-second poll.
    live.wait_for(r#""method":"lumenna/changed""#);
}

#[test]
fn a_write_from_another_process_is_pushed_even_when_a_request_took_it_in_first() {
    // A request refreshes before answering, so it can be the call that takes the write in.
    // The push must not depend on the poll being the first to look: the client's other views
    // only hear of it this way.
    let rpc = Rpc::new();
    let mut live = Live::start(&rpc);
    live.send(r#"{"jsonrpc":"2.0","id":1,"method":"task.list"}"#);
    live.wait_for(r#""id":1"#);
    rpc.cli(&["task", "add", "from another process", "--quiet"]);
    live.send(r#"{"jsonrpc":"2.0","id":2,"method":"task.list"}"#);
    let lines = live.until(r#""id":2"#);
    assert!(lines.last().unwrap().contains("from another process"), "{lines:?}");
    if !lines.iter().any(|line| line.contains("lumenna/changed")) {
        live.wait_for(r#""method":"lumenna/changed""#);
    }
}

#[test]
fn the_clients_own_writes_are_not_pushed_back_to_it() {
    let rpc = Rpc::new();
    let mut live = Live::start(&rpc);
    live.send(r#"{"jsonrpc":"2.0","id":1,"method":"task.add","params":{"text":"mine"}}"#);
    live.wait_for(r#""id":1"#);
    // Three polls' worth: anything pushed would be here by then.
    std::thread::sleep(std::time::Duration::from_secs(3));
    live.send(r#"{"jsonrpc":"2.0","id":2,"method":"task.list"}"#);
    let lines = live.until(r#""id":2"#);
    assert!(!lines.iter().any(|line| line.contains("lumenna/changed")), "{lines:?}");
}

#[test]
fn refreshing_before_answering_keeps_a_reply_from_being_stale() {
    // The push says something happened; the next answer has to already know what.
    let rpc = Rpc::new();
    let mut server = rpc.spawn();
    {
        let stdin = server.stdin.as_mut().expect("stdin");
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"task.list"}}"#).unwrap();
        stdin.flush().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        rpc.cli(&["task", "add", "written elsewhere", "--quiet"]);
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"task.list"}}"#).unwrap();
    }
    server.stdin.take();
    let mut out = String::new();
    server.stdout.as_mut().unwrap().read_to_string(&mut out).unwrap();
    server.wait().unwrap();

    assert!(out.contains(r#""title":"written elsewhere""#), "{out}");
}

#[test]
fn row_numbers_do_not_address_anything_here() {
    // The last listing is one file per profile, so a resident server and a shell would
    // overwrite each other's numbering — and `1` would silently name the wrong task.
    let rpc = Rpc::new();
    rpc.cli(&["task", "add", "review PR", "--quiet"]);
    rpc.cli(&["task", "list"]);
    let out = rpc.talk(&[r#"{"jsonrpc":"2.0","id":1,"method":"task.done","params":{"id":"1"}}"#]);
    assert!(out.contains("row number"), "{out}");
    assert!(out.contains("pass an identifier"), "{out}");
}

#[test]
fn erasing_needs_the_caller_to_confirm_because_nothing_here_can_ask() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"task.erase","params":{"id":"whatever"}}"#,
    ]);
    assert!(out.contains("-32602"), "{out}");
    assert!(out.contains("confirm"), "{out}");
}

#[test]
fn an_unknown_method_names_the_nearest_one() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[r#"{"jsonrpc":"2.0","id":1,"method":"task.lsit"}"#]);
    assert!(out.contains("-32601"), "{out}");
    assert!(out.contains("did you mean 'task.list'?"), "{out}");
}

#[test]
fn a_notification_does_the_work_and_says_nothing() {
    // JSON-RPC: no id, no reply. The write still has to happen.
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","method":"task.add","params":{"text":"silent"}}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"task.list"}"#,
    ]);
    assert_eq!(out.matches(r#""jsonrpc":"2.0""#).count(), 1, "one reply, not two: {out}");
    assert!(out.contains(r#""title":"silent""#), "{out}");
}

#[test]
fn broken_json_is_a_parse_error_rather_than_a_dead_server() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        "{not json",
        r#"{"jsonrpc":"2.0","id":1,"method":"task.list"}"#,
    ]);
    assert!(out.contains("-32700"), "{out}");
    assert!(out.contains(r#""result":"rows""#), "it kept serving: {out}");
}

#[test]
fn content_length_framing_is_answered_in_kind() {
    // MCP's stdio transport delimits by newline; `jsonrpc.el` uses headers.
    // Both are clients this has to serve, so the reply is framed the way the request was.
    let rpc = Rpc::new();
    let mut server = rpc.spawn();
    let request = r#"{"jsonrpc":"2.0","id":1,"method":"task.list"}"#;
    {
        let stdin = server.stdin.as_mut().expect("stdin");
        write!(stdin, "Content-Length: {}\r\n\r\n{request}", request.len()).unwrap();
    }
    server.stdin.take();
    let mut out = String::new();
    server.stdout.as_mut().unwrap().read_to_string(&mut out).unwrap();
    server.wait().unwrap();

    assert!(out.starts_with("Content-Length: "), "{out}");
    assert!(out.contains(r#""result":"rows""#), "{out}");
}

#[test]
fn a_block_takes_its_settings_and_a_sitting_pauses_over_rpc() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"task.add","params":{"text":"read the paper"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"block.add","params":{"title":"Train","at":"00:00","minutes":1440,"kind":"break","accepts_tasks":true,"notes":"window seat","colour":"Blue"}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"plan"}"#,
    ]);
    assert!(out.contains(r#""accepts_tasks":true"#), "{out}");
    assert!(out.contains(r#""takes tasks""#), "the details say what differs from the kind: {out}");
    assert!(out.contains(r#""colour":"blue""#), "{out}");
    let block = out.split(r#""series":""#).nth(1).and_then(|rest| rest.split('"').next()).expect("a series").to_owned();
    // What the line added, as its change says: a task's own record holds its actions' answers'
    // identifiers before its own.
    let task = out.split(r#""affected":{"tasks":[""#).nth(1).and_then(|rest| rest.split('"').next()).expect("a task").to_owned();
    let assign = format!(r#"{{"jsonrpc":"2.0","id":4,"method":"assign","params":{{"task":"{task}","block":"{block}"}}}}"#);
    let out = rpc.talk(&[
        &assign,
        r#"{"jsonrpc":"2.0","id":5,"method":"plan"}"#,
    ]);
    let sitting = out.split(r#""assignments":[{"#).nth(1).and_then(|rest| rest.split(r#""id":""#).nth(1)).and_then(|rest| rest.split('"').next()).expect("a sitting").to_owned();
    let start = format!(r#"{{"jsonrpc":"2.0","id":6,"method":"start","params":{{"assignment":"{sitting}"}}}}"#);
    let pause = format!(r#"{{"jsonrpc":"2.0","id":7,"method":"pause","params":{{"assignment":"{sitting}"}}}}"#);
    let out = rpc.talk(&[&start, &pause, r#"{"jsonrpc":"2.0","id":8,"method":"plan"}"#]);
    assert!(out.contains("Paused timer"), "{out}");
    assert!(out.contains(r#""status":"paused""#) && out.contains(r#""running":false"#), "{out}");
}

#[test]
fn an_export_comes_back_in_the_reply_and_a_bad_format_is_named() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"task.add","params":{"text":"write the chapter"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"export","params":{"format":"markdown"}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"export","params":{"format":"pdf"}}"#,
    ]);
    assert!(out.contains(r#""result":"export""#), "{out}");
    assert!(out.contains(r"- [ ] write the chapter"), "{out}");
    assert!(out.contains("'pdf' is not a format"), "{out}");
}

/// A running server read line by line, for a conversation that has to answer what it hears.
struct Live {
    child: Child,
    lines: std::sync::mpsc::Receiver<String>,
}

impl Live {
    fn start(rpc: &Rpc) -> Self {
        let mut child = rpc.spawn();
        let out = child.stdout.take().unwrap();
        let (send, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    fn send(&mut self, request: &str) {
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
    }

    /// Every line up to and including the next one containing `needle`.
    fn until(&self, needle: &str) -> Vec<String> {
        let mut seen = Vec::new();
        loop {
            let line = self
                .lines
                .recv_timeout(std::time::Duration::from_secs(60))
                .unwrap_or_else(|_| panic!("nothing containing {needle} arrived: {seen:?}"));
            let found = line.contains(needle);
            seen.push(line);
            if found {
                return seen;
            }
        }
    }

    /// The next line containing `needle`, skipping the rest.
    fn wait_for(&self, needle: &str) -> String {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) if line.contains(needle) => return line,
                Ok(_) => {}
                Err(_) => panic!("nothing containing {needle} arrived"),
            }
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.wait();
    }
}

/// One string field out of a line of JSON.
fn field(line: &str, key: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(line).unwrap();
    value["params"][key].as_str().unwrap_or_default().to_owned()
}

#[test]
fn a_pairing_can_be_cancelled_and_only_one_runs_at_a_time() {
    let rpc = Rpc::new();
    let mut live = Live::start(&rpc);
    live.send(r#"{"jsonrpc":"2.0","id":1,"method":"pair.confirm","params":{"match":true,"number":1}}"#);
    assert!(live.wait_for(r#""id":1"#).contains("no pairing is under way"));

    live.send(r#"{"jsonrpc":"2.0","id":2,"method":"pair","params":{"local_only":true}}"#);
    let waiting = live.wait_for("lumenna/pairing");
    assert!(!field(&waiting, "code").is_empty(), "the code to give the other device: {waiting}");
    // An answer before anything is asked, which must not wait for the first words to come.
    live.send(r#"{"jsonrpc":"2.0","id":6,"method":"pair.confirm","params":{"match":true,"number":1}}"#);
    assert!(live.wait_for(r#""id":6"#).contains("not asked about any more"));

    // The server goes on answering while the pairing waits.
    live.send(r#"{"jsonrpc":"2.0","id":3,"method":"task.list"}"#);
    assert!(live.wait_for(r#""id":3"#).contains(r#""result":"rows""#));
    live.send(r#"{"jsonrpc":"2.0","id":4,"method":"pair","params":{"local_only":true}}"#);
    assert!(live.wait_for(r#""id":4"#).contains("already under way"));

    live.send(r#"{"jsonrpc":"2.0","id":5,"method":"pair.cancel"}"#);
    let ended = live.wait_for(r#""id":2"#);
    assert!(ended.contains("cancelled"), "{ended}");
}

#[test]
fn a_pairing_asked_for_wrongly_leaves_room_for_the_next() {
    let rpc = Rpc::new();
    let mut live = Live::start(&rpc);
    live.send(r#"{"jsonrpc":"2.0","id":1,"method":"pair","params":{"local_only":true,"name":7}}"#);
    assert!(live.wait_for(r#""id":1"#).contains("'name' has to be a string"));
    live.send(r#"{"jsonrpc":"2.0","id":2,"method":"pair","params":{"local_only":"yes"}}"#);
    assert!(live.wait_for(r#""id":2"#).contains("local_only"));
    live.send(r#"{"jsonrpc":"2.0","id":3,"method":"pair","params":{"local_only":true}}"#);
    assert!(!field(&live.wait_for("lumenna/"), "code").is_empty());
    live.send(r#"{"jsonrpc":"2.0","id":4,"method":"pair.cancel"}"#);
    live.wait_for(r#""id":3"#);
}

#[test]
fn a_pairing_is_asked_to_look_or_to_take_a_code_and_not_both() {
    let rpc = Rpc::new();
    let mut live = Live::start(&rpc);
    live.send(r#"{"jsonrpc":"2.0","id":1,"method":"pair","params":{"find":true,"code":"bcdf"}}"#);
    assert!(live.wait_for(r#""id":1"#).contains("one or the other"));
}

#[test]
fn two_servers_pair_by_code_comparing_words_through_notifications() {
    let (laptop, phone) = (Rpc::new(), Rpc::new());
    let mut waiting = Live::start(&laptop);
    waiting.send(r#"{"jsonrpc":"2.0","id":1,"method":"task.add","params":{"text":"made on the laptop"}}"#);
    waiting.wait_for(r#""id":1"#);
    waiting.send(r#"{"jsonrpc":"2.0","id":2,"method":"pair","params":{"local_only":true,"name":"laptop"}}"#);
    let code = field(&waiting.wait_for("lumenna/pairing"), "code");

    let mut joining = Live::start(&phone);
    joining.send(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"pair","params":{{"local_only":true,"name":"phone","code":"{code}"}}}}"#
    ));
    let words_here: serde_json::Value =
        serde_json::from_str(&joining.wait_for(r#""words""#)).unwrap();
    let words_there: serde_json::Value =
        serde_json::from_str(&waiting.wait_for(r#""words""#)).unwrap();
    assert_eq!(words_here["params"]["words"], words_there["params"]["words"]);

    let confirm = |id: u32, number: &serde_json::Value| {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "pair.confirm", "params": { "match": true, "number": number } }).to_string()
    };
    joining.send(r#"{"jsonrpc":"2.0","id":4,"method":"pair.confirm","params":{"match":true}}"#);
    assert!(joining.wait_for(r#""id":4"#).contains("'number' is required"), "an answer says which words it is to");
    joining.send(&confirm(2, &words_here["params"]["number"]));
    waiting.send(&confirm(3, &words_there["params"]["number"]));
    let joined = joining.wait_for(r#""id":1"#);
    assert!(joined.contains(r#""result":"paired""#) && joined.contains("laptop"), "{joined}");
    assert!(waiting.wait_for(r#""id":2"#).contains(r#""result":"paired""#));

    joining.send(r#"{"jsonrpc":"2.0","id":3,"method":"task.list"}"#);
    assert!(joining.wait_for(r#""id":3"#).contains("made on the laptop"), "the first sync came across");
}

#[test]
fn hints_that_name_a_lum_command_stay_at_the_terminal() {
    // A client says these its own way, and a screen reader would read the backticks out.
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"task.add","params":{"text":"tidy"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"sync.status"}"#,
    ]);
    let id = out.split(r#""id":""#).nth(1).and_then(|rest| rest.split('"').next()).unwrap().to_owned();
    let out = rpc.talk(&[&format!(r#"{{"jsonrpc":"2.0","id":3,"method":"task.rm","params":{{"id":"{id}"}}}}"#)]);
    assert!(!out.contains("`lum"), "{out}");
    let status = rpc.talk(&[r#"{"jsonrpc":"2.0","id":4,"method":"sync.status"}"#]);
    assert!(!status.contains("`lum"), "{status}");
}

#[test]
fn upcoming_reminders_come_over_the_pipe_with_what_dismissing_one_takes() {
    let rpc = Rpc::new();
    // The next hour but one: at least an hour off, so its 5-minute reminder is still to come.
    let start = jiff::ZonedDateTime::now().checked_add(jiff::SignedDuration::from_hours(2)).unwrap();
    let at = format!("{:02}:00", start.hour());
    rpc.cli(&["block", "add", "Deep work", "--at", &at, "--minutes", "60", "--date", &start.date().to_string()]);
    let until = jiff::Timestamp::now().checked_add(jiff::SignedDuration::from_hours(3)).unwrap();
    let out = rpc.talk(&[&format!(r#"{{"jsonrpc":"2.0","id":1,"method":"reminder.upcoming","params":{{"until":"{until}"}}}}"#)]);
    let reply: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    let first = &reply["result"]["due"][0];
    assert_eq!(first["text"], "Deep work starts in 5 minutes — nothing assigned yet", "{out}");
    let (key, occurrence) = (first["key"].as_str().unwrap(), first["occurrence"].as_str().unwrap());
    let out = rpc.talk(&[&format!(r#"{{"jsonrpc":"2.0","id":2,"method":"reminder.dismiss","params":{{"key":"{key}","occurrence":"{occurrence}"}}}}"#)]);
    assert!(out.contains(r#""changed":true"#), "{out}");
}

#[test]
fn only_one_client_gives_reminders_and_the_next_waits_its_turn() {
    // Two `lum rpc` servers at once, as a person's Emacs and BTSpeak service might be: the
    // first takes the right to give reminders; the second is told another gives them.
    let rpc = Rpc::new();
    let deliver = r#"{"jsonrpc":"2.0","id":1,"method":"reminder.deliver","params":{}}"#;
    let mut first = rpc.spawn();
    writeln!(first.stdin.as_mut().unwrap(), "{deliver}").unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(first.stdout.as_mut().unwrap()), &mut line).unwrap();
    assert!(line.contains(r#""result":"due_reminders""#), "{line}");
    let second = rpc.talk(&[deliver]);
    assert!(second.contains("Another app on this device gives reminders"), "{second}");
    assert!(second.contains(r#""elsewhere":true"#), "a flag to act on, not only prose: {second}");
    drop(first.stdin.take());
    first.wait().unwrap();
    let after = rpc.talk(&[deliver]);
    assert!(!after.contains("Another app"), "free once the first let go: {after}");
}

#[test]
fn the_app_over_rpc_keeps_a_screen_per_buffer_and_pushes_each_screens_turn() {
    // The Crux app for a client that cannot link it: what the person does goes in as the app's
    // events, on the screen of the buffer they did it in, and each screen's turn comes back.
    let rpc = Rpc::new();
    let mut live = Live::start(&rpc);
    live.send(r#"{"jsonrpc":"2.0","id":1,"method":"app.clock","params":{"twenty_four":true}}"#);
    live.wait_for(r#""id":1"#);
    live.send(r#"{"jsonrpc":"2.0","id":2,"method":"app.send","params":{"screen":1,"event":{"Open":"Tasks"}}}"#);
    live.send(r#"{"jsonrpc":"2.0","id":3,"method":"app.send","params":{"screen":1,"event":{"QuickAdd":"Buy milk"}}}"#);
    let turn = live.wait_for(r#""said":["Buy milk"]"#);
    assert!(turn.contains(r#""method":"lumenna/turn""#), "{turn}");
    assert!(turn.contains(r#""screen":1"#), "said on the screen it was added on: {turn}");
    assert!(turn.contains(r#""title":"Buy milk""#), "{turn}");
    live.send(r#"{"jsonrpc":"2.0","id":4,"method":"app.send","params":{"screen":2,"event":{"Open":"Trash"}}}"#);
    live.send(r#"{"jsonrpc":"2.0","id":5,"method":"app.view","params":{"screen":1}}"#);
    let view = live.wait_for(r#""id":5"#);
    assert!(view.contains(r#""place":"Tasks""#), "the other screen's place is its own: {view}");
    live.send(r#"{"jsonrpc":"2.0","id":6,"method":"app.send","params":{"event":"Bogus"}}"#);
    let refused = live.wait_for(r#""id":6"#);
    assert!(refused.contains(r#""error""#) && refused.contains("not an event"), "{refused}");
}

/// Each reply in what the server said, by its id.
fn replies(out: &str) -> std::collections::HashMap<i64, serde_json::Value> {
    out.lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|reply| Some((reply.get("id")?.as_i64()?, reply)))
        .collect()
}

#[test]
fn the_assistant_table_over_rpc_is_what_lum_assist_list_writes() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[r#"{"jsonrpc":"2.0","id":1,"method":"assist.list"}"#]);
    let listed = replies(&out)[&1]["result"].clone();
    let written = Command::new(env!("CARGO_BIN_EXE_lum"))
        .args(["--json", "assist", "--list"])
        .env("LUMENNA_PROFILE", rpc.profile.path())
        .env("LUMENNA_BACKUP_DIR", rpc.profile.path().join("backups"))
        .output()
        .unwrap();
    let written: serde_json::Value = serde_json::from_slice(&written.stdout).unwrap();
    assert_eq!(listed["result"], "operations");
    assert_eq!(listed, written);
}

#[test]
fn assist_runs_an_assistants_operation_and_erasing_needs_confirm_as_it_does_everywhere_here() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"assist","params":{"operation":"add_task","args":{"text":"call the bank @calls"}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"assist","params":{"operation":"list_tasks","args":{"query":"@calls"}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"assist","params":{"operation":"list_tasks","args":{"filter":"@calls"}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"assist","params":{"operation":"no_such_thing"}}"#,
    ]);
    let said = replies(&out);
    assert_eq!(said[&1]["result"]["result"], "change");
    let id = said[&1]["result"]["task"]["id"].as_str().unwrap().to_owned();
    assert_eq!(said[&2]["result"]["count"], 1);
    assert!(said[&3]["error"]["message"].as_str().unwrap().contains("list_tasks takes no filter; it takes query"), "{out}");
    assert!(said[&4]["error"]["message"].as_str().unwrap().contains("no operation called no_such_thing"), "{out}");

    let trash = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"assist","params":{{"operation":"trash_task","args":{{"id":"{id}"}}}}}}"#);
    let unconfirmed = format!(r#"{{"jsonrpc":"2.0","id":2,"method":"assist","params":{{"operation":"erase_task_permanently","args":{{"id":"{id}"}}}}}}"#);
    let confirmed = format!(r#"{{"jsonrpc":"2.0","id":3,"method":"assist","params":{{"operation":"erase_task_permanently","args":{{"id":"{id}","confirm":true}}}}}}"#);
    let out = rpc.talk(&[&trash, &unconfirmed, &confirmed]);
    let said = replies(&out);
    assert_eq!(said[&1]["result"]["changed"], true);
    assert!(said[&2]["error"]["message"].as_str().unwrap().contains("go ahead with confirm only once they say yes"), "{out}");
    assert_eq!(said[&3]["result"]["changed"], true);
}

#[test]
fn a_confirm_given_as_anything_but_true_erases_nothing() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[r#"{"jsonrpc":"2.0","id":1,"method":"assist","params":{"operation":"add_task","args":{"text":"keep me"}}}"#]);
    let id = replies(&out)[&1]["result"]["task"]["id"].as_str().unwrap().to_owned();
    rpc.cli(&["task", "rm", &id]);
    let mut asked = Vec::new();
    for confirm in ["false", "null", "\"false\"", "\"true\"", "0", "1", "[]"] {
        for (operation, id) in [("erase_task_permanently", format!(r#""id":"{id}","#)), ("erase_everything_deleted", String::new())] {
            asked.push(format!(r#""method":"assist","params":{{"operation":"{operation}","args":{{{id}"confirm":{confirm}}}}}"#));
        }
        asked.push(format!(r#""method":"task.erase","params":{{"id":"{id}","confirm":{confirm}}}"#));
        asked.push(format!(r#""method":"task.erase_permanently","params":{{"id":"{id}","confirm":{confirm}}}"#));
        asked.push(format!(r#""method":"erase_everything_deleted","params":{{"confirm":{confirm}}}"#));
    }
    let lines: Vec<String> = asked.iter().enumerate().map(|(n, what)| format!(r#"{{"jsonrpc":"2.0","id":{},{what}}}"#, n + 1)).collect();
    let out = rpc.talk(&lines.iter().map(String::as_str).collect::<Vec<_>>());
    let said = replies(&out);
    for (n, what) in (1..).zip(&asked) {
        assert!(said[&n]["error"]["message"].as_str().is_some_and(|why| why.contains("confirm")), "{what}: {out}");
    }
    let out = rpc.talk(&[r#"{"jsonrpc":"2.0","id":1,"method":"assist","params":{"operation":"list_tasks","args":{"query":"deleted"}}}"#]);
    assert_eq!(replies(&out)[&1]["result"]["count"], 1, "{out}");
}

#[test]
fn complete_says_what_could_come_next_in_a_line_a_filter_or_a_name() {
    let rpc = Rpc::new();
    rpc.cli(&["task", "add", "phone @calls"]);
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"complete","params":{"kind":"line","text":"buy paper #In"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"complete","params":{"kind":"label","text":"C"}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"complete","params":{"kind":"colour","text":""}}"#,
    ]);
    let said = replies(&out);
    assert_eq!(said[&1]["result"]["result"], "completions");
    assert_eq!(said[&1]["result"]["candidates"][0]["text"], "#Inbox");
    assert_eq!(said[&1]["result"]["start"], 10);
    assert_eq!(said[&2]["result"]["candidates"][0]["text"], "calls");
    assert!(said[&3]["error"]["message"].as_str().unwrap().contains("'kind' is required"), "{out}");
}

#[test]
fn a_byte_order_mark_before_the_first_request_is_passed_over() {
    // .NET Framework writes one at the start of a child's input when the console's code page is
    // UTF-8, which is how Windows PowerShell 5.1 starts `lum rpc` on a CI runner.
    let rpc = Rpc::new();
    let out = rpc.talk(&["\u{feff}{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"assist.list\"}"]);
    assert_eq!(replies(&out)[&1]["result"]["result"], "operations", "{out}");
}

#[test]
fn a_parameter_a_method_does_not_take_is_refused_and_nothing_is_done() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"task.add","params":{"txet":"review PR"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"task.list"}"#,
    ]);
    assert!(out.contains("task.add takes no 'txet'; it takes text"), "{out}");
    assert!(out.contains(r#""count":0"#), "{out}");
}

#[test]
fn a_relative_path_is_refused_since_it_would_be_the_server_s_and_not_the_client_s() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[r#"{"jsonrpc":"2.0","id":1,"method":"export","params":{"format":"markdown","output":"tasks.md"}}"#]);
    assert!(out.contains("has to be a whole path"), "{out}");
}

#[test]
fn what_the_command_line_does_beyond_the_first_methods_is_a_method_too() {
    let rpc = Rpc::new();
    rpc.cli(&["project", "add", "Work"]);
    rpc.cli(&["task", "add", "Call Tokyo tomorrow at 9am"]);
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"project.colour","params":{"name":"Work","colour":"teal"}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"history"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"assist","params":{"operation":"timer"}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"reminder.give"}"#,
    ]);
    assert!(out.contains("teal"), "{out}");
    assert!(out.contains("Nothing done in the last two weeks"), "{out}");
    assert!(out.contains("No timer is running."), "{out}");
    assert!(out.contains(r#""result":"due_reminders""#), "{out}");
}

#[test]
fn a_content_length_past_what_is_read_ends_the_session_without_the_server_falling_over() {
    let rpc = Rpc::new();
    let mut server = rpc.spawn();
    {
        let stdin = server.stdin.as_mut().unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"task.list"}}"#).unwrap();
        write!(stdin, "Content-Length: 99999999999999\r\n\r\n{{}}").unwrap();
    }
    server.stdin.take();
    let mut out = String::new();
    server.stdout.as_mut().unwrap().read_to_string(&mut out).unwrap();
    assert!(server.wait().unwrap().success(), "it ends as the input does, not by aborting");
    assert!(out.contains(r#""id":1"#), "{out}");
}

#[test]
fn a_parameter_of_the_wrong_type_is_refused_never_taken_for_one_left_out() {
    let rpc = Rpc::new();
    let out = rpc.talk(&[
        r#"{"jsonrpc":"2.0","id":1,"method":"project.add","params":{"name":"Work"}}"#,
        r##"{"jsonrpc":"2.0","id":2,"method":"task.add","params":{"text":"Essay #Work"}}"##,
        r#"{"jsonrpc":"2.0","id":3,"method":"project.rm","params":{"name":"Work","keep_tasks":"true"}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"project.move","params":{"name":"Work","parent":5}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"project.colour","params":{"name":"Work","colour":5}}"#,
        r#"{"jsonrpc":"2.0","id":6,"method":"task.list","params":{"query":null}}"#,
    ]);
    let reply = |id: u32| out.lines().find(|line| line.contains(&format!(r#""id":{id}"#))).unwrap_or_else(|| panic!("{out}")).to_owned();
    assert!(reply(3).contains("'keep_tasks' must be true or false"), "{out}");
    assert!(reply(4).contains("'parent' has to be a string"), "{out}");
    assert!(reply(5).contains("'colour' has to be a string"), "{out}");
    assert!(reply(6).contains(r#""title":"Essay""#), "null is left out, and nothing was trashed: {out}");
}
