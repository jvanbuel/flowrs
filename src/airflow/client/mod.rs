mod convert;
mod open_url;
#[cfg(test)]
mod tests;

use std::time::Duration;

use anyhow::Result;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use flowrs_airflow::client::AirflowClient;
use flowrs_airflow::{AirflowConfig, AirflowVersion};

use crate::airflow::model::common::{
    Dag, DagList, DagRun, DagRunList, DagStatsResponse, Health, Log, OpenItem, TaskInstanceList,
    TaskList, TaskTryGantt,
};

use open_url::{build_v1_open_url, build_v2_open_url};

/// The most failed DAG runs a health check returns per environment.
pub const FAILED_RUNS_CAP: usize = 50;

/// The Airflow operations the TUI uses, returning its view models.
#[derive(Debug)]
pub struct FlowrsClient {
    client: AirflowClient,
}

impl FlowrsClient {
    pub fn new(config: &AirflowConfig) -> Result<Self> {
        Ok(Self {
            client: AirflowClient::new(config.clone())?,
        })
    }

    /// Whether clearing a mapped task instance targets only its own map index.
    pub fn clears_single_map_index(&self) -> bool {
        self.client.clears_single_map_index()
    }

    pub fn build_open_url(&self, item: &OpenItem) -> Result<String> {
        match self.client.version() {
            AirflowVersion::V2 => build_v1_open_url(self.client.endpoint(), item),
            AirflowVersion::V3 => build_v2_open_url(self.client.endpoint(), item),
        }
    }

    /// Count failed runs of the last 24 hours, running runs and import
    /// errors, all at once, and return the failed runs that ended last (at
    /// most [`FAILED_RUNS_CAP`], latest first) with the counts. Never fails:
    /// an environment that does not answer any of the three requests within
    /// `timeout` is [`Health::Unreachable`]. Without an answer to the failed
    /// runs request there are no failed runs to return.
    pub async fn health(&self, timeout: Duration) -> (Health, Vec<DagRun>) {
        // Whole seconds: not every Airflow version parses nine fractional digits.
        let day_ago = (OffsetDateTime::now_utc() - time::Duration::hours(24))
            .replace_nanosecond(0)
            .expect("0 is a valid nanosecond")
            .format(&Rfc3339)
            .expect("a UTC time formats as RFC 3339");
        let answers = tokio::time::timeout(timeout, async {
            tokio::join!(
                self.client.fetch_failed_dag_runs(&day_ago, FAILED_RUNS_CAP),
                self.client.count_dag_runs("running"),
                self.client.count_import_errors(),
            )
        })
        .await;
        let Ok((failed, running_runs, import_errors)) = answers else {
            log::debug!("Health check timed out after {timeout:?}");
            return (Health::Unreachable, vec![]);
        };
        let failed = failed
            .inspect_err(|e| log::debug!("Health check request failed: {e}"))
            .ok()
            .map(DagRunList::from);
        let count = |result: flowrs_airflow::Result<u64>| {
            result
                .inspect_err(|e| log::debug!("Health check request failed: {e}"))
                .ok()
        };
        let failed_runs = failed
            .as_ref()
            .and_then(|list| u64::try_from(list.total_entries).ok());
        let health = match (failed_runs, count(running_runs), count(import_errors)) {
            (None, None, None) => Health::Unreachable,
            (failed_runs, running_runs, import_errors) => Health::Reachable {
                failed_runs,
                running_runs,
                import_errors,
            },
        };
        (health, failed.map(|list| list.dag_runs).unwrap_or_default())
    }

    pub async fn list_dags(&self) -> Result<DagList> {
        Ok(self.client.fetch_dags().await?.into())
    }

    pub async fn toggle_dag(&self, dag_id: &str, is_paused: bool) -> Result<()> {
        Ok(self.client.patch_dag_pause(dag_id, is_paused).await?)
    }

    pub async fn get_dag_code(&self, dag: &Dag) -> Result<String> {
        Ok(self
            .client
            .fetch_dag_code(&dag.dag_id, &dag.file_token)
            .await?)
    }

    pub async fn get_dag_params(&self, dag_id: &str) -> Result<Option<serde_json::Value>> {
        Ok(self.client.fetch_dag_params(dag_id).await?)
    }

    pub async fn get_dag_stats(&self, dag_ids: Vec<&str>) -> Result<DagStatsResponse> {
        Ok(self.client.fetch_dag_stats(&dag_ids).await?.into())
    }

    pub async fn list_dagruns(&self, dag_id: &str) -> Result<DagRunList> {
        Ok(self.client.fetch_dagruns(dag_id).await?.into())
    }

    pub async fn mark_dag_run(&self, dag_id: &str, dag_run_id: &str, status: &str) -> Result<()> {
        Ok(self
            .client
            .patch_dag_run(dag_id, dag_run_id, status)
            .await?)
    }

    pub async fn clear_dagrun(&self, dag_id: &str, dag_run_id: &str) -> Result<()> {
        Ok(self.client.post_clear_dagrun(dag_id, dag_run_id).await?)
    }

    pub async fn trigger_dag_run(
        &self,
        dag_id: &str,
        logical_date: Option<&str>,
        conf: Option<serde_json::Value>,
    ) -> Result<()> {
        Ok(self
            .client
            .post_trigger_dag_run(dag_id, logical_date, conf)
            .await?)
    }

    pub async fn list_tasks(&self, dag_id: &str) -> Result<TaskList> {
        Ok(self.client.fetch_tasks(dag_id).await?.into())
    }

    pub async fn list_task_instances(
        &self,
        dag_id: &str,
        dag_run_id: &str,
    ) -> Result<TaskInstanceList> {
        Ok(self
            .client
            .fetch_task_instances(dag_id, dag_run_id)
            .await?
            .into())
    }

    pub async fn list_task_instance_tries(
        &self,
        dag_id: &str,
        dag_run_id: &str,
        task_id: &str,
        map_index: i64,
    ) -> Result<Vec<TaskTryGantt>> {
        let tries = self
            .client
            .fetch_task_instance_tries(dag_id, dag_run_id, task_id, map_index)
            .await?;
        Ok(tries
            .task_instances
            .into_iter()
            .map(TaskTryGantt::from)
            .collect())
    }

    pub async fn mark_task_instance(
        &self,
        dag_id: &str,
        dag_run_id: &str,
        task_id: &str,
        map_index: i64,
        status: &str,
    ) -> Result<()> {
        Ok(self
            .client
            .patch_task_instance(dag_id, dag_run_id, task_id, map_index, status)
            .await?)
    }

    /// On Airflow 2 a mapped task is cleared for all of its map indices; see
    /// [`Self::clears_single_map_index`].
    pub async fn clear_task_instance(
        &self,
        dag_id: &str,
        dag_run_id: &str,
        task_id: &str,
        map_index: i64,
    ) -> Result<()> {
        Ok(self
            .client
            .post_clear_task_instance(dag_id, dag_run_id, task_id, map_index)
            .await?)
    }

    pub async fn get_task_logs(
        &self,
        dag_id: &str,
        dag_run_id: &str,
        task_id: &str,
        map_index: i64,
        task_try: u32,
    ) -> Result<Log> {
        Ok(self
            .client
            .fetch_task_logs(dag_id, dag_run_id, task_id, map_index, task_try)
            .await?
            .into())
    }
}
