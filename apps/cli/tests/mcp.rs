//! `lum mcp`, driven as an assistant's client drives it: the real server over stdio, speaking
//! the Model Context Protocol's JSON-RPC, a request at a time.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// A server and the profile it serves.
struct Mcp {
    _profile: tempfile::TempDir,
    child: Child,
    /// Every message the server writes, read on a thread of its own so a test can wait for a
    /// notification with a deadline.
    out: Receiver<Value>,
    /// Notifications read while waiting for an answer, in the order they came.
    notifications: Vec<Value>,
    next: u64,
}

impl Mcp {
    fn start(writes: bool) -> Self {
        Self::start_on("2025-06-18", writes)
    }

    /// A server whose client speaks `version`; from 2026-07-28 there is no `initialize`, each
    /// request carrying who asks in its `_meta`.
    fn start_on(version: &str, writes: bool) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lum"));
        command.arg("mcp");
        if writes {
            command.arg("--writes");
        }
        Self::started_by(command, version)
    }

    /// The server `command` starts, on a profile of its own.
    fn started_by(mut command: Command, version: &str) -> Self {
        let profile = tempfile::tempdir().unwrap();
        let mut child = command
            .env("LUMENNA_PROFILE", profile.path())
            .env("LUMENNA_BACKUP_DIR", profile.path().join("backups"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the server should start");
        let lines = BufReader::new(child.stdout.take().unwrap());
        let (sent, out) = channel();
        std::thread::spawn(move || {
            for line in lines.lines().map_while(Result::ok) {
                if sent.send(serde_json::from_str::<Value>(&line).unwrap()).is_err() {
                    return;
                }
            }
        });
        let mut mcp = Self { _profile: profile, child, out, notifications: Vec::new(), next: 1 };
        if version >= "2026-07-28" {
            return mcp;
        }
        let init = mcp.call(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }),
        );
        assert_eq!(init["serverInfo"]["name"], "lumenna", "{init}");
        mcp.notify("notifications/initialized");
        mcp
    }

    fn notify(&mut self, method: &str) {
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "method": method })).unwrap();
    }

    /// Sends a request and reads until its answer, past any notifications: its `result`, or
    /// its `error` as the result for a test that expects one.
    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        loop {
            let message = self.out.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| panic!("no answer to {method}"));
            if message["id"] == id {
                return message.get("result").or_else(|| message.get("error")).cloned().unwrap();
            }
            if message.get("id").is_none() {
                self.notifications.push(message);
            }
        }
    }

    /// Waits for a notification `method`, taking it and those before it; none by the deadline.
    fn notified(&mut self, method: &str, within: Duration) -> Option<Value> {
        let deadline = Instant::now() + within;
        loop {
            if let Some(at) = self.notifications.iter().position(|n| n["method"] == method) {
                return Some(self.notifications.drain(..=at).next_back().unwrap());
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            let message = self.out.recv_timeout(left).ok()?;
            if message.get("id").is_none() {
                self.notifications.push(message);
            }
        }
    }

    /// Runs `lum` on the same store, as another process writing to it would.
    fn lum(&self, args: &[&str]) {
        let status = Command::new(env!("CARGO_BIN_EXE_lum"))
            .args(args)
            .env("LUMENNA_PROFILE", self._profile.path())
            .env("LUMENNA_BACKUP_DIR", self._profile.path().join("backups"))
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "lum {args:?}");
    }

    /// Calls a tool; its record, parsed out of the text it answers with, and whether it was
    /// an error.
    fn tool(&mut self, name: &str, arguments: Value) -> (Value, bool) {
        let result = self.call("tools/call", json!({ "name": name, "arguments": arguments }));
        let text = result["content"][0]["text"].as_str().unwrap_or_default().to_owned();
        let error = result["isError"].as_bool().unwrap_or(false);
        (serde_json::from_str(&text).unwrap_or(Value::String(text)), error)
    }

    fn tools(&mut self) -> Vec<String> {
        self.call("tools/list", json!({}))["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// A resource's record.
    fn read(&mut self, uri: &str) -> Value {
        let result = self.call("resources/read", json!({ "uri": uri }));
        serde_json::from_str(result["contents"][0]["text"].as_str().unwrap_or("null")).unwrap_or(result)
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = self.child.wait();
    }
}

#[test]
fn without_writes_it_offers_only_what_reads() {
    let mut mcp = Mcp::start(false);
    let tools = mcp.tools();
    assert!(tools.contains(&"list_tasks".to_owned()) && tools.contains(&"day".to_owned()), "{tools:?}");
    assert!(!tools.iter().any(|t| ["add_task", "complete_task", "undo"].contains(&t.as_str())), "{tools:?}");
    let refused = mcp.call("tools/call", json!({ "name": "add_task", "arguments": { "text": "sneak in" } }));
    assert!(refused.get("code").is_some() || refused["isError"] == true, "a tool not offered is not run: {refused}");
    assert_eq!(mcp.read("lumenna://tasks")["count"], 0, "and nothing was added");
}

#[test]
fn with_writes_a_task_is_added_from_a_quick_add_line_and_its_reading_said() {
    let mut mcp = Mcp::start(true);
    let (added, error) = mcp.tool("add_task", json!({ "text": "call the bank tomorrow p1 @calls" }));
    assert!(!error, "{added}");
    let said = added["announcement"].as_str().unwrap();
    assert!(said.starts_with("call the bank, due tomorrow"), "{said}");
    assert!(said.contains("priority 1"), "{said}");
    let (listed, _) = mcp.tool("list_tasks", json!({ "query": "@calls" }));
    assert_eq!(listed["rows"][0]["title"], "call the bank", "{listed}");
}

#[test]
fn a_task_is_completed_by_its_identifier_and_undo_brings_it_back() {
    let mut mcp = Mcp::start(true);
    let (added, _) = mcp.tool("add_task", json!({ "text": "water the plants" }));
    let id = added["affected"]["tasks"][0].as_str().unwrap().to_owned();
    // A prefix that names one record is enough, as everywhere.
    let (done, error) = mcp.tool("complete_task", json!({ "id": &id[..13] }));
    assert!(!error, "{done}");
    assert_eq!(done["announcement"], "Completed water the plants");
    assert_eq!(mcp.read("lumenna://tasks")["count"], 0);
    let (undone, _) = mcp.tool("undo", json!({}));
    assert!(undone["announcement"].as_str().unwrap().starts_with("Undid"), "{undone}");
    assert_eq!(mcp.read(&format!("lumenna://task/{id}"))["title"], "water the plants");
}

/// Pairs the served profile with a device whose build is too old to follow an erasure, as one
/// that last synced before format version 2 would be.
fn pair_an_old_device(mcp: &Mcp) {
    let lumenna = lumenna_host::Lumenna::open_at(mcp._profile.path()).unwrap();
    let old = lumenna_core::model::Device {
        node_id: lumenna_core::id::NodeId::from_bytes([3; 32]),
        name: "Old Laptop".to_owned(),
        platform: "linux".to_owned(),
        paired_at: lumenna_core::time::now(),
        last_seen: lumenna_core::time::now(),
        schema: 1,
        accounts: Vec::new(),
    };
    lumenna.store().write(|docs| docs.put_device(&old, None)).unwrap();
}

/// A task added and moved to the trash, by identifier.
fn trashed(mcp: &mut Mcp, title: &str) -> String {
    let (added, _) = mcp.tool("add_task", json!({ "text": title }));
    let id = added["affected"]["tasks"][0].as_str().unwrap().to_owned();
    mcp.tool("trash_task", json!({ "id": &id }));
    id
}

#[test]
fn erasing_is_offered_only_with_writes() {
    let erasing = ["erase_task_permanently", "erase_everything_deleted"];
    let tools = Mcp::start(false).tools();
    assert!(!tools.iter().any(|t| erasing.contains(&t.as_str())), "{tools:?}");
    let tools = Mcp::start(true).tools();
    assert!(erasing.iter().all(|t| tools.contains(&(*t).to_owned())), "{tools:?}");
}

#[test]
fn a_blocks_reminders_and_one_day_of_it_are_changed_through_the_tools() {
    let mut mcp = Mcp::start(true);
    mcp.tool("add_task", json!({ "text": "block Deep work 9-11am every day" }));
    let block = mcp.tool("list_blocks", json!({})).0["rows"][0]["id"].clone();
    let (added, error) = mcp.tool("add_reminder", json!({ "block": &block, "when": "at end" }));
    assert!(!error, "{added}");
    let (set, _) = mcp.tool("list_reminders", json!({}));
    assert_eq!((&set["reminders"][0]["about"], &set["reminders"][0]["words"]), (&json!("Deep work"), &json!("when it ends")), "{set}");
    let (removed, error) = mcp.tool("remove_reminder", json!({ "reminder": &set["reminders"][0]["id"] }));
    assert!(!error, "{removed}");

    let (refused, error) = mcp.tool("edit_block", json!({ "block": &block, "minutes": 30 }));
    assert!(error && refused.as_str().unwrap().contains("say which day to change"), "{refused}");
    let (changed, error) = mcp.tool("edit_block", json!({ "block": &block, "minutes": 30, "date": "tomorrow" }));
    assert!(!error, "{changed}");
    let (cancelled, error) = mcp.tool("cancel_block_day", json!({ "block": &block, "date": "in 2 days" }));
    assert!(!error, "{cancelled}");
    let minutes = |mcp: &mut Mcp, day: &str| mcp.tool("day", json!({ "date": day })).0["blocks"][0]["duration_mins"].clone();
    assert_eq!(minutes(&mut mcp, "tomorrow"), 30);
    assert!(minutes(&mut mcp, "in 2 days").is_null());
}

#[test]
fn erasing_a_task_permanently_without_confirm_answers_with_the_cores_question_and_erases_nothing() {
    let mut mcp = Mcp::start(true);
    let id = trashed(&mut mcp, "the secret");
    let (refused, error) = mcp.tool("erase_task_permanently", json!({ "id": &id }));
    assert!(error, "{refused}");
    let said = refused.as_str().unwrap();
    assert!(said.starts_with("Erase the secret permanently? Permanently erase — rebuilds your database"), "{said}");
    for confirm in [json!(false), json!(null), json!("true"), json!(1)] {
        let (refused, error) = mcp.tool("erase_task_permanently", json!({ "id": &id, "confirm": &confirm }));
        assert!(error, "{confirm}: {refused}");
    }
    assert_eq!(mcp.read("lumenna://tasks/deleted")["count"], 1, "nothing was erased");
    let (erased, error) = mcp.tool("erase_task_permanently", json!({ "id": &id, "confirm": true }));
    assert!(!error, "{erased}");
    assert_eq!(erased["announcement"], "Erased the secret permanently");
    assert_eq!(mcp.read("lumenna://tasks/deleted")["count"], 0);
}

#[test]
fn erasing_everything_deleted_needs_confirm_and_then_empties_the_trash() {
    let mut mcp = Mcp::start(true);
    trashed(&mut mcp, "the first secret");
    trashed(&mut mcp, "the second secret");
    let (refused, error) = mcp.tool("erase_everything_deleted", json!({}));
    assert!(error, "{refused}");
    assert!(refused.as_str().unwrap().starts_with("Erase everything deleted permanently?"), "{refused}");
    assert_eq!(mcp.read("lumenna://tasks/deleted")["count"], 2, "nothing was erased");
    let (erased, error) = mcp.tool("erase_everything_deleted", json!({ "confirm": true }));
    assert!(!error, "{erased}");
    assert_eq!(erased["announcement"], "Erased 2 tasks and the history of everything deleted");
    assert_eq!(mcp.read("lumenna://tasks/deleted")["count"], 0);
}

#[test]
fn erasing_is_refused_while_a_paired_device_runs_format_version_one_and_names_it() {
    let mut mcp = Mcp::start(true);
    let id = trashed(&mut mcp, "the secret");
    pair_an_old_device(&mcp);
    for (tool, arguments) in [
        ("erase_task_permanently", json!({ "id": &id, "confirm": true })),
        ("erase_everything_deleted", json!({ "confirm": true })),
    ] {
        let (refused, error) = mcp.tool(tool, arguments);
        assert!(error, "{tool}: {refused}");
        assert!(refused.as_str().unwrap().contains("Old Laptop runs an older version"), "{tool}: {refused}");
    }
    assert_eq!(mcp.read("lumenna://tasks/deleted")["count"], 1, "nothing was erased");
}

#[test]
fn a_refusal_is_the_cores_sentence_as_a_tool_error() {
    let mut mcp = Mcp::start(true);
    let (refused, error) = mcp.tool("show_task", json!({ "id": "no-such-task" }));
    assert!(error, "{refused}");
    assert!(refused.as_str().is_some_and(|reason| !reason.is_empty()), "the core's reason, said: {refused}");
}

#[test]
fn the_day_and_a_filter_are_resources_to_read() {
    let mut mcp = Mcp::start(true);
    mcp.tool("add_task", json!({ "text": "ring Sam @calls" }));
    mcp.tool("add_task", json!({ "text": "block Deep work 9-11am" }));
    let listed = mcp.call("resources/list", json!({}));
    let uris: Vec<&str> = listed["resources"].as_array().unwrap().iter().map(|r| r["uri"].as_str().unwrap()).collect();
    assert_eq!(uris, ["lumenna://today", "lumenna://tasks", "lumenna://blocks"]);
    assert_eq!(mcp.read("lumenna://tasks/%40calls")["rows"][0]["title"], "ring Sam", "a filter, escaped in the URI");
    let blocks = mcp.read("lumenna://blocks");
    assert_eq!(blocks["rows"][0]["title"], "Deep work", "{blocks}");
    assert!(mcp.read("lumenna://today")["announcement"].is_string());
    let nothing = mcp.call("resources/read", json!({ "uri": "lumenna://elsewhere" }));
    assert!(nothing.get("code").is_some(), "{nothing}");
}

#[test]
fn a_replan_is_proposed_and_nothing_changes_until_it_is_applied() {
    let mut mcp = Mcp::start(true);
    let (proposal, error) = mcp.tool("propose_replan", json!({}));
    assert!(!error, "{proposal}");
    // Applied with nothing accepted: nothing changes, and the day is proposed again.
    let (applied, error) = mcp.tool("apply_replan", json!({ "proposal": proposal, "accepted": [] }));
    assert!(!error, "{applied}");
}

const UPDATED: &str = "notifications/resources/updated";

#[test]
fn a_resource_subscribed_to_is_told_of_when_another_process_changes_it_and_not_otherwise() {
    let mut mcp = Mcp::start(false);
    for uri in ["lumenna://tasks", "lumenna://blocks"] {
        let answer = mcp.call("resources/subscribe", json!({ "uri": uri }));
        assert!(answer.get("code").is_none(), "{answer}");
    }
    mcp.lum(&["task", "add", "call the bank"]);
    let told = mcp.notified(UPDATED, Duration::from_secs(10)).unwrap_or_else(|| panic!("the tasks were not told of: {:?}", mcp.notifications));
    assert_eq!(told["params"]["uri"], "lumenna://tasks", "{told}");
    // A block changes the blocks and leaves the tasks alone, so only the blocks are told of.
    mcp.lum(&["task", "add", "block Deep work 9-11am"]);
    let told = mcp.notified(UPDATED, Duration::from_secs(10)).unwrap_or_else(|| panic!("the blocks were not told of: {:?}", mcp.notifications));
    assert_eq!(told["params"]["uri"], "lumenna://blocks", "{told}");
    // Unsubscribed, nothing more is said of it.
    mcp.call("resources/unsubscribe", json!({ "uri": "lumenna://blocks" }));
    mcp.lum(&["task", "add", "block Admin 2-3pm"]);
    assert_eq!(mcp.notified(UPDATED, Duration::from_secs(3)), None);
}

#[test]
fn subscribing_to_what_is_not_a_resource_is_refused() {
    let mut mcp = Mcp::start(false);
    let refused = mcp.call("resources/subscribe", json!({ "uri": "lumenna://elsewhere" }));
    assert!(refused.get("code").is_some(), "{refused}");
}

#[test]
fn a_client_on_the_newest_protocol_listens_and_is_told_of_its_resources_changing() {
    let mut mcp = Mcp::start_on("2026-07-28", false);
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "0" },
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let stdin = mcp.child.stdin.as_mut().unwrap();
    let listen = json!({
        "jsonrpc": "2.0", "id": 99, "method": "subscriptions/listen",
        "params": { "_meta": meta, "notifications": { "resourceSubscriptions": ["lumenna://tasks", "lumenna://elsewhere"] } },
    });
    writeln!(stdin, "{listen}").unwrap();
    let acknowledged = mcp.notified("notifications/subscriptions/acknowledged", Duration::from_secs(10)).expect("the listen was acknowledged");
    assert_eq!(
        acknowledged["params"]["notifications"]["resourceSubscriptions"],
        json!(["lumenna://tasks"]),
        "only what is a resource is accepted: {acknowledged}"
    );
    mcp.lum(&["task", "add", "call the bank"]);
    let told = mcp.notified(UPDATED, Duration::from_secs(10)).unwrap_or_else(|| panic!("the tasks were not told of: {:?}", mcp.notifications));
    assert_eq!(told["params"]["uri"], "lumenna://tasks", "{told}");
    assert_eq!(told["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], 99, "{told}");
}

#[test]
fn a_change_made_through_the_servers_own_tools_is_told_of_too() {
    let mut mcp = Mcp::start(true);
    mcp.call("resources/subscribe", json!({ "uri": "lumenna://tasks/%40calls" }));
    mcp.tool("add_task", json!({ "text": "ring Sam @calls" }));
    let told = mcp.notified(UPDATED, Duration::from_secs(10)).expect("the filter's tasks were told of");
    assert_eq!(told["params"]["uri"], "lumenna://tasks/%40calls", "{told}");
}

#[test]
fn a_write_given_a_name_it_does_not_take_is_refused_never_run_on_something_else() {
    let mut mcp = Mcp::start(true);
    let (added, _) = mcp.tool("add_task", json!({ "text": "Essay" }));
    let id = added["affected"]["tasks"][0].as_str().unwrap().to_owned();
    mcp.tool("start_on", json!({ "choice": &id }));
    let (running, _) = mcp.tool("timer", json!({}));
    assert_eq!(running["running"], true, "{running}");
    let (refused, error) = mcp.tool("stop_timer", json!({ "assigment": "another", "minutes": 0 }));
    assert!(error, "{refused}");
    assert!(refused.as_str().unwrap().contains("takes no assigment"), "{refused}");
    let (running, _) = mcp.tool("timer", json!({}));
    assert_eq!(running["running"], true, "{running}");
}

/// A Claude Desktop extension `lum mcp bundle` made, unpacked as Claude Desktop does: its manifest,
/// and the folder it is in.
fn extension(arguments: &[&std::ffi::OsStr]) -> (Value, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("Lumenna.mcpb");
    let made = Command::new(env!("CARGO_BIN_EXE_lum")).args(["mcp", "bundle"]).arg(&file).args(arguments).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&file).unwrap()).unwrap();
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).unwrap();
        let to = folder.path().join(&*entry.name().unwrap());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::io::copy(&mut entry, &mut std::fs::File::create(&to).unwrap()).unwrap();
        // Claude Desktop makes a program of what the zip says is one, and of nothing else.
        #[cfg(unix)]
        if entry.unix_mode().is_some_and(|mode| mode & 0o100 != 0) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    let manifest = std::fs::read(folder.path().join("manifest.json")).unwrap();
    (serde_json::from_slice(&manifest).unwrap(), folder)
}

/// The command an extension's manifest gives, its variables filled in as Claude Desktop fills them,
/// with its Allow changes box as `allowed`, or as the manifest leaves it.
fn run_by_claude(manifest: &Value, folder: &std::path::Path, allowed: Option<bool>) -> Command {
    let mut config = manifest["server"]["mcp_config"].clone();
    let system = if cfg!(windows) { "win32" } else { "darwin" };
    // Each of an override's own takes the place of the whole of what it overrides.
    for (key, value) in config["platform_overrides"][system].as_object().cloned().unwrap_or_default() {
        config[key] = value;
    }
    let allowed = allowed.unwrap_or_else(|| manifest["user_config"]["allow_changes"]["default"].as_bool().unwrap());
    let filled = |text: &Value| {
        text.as_str()
            .unwrap()
            .replace("${__dirname}", folder.to_str().unwrap())
            .replace("${user_config.allow_changes}", if allowed { "true" } else { "false" })
    };
    let mut command = Command::new(filled(&config["command"]));
    command.args(config["args"].as_array().unwrap().iter().map(filled));
    command.envs(config["env"].as_object().unwrap().iter().map(|(name, value)| (name, filled(value))));
    command
}

#[test]
fn an_extension_runs_this_lum_and_changes_nothing_until_allowed() {
    let (manifest, folder) = extension(&[]);
    let command = manifest["server"]["mcp_config"]["command"].as_str().unwrap();
    assert_eq!(std::path::Path::new(command), std::path::Path::new(env!("CARGO_BIN_EXE_lum")));
    let mut mcp = Mcp::started_by(run_by_claude(&manifest, folder.path(), None), "2025-06-18");
    let tools = mcp.tools();
    let mut named: Vec<&str> = manifest["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    named.sort_unstable();
    let mut offered: Vec<&str> = tools.iter().map(String::as_str).collect();
    offered.sort_unstable();
    assert_eq!(named, offered, "the manifest names what is offered with nothing allowed");
    let mut mcp = Mcp::started_by(run_by_claude(&manifest, folder.path(), Some(true)), "2025-06-18");
    let (added, _) = mcp.tool("add_task", json!({ "text": "call the bank" }));
    assert_eq!(added["affected"]["tasks"].as_array().map(Vec::len), Some(1), "{added}");
}

#[test]
fn an_extension_that_carries_lum_runs_its_own() {
    let folder = tempfile::tempdir().unwrap();
    let other = folder.path().join("other");
    std::fs::write(&other, "the other system's").unwrap();
    let lum = std::ffi::OsStr::new(env!("CARGO_BIN_EXE_lum"));
    let (macos, windows) = if cfg!(windows) { (other.as_os_str(), lum) } else { (lum, other.as_os_str()) };
    let (manifest, unpacked) = extension(&["--macos".as_ref(), macos, "--windows".as_ref(), windows]);
    assert_eq!(manifest["compatibility"]["platforms"], json!(["darwin", "win32"]));
    let command = run_by_claude(&manifest, unpacked.path(), None);
    assert!(std::path::Path::new(command.get_program()).starts_with(unpacked.path()), "{command:?}");
    assert!(Mcp::started_by(command, "2025-06-18").tools().contains(&"list_tasks".to_owned()));
}
