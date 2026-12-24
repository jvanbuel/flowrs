//! `FlowrsClient` against a fake Airflow server.
//!
//! Each test states the request an operation sends (method, path, query and
//! body) and what the response becomes in the view model. Response bodies hold
//! only the fields the API models need; whether those models match Airflow's
//! real responses is checked by the integration tests in `tests/`.

mod v1;
mod v2;

use flowrs_airflow::{AirflowAuth, AirflowConfig, AirflowVersion, BasicAuth};
use serde_json::Value;
use wiremock::matchers::{body_json, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::FlowrsClient;

/// What Airflow 3 answers a login with.
fn login(token: &str) -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_json(serde_json::json!({ "access_token": token }))
}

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
            version: version.clone(),
            timeout_secs: 5,
            insecure: false,
        };
        if version == AirflowVersion::V3 {
            Mock::given(method("POST"))
                .and(path_regex("/auth/token$"))
                .respond_with(login("first"))
                .mount(&server)
                .await;
        }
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

    /// The one request the server received, apart from logging in.
    async fn only_request(&self) -> wiremock::Request {
        let mut requests = self.server.received_requests().await.unwrap_or_default();
        requests.retain(|request| !request.url.path().ends_with("/auth/token"));
        assert_eq!(requests.len(), 1, "expected exactly one request");
        requests.remove(0)
    }
}
