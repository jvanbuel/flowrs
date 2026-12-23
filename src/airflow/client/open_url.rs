use anyhow::{anyhow, Result};
use flowrs_airflow::AirflowVersion;
use url::Url;

use crate::airflow::model::common::OpenItem;

/// The page of `item` in the Airflow web UI at `endpoint`.
///
/// Ids are added as path segments or query pairs, which encodes each for where
/// it stands: a space is `%20` in a path but `+` in a query.
pub(super) fn build_open_url(
    endpoint: &Url,
    version: &AirflowVersion,
    item: &OpenItem,
) -> Result<String> {
    let (dag_id, dag_run_id, task_id) = match item {
        OpenItem::Dag { dag_id } => (dag_id, None, None),
        OpenItem::DagRun { dag_id, dag_run_id } => (dag_id, Some(dag_run_id), None),
        OpenItem::TaskInstance {
            dag_id,
            dag_run_id,
            task_id,
        }
        | OpenItem::Log {
            dag_id,
            dag_run_id,
            task_id,
            ..
        } => (dag_id, Some(dag_run_id), Some(task_id)),
    };

    let mut path: Vec<&str> = vec!["dags", dag_id];
    let mut query: Vec<(&str, String)> = Vec::new();
    match version {
        // Airflow 2 shows runs and tasks in the DAG's grid, picked by the query.
        AirflowVersion::V2 => {
            if let Some(dag_run_id) = dag_run_id {
                path.push("grid");
                query.push(("dag_run_id", dag_run_id.to_string()));
            }
            if let Some(task_id) = task_id {
                query.push(("task_id", task_id.to_string()));
            }
            if matches!(item, OpenItem::Log { .. }) {
                query.push(("tab", "logs".to_string()));
            }
        }
        AirflowVersion::V3 => {
            if let Some(dag_run_id) = dag_run_id {
                path.extend(["runs", dag_run_id]);
            }
            if let Some(task_id) = task_id {
                path.extend(["tasks", task_id]);
            }
            if let OpenItem::Log { task_try, .. } = item {
                query.push(("tab", "logs".to_string()));
                query.push(("try_number", task_try.to_string()));
            }
        }
    }

    let mut url = endpoint.clone();
    url.set_query(None);
    url.set_fragment(None);
    url.path_segments_mut()
        .map_err(|()| anyhow!("{endpoint} cannot hold a path"))?
        .pop_if_empty()
        .extend(path);
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    Ok(url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(version: &AirflowVersion, item: &OpenItem) -> String {
        let endpoint = Url::parse("http://localhost:8080/airflow/").unwrap();
        build_open_url(&endpoint, version, item).unwrap()
    }

    fn log() -> OpenItem {
        OpenItem::Log {
            dag_id: "etl".into(),
            dag_run_id: "my run #1".into(),
            task_id: "load".into(),
            task_try: 2,
        }
    }

    #[test]
    fn airflow_3_ids_are_encoded_for_the_path() {
        assert_eq!(
            url(&AirflowVersion::V3, &log()),
            "http://localhost:8080/airflow/dags/etl/runs/my%20run%20%231/tasks/load?tab=logs&try_number=2"
        );
    }

    #[test]
    fn airflow_2_ids_are_encoded_for_the_query() {
        assert_eq!(
            url(&AirflowVersion::V2, &log()),
            "http://localhost:8080/airflow/dags/etl/grid?dag_run_id=my+run+%231&task_id=load&tab=logs"
        );
    }

    #[test]
    fn a_dag_opens_on_its_own_page() {
        let dag = OpenItem::Dag {
            dag_id: "etl".into(),
        };
        for version in [AirflowVersion::V2, AirflowVersion::V3] {
            assert_eq!(
                url(&version, &dag),
                "http://localhost:8080/airflow/dags/etl"
            );
        }
    }

    #[test]
    fn a_run_opens_without_a_task() {
        let run = OpenItem::DagRun {
            dag_id: "etl".into(),
            dag_run_id: "r1".into(),
        };
        assert_eq!(
            url(&AirflowVersion::V2, &run),
            "http://localhost:8080/airflow/dags/etl/grid?dag_run_id=r1"
        );
        assert_eq!(
            url(&AirflowVersion::V3, &run),
            "http://localhost:8080/airflow/dags/etl/runs/r1"
        );
    }
}
