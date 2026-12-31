//! `lum pair` at a terminal, as a person has it: a pseudo-terminal, or a pseudoconsole on Windows.
#![cfg(any(unix, windows))]

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::time::{Duration, Instant};

use terminal::{ENTER, Terminal};

#[cfg(unix)]
mod terminal {
    use std::fs::File;
    use std::process::{Child, Command, Stdio};

    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};

    pub const ENTER: &str = "\n";

    /// `lum` at a pseudo-terminal, which is its standard input.
    pub struct Terminal(Child);

    impl Terminal {
        /// Starts it, with what types to it and what it says.
        pub fn start(args: &[&str], variables: &[(&str, &str)]) -> (Self, File, impl std::io::Read + Send + 'static) {
            let keys = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
            grantpt(&keys).unwrap();
            unlockpt(&keys).unwrap();
            let path = ptsname(&keys, Vec::new()).unwrap().into_string().unwrap();
            let terminal = File::options().read(true).write(true).open(path).unwrap();
            let mut child = Command::new(env!("CARGO_BIN_EXE_lum"))
                .args(args)
                .envs(variables.iter().copied())
                .stdin(terminal)
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let says = child.stderr.take().unwrap();
            (Self(child), File::from(keys), says)
        }

        /// Whether it ended well, once it has.
        pub fn ended(&mut self) -> Option<bool> {
            self.0.try_wait().unwrap().map(|status| status.success())
        }
    }

    impl Drop for Terminal {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[cfg(windows)]
mod terminal {
    use std::fs::File;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON};
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_UNICODE_ENVIRONMENT, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject,
    };

    /// As a console gets it from its keyboard.
    pub const ENTER: &str = "\r";

    /// `lum` in a pseudoconsole, its standard input, output and error all that console.
    pub struct Terminal {
        console: HPCON,
        process: OwnedHandle,
    }

    fn pipe() -> (File, File) {
        let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
        assert_ne!(unsafe { CreatePipe(&mut read, &mut write, null(), 0) }, 0, "{}", std::io::Error::last_os_error());
        unsafe { (File::from_raw_handle(read), File::from_raw_handle(write)) }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    impl Terminal {
        /// Starts it, with what types to it and what it says.
        pub fn start(args: &[&str], variables: &[(&str, &str)]) -> (Self, File, impl std::io::Read + Send + 'static) {
            let (input, keys) = pipe();
            let (says, output) = pipe();
            // Wide enough that no line of its is broken.
            let size = COORD { X: 400, Y: 200 };
            let mut console: HPCON = 0;
            let made = unsafe { CreatePseudoConsole(size, input.as_raw_handle(), output.as_raw_handle(), 0, &mut console) };
            assert_eq!(made, 0, "a pseudoconsole");

            let mut line = wide(&format!("\"{}\" {}", env!("CARGO_BIN_EXE_lum"), args.join(" ")));
            let ours = |name: &str| variables.iter().any(|(variable, _)| variable.eq_ignore_ascii_case(name));
            let mut block: Vec<u16> = std::env::vars().filter(|(name, _)| !ours(name)).flat_map(|(name, value)| wide(&format!("{name}={value}"))).collect();
            block.extend(variables.iter().flat_map(|(name, value)| wide(&format!("{name}={value}"))));
            block.push(0);
            let mut size = 0;
            // The size it needs first, which is a failure by its lights.
            unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
            let mut attributes = vec![0_usize; size.div_ceil(size_of::<usize>())];
            let list = attributes.as_mut_ptr().cast();
            let mut startup = STARTUPINFOEXW::default();
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            // No handles of the test's own, or it would write to them and not to the console.
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.lpAttributeList = list;
            let mut started = PROCESS_INFORMATION::default();
            unsafe {
                assert_ne!(InitializeProcThreadAttributeList(list, 1, 0, &mut size), 0);
                let attribute = PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize;
                assert_ne!(UpdateProcThreadAttribute(list, 0, attribute, console as *const _, size_of::<HPCON>(), null_mut(), null()), 0);
                let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
                let made = CreateProcessW(
                    null(),
                    line.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    flags,
                    block.as_ptr().cast(),
                    null(),
                    (&raw const startup).cast(),
                    &mut started,
                );
                assert_ne!(made, 0, "{}", std::io::Error::last_os_error());
                drop(OwnedHandle::from_raw_handle(started.hThread));
                (Self { console, process: OwnedHandle::from_raw_handle(started.hProcess) }, keys, says)
            }
        }

        /// Whether it ended well, once it has.
        pub fn ended(&mut self) -> Option<bool> {
            let process = self.process.as_raw_handle();
            let mut code = 0;
            unsafe { (WaitForSingleObject(process, 0) == WAIT_OBJECT_0 && GetExitCodeProcess(process, &mut code) != 0).then_some(code == 0) }
        }
    }

    impl Drop for Terminal {
        fn drop(&mut self) {
            unsafe {
                TerminateProcess(self.process.as_raw_handle(), 1);
                ClosePseudoConsole(self.console);
            }
        }
    }
}

/// `text` without what moves a console's cursor and names its window, but for the blanks a console skips
/// over rather than writes.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        if c != '\u{1b}' {
            plain.push(c);
            continue;
        }
        match rest.next() {
            Some('[') => {
                let mut said = String::new();
                while let Some(c) = rest.next() {
                    if c == 'C' {
                        plain.extend(std::iter::repeat_n(' ', said.parse().unwrap_or(1)));
                    }
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                    said.push(c);
                }
            }
            Some(']') => while rest.next().is_some_and(|c| c != '\u{7}') {},
            _ => {}
        }
    }
    plain
}

/// One `lum pair`, its terminal, and what it has said so far.
struct Pairing {
    keys: File,
    said: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    terminal: Terminal,
    _profile: tempfile::TempDir,
}

impl Pairing {
    fn start(args: &[&str]) -> Self {
        let profile = tempfile::tempdir().unwrap();
        let backups = profile.path().join("backups");
        let variables = [
            ("LUMENNA_PROFILE", profile.path().to_str().unwrap()),
            ("LUMENNA_BACKUP_DIR", backups.to_str().unwrap()),
            ("NO_COLOR", "1"),
        ];
        let (terminal, keys, mut from) = Terminal::start(&[&["pair", "--local-only"], args].concat(), &variables);
        let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let heard = std::sync::Arc::clone(&said);
        std::thread::spawn(move || {
            // By the byte, since a question ends in no line.
            let mut some = [0; 256];
            while let Ok(n @ 1..) = from.read(&mut some) {
                heard.lock().unwrap().extend_from_slice(&some[..n]);
            }
        });
        Self { keys, said, terminal, _profile: profile }
    }

    fn said(&self) -> String {
        plain(&String::from_utf8_lossy(&self.said.lock().unwrap()))
    }

    fn wait_for(&self, words: &str) {
        let started = Instant::now();
        while !self.said().contains(words) {
            assert!(started.elapsed() < Duration::from_secs(60), "'{words}' was not said: {}", self.said());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn types(&mut self, line: &str) {
        write!(self.keys, "{line}{ENTER}").unwrap();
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
            if let Some(well) = self.terminal.ended() {
                return well;
            }
            assert!(started.elapsed() < Duration::from_secs(60), "it goes on: {}", self.said());
            std::thread::sleep(Duration::from_millis(20));
        }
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
    assert!(joining.terminal.ended().is_none(), "nobody has said yes there: {}", joining.said());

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
