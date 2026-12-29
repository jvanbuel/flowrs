//! Runs the flowrs binary in a terminal, against a fake Airflow. Unlike
//! `tui_test.rs` it needs no real one, so it also runs on Windows in CI.

mod common;

use std::path::Path;

use common::tui::Tui;
use flowrs_config::{
    AirflowAuth, AirflowConfig, AirflowVersion, ConfigPaths, FlowrsConfig, Theme, TokenSource,
};
use serde_json::{json, Value};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Answer `GET at` with `body`, but only with the token the helper prints.
async fn answer(server: &MockServer, at: &str, body: Value) {
    Mock::given(method("GET"))
        .and(path(at))
        .and(header("authorization", "Bearer tok-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

fn dag(dag_id: &str) -> Value {
    json!({
        "dag_id": dag_id,
        "is_paused": false,
        "is_subdag": false,
        "last_parsed_time": null,
        "last_pickled": null,
        "last_expired": null,
        "fileloc": "/dags/dag.py",
        "file_token": "token",
        "owners": [],
        "next_dagrun": null,
        "next_dagrun_data_interval_start": null,
        "next_dagrun_data_interval_end": null,
        "next_dagrun_create_after": null,
    })
}

fn dag_run(dag_id: &str) -> Value {
    json!({
        "dag_run_id": format!("run_of_{dag_id}"),
        "dag_id": dag_id,
        "logical_date": null,
        "execution_date": null,
        "start_date": null,
        "end_date": null,
        "data_interval_start": null,
        "data_interval_end": null,
        "last_scheduling_decision": null,
        "run_type": "scheduled",
        "state": "success",
        "external_trigger": false,
        "conf": null,
        "note": null,
    })
}

/// Each key acts once, and a token helper command with quotes in it works.
#[tokio::test]
async fn test_keys_act_once_and_the_token_helper_runs() {
    let server = MockServer::start().await;
    let dag_ids = ["dag_1", "dag_2", "dag_3"];
    let dags = dag_ids.map(dag);
    answer(
        &server,
        "/api/v1/dags",
        json!({ "dags": dags, "total_entries": dags.len() }),
    )
    .await;
    answer(
        &server,
        "/api/v1/dagStats",
        json!({ "dags": [], "total_entries": 0 }),
    )
    .await;
    // Asked of every environment, whichever is open.
    answer(
        &server,
        "/api/v1/dags/~/dagRuns",
        json!({ "dag_runs": [], "total_entries": 312 }),
    )
    .await;
    for dag_id in dag_ids {
        answer(
            &server,
            &format!("/api/v1/dags/{dag_id}/dagRuns"),
            json!({ "dag_runs": [dag_run(dag_id)], "total_entries": 1 }),
        )
        .await;
    }

    let mut config = FlowrsConfig::parse_toml("").unwrap();
    config.servers = ["env_1", "env_2", "env_3"]
        .map(|name| AirflowConfig {
            name: name.to_string(),
            endpoint: server.uri(),
            auth: AirflowAuth::Token(TokenSource::Command {
                cmd: r#"echo "tok-123""#.to_string(),
            }),
            managed: None,
            version: AirflowVersion::V2,
            timeout_secs: 30,
            insecure: false,
        })
        .to_vec();
    config.theme = Theme::Dark;
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("tui_fake_test.toml");
    config.path = Some(path.clone());
    config.write_to_file(&ConfigPaths::resolve()).unwrap();

    let mut tui = Tui::start(path);
    tui.wait_for("Enter open");
    tui.wait_until("three counts of failed runs", |screen| {
        // As a word of its own, since the port in an endpoint can hold 312. Not
        // by row: Windows gives the rows without line breaks between them.
        let words = screen.split_whitespace();
        words.filter(|word| *word == "312").count() == 3
    });
    // The first `j` puts the cursor on the first row.
    tui.press("j\r");
    tui.wait_for("dag_3");
    // The first line names the environment.
    assert!(tui.contents().contains("env_1"), "{}", tui.contents());

    tui.press("j\r");
    tui.wait_for("run_of_");
    let screen = tui.contents();
    assert!(screen.contains("env_1 > dag_2"), "{screen}");
    assert!(screen.contains("run_of_dag_2"), "{screen}");

    tui.quit();
}
