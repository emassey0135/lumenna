//! `lum pair` at a terminal, as a person has it: a pseudo-terminal for its standard input.
#![cfg(unix)]

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};

/// One `lum pair`, its terminal, and what it has said so far.
struct Pairing {
    child: Child,
    keys: File,
    said: std::sync::Arc<std::sync::Mutex<String>>,
    _profile: tempfile::TempDir,
}

impl Pairing {
    fn start(args: &[&str]) -> Self {
        let keys = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&keys).unwrap();
        unlockpt(&keys).unwrap();
        let path = ptsname(&keys, Vec::new()).unwrap().into_string().unwrap();
        let terminal = File::options().read(true).write(true).open(path).unwrap();
        let profile = tempfile::tempdir().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_lum"))
            .args(["pair", "--local-only"])
            .args(args)
            .env("LUMENNA_PROFILE", profile.path())
            .env("LUMENNA_BACKUP_DIR", profile.path().join("backups"))
            .env("NO_COLOR", "1")
            .stdin(terminal)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut from = child.stderr.take().unwrap();
        let said = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let heard = std::sync::Arc::clone(&said);
        std::thread::spawn(move || {
            // By the byte, since a question ends in no line.
            let mut some = [0; 256];
            while let Ok(n @ 1..) = from.read(&mut some) {
                heard.lock().unwrap().push_str(&String::from_utf8_lossy(&some[..n]));
            }
        });
        Self { child, keys: File::from(keys), said, _profile: profile }
    }

    fn said(&self) -> String {
        self.said.lock().unwrap().clone()
    }

    fn wait_for(&self, words: &str) {
        let started = Instant::now();
        while !self.said().contains(words) {
            assert!(started.elapsed() < Duration::from_secs(60), "'{words}' was not said: {}", self.said());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn types(&mut self, line: &str) {
        writeln!(self.keys, "{line}").unwrap();
    }

    fn code(&self) -> String {
        self.wait_for("lum pair ");
        let started = Instant::now();
        loop {
            // Whole once its line has ended.
            let line = BufReader::new(self.said().as_bytes()).split(b'\n').map_while(Result::ok).find_map(|line| {
                String::from_utf8(line).unwrap().strip_prefix("lum pair ").map(str::to_owned)
            });
            match line {
                Some(code) if code.trim().len() == 29 => return code.trim().to_owned(),
                _ => assert!(started.elapsed() < Duration::from_secs(10), "no code: {}", self.said()),
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn ended(&mut self) -> bool {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.success();
            }
            assert!(started.elapsed() < Duration::from_secs(60), "it goes on: {}", self.said());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Pairing {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_yes_typed_before_the_words_are_asked_about_answers_nothing() {
    let mut waiting = Pairing::start(&["--wait"]);
    let code = waiting.code();
    waiting.types("yes");
    let mut joining = Pairing::start(&[&code]);
    joining.wait_for("Type yes or no: ");
    waiting.wait_for("Type yes or no: ");
    joining.types("yes");
    joining.wait_for("Waiting for the same answer on the other device.");
    std::thread::sleep(Duration::from_secs(2));
    assert!(!waiting.said().contains("Waiting for the same answer"), "{}", waiting.said());
    assert!(joining.child.try_wait().unwrap().is_none(), "nobody has said yes there: {}", joining.said());

    waiting.types("yes");
    waiting.wait_for("Waiting for the same answer on the other device.");
    assert!(waiting.ended() && joining.ended());
}

#[test]
fn words_taken_back_leave_the_line_being_typed_answering_nothing() {
    let mut waiting = Pairing::start(&["--wait"]);
    let code = waiting.code();
    let mut first = Pairing::start(&[&code]);
    waiting.wait_for("Type yes or no: ");
    first.wait_for("Type yes or no: ");
    // The other person says no before this one has answered, and another device comes.
    first.types("no");
    assert!(!first.ended());
    waiting.wait_for("The other device said the words did not match");
    let mut second = Pairing::start(&[&code]);
    waiting.wait_for("Press Enter to see the words of the next device.");
    // What was on its way to the first, sent twice: neither answers the second.
    waiting.types("yes");
    waiting.types("yes");
    second.wait_for("Type yes or no: ");
    second.types("yes");
    second.wait_for("Waiting for the same answer on the other device.");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(waiting.said().matches("Type yes or no: ").count(), 2, "{}", waiting.said());
    assert!(!waiting.said().contains("Waiting for the same answer"), "{}", waiting.said());
    waiting.types("yes");
    assert!(waiting.ended() && second.ended());
}
