//! The flowrs binary in a pseudo-terminal, to press keys and read the screen.

use std::io::{Read, Write};
use std::num::NonZero;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

/// flowrs running in a terminal of its own.
pub struct Tui {
    screen: Arc<Mutex<vt100::Parser>>,
    keyboard: Keyboard,
    process: Box<dyn Child + Send + Sync>,
    /// Holds the password of the server, so it goes when the test ends.
    config: PathBuf,
    /// Closing the terminal would end flowrs.
    _terminal: Box<dyn MasterPty + Send>,
}

type Keyboard = Arc<Mutex<Box<dyn Write + Send>>>;

/// The size of the terminal.
const ROWS: NonZero<u16> = NonZero::new(40).unwrap();
const COLUMNS: NonZero<u16> = NonZero::new(160).unwrap();

impl Tui {
    pub fn start(config: PathBuf) -> Self {
        let size = PtySize {
            rows: ROWS.get(),
            cols: COLUMNS.get(),
            ..PtySize::default()
        };
        let terminal = native_pty_system().openpty(size).unwrap();
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_flowrs"));
        command.args(["run", "--file"]);
        command.arg(&config);
        command.env("TERM", "xterm-256color");
        let process = terminal.slave.spawn_command(command).unwrap();

        let screen = Arc::new(Mutex::new(vt100::Parser::new(ROWS, COLUMNS, 0)));
        let mut output = terminal.master.try_clone_reader().unwrap();
        let drawn = Arc::clone(&screen);
        let keyboard = Arc::new(Mutex::new(terminal.master.take_writer().unwrap()));
        let replies = Arc::clone(&keyboard);
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            let mut unanswered = Vec::new();
            while let Ok(read @ 1..) = output.read(&mut buffer) {
                // A Windows pseudo-terminal asks where the cursor is when it
                // starts, and shows nothing until it gets an answer. The
                // question may be split over two reads.
                unanswered.extend_from_slice(&buffer[..read]);
                if unanswered.windows(4).any(|bytes| bytes == b"\x1b[6n") {
                    let _ = replies.lock().unwrap().write_all(b"\x1b[1;1R");
                    unanswered.clear();
                }
                unanswered.drain(..unanswered.len().saturating_sub(3));
                drawn.lock().unwrap().process(&buffer[..read]);
            }
        });
        Self {
            screen,
            keyboard,
            process,
            config,
            _terminal: terminal.master,
        }
    }

    pub fn press(&mut self, keys: &str) {
        let mut keyboard = self.keyboard.lock().unwrap();
        keyboard.write_all(keys.as_bytes()).unwrap();
        keyboard.flush().unwrap();
    }

    pub fn contents(&self) -> String {
        self.screen.lock().unwrap().screen().contents()
    }

    /// Wait until the screen is as `expected` says, and fail with what it
    /// shows if that takes too long.
    pub fn wait_until(&self, what: &str, expected: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !expected(&self.contents()) {
            assert!(
                Instant::now() < deadline,
                "never showed {what}:\n{}",
                self.contents()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn wait_for(&self, text: &str) {
        self.wait_until(text, |screen| screen.contains(text));
    }

    /// Press `q` and wait until flowrs has ended without an error.
    pub fn quit(&mut self) {
        self.press("q");
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "flowrs did not quit");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(status.success(), "flowrs ended with {status:?}");
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        // It has already ended if the test got to the last step.
        let _ = self.process.kill();
        let _ = std::fs::remove_file(&self.config);
    }
}
