//! `FlowrsClient` against a fake Airflow server.
//!
//! Each test states the request an operation sends (method, path, query and
//! body) and what the response becomes in the view model. Response bodies hold
//! only the fields the API models need; whether those models match Airflow's
//! real responses is checked by the integration tests in `tests/`.

mod v1;
mod v2;

use std::time::Duration;

use flowrs_airflow::{AirflowAuth, AirflowConfig, AirflowVersion, BasicAuth};
use serde_json::{json, Value};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::FlowrsClient;
use crate::airflow::model::common::{DagRunState, Health};

/// A fake Airflow server and a client pointed at it.
struct Airflow {
    server: MockServer,
    client: FlowrsClient,
}

impl Airflow {
    async fn start(version: AirflowVersion) -> Self {
        Self::start_at(version, "").await
    }

    /// Serve Airflow under `prefix` on the fake server, as a proxy would.
    async fn start_at(version: AirflowVersion, prefix: &str) -> Self {
        let server = MockServer::start().await;
        let config = AirflowConfig {
            name: "test".to_string(),
            endpoint: format!("{}{prefix}", server.uri()),
            auth: AirflowAuth::Basic(BasicAuth {
                username: "airflow".to_string(),
                password: "airflow".to_string(),
            }),
            managed: None,
            version,
            timeout_secs: 5,
            insecure: false,
        };
        let client = FlowrsClient::new(&config).expect("client for the fake server");
        Self { server, client }
    }

    async fn v1() -> Self {
        Self::start(AirflowVersion::V2).await
    }

    async fn v2() -> Self {
        Self::start(AirflowVersion::V3).await
    }

    /// Answer `GET path` with `body`, for any query.
    async fn get(&self, at: &str, body: Value) {
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&self.server)
            .await;
    }

    /// Answer `GET path?name=value` with `body`.
    async fn get_with_query(&self, at: &str, query: &[(&str, &str)], body: Value) {
        let mut mock = Mock::given(method("GET")).and(path(at));
        for (name, value) in query {
            mock = mock.and(query_param(*name, *value));
        }
        mock.respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(&self.server)
            .await;
    }

    /// Expect exactly one `verb path` request carrying `body`.
    async fn expect_json(&self, verb: &str, at: &str, body: Value) {
        Mock::given(method(verb))
            .and(path(at))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&self.server)
            .await;
    }

    /// The one request the server received.
    async fn only_request(&self) -> wiremock::Request {
        let mut requests = self.server.received_requests().await.unwrap_or_default();
        assert_eq!(requests.len(), 1, "expected exactly one request");
        requests.remove(0)
    }
}

/// Answer the three health requests under `api` (`/api/v1` or `/api/v2`),
/// the failed runs request with the two runs `failed` of three in all, and
/// check what `health` makes of them.
async fn health_reads_the_failed_runs_and_the_counts(
    airflow: &Airflow,
    api: &str,
    failed: &[Value],
) {
    let runs = format!("{api}/dags/~/dagRuns");
    // One request gives the rows, cut at the cap, and the count of them all.
    airflow
        .get_with_query(
            &runs,
            &[
                ("state", "failed"),
                ("order_by", "-end_date"),
                ("limit", "50"),
            ],
            json!({ "dag_runs": failed, "total_entries": 3 }),
        )
        .await;
    airflow
        .get_with_query(
            &runs,
            &[("state", "running"), ("limit", "1")],
            json!({ "dag_runs": [], "total_entries": 2 }),
        )
        .await;
    airflow
        .get_with_query(
            &format!("{api}/importErrors"),
            &[("limit", "1")],
            json!({ "import_errors": [], "total_entries": 1 }),
        )
        .await;

    let (health, failed_runs) = airflow.client.health(Duration::from_secs(5)).await;

    assert_eq!(
        health,
        Health::Reachable {
            failed_runs: Some(3),
            running_runs: Some(2),
            import_errors: Some(1),
        }
    );
    let listed: Vec<(&str, &str)> = failed_runs
        .iter()
        .map(|run| (&*run.dag_id, &*run.dag_run_id))
        .collect();
    assert_eq!(listed, [("etl", "run_2"), ("load", "run_1")]);
    assert_eq!(failed_runs[0].state, DagRunState::Failed);
    assert_eq!(
        failed_runs[0].end_date,
        Some(time::macros::datetime!(2026-01-01 10:00 UTC))
    );
    // Failed runs are those that ended in the last 24 hours; running runs
    // have no end date to filter on.
    let requests = airflow.server.received_requests().await.unwrap();
    let query_of = |state: &str| {
        requests
            .iter()
            .map(|request| request.url.query_pairs().into_owned().collect::<Vec<_>>())
            .find(|query| query.contains(&("state".to_string(), state.to_string())))
            .unwrap()
    };
    let since = query_of("failed")
        .into_iter()
        .find_map(|(name, value)| (name == "end_date_gte").then_some(value))
        .expect("failed runs are counted since a time");
    let since = OffsetDateTime::parse(&since, &Rfc3339).unwrap();
    let age = OffsetDateTime::now_utc() - since;
    assert!((age - time::Duration::hours(24)).abs() < time::Duration::minutes(1));
    assert!(query_of("running")
        .iter()
        .all(|(name, _)| name != "end_date_gte"));
}

#[tokio::test]
async fn an_environment_slower_than_the_timeout_is_unreachable() {
    let airflow = Airflow::v2().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "total_entries": 0 }))
                .set_delay(Duration::from_secs(5)),
        )
        .mount(&airflow.server)
        .await;

    let health = airflow.client.health(Duration::from_millis(50)).await;

    assert_eq!(health, (Health::Unreachable, vec![]));
}

#[tokio::test]
async fn an_environment_that_answers_only_errors_is_unreachable() {
    let airflow = Airflow::v2().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&airflow.server)
        .await;

    let health = airflow.client.health(Duration::from_secs(5)).await;

    assert_eq!(health, (Health::Unreachable, vec![]));
}

#[tokio::test]
async fn a_count_the_user_may_not_read_is_left_out() {
    let airflow = Airflow::v2().await;
    airflow
        .get(
            "/api/v2/dags/~/dagRuns",
            json!({ "dag_runs": [], "total_entries": 4 }),
        )
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v2/importErrors"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&airflow.server)
        .await;

    let (health, _) = airflow.client.health(Duration::from_secs(5)).await;

    assert_eq!(
        health,
        Health::Reachable {
            failed_runs: Some(4),
            running_runs: Some(4),
            import_errors: None,
        }
    );
}

#[tokio::test]
async fn failed_runs_are_not_listed_when_their_request_fails() {
    let airflow = Airflow::v2().await;
    airflow
        .get("/api/v2/importErrors", json!({ "total_entries": 0 }))
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v2/dags/~/dagRuns"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&airflow.server)
        .await;

    let health = airflow.client.health(Duration::from_secs(5)).await;

    assert_eq!(
        health,
        (
            Health::Reachable {
                failed_runs: None,
                running_runs: None,
                import_errors: Some(0),
            },
            vec![]
        )
    );
}
