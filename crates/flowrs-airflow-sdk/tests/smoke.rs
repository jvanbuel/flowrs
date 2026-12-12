//! Each generated client is driven against a local server that answers one
//! request with a canned Airflow response, to check the request it sends and
//! that it decodes the response.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread::JoinHandle;

/// Answer one request with `body`; returns the base URL and the raw request.
fn serve_once(body: &'static str) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let request = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut chunk = [0; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let read = stream.read(&mut chunk).unwrap();
            request.extend_from_slice(&chunk[..read]);
        }
        write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        String::from_utf8(request).unwrap().to_lowercase()
    });
    (base_url, request)
}

/// A DAG run as Airflow 3 returns it, with the fields of every 3.x minor and
/// the optional ones set to `null`.
const V3_DAG_RUNS: &str = r#"{
  "dag_runs": [{
    "dag_run_id": "manual__2026-01-02",
    "dag_id": "example",
    "logical_date": null,
    "queued_at": "2026-01-02T03:04:05.123456Z",
    "start_date": "2026-01-02T03:04:06+00:00",
    "end_date": null,
    "duration": null,
    "data_interval_start": null,
    "data_interval_end": null,
    "run_after": "2026-01-02T03:04:05Z",
    "last_scheduling_decision": null,
    "run_type": "manual",
    "state": "running",
    "triggered_by": "rest_api",
    "triggering_user_name": null,
    "conf": {"path": "/tmp/x"},
    "note": null,
    "dag_versions": [],
    "bundle_version": null,
    "dag_display_name": "example",
    "partition_key": null
  }],
  "total_entries": 1
}"#;

macro_rules! v3_smoke_test {
    ($feature:literal, $module:ident) => {
        #[cfg(feature = $feature)]
        #[tokio::test]
        async fn $module() {
            use flowrs_airflow_sdk::$module::{DagRunState, HttpClient};

            let (base_url, request) = serve_once(V3_DAG_RUNS);
            let client = HttpClient::new()
                .with_base_url(base_url)
                .with_api_key("secret");

            let runs = client
                .get_dag_runs_builder("example")
                .limit(5)
                .send()
                .await
                .unwrap();

            let request = request.join().unwrap();
            assert!(
                request.starts_with("get /api/v2/dags/example/dagruns?limit=5 "),
                "{request}"
            );
            assert!(
                request.contains("authorization: bearer secret"),
                "{request}"
            );
            let run = &runs.dag_runs[0];
            assert_eq!(run.state, DagRunState::Running);
            assert_eq!(run.logical_date, None);
            assert_eq!(run.start_date.unwrap().unix_timestamp(), 1_767_323_046);
        }
    };
}

v3_smoke_test!("v3_0", v3_0);
v3_smoke_test!("v3_1", v3_1);
v3_smoke_test!("v3_2", v3_2);
v3_smoke_test!("v3_3", v3_3);
v3_smoke_test!("v3_4", v3_4);

#[cfg(feature = "v2_11")]
#[tokio::test]
async fn v2_11() {
    use flowrs_airflow_sdk::v2_11::{DagState, HttpClient};

    let (base_url, request) = serve_once(
        r#"{
          "dag_runs": [{
            "dag_run_id": "manual__2026-01-02",
            "dag_id": "example",
            "logical_date": "2026-01-02T03:04:05+00:00",
            "execution_date": "2026-01-02T03:04:05+00:00",
            "start_date": "2026-01-02T03:04:06+00:00",
            "end_date": null,
            "data_interval_start": null,
            "data_interval_end": null,
            "last_scheduling_decision": null,
            "run_type": "manual",
            "state": "running",
            "external_trigger": true,
            "conf": {},
            "note": null
          }],
          "total_entries": 1
        }"#,
    );
    // Airflow 2 serves the API under `/api/v1`, which its document lists as
    // the server URL rather than as part of each path.
    let client = HttpClient::new()
        .with_base_url(format!("{base_url}/api/v1"))
        .with_header("authorization", "Basic YWlyZmxvdzphaXJmbG93");

    let runs = client
        .get_dag_runs_builder("example")
        .limit(5)
        .send()
        .await
        .unwrap();

    let request = request.join().unwrap();
    assert!(
        request.starts_with("get /api/v1/dags/example/dagruns?limit=5 "),
        "{request}"
    );
    assert!(request.contains("authorization: basic"), "{request}");
    let run = &runs.dag_runs.unwrap()[0];
    assert_eq!(run.state, Some(DagState::Running));
    // Optional and nullable: present in the response, with the value `null`.
    assert_eq!(run.end_date, Some(None));
}
