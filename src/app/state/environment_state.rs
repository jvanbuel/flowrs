use std::collections::HashMap;
use std::sync::Arc;

use flowrs_config::AirflowConfig;

use crate::airflow::client::FlowrsClient;
use crate::airflow::model::common::{
    Dag, DagId, DagRun, DagRunId, DagStatistic, EnvironmentKey, Log, TaskId, TaskInstance,
};

/// Flat, request-keyed cache for a single Airflow environment.
///
/// Each collection is keyed by the parameters of the API request that produced
/// it. `task_instances` and `task_logs` use composite tuple keys instead of
/// nested `HashMap`s, giving single-lookup access and eliminating intermediate
/// allocations.
#[derive(Debug, Clone)]
pub struct EnvironmentData {
    pub client: Arc<FlowrsClient>,

    /// Result of `list_dags()` — sorted alphabetically by `dag_id` on write.
    pub dags: Vec<Dag>,

    /// Result of `get_dag_stats(dag_ids)` — keyed per DAG.
    pub dag_stats: HashMap<DagId, Vec<DagStatistic>>,

    /// Result of `list_dagruns(dag_id)` — keyed by `dag_id`.
    pub dag_runs: HashMap<DagId, Vec<DagRun>>,

    /// Result of `list_task_instances(dag_id, dag_run_id)` — flat composite key.
    pub task_instances: HashMap<(DagId, DagRunId), Vec<TaskInstance>>,

    /// Result of `get_task_logs(dag_id, dag_run_id, task_id, map_index, try)` — flat composite key.
    pub task_logs: HashMap<(DagId, DagRunId, TaskId, i64), Vec<Log>>,

    /// Result of `get_dag_params(dag_id)` — cached param schemas for trigger popup.
    /// `Arc` so the per-sync copies into the panel models are pointer bumps,
    /// not deep clones of the (potentially large) schema JSON.
    pub dag_params: HashMap<DagId, Arc<serde_json::Value>>,
}

impl EnvironmentData {
    pub fn new(client: Arc<FlowrsClient>) -> Self {
        Self {
            client,
            dags: Vec::new(),
            dag_stats: HashMap::new(),
            dag_runs: HashMap::new(),
            task_instances: HashMap::new(),
            task_logs: HashMap::new(),
            dag_params: HashMap::new(),
        }
    }

    // ── Write methods (called by workers after API responses) ────────

    /// Replace the full DAG list (evicts deleted DAGs).
    pub fn replace_dags(&mut self, mut dags: Vec<Dag>) {
        dags.sort_by(|a, b| a.dag_id.cmp(&b.dag_id));
        self.dags = dags;
    }

    /// Replace stats for a single DAG.
    pub fn update_dag_stats(&mut self, dag_id: &DagId, stats: Vec<DagStatistic>) {
        self.dag_stats.insert(dag_id.clone(), stats);
    }

    /// Replace all DAG runs for a DAG (evicts deleted runs).
    pub fn replace_dag_runs(&mut self, dag_id: &DagId, dag_runs: Vec<DagRun>) {
        self.dag_runs.insert(dag_id.clone(), dag_runs);
    }

    /// Replace all task instances for a DAG run (evicts deleted instances).
    pub fn replace_task_instances(
        &mut self,
        dag_id: &DagId,
        dag_run_id: &DagRunId,
        task_instances: Vec<TaskInstance>,
    ) {
        self.task_instances
            .insert((dag_id.clone(), dag_run_id.clone()), task_instances);
    }

    /// Update cached params for a DAG.
    pub fn update_dag_params(&mut self, dag_id: &DagId, params: serde_json::Value) {
        self.dag_params.insert(dag_id.clone(), Arc::new(params));
    }

    /// Replace logs for a specific task instance.
    pub fn replace_task_logs(
        &mut self,
        dag_id: &DagId,
        dag_run_id: &DagRunId,
        task_id: &TaskId,
        map_index: i64,
        logs: Vec<Log>,
    ) {
        self.task_logs.insert(
            (
                dag_id.clone(),
                dag_run_id.clone(),
                task_id.clone(),
                map_index,
            ),
            logs,
        );
    }
}

/// Container for all environment states
#[derive(Debug, Clone)]
pub struct EnvironmentStateContainer {
    pub environments: HashMap<EnvironmentKey, EnvironmentData>,
    pub active_environment: Option<EnvironmentKey>,
}

impl EnvironmentStateContainer {
    pub fn new() -> Self {
        Self {
            environments: HashMap::new(),
            active_environment: None,
        }
    }

    pub fn get_active_environment(&self) -> Option<&EnvironmentData> {
        self.active_environment
            .as_ref()
            .and_then(|key| self.environments.get(key))
    }

    pub fn set_active_environment(&mut self, key: EnvironmentKey) {
        if self.environments.contains_key(&key) {
            self.active_environment = Some(key);
        }
    }

    /// Make `config`'s environment the active one, creating its client the
    /// first time it is selected.
    pub fn activate(&mut self, config: &AirflowConfig) -> anyhow::Result<()> {
        let key = EnvironmentKey::from(config.name.clone());
        if !self.environments.contains_key(&key) {
            let client = FlowrsClient::new(config)
                .map_err(|e| anyhow::anyhow!("Failed to connect to '{key}': {e}"))?;
            self.environments
                .insert(key.clone(), EnvironmentData::new(Arc::new(client)));
        }
        self.active_environment = Some(key);
        Ok(())
    }

    // ── Read methods (called by sync_panel) ────────────────────────

    /// Get all DAGs for the active environment (already sorted).
    pub fn get_active_dags(&self) -> Vec<Dag> {
        self.get_active_environment()
            .map(|env| env.dags.clone())
            .unwrap_or_default()
    }

    /// Get all DAG statistics for the active environment.
    pub fn get_active_dag_stats(&self) -> HashMap<DagId, Vec<DagStatistic>> {
        self.get_active_environment()
            .map(|env| env.dag_stats.clone())
            .unwrap_or_default()
    }

    /// Get all DAG runs for a specific DAG in the active environment.
    pub fn get_active_dag_runs(&self, dag_id: &DagId) -> Vec<DagRun> {
        self.get_active_environment()
            .and_then(|env| env.dag_runs.get(dag_id))
            .cloned()
            .unwrap_or_default()
    }

    /// Get all task instances for a specific DAG run in the active environment.
    pub fn get_active_task_instances(
        &self,
        dag_id: &DagId,
        dag_run_id: &DagRunId,
    ) -> Vec<TaskInstance> {
        self.get_active_environment()
            .and_then(|env| {
                env.task_instances
                    .get(&(dag_id.clone(), dag_run_id.clone()))
            })
            .cloned()
            .unwrap_or_default()
    }

    /// Get logs for a specific task instance in the active environment.
    pub fn get_active_task_logs(
        &self,
        dag_id: &DagId,
        dag_run_id: &DagRunId,
        task_id: &TaskId,
        map_index: i64,
    ) -> Vec<Log> {
        self.get_active_environment()
            .and_then(|env| {
                env.task_logs.get(&(
                    dag_id.clone(),
                    dag_run_id.clone(),
                    task_id.clone(),
                    map_index,
                ))
            })
            .cloned()
            .unwrap_or_default()
    }
}

impl Default for EnvironmentStateContainer {
    fn default() -> Self {
        Self::new()
    }
}
