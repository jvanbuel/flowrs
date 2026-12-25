//! Data shared by the tests of the environment cache.

use flowrs_config::FlowrsConfig;
use time::OffsetDateTime;

use super::environment_state::{EnvironmentStateContainer, FetchTicket, Fetched, RunQuery};
use crate::airflow::model::common::{DagRun, DagRunKey, TaskInstance, TaskInstanceKey};

/// A cache with the environments `prod` and `dev`.
pub fn cache() -> EnvironmentStateContainer {
    let config = FlowrsConfig::parse_toml(
        r#"
        [[servers]]
        name = "dev"
        endpoint = "http://localhost:8081"
        [servers.auth.Basic]
        username = "airflow"
        password = "airflow"

        [[servers]]
        name = "prod"
        endpoint = "http://localhost:8080"
        [servers.auth.Basic]
        username = "airflow"
        password = "airflow"
        "#,
    )
    .unwrap();
    let mut cache = EnvironmentStateContainer::new();
    for server in &config.servers {
        cache.connect(server).unwrap();
    }
    cache
}

pub fn monday() -> DagRunKey {
    DagRunKey::new("a", "monday")
}

pub fn extract() -> TaskInstanceKey {
    TaskInstanceKey::new(monday(), "extract", -1)
}

pub fn run(dag_run_id: &str, logical_date: OffsetDateTime) -> DagRun {
    DagRun {
        dag_id: "a".into(),
        dag_run_id: dag_run_id.into(),
        logical_date: Some(logical_date),
        ..Default::default()
    }
}

pub fn fetch_runs(cache: &mut EnvironmentStateContainer, ticket: &FetchTicket, runs: Vec<DagRun>) {
    cache.apply(
        ticket,
        Fetched::DagRuns {
            dag_id: "a".into(),
            query: RunQuery::default(),
            dag_runs: runs,
        },
    );
}

pub fn task_instance(task_id: &str) -> TaskInstance {
    TaskInstance {
        dag_id: "a".into(),
        dag_run_id: "monday".into(),
        task_id: task_id.into(),
        map_index: -1,
        ..Default::default()
    }
}
