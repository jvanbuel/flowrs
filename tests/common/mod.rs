// Functions are used across different test files but appear unused when compiling each test separately
#![allow(
    dead_code,
    reason = "helpers are shared across test files and look unused when each is compiled separately"
)]

pub mod tui;

use std::env;
use std::sync::Arc;

use flowrs_config::{AirflowAuth, AirflowConfig, AirflowVersion, BasicAuth};
use flowrs_tui::airflow::client::FlowrsClient;

/// Check if we should run tests for a specific API version.
/// Returns false if `TEST_AIRFLOW_URL` is not set (required for all API tests).
pub fn should_run_for_api_version(version: &str) -> bool {
    // Skip if TEST_AIRFLOW_URL is not configured
    if env::var("TEST_AIRFLOW_URL").is_err() {
        return false;
    }

    let test_version = env::var("TEST_API_VERSION").unwrap_or_default();
    test_version.is_empty() || test_version == version
}

/// The server the environment variables point at, speaking `version`
pub fn test_server(version: AirflowVersion) -> AirflowConfig {
    let url = env::var("TEST_AIRFLOW_URL").expect("TEST_AIRFLOW_URL must be set");
    let username = env::var("TEST_AIRFLOW_USERNAME").unwrap_or_else(|_| "airflow".to_string());
    let password = env::var("TEST_AIRFLOW_PASSWORD").unwrap_or_else(|_| "airflow".to_string());

    AirflowConfig {
        name: "test".to_string(),
        endpoint: url,
        auth: AirflowAuth::Basic(BasicAuth { username, password }),
        managed: None,
        version,
        timeout_secs: 30,
        insecure: false,
    }
}

/// Create a test client for `version` from environment variables
pub fn create_test_client(version: AirflowVersion) -> anyhow::Result<Arc<FlowrsClient>> {
    let client = FlowrsClient::new(&test_server(version))?;
    Ok(Arc::new(client))
}
