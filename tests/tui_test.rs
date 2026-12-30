//! Runs the flowrs binary in a terminal, against a real Airflow.

mod common;

use std::path::Path;

use common::tui::Tui;
use common::{create_test_client, should_run_for_api_version, test_server};
use flowrs_config::{AirflowVersion, ConfigPaths, FlowrsConfig, Theme};
use flowrs_tui::airflow::client::FlowrsClient;
use flowrs_tui::airflow::model::common::DagRunState;

/// An example DAG, paused as every new DAG is, so its runs stay as they are.
const DAG: &str = "example_bash_operator";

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
    // The rest of the question may be on the next line.
    tui.wait_for("Mark manual__");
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

    tui.quit();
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
