mod convert;
mod open_url;
#[cfg(test)]
mod tests;

use anyhow::Result;
use tokio::sync::Semaphore;

use flowrs_airflow::client::AirflowClient;
use flowrs_airflow::AirflowConfig;

use crate::airflow::model::common::{
    Dag, DagList, DagRunList, DagRunState, DagStatsResponse, Log, OpenItem, TaskInstanceList,
    TaskList, TaskTryGantt,
};

/// How many marks and clears are sent to one Airflow at a time.
///
/// Each keeps the API server busy for a while (about a second for a run of 500
/// tasks on half a CPU). 30 at once kept such a server from answering health
/// checks for 23 seconds, and 100 at once could lock up a larger one. Two at a
/// time took no longer in total, so a higher limit gains nothing.
const MAX_CONCURRENT_CHANGES: usize = 2;

/// The Airflow operations the TUI uses, returning its view models.
#[derive(Debug)]
pub struct FlowrsClient {
    client: AirflowClient,
    /// Held while a mark or clear is sent. Waiting for it does not count
    /// towards the request's timeout.
    changes: Semaphore,
}

impl FlowrsClient {
    pub fn new(config: &AirflowConfig) -> Result<Self> {
        Ok(Self {
            client: AirflowClient::new(config.clone())?,
            changes: Semaphore::new(MAX_CONCURRENT_CHANGES),
        })
    }

    /// Whether clearing a mapped task instance targets only its own map index.
    pub fn clears_single_map_index(&self) -> bool {
        self.client.clears_single_map_index()
    }

    pub fn build_open_url(&self, item: &OpenItem) -> Result<String> {
        open_url::build_open_url(self.client.endpoint(), self.client.version(), item)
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

    /// The `limit` newest runs of a DAG, or of its runs in `state`.
    pub async fn list_dagruns(
        &self,
        dag_id: &str,
        state: Option<&DagRunState>,
        limit: usize,
    ) -> Result<DagRunList> {
        let state = state.map(ToString::to_string);
        Ok(self
            .client
            .fetch_dagruns(dag_id, state.as_deref(), limit)
            .await?
            .into())
    }

    /// The latest 3 runs, of all DAGs, that failed in the last 24 hours, and
    /// how many there are in total.
    pub async fn list_failed_runs(&self) -> Result<DagRunList> {
        let yesterday = chrono::Utc::now() - chrono::TimeDelta::days(1);
        let ended_after = yesterday.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        Ok(self
            .client
            .fetch_failed_dagruns(&ended_after, 10)
            .await?
            .into())
    }

    pub async fn mark_dag_run(&self, dag_id: &str, dag_run_id: &str, status: &str) -> Result<()> {
        let _permit = self.changes.acquire().await?;
        Ok(self
            .client
            .patch_dag_run(dag_id, dag_run_id, status)
            .await?)
    }

    pub async fn clear_dagrun(&self, dag_id: &str, dag_run_id: &str) -> Result<()> {
        let _permit = self.changes.acquire().await?;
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
        let _permit = self.changes.acquire().await?;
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
        let _permit = self.changes.acquire().await?;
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
        let log = self
            .client
            .fetch_task_logs(dag_id, dag_run_id, task_id, map_index, task_try)
            .await?;
        Ok(Log {
            try_number: task_try,
            content: log.content,
        })
    }
}
