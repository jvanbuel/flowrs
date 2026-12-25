//! Runs the flowrs binary in a terminal, against a real Airflow.

mod common;

use std::io::{Read, Write};
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{create_test_client, should_run_for_api_version, test_server};
use flowrs_config::{AirflowVersion, ConfigPaths, FlowrsConfig, Theme};
use flowrs_tui::airflow::client::FlowrsClient;
use flowrs_tui::airflow::model::common::DagRunState;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

/// An example DAG, paused as every new DAG is, so its runs stay as they are.
const DAG: &str = "example_bash_operator";

/// flowrs running in a terminal of its own.
struct Tui {
    screen: Arc<Mutex<vt100::Parser>>,
    keyboard: Box<dyn Write + Send>,
    process: Box<dyn Child + Send + Sync>,
    /// Holds the password of the server, so it goes when the test ends.
    config: PathBuf,
    /// Closing the terminal would end flowrs.
    _terminal: Box<dyn MasterPty + Send>,
}

/// The size of the terminal.
const ROWS: NonZero<u16> = NonZero::new(40).unwrap();
const COLUMNS: NonZero<u16> = NonZero::new(160).unwrap();

impl Tui {
    fn start(config: PathBuf) -> Self {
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
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(read @ 1..) = output.read(&mut buffer) {
                drawn.lock().unwrap().process(&buffer[..read]);
            }
        });
        Self {
            screen,
            keyboard: terminal.master.take_writer().unwrap(),
            process,
            config,
            _terminal: terminal.master,
        }
    }

    fn press(&mut self, keys: &str) {
        self.keyboard.write_all(keys.as_bytes()).unwrap();
        self.keyboard.flush().unwrap();
    }

    fn contents(&self) -> String {
        self.screen.lock().unwrap().screen().contents()
    }

    /// Wait until the screen is as `expected` says, and fail with what it
    /// shows if that takes too long.
    fn wait_until(&self, what: &str, expected: impl Fn(&str) -> bool) {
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

    fn wait_for(&self, text: &str) {
        self.wait_until(text, |screen| screen.contains(text));
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        // It has already ended if the test got to the last step.
        let _ = self.process.kill();
        let _ = std::fs::remove_file(&self.config);
    }
}

/// Add `count` runs of [`DAG`] that ended in `state`.
async fn add_runs(client: &FlowrsClient, count: usize, state: DagRunState) {
    for _ in 0..count {
        client.trigger_dag_run(DAG, None, None).await.unwrap();
    }
    let added = client.list_dagruns(DAG, None, count).await.unwrap();
    for run in added.dag_runs {
        client
            .mark_dag_run(DAG, &run.dag_run_id, &state.to_string())
            .await
            .unwrap();
    }
}

async fn count_failed(client: &FlowrsClient) -> usize {
    let failed = client.list_dagruns(DAG, Some(&DagRunState::Failed), 1);
    failed.await.unwrap().total
}

/// Find failed runs older than the newest 50, mark one as success, and scroll
/// to the ones not loaded at first.
async fn find_and_mark_failed_runs(version: AirflowVersion) {
    let client = create_test_client(version.clone()).unwrap();
    add_runs(&client, 60, DagRunState::Failed).await;
    add_runs(&client, 50, DagRunState::Success).await;
    let all = client.list_dagruns(DAG, None, 1).await.unwrap().total;
    let failed = count_failed(&client).await;

    let mut config = FlowrsConfig::parse_toml("").unwrap();
    config.servers = vec![test_server(version)];
    config.theme = Theme::Dark;
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("tui_test.toml");
    config.path = Some(path.clone());
    config.write_to_file(&ConfigPaths::resolve()).unwrap();

    let mut tui = Tui::start(path);
    tui.wait_for("Enter open");
    tui.press("j\r");
    tui.wait_for("v code");
    tui.press(&format!("/{DAG}\r"));
    tui.wait_until("the DAG", |screen| {
        screen
            .lines()
            .any(|line| line.contains(DAG) && line.contains("airflow"))
    });
    tui.press("\r");
    tui.wait_for(&format!("50 of {all} runs loaded"));

    tui.press("/:state failed\r");
    tui.wait_for(&format!("50 of {failed} failed runs loaded"));

    tui.press("m");
    tui.wait_for("Mark status as");
    tui.press("\r");
    let failed = failed - 1;
    tui.wait_for(&format!("50 of {failed} failed runs loaded"));
    assert_eq!(count_failed(&client).await, failed);

    tui.press("G");
    // With all of them loaded there is no count.
    tui.wait_until("more failed runs", |screen| {
        screen.contains(&format!("100 of {failed} failed runs loaded"))
            || (failed <= 100 && !screen.contains("runs loaded"))
    });
    let loaded = client.list_dagruns(DAG, Some(&DagRunState::Failed), 100);
    let loaded = loaded.await.unwrap().dag_runs;
    assert!(loaded.len() > 50, "too few failed runs to load more");
    tui.press("G");
    // The column shows the start of the id, which has the time to 10 ms.
    tui.wait_for(&loaded.last().unwrap().dag_run_id[..30]);

    tui.press("q");
    let deadline = Instant::now() + Duration::from_secs(10);
    while tui.process.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "flowrs did not quit");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[tokio::test]
async fn test_v1_find_and_mark_failed_runs() {
    if should_run_for_api_version("v1") {
        find_and_mark_failed_runs(AirflowVersion::V2).await;
    }
}

#[tokio::test]
async fn test_v2_find_and_mark_failed_runs() {
    if should_run_for_api_version("v2") {
        find_and_mark_failed_runs(AirflowVersion::V3).await;
    }
}
