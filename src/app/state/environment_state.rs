use std::collections::HashMap;
use std::sync::Arc;

use flowrs_config::AirflowConfig;

use crate::airflow::client::FlowrsClient;
use crate::airflow::graph::{sort_task_instances, TaskGraph};
use crate::airflow::model::common::{
    Dag, DagId, DagRun, DagRunId, DagRunState, DagStatistic, EnvironmentKey, Log, TaskId,
    TaskInstance, TaskInstanceState,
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
    fetched_dags: Arc<[Dag]>,
    /// `fetched_dags` with pending patches applied; what panels show.
    pub dags: Arc<[Dag]>,

    /// Result of `get_dag_stats(dag_ids)` — keyed per DAG.
    dag_stats: Arc<HashMap<DagId, Vec<DagStatistic>>>,

    /// Result of `list_dagruns(dag_id)` — keyed by `dag_id`, newest first.
    fetched_dag_runs: HashMap<DagId, Arc<[DagRun]>>,
    /// `fetched_dag_runs` with pending patches applied; what panels show.
    dag_runs: HashMap<DagId, Arc<[DagRun]>>,

    /// Result of `list_tasks(dag_id)`: the order task instances are shown in.
    task_graphs: HashMap<DagId, Arc<TaskGraph>>,

    /// Result of `list_task_instances(dag_id, dag_run_id)` — flat composite
    /// key, in task graph order once the DAG's graph is known.
    fetched_task_instances: HashMap<(DagId, DagRunId), Arc<[TaskInstance]>>,
    /// `fetched_task_instances` with pending patches applied; what panels show.
    task_instances: HashMap<(DagId, DagRunId), Arc<[TaskInstance]>>,

    /// Logs of a task instance, per try — flat composite key.
    task_logs: HashMap<(DagId, DagRunId, TaskId, i64), TaskLogs>,

    /// Result of `get_dag_params(dag_id)` — cached param schemas for trigger popup.
    /// `Arc` so the per-sync copies into the panel models are pointer bumps,
    /// not deep clones of the (potentially large) schema JSON.
    pub dag_params: HashMap<DagId, Arc<serde_json::Value>>,

    /// Changes shown before the server confirmed them, re-applied on top of
    /// every fetch result until a fetch started after they were settled.
    pending: Vec<PendingPatch>,

    /// When the newest stored result of each request was started, so a
    /// slower result of an earlier fetch cannot overwrite it.
    newest_fetch: HashMap<FetchKey, u64>,
}

impl EnvironmentData {
    pub fn new(client: Arc<FlowrsClient>) -> Self {
        Self {
            client,
            fetched_dags: Arc::default(),
            dags: Arc::default(),
            dag_stats: Arc::default(),
            fetched_dag_runs: HashMap::new(),
            dag_runs: HashMap::new(),
            task_graphs: HashMap::new(),
            fetched_task_instances: HashMap::new(),
            task_instances: HashMap::new(),
            task_logs: HashMap::new(),
            dag_params: HashMap::new(),
            pending: Vec::new(),
            newest_fetch: HashMap::new(),
        }
    }

    /// Store a DAG's task graph and put its cached task instances in order.
    fn replace_task_graph(&mut self, dag_id: &DagId, graph: TaskGraph) {
        for ((instances_dag, _), instances) in &mut self.fetched_task_instances {
            if instances_dag == dag_id {
                let mut sorted = instances.to_vec();
                sort_task_instances(&mut sorted, &graph);
                *instances = sorted.into();
            }
        }
        self.task_graphs.insert(dag_id.clone(), Arc::new(graph));
    }

    /// Recompute what panels show: the fetched rows with every pending patch
    /// applied on top.
    fn rebuild_views(&mut self) {
        self.dags = Arc::clone(&self.fetched_dags);
        self.dag_runs.clone_from(&self.fetched_dag_runs);
        self.task_instances.clone_from(&self.fetched_task_instances);
        for pending in self.pending.clone() {
            if !pending.superseded {
                pending.patch.apply_to(self);
            }
        }
    }

    /// Update cached params for a DAG.
    pub fn update_dag_params(&mut self, dag_id: &DagId, params: serde_json::Value) {
        self.dag_params.insert(dag_id.clone(), Arc::new(params));
    }
}

/// One try of a task instance whose log is fetched, and whether its log was
/// complete when the fetch started: a complete log is not fetched again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogTry {
    pub try_number: u32,
    pub complete: bool,
}

/// The fetched logs of one task instance, in try order.
#[derive(Clone, Debug, Default)]
struct TaskLogs {
    tries: Vec<LogTry>,
    /// The log of each entry in `tries`; what the logs panel shows.
    logs: Arc<[Log]>,
    /// When the user last opened these logs: a fetch started before then
    /// cannot mark a try complete, so the opening still fetches every try.
    opened: u64,
}

impl TaskLogs {
    fn has_complete(&self, try_number: u32) -> bool {
        self.tries
            .iter()
            .any(|stored| stored.try_number == try_number && stored.complete)
    }

    /// Replace the logs of the fetched tries, keeping the others. A fetch
    /// started before the logs were last opened leaves its tries incomplete.
    fn merge(&self, started: u64, mut fetched: Vec<(LogTry, Log)>) -> Self {
        if started <= self.opened {
            for (log_try, _) in &mut fetched {
                log_try.complete = false;
            }
        }
        let mut merged: Vec<(LogTry, Log)> = self
            .tries
            .iter()
            .copied()
            .zip(self.logs.iter().cloned())
            .filter(|(stored, _)| {
                !fetched
                    .iter()
                    .any(|(log_try, _)| log_try.try_number == stored.try_number)
            })
            .collect();
        merged.extend(fetched);
        merged.sort_by_key(|(log_try, _)| log_try.try_number);
        let (tries, logs): (Vec<LogTry>, Vec<Log>) = merged.into_iter().unzip();
        Self {
            tries,
            logs: logs.into(),
            opened: self.opened,
        }
    }
}

/// Identifies a fetch: the environment it was started for, and when it was
/// started, so its result and pending patches can be ordered against each other.
#[derive(Clone, Debug)]
pub struct FetchTicket {
    environment: String,
    started: u64,
}

impl FetchTicket {
    /// The environment the fetch was started for.
    pub fn environment(&self) -> &str {
        &self.environment
    }
}

/// A fetch result, as handed to [`EnvironmentStateContainer::apply`].
#[derive(Debug)]
pub enum Fetched {
    Dags(Vec<Dag>),
    DagStats(Vec<(DagId, Vec<DagStatistic>)>),
    DagRuns {
        dag_id: DagId,
        dag_runs: Vec<DagRun>,
    },
    TaskInstances {
        dag_id: DagId,
        dag_run_id: DagRunId,
        task_instances: Vec<TaskInstance>,
    },
    TaskGraph {
        dag_id: DagId,
        graph: TaskGraph,
    },
    TaskLogs {
        dag_id: DagId,
        dag_run_id: DagRunId,
        task_id: TaskId,
        map_index: i64,
        logs: Vec<(LogTry, Log)>,
    },
}

/// The request a fetch result answers; results of the same request replace
/// each other.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum FetchKey {
    Dags,
    DagRuns(DagId),
    TaskInstances(DagId, DagRunId),
    TaskGraph(DagId),
    TaskLogs(DagId, DagRunId, TaskId, i64),
}

impl Fetched {
    /// The request this result answers. DAG statistics have none: each
    /// result adds to the statistics of the DAGs it covers.
    fn key(&self) -> Option<FetchKey> {
        Some(match self {
            Fetched::Dags(_) => FetchKey::Dags,
            Fetched::DagStats(_) => return None,
            Fetched::DagRuns { dag_id, .. } => FetchKey::DagRuns(dag_id.clone()),
            Fetched::TaskInstances {
                dag_id, dag_run_id, ..
            } => FetchKey::TaskInstances(dag_id.clone(), dag_run_id.clone()),
            Fetched::TaskGraph { dag_id, .. } => FetchKey::TaskGraph(dag_id.clone()),
            Fetched::TaskLogs {
                dag_id,
                dag_run_id,
                task_id,
                map_index,
                ..
            } => FetchKey::TaskLogs(
                dag_id.clone(),
                dag_run_id.clone(),
                task_id.clone(),
                *map_index,
            ),
        })
    }
}

/// Identifies one patched change, so the server's answer to its request
/// settles exactly that change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatchId(u64);

#[derive(Clone, Debug)]
struct PendingPatch {
    id: PatchId,
    patch: Patch,
    /// The last fetch started when the server confirmed the change; fetches
    /// started later already include it.
    settled_at: Option<u64>,
    /// A newer change to the same row was confirmed and fetched while this
    /// one was in flight; it shows again only if the server confirms it.
    superseded: bool,
}

/// A change the user made that is shown before the server confirms it.
#[derive(Clone, Debug, PartialEq)]
pub enum Patch {
    DagPaused {
        dag_id: DagId,
        is_paused: bool,
    },
    DagRunState {
        dag_id: DagId,
        dag_run_id: DagRunId,
        state: DagRunState,
    },
    TaskInstanceState {
        dag_id: DagId,
        dag_run_id: DagRunId,
        task_id: TaskId,
        /// `-1` for unmapped tasks, as in the Airflow API.
        map_index: i64,
        state: TaskInstanceState,
    },
}

impl Patch {
    /// Whether `fetched` returns the rows this patch changes, so a newer
    /// fetch of it can replace the patch.
    fn is_covered_by(&self, fetched: &Fetched) -> bool {
        match (self, fetched) {
            (Patch::DagPaused { .. }, Fetched::Dags(_)) => true,
            (
                Patch::DagRunState { dag_id, .. },
                Fetched::DagRuns {
                    dag_id: fetched, ..
                },
            ) => dag_id == fetched,
            (
                Patch::TaskInstanceState {
                    dag_id, dag_run_id, ..
                },
                Fetched::TaskInstances {
                    dag_id: fetched_dag,
                    dag_run_id: fetched_run,
                    ..
                },
            ) => dag_id == fetched_dag && dag_run_id == fetched_run,
            _ => false,
        }
    }

    /// Whether both patches change the same field of the same row.
    fn changes_same_row(&self, other: &Patch) -> bool {
        match (self, other) {
            (Patch::DagPaused { dag_id: a, .. }, Patch::DagPaused { dag_id: b, .. }) => a == b,
            (
                Patch::DagRunState {
                    dag_id: a_dag,
                    dag_run_id: a_run,
                    ..
                },
                Patch::DagRunState {
                    dag_id: b_dag,
                    dag_run_id: b_run,
                    ..
                },
            ) => a_dag == b_dag && a_run == b_run,
            (
                Patch::TaskInstanceState {
                    dag_id: a_dag,
                    dag_run_id: a_run,
                    task_id: a_task,
                    map_index: a_index,
                    ..
                },
                Patch::TaskInstanceState {
                    dag_id: b_dag,
                    dag_run_id: b_run,
                    task_id: b_task,
                    map_index: b_index,
                    ..
                },
            ) => a_dag == b_dag && a_run == b_run && a_task == b_task && a_index == b_index,
            _ => false,
        }
    }

    fn apply_to(&self, env: &mut EnvironmentData) {
        match self {
            Patch::DagPaused { dag_id, is_paused } => {
                env.dags = patched(
                    &env.dags,
                    |dag| dag.dag_id == *dag_id,
                    |dag| {
                        dag.is_paused = *is_paused;
                    },
                );
            }
            Patch::DagRunState {
                dag_id,
                dag_run_id,
                state,
            } => {
                if let Some(runs) = env.dag_runs.get_mut(dag_id) {
                    *runs = patched(
                        runs,
                        |run| run.dag_run_id == *dag_run_id,
                        |run| {
                            run.state = state.clone();
                        },
                    );
                }
            }
            Patch::TaskInstanceState {
                dag_id,
                dag_run_id,
                task_id,
                map_index,
                state,
            } => {
                let key = (dag_id.clone(), dag_run_id.clone());
                if let Some(instances) = env.task_instances.get_mut(&key) {
                    *instances = patched(
                        instances,
                        |ti| ti.task_id == *task_id && ti.map_index == *map_index,
                        |ti| {
                            ti.state = Some(state.clone());
                        },
                    );
                }
            }
        }
    }
}

/// A copy of `rows` with `change` applied to the rows that match.
fn patched<T: Clone>(
    rows: &[T],
    matches: impl Fn(&T) -> bool,
    change: impl Fn(&mut T),
) -> Arc<[T]> {
    rows.iter()
        .cloned()
        .map(|mut row| {
            if matches(&row) {
                change(&mut row);
            }
            row
        })
        .collect()
}

/// Container for all environment states
#[derive(Debug, Clone)]
pub struct EnvironmentStateContainer {
    pub environments: HashMap<EnvironmentKey, EnvironmentData>,
    pub active_environment: Option<EnvironmentKey>,
    next_ticket: u64,
    next_patch: u64,
}

impl EnvironmentStateContainer {
    pub fn new() -> Self {
        Self {
            environments: HashMap::new(),
            active_environment: None,
            next_ticket: 0,
            next_patch: 0,
        }
    }

    /// Call before starting a fetch for `environment`; pass the ticket to
    /// `apply` with its result.
    pub fn begin_fetch(&mut self, environment: &str) -> FetchTicket {
        self.next_ticket += 1;
        FetchTicket {
            environment: environment.to_string(),
            started: self.next_ticket,
        }
    }

    /// Store a fetch result in the environment that requested it. Returns
    /// whether that environment is the active one, i.e. whether the visible
    /// panels should be refreshed.
    pub fn apply(&mut self, ticket: &FetchTicket, fetched: Fetched) -> bool {
        let environment = ticket.environment();
        let Some(env) = self.environments.get_mut(environment) else {
            return false;
        };
        // A result older than the one already stored for the same request
        // would bring back rows that have since changed.
        if let Some(key) = fetched.key() {
            let newest = env.newest_fetch.entry(key).or_default();
            if ticket.started < *newest {
                return false;
            }
            *newest = ticket.started;
        }
        // A settled patch gives way to a fetch started after the server
        // confirmed it, but only one that returns the rows it changes.
        let gives_way = |pending: &PendingPatch| {
            pending.patch.is_covered_by(&fetched)
                && pending
                    .settled_at
                    .is_some_and(|settled| ticket.started > settled)
        };
        let retired: Vec<(PatchId, Patch)> = env
            .pending
            .iter()
            .filter(|pending| gives_way(pending))
            .map(|pending| (pending.id, pending.patch.clone()))
            .collect();
        env.pending.retain(|pending| !gives_way(pending));
        // An older change to the same row that is still in flight stops
        // showing: the newer one was most likely applied after it. It is
        // kept, as the server may yet confirm it after this fetch started.
        for pending in &mut env.pending {
            if pending.settled_at.is_none()
                && retired
                    .iter()
                    .any(|(id, newer)| pending.id.0 < id.0 && pending.patch.changes_same_row(newer))
            {
                pending.superseded = true;
            }
        }
        // Store the fetched rows in display order; `rebuild_views` derives
        // what panels show from them.
        match fetched {
            Fetched::Dags(mut dags) => {
                dags.sort_by(|a, b| a.dag_id.cmp(&b.dag_id));
                env.fetched_dags = dags.into();
            }
            Fetched::DagStats(stats) => Arc::make_mut(&mut env.dag_stats).extend(stats),
            Fetched::DagRuns {
                dag_id,
                mut dag_runs,
            } => {
                // Newest first; a run without a logical date is placed by its
                // start date.
                dag_runs.sort_by(|a, b| {
                    b.logical_date
                        .or(b.start_date)
                        .cmp(&a.logical_date.or(a.start_date))
                });
                env.fetched_dag_runs.insert(dag_id, dag_runs.into());
            }
            Fetched::TaskInstances {
                dag_id,
                dag_run_id,
                mut task_instances,
            } => {
                if let Some(graph) = env.task_graphs.get(&dag_id) {
                    sort_task_instances(&mut task_instances, graph);
                }
                env.fetched_task_instances
                    .insert((dag_id, dag_run_id), task_instances.into());
            }
            Fetched::TaskGraph { dag_id, graph } => env.replace_task_graph(&dag_id, graph),
            Fetched::TaskLogs {
                dag_id,
                dag_run_id,
                task_id,
                map_index,
                logs,
            } => {
                let key = (dag_id, dag_run_id, task_id, map_index);
                let merged = env
                    .task_logs
                    .get(&key)
                    .cloned()
                    .unwrap_or_default()
                    .merge(ticket.started, logs);
                env.task_logs.insert(key, merged);
            }
        }
        env.rebuild_views();
        self.active_environment.as_deref() == Some(environment)
    }

    /// Show a change in `environment` before the server confirms it.
    pub fn patch(&mut self, environment: &str, patch: Patch) -> PatchId {
        self.next_patch += 1;
        let id = PatchId(self.next_patch);
        if let Some(env) = self.environments.get_mut(environment) {
            patch.apply_to(env);
            env.pending.push(PendingPatch {
                id,
                patch,
                settled_at: None,
                superseded: false,
            });
        }
        id
    }

    /// Record the server's answer to a patched change. Once it succeeded,
    /// fetches started from now on carry the change themselves.
    /// If it failed, the change is undone.
    pub fn settle(&mut self, environment: &str, id: PatchId, succeeded: bool) {
        let now = self.next_ticket;
        let Some(env) = self.environments.get_mut(environment) else {
            return;
        };
        if succeeded {
            if let Some(pending) = env.pending.iter_mut().find(|p| p.id == id) {
                pending.settled_at = Some(now);
                if pending.superseded {
                    // Confirmed after a newer change to its row: the server
                    // may hold this one, until a later fetch says otherwise.
                    pending.superseded = false;
                    env.rebuild_views();
                }
            }
        } else {
            env.pending.retain(|p| p.id != id);
            env.rebuild_views();
        }
    }

    /// The active environment's DAGs, by `dag_id`.
    pub fn dags(&self) -> Arc<[Dag]> {
        self.get_active_environment()
            .map(|env| Arc::clone(&env.dags))
            .unwrap_or_default()
    }

    /// The active environment's DAG statistics, per DAG.
    pub fn dag_stats(&self) -> Arc<HashMap<DagId, Vec<DagStatistic>>> {
        self.get_active_environment()
            .map(|env| Arc::clone(&env.dag_stats))
            .unwrap_or_default()
    }

    /// The active environment's runs of `dag_id`, newest first.
    pub fn dag_runs(&self, dag_id: &DagId) -> Arc<[DagRun]> {
        self.get_active_environment()
            .and_then(|env| env.dag_runs.get(dag_id))
            .cloned()
            .unwrap_or_default()
    }

    /// The active environment's task instances of one DAG run, in task graph
    /// order once the DAG's graph is known.
    pub fn task_instances(&self, dag_id: &DagId, dag_run_id: &DagRunId) -> Arc<[TaskInstance]> {
        self.get_active_environment()
            .and_then(|env| {
                env.task_instances
                    .get(&(dag_id.clone(), dag_run_id.clone()))
            })
            .cloned()
            .unwrap_or_default()
    }

    /// The active environment's task graph of `dag_id`, once fetched.
    pub fn task_graph(&self, dag_id: &DagId) -> Option<Arc<TaskGraph>> {
        self.get_active_environment()
            .and_then(|env| env.task_graphs.get(dag_id))
            .cloned()
    }

    /// The active environment's logs of a task instance, one per try.
    pub fn task_logs(
        &self,
        dag_id: &DagId,
        dag_run_id: &DagRunId,
        task_id: &TaskId,
        map_index: i64,
    ) -> Arc<[Log]> {
        self.get_active_environment()
            .and_then(|env| {
                env.task_logs.get(&(
                    dag_id.clone(),
                    dag_run_id.clone(),
                    task_id.clone(),
                    map_index,
                ))
            })
            .map(|logs| Arc::clone(&logs.logs))
            .unwrap_or_default()
    }

    /// The user opened the logs of a task instance in the active environment:
    /// fetch every try again, even those whose log was complete. Airflow can
    /// answer a log request with a diagnostic (say, its log server was down)
    /// that would otherwise be kept as the complete log. The cached logs stay
    /// on screen until the new ones arrive. A fetch already in flight does not
    /// count: it may have started before the log server recovered.
    pub fn open_logs(
        &mut self,
        dag_id: &DagId,
        dag_run_id: &DagRunId,
        task_id: &TaskId,
        map_index: i64,
    ) {
        let opened = self.next_ticket;
        let Some(env) = self
            .active_environment
            .as_ref()
            .and_then(|key| self.environments.get_mut(key))
        else {
            return;
        };
        let logs = env
            .task_logs
            .entry((
                dag_id.clone(),
                dag_run_id.clone(),
                task_id.clone(),
                map_index,
            ))
            .or_default();
        logs.opened = opened;
        for log_try in &mut logs.tries {
            log_try.complete = false;
        }
    }

    /// The tries, up to `latest_try`, of a task instance in `environment`
    /// whose logs still need fetching: every try but those whose log was
    /// complete when it was fetched. A try's log is complete once a later try
    /// exists, or once the task instance has finished.
    pub fn log_tries_to_fetch(
        &self,
        environment: &str,
        dag_id: &DagId,
        dag_run_id: &DagRunId,
        task_id: &TaskId,
        map_index: i64,
        latest_try: u32,
    ) -> Vec<LogTry> {
        let env = self.environments.get(environment);
        let stored = env.and_then(|env| {
            env.task_logs.get(&(
                dag_id.clone(),
                dag_run_id.clone(),
                task_id.clone(),
                map_index,
            ))
        });
        // The server's view, not one with the user's pending changes on top.
        let finished = env
            .and_then(|env| {
                env.fetched_task_instances
                    .get(&(dag_id.clone(), dag_run_id.clone()))
            })
            .and_then(|instances| {
                instances.iter().find(|instance| {
                    instance.task_id == *task_id && instance.map_index == map_index
                })
            })
            .and_then(|instance| instance.state.as_ref())
            .is_some_and(TaskInstanceState::is_finished);
        (1..=latest_try)
            .filter(|&try_number| !stored.is_some_and(|logs| logs.has_complete(try_number)))
            .map(|try_number| LogTry {
                try_number,
                complete: try_number < latest_try || finished,
            })
            .collect()
    }

    /// The ids of the DAGs cached for `environment`.
    pub fn dag_ids(&self, environment: &str) -> Vec<DagId> {
        self.environments
            .get(environment)
            .map(|env| env.dags.iter().map(|dag| dag.dag_id.clone()).collect())
            .unwrap_or_default()
    }

    /// The DAG `dag_id` as cached for `environment`.
    pub fn dag(&self, environment: &str, dag_id: &DagId) -> Option<Dag> {
        let env = self.environments.get(environment)?;
        env.dags.iter().find(|dag| dag.dag_id == *dag_id).cloned()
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
}

impl Default for EnvironmentStateContainer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use flowrs_config::FlowrsConfig;
    use time::macros::datetime;
    use time::OffsetDateTime;

    use super::*;
    use crate::airflow::graph::TaskGraph;
    use crate::airflow::model::common::Task;

    /// A cache with `prod` (active) and `dev`.
    fn cache() -> EnvironmentStateContainer {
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
            cache.activate(server).unwrap();
        }
        cache
    }

    fn run(dag_run_id: &str, logical_date: OffsetDateTime) -> DagRun {
        DagRun {
            dag_id: "a".into(),
            dag_run_id: dag_run_id.into(),
            logical_date: Some(logical_date),
            ..Default::default()
        }
    }

    fn run_ids(cache: &EnvironmentStateContainer) -> Vec<String> {
        cache
            .dag_runs(&"a".into())
            .iter()
            .map(|r| r.dag_run_id.to_string())
            .collect()
    }

    #[test]
    fn fetched_dag_runs_are_listed_newest_first() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("prod");

        cache.apply(
            &ticket,
            Fetched::DagRuns {
                dag_id: "a".into(),
                dag_runs: vec![
                    run("monday", datetime!(2026-10-05 00:00 UTC)),
                    run("tuesday", datetime!(2026-10-06 00:00 UTC)),
                ],
            },
        );

        assert_eq!(run_ids(&cache), ["tuesday", "monday"]);
    }

    #[test]
    fn a_result_for_an_inactive_environment_does_not_reach_the_active_one() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("dev");

        let visible = cache.apply(
            &ticket,
            Fetched::DagRuns {
                dag_id: "a".into(),
                dag_runs: vec![run("from_dev", datetime!(2026-10-05 00:00 UTC))],
            },
        );

        assert!(!visible);
        assert_eq!(run_ids(&cache), Vec::<String>::new());
        cache.active_environment = Some("dev".into());
        assert_eq!(run_ids(&cache), ["from_dev"]);
    }

    fn fetch_runs(cache: &mut EnvironmentStateContainer, ticket: &FetchTicket, runs: Vec<DagRun>) {
        cache.apply(
            ticket,
            Fetched::DagRuns {
                dag_id: "a".into(),
                dag_runs: runs,
            },
        );
    }

    fn mark_monday_failed() -> Patch {
        Patch::DagRunState {
            dag_id: "a".into(),
            dag_run_id: "monday".into(),
            state: DagRunState::Failed,
        }
    }

    fn monday_state(cache: &EnvironmentStateContainer) -> DagRunState {
        cache.dag_runs(&"a".into())[0].state.clone()
    }

    #[test]
    fn a_marked_dag_run_shows_its_new_state_at_once() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &ticket,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );

        cache.patch("prod", mark_monday_failed());

        assert_eq!(monday_state(&cache), DagRunState::Failed);
    }

    #[test]
    fn a_refresh_already_in_flight_keeps_the_mark() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let in_flight = cache.begin_fetch("prod");

        cache.patch("prod", mark_monday_failed());
        fetch_runs(
            &mut cache,
            &in_flight,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );

        assert_eq!(monday_state(&cache), DagRunState::Failed);
    }

    #[test]
    fn a_refresh_started_after_the_mark_succeeded_shows_the_server_state() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let marked = cache.patch("prod", mark_monday_failed());
        let before_settling = cache.begin_fetch("prod");

        cache.settle("prod", marked, true);
        let after_settling = cache.begin_fetch("prod");
        let mut succeeded = run("monday", datetime!(2026-10-05 00:00 UTC));
        succeeded.state = DagRunState::Success;
        fetch_runs(
            &mut cache,
            &before_settling,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        assert_eq!(monday_state(&cache), DagRunState::Failed);
        fetch_runs(&mut cache, &after_settling, vec![succeeded]);

        assert_eq!(monday_state(&cache), DagRunState::Success);
    }

    #[test]
    fn a_mark_the_server_rejected_is_undone() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        let mut running = run("monday", datetime!(2026-10-05 00:00 UTC));
        running.state = DagRunState::Running;
        fetch_runs(&mut cache, &first, vec![running]);
        let marked = cache.patch("prod", mark_monday_failed());

        cache.settle("prod", marked, false);

        assert_eq!(monday_state(&cache), DagRunState::Running);
    }

    #[test]
    fn a_paused_dag_shows_as_paused_at_once_and_after_a_stale_refresh() {
        let mut cache = cache();
        let dag = Dag {
            dag_id: "a".into(),
            ..Default::default()
        };
        let first = cache.begin_fetch("prod");
        cache.apply(&first, Fetched::Dags(vec![dag.clone()]));
        let in_flight = cache.begin_fetch("prod");

        cache.patch(
            "prod",
            Patch::DagPaused {
                dag_id: "a".into(),
                is_paused: true,
            },
        );
        assert!(cache.dags()[0].is_paused);
        cache.apply(&in_flight, Fetched::Dags(vec![dag]));

        assert!(cache.dags()[0].is_paused);
    }

    fn task_instance(task_id: &str) -> TaskInstance {
        TaskInstance {
            dag_id: "a".into(),
            dag_run_id: "monday".into(),
            task_id: task_id.into(),
            map_index: -1,
            ..Default::default()
        }
    }

    #[test]
    fn a_marked_task_instance_shows_its_new_state_at_once() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("prod");
        cache.apply(
            &ticket,
            Fetched::TaskInstances {
                dag_id: "a".into(),
                dag_run_id: "monday".into(),
                task_instances: vec![task_instance("extract")],
            },
        );

        cache.patch(
            "prod",
            Patch::TaskInstanceState {
                dag_id: "a".into(),
                dag_run_id: "monday".into(),
                task_id: "extract".into(),
                map_index: -1,
                state: TaskInstanceState::Failed,
            },
        );

        let instances = cache.task_instances(&"a".into(), &"monday".into());
        assert_eq!(instances[0].state, Some(TaskInstanceState::Failed));
    }

    #[test]
    fn task_instances_follow_the_task_graph_even_when_it_arrives_later() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("prod");
        cache.apply(
            &ticket,
            Fetched::TaskInstances {
                dag_id: "a".into(),
                dag_run_id: "monday".into(),
                task_instances: vec![task_instance("load"), task_instance("extract")],
            },
        );

        let tasks = [
            Task {
                task_id: "extract".to_string(),
                downstream_task_ids: vec!["load".to_string()],
            },
            Task {
                task_id: "load".to_string(),
                downstream_task_ids: vec![],
            },
        ];
        let graph_ticket = cache.begin_fetch("prod");
        cache.apply(
            &graph_ticket,
            Fetched::TaskGraph {
                dag_id: "a".into(),
                graph: TaskGraph::from_tasks(&tasks),
            },
        );

        let order: Vec<String> = cache
            .task_instances(&"a".into(), &"monday".into())
            .iter()
            .map(|ti| ti.task_id.to_string())
            .collect();
        assert_eq!(order, ["extract", "load"]);
    }

    #[test]
    fn a_dag_run_without_a_logical_date_is_placed_by_its_start_date() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("prod");
        let manual = DagRun {
            dag_id: "a".into(),
            dag_run_id: "manual".into(),
            start_date: Some(datetime!(2026-10-06 00:00 UTC)),
            ..Default::default()
        };

        fetch_runs(
            &mut cache,
            &ticket,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC)), manual],
        );

        assert_eq!(run_ids(&cache), ["manual", "monday"]);
    }

    #[test]
    fn a_patch_lands_in_the_environment_it_was_made_for() {
        let mut cache = cache();
        for environment in ["prod", "dev"] {
            let ticket = cache.begin_fetch(environment);
            fetch_runs(
                &mut cache,
                &ticket,
                vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
            );
        }

        cache.patch("dev", mark_monday_failed());

        assert_eq!(monday_state(&cache), DagRunState::Unknown);
        cache.active_environment = Some("dev".into());
        assert_eq!(monday_state(&cache), DagRunState::Failed);
    }

    #[test]
    fn a_settled_mark_survives_a_fetch_that_does_not_return_its_rows() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let marked = cache.patch("prod", mark_monday_failed());
        cache.settle("prod", marked, true);

        let later = cache.begin_fetch("prod");
        cache.apply(
            &later,
            Fetched::TaskInstances {
                dag_id: "a".into(),
                dag_run_id: "monday".into(),
                task_instances: vec![],
            },
        );

        assert_eq!(monday_state(&cache), DagRunState::Failed);
    }

    #[test]
    fn settling_a_change_leaves_the_same_change_in_another_environment_alone() {
        let mut cache = cache();
        let mut marked = None;
        for environment in ["prod", "dev"] {
            let ticket = cache.begin_fetch(environment);
            fetch_runs(
                &mut cache,
                &ticket,
                vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
            );
            let id = cache.patch(environment, mark_monday_failed());
            if environment == "prod" {
                marked = Some(id);
            }
        }

        cache.settle("prod", marked.unwrap(), false);

        cache.active_environment = Some("dev".into());
        assert_eq!(monday_state(&cache), DagRunState::Failed);
    }

    #[test]
    fn each_mark_is_settled_by_its_own_request() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let mark_success = Patch::DagRunState {
            dag_id: "a".into(),
            dag_run_id: "monday".into(),
            state: DagRunState::Success,
        };

        let first_failed = cache.patch("prod", mark_monday_failed());
        let success = cache.patch("prod", mark_success);
        let second_failed = cache.patch("prod", mark_monday_failed());
        cache.settle("prod", second_failed, true);
        cache.settle("prod", success, true);
        cache.settle("prod", first_failed, false);

        // The last mark the server accepted was Failed.
        assert_eq!(monday_state(&cache), DagRunState::Failed);
    }

    #[test]
    fn an_older_mark_gives_way_once_a_newer_one_is_confirmed() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let mark_success = Patch::DagRunState {
            dag_id: "a".into(),
            dag_run_id: "monday".into(),
            state: DagRunState::Success,
        };
        let _failed = cache.patch("prod", mark_monday_failed());
        let success = cache.patch("prod", mark_success);

        cache.settle("prod", success, true);
        let after_settling = cache.begin_fetch("prod");
        let mut succeeded = run("monday", datetime!(2026-10-05 00:00 UTC));
        succeeded.state = DagRunState::Success;
        fetch_runs(&mut cache, &after_settling, vec![succeeded]);

        assert_eq!(monday_state(&cache), DagRunState::Success);
    }

    #[test]
    fn a_fetch_that_started_earlier_does_not_overwrite_a_newer_one() {
        let mut cache = cache();
        let older = cache.begin_fetch("prod");
        let newer = cache.begin_fetch("prod");

        fetch_runs(
            &mut cache,
            &newer,
            vec![
                run("monday", datetime!(2026-10-05 00:00 UTC)),
                run("tuesday", datetime!(2026-10-06 00:00 UTC)),
            ],
        );
        fetch_runs(
            &mut cache,
            &older,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );

        assert_eq!(run_ids(&cache), ["tuesday", "monday"]);
    }

    #[test]
    fn an_older_fetch_of_other_rows_is_still_stored() {
        let mut cache = cache();
        let older = cache.begin_fetch("prod");
        let newer = cache.begin_fetch("prod");

        fetch_runs(
            &mut cache,
            &newer,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        cache.apply(
            &older,
            Fetched::DagRuns {
                dag_id: "b".into(),
                dag_runs: vec![DagRun {
                    dag_id: "b".into(),
                    dag_run_id: "run_b".into(),
                    ..Default::default()
                }],
            },
        );

        assert_eq!(cache.dag_runs(&"b".into()).len(), 1);
    }

    #[test]
    fn an_older_mark_confirmed_after_a_fetch_started_still_shows() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let mark_success = Patch::DagRunState {
            dag_id: "a".into(),
            dag_run_id: "monday".into(),
            state: DagRunState::Success,
        };
        let failed = cache.patch("prod", mark_monday_failed());
        let success = cache.patch("prod", mark_success);
        cache.settle("prod", success, true);
        let snapshot = cache.begin_fetch("prod");

        // The server applied Failed last, after the snapshot was read.
        cache.settle("prod", failed, true);
        let mut succeeded = run("monday", datetime!(2026-10-05 00:00 UTC));
        succeeded.state = DagRunState::Success;
        fetch_runs(&mut cache, &snapshot, vec![succeeded]);

        assert_eq!(monday_state(&cache), DagRunState::Failed);
    }

    #[test]
    fn an_older_mark_confirmed_after_it_gave_way_shows_again() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let mark_success = Patch::DagRunState {
            dag_id: "a".into(),
            dag_run_id: "monday".into(),
            state: DagRunState::Success,
        };
        let failed = cache.patch("prod", mark_monday_failed());
        let success = cache.patch("prod", mark_success);
        cache.settle("prod", success, true);
        let snapshot = cache.begin_fetch("prod");
        let mut succeeded = run("monday", datetime!(2026-10-05 00:00 UTC));
        succeeded.state = DagRunState::Success;
        fetch_runs(&mut cache, &snapshot, vec![succeeded]);
        assert_eq!(monday_state(&cache), DagRunState::Success);

        // Its confirmation arrives late: the server may have applied it last.
        cache.settle("prod", failed, true);

        assert_eq!(monday_state(&cache), DagRunState::Failed);
    }

    fn extract_logs(cache: &EnvironmentStateContainer) -> Vec<String> {
        cache
            .task_logs(&"a".into(), &"monday".into(), &"extract".into(), -1)
            .iter()
            .map(|log| log.content.clone())
            .collect()
    }

    fn tries_to_fetch(cache: &EnvironmentStateContainer, latest_try: u32) -> Vec<LogTry> {
        cache.log_tries_to_fetch(
            "prod",
            &"a".into(),
            &"monday".into(),
            &"extract".into(),
            -1,
            latest_try,
        )
    }

    fn fetch_logs(cache: &mut EnvironmentStateContainer, logs: Vec<(LogTry, &str)>) {
        let ticket = cache.begin_fetch("prod");
        cache.apply(
            &ticket,
            Fetched::TaskLogs {
                dag_id: "a".into(),
                dag_run_id: "monday".into(),
                task_id: "extract".into(),
                map_index: -1,
                logs: logs
                    .into_iter()
                    .map(|(log_try, content)| {
                        (
                            log_try,
                            Log {
                                continuation_token: None,
                                content: content.to_string(),
                            },
                        )
                    })
                    .collect(),
            },
        );
    }

    fn extract_is(cache: &mut EnvironmentStateContainer, state: TaskInstanceState) {
        let ticket = cache.begin_fetch("prod");
        cache.apply(
            &ticket,
            Fetched::TaskInstances {
                dag_id: "a".into(),
                dag_run_id: "monday".into(),
                task_instances: vec![TaskInstance {
                    state: Some(state),
                    ..task_instance("extract")
                }],
            },
        );
    }

    const fn complete(try_number: u32) -> LogTry {
        LogTry {
            try_number,
            complete: true,
        }
    }

    const fn growing(try_number: u32) -> LogTry {
        LogTry {
            try_number,
            complete: false,
        }
    }

    #[test]
    fn a_try_with_a_newer_try_after_it_is_fetched_once() {
        let mut cache = cache();
        assert_eq!(tries_to_fetch(&cache, 2), [complete(1), growing(2)]);

        fetch_logs(
            &mut cache,
            vec![(complete(1), "first"), (growing(2), "second")],
        );

        assert_eq!(tries_to_fetch(&cache, 2), [growing(2)]);
    }

    #[test]
    fn the_last_try_of_a_finished_task_is_fetched_once() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::Success);
        assert_eq!(tries_to_fetch(&cache, 1), [complete(1)]);

        fetch_logs(&mut cache, vec![(complete(1), "done")]);

        assert_eq!(tries_to_fetch(&cache, 1), []);
    }

    #[test]
    fn the_last_try_of_a_running_task_is_fetched_every_time() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::Running);

        fetch_logs(&mut cache, vec![(growing(1), "started")]);

        assert_eq!(tries_to_fetch(&cache, 1), [growing(1)]);
    }

    #[test]
    fn a_task_waiting_to_retry_has_not_finished_its_tries() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::UpForRetry);

        assert_eq!(tries_to_fetch(&cache, 1), [growing(1)]);
    }

    #[test]
    fn refetched_tries_replace_their_log_and_keep_the_others() {
        let mut cache = cache();
        fetch_logs(
            &mut cache,
            vec![(complete(1), "first"), (growing(2), "sec")],
        );

        fetch_logs(&mut cache, vec![(growing(2), "second")]);

        assert_eq!(extract_logs(&cache), ["first", "second"]);
    }

    #[test]
    fn opening_the_logs_again_fetches_complete_tries_again() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::Success);
        fetch_logs(
            &mut cache,
            vec![(complete(1), "*** Could not read served logs")],
        );

        cache.open_logs(&"a".into(), &"monday".into(), &"extract".into(), -1);

        assert_eq!(tries_to_fetch(&cache, 1), [complete(1)]);
        assert_eq!(extract_logs(&cache), ["*** Could not read served logs"]);
    }

    #[test]
    fn a_fetch_started_before_the_logs_were_opened_does_not_complete_a_try() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::Success);
        let in_flight = cache.begin_fetch("prod");

        cache.open_logs(&"a".into(), &"monday".into(), &"extract".into(), -1);
        cache.apply(
            &in_flight,
            Fetched::TaskLogs {
                dag_id: "a".into(),
                dag_run_id: "monday".into(),
                task_id: "extract".into(),
                map_index: -1,
                logs: vec![(
                    complete(1),
                    Log {
                        continuation_token: None,
                        content: "*** Could not read served logs".to_string(),
                    },
                )],
            },
        );

        assert_eq!(tries_to_fetch(&cache, 1), [complete(1)]);
        assert_eq!(extract_logs(&cache), ["*** Could not read served logs"]);
    }
}
