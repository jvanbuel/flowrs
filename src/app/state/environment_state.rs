use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

use flowrs_config::AirflowConfig;

use super::pending::{Patch, PatchId, PendingPatches};
use super::task_logs::{LogTry, TaskLogs};
use crate::airflow::client::FlowrsClient;
use crate::airflow::graph::{sort_task_instances, TaskGraph};
use crate::airflow::model::common::{
    Dag, DagId, DagRun, DagRunKey, DagRunList, DagRunState, DagStatistic, EnvironmentKey, Log,
    TaskInstance, TaskInstanceKey, TaskInstanceState,
};

/// Flat, request-keyed cache for a single Airflow environment.
///
/// Each collection is keyed by what the API request that produced it asked
/// for.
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
    /// What the server was asked for to get `fetched_dag_runs`.
    run_queries: HashMap<DagId, RunQuery>,

    /// Result of `list_tasks(dag_id)`: the order task instances are shown in.
    task_graphs: HashMap<DagId, Arc<TaskGraph>>,

    /// Result of `list_task_instances(dag_id, dag_run_id)`, in task graph
    /// order once the DAG's graph is known.
    fetched_task_instances: HashMap<DagRunKey, Arc<[TaskInstance]>>,
    /// `fetched_task_instances` with pending patches applied; what panels show.
    task_instances: HashMap<DagRunKey, Arc<[TaskInstance]>>,

    /// Logs of a task instance, per try.
    task_logs: HashMap<TaskInstanceKey, TaskLogs>,

    /// Result of `get_dag_params(dag_id)` — cached param schemas for trigger popup.
    /// `Arc` so the per-sync copies into the panel models are pointer bumps,
    /// not deep clones of the (potentially large) schema JSON.
    pub dag_params: HashMap<DagId, Arc<serde_json::Value>>,

    /// Changes shown before the server confirmed them, re-applied on top of
    /// every fetch result until a fetch started after they were settled.
    pub(super) pending: PendingPatches,
    /// The ticket of the last failed runs shown on the environments panel.
    newest_failed_runs: u64,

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
            run_queries: HashMap::new(),
            task_graphs: HashMap::new(),
            fetched_task_instances: HashMap::new(),
            task_instances: HashMap::new(),
            task_logs: HashMap::new(),
            dag_params: HashMap::new(),
            pending: PendingPatches::default(),
            newest_failed_runs: 0,
            newest_fetch: HashMap::new(),
        }
    }

    /// Store a DAG's task graph and put its cached task instances in order.
    fn replace_task_graph(&mut self, dag_id: &DagId, graph: TaskGraph) {
        for (run, instances) in &mut self.fetched_task_instances {
            if run.dag_id == *dag_id {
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
        for patch in self.pending.clone().showing() {
            self.show(patch);
        }
    }

    /// Apply a pending patch to what panels show.
    fn show(&mut self, patch: &Patch) {
        match patch {
            Patch::DagPaused { dag_id, is_paused } => {
                self.dags = patched(
                    &self.dags,
                    |dag| dag.dag_id == *dag_id,
                    |dag| {
                        dag.is_paused = *is_paused;
                    },
                );
            }
            Patch::DagRunState { run, state } => {
                if let Some(runs) = self.dag_runs.get_mut(&run.dag_id) {
                    *runs = patched(
                        runs,
                        |row| row.dag_run_id == run.dag_run_id,
                        |row| {
                            row.state = state.clone();
                        },
                    );
                }
            }
            Patch::TaskInstanceState {
                task_instance: key,
                state,
            } => {
                if let Some(instances) = self.task_instances.get_mut(&key.run) {
                    *instances = patched(
                        instances,
                        |ti| ti.task_id == key.task_id && ti.map_index == key.map_index,
                        |ti| {
                            ti.state = Some(state.clone());
                        },
                    );
                }
            }
        }
    }

    /// Update cached params for a DAG.
    pub fn update_dag_params(&mut self, dag_id: &DagId, params: serde_json::Value) {
        self.dag_params.insert(dag_id.clone(), Arc::new(params));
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

/// Which runs of a DAG to fetch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunWindow {
    /// Only runs in this state, or in any state if `None`.
    pub state: Option<DagRunState>,
    /// How many runs, from the newest on.
    pub limit: usize,
}

impl RunWindow {
    /// How many runs to load at first, and each time the user wants more.
    pub const STEP: usize = 50;
}

impl Default for RunWindow {
    fn default() -> Self {
        Self {
            state: None,
            limit: Self::STEP,
        }
    }
}

/// Which runs of a DAG were fetched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunQuery {
    /// Only runs in this state, or in any state if `None`.
    pub state: Option<DagRunState>,
    /// How many runs match on the server; only the newest are fetched.
    pub total: usize,
}

/// A fetch result, as handed to [`EnvironmentStateContainer::apply`].
#[derive(Debug)]
pub enum Fetched {
    Dags(Vec<Dag>),
    DagStats(Vec<(DagId, Vec<DagStatistic>)>),
    DagRuns {
        dag_id: DagId,
        query: RunQuery,
        dag_runs: Vec<DagRun>,
    },
    TaskInstances {
        run: DagRunKey,
        task_instances: Vec<TaskInstance>,
    },
    TaskGraph {
        dag_id: DagId,
        graph: TaskGraph,
    },
    TaskLogs {
        task_instance: TaskInstanceKey,
        logs: Vec<(LogTry, Log)>,
    },
}

/// The request a fetch result answers; results of the same request replace
/// each other.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum FetchKey {
    Dags,
    DagRuns(DagId),
    TaskInstances(DagRunKey),
    TaskGraph(DagId),
    TaskLogs(TaskInstanceKey),
}

impl Fetched {
    /// The request this result answers. DAG statistics have none: each
    /// result adds to the statistics of the DAGs it covers.
    fn key(&self) -> Option<FetchKey> {
        Some(match self {
            Fetched::Dags(_) => FetchKey::Dags,
            Fetched::DagStats(_) => return None,
            Fetched::DagRuns { dag_id, .. } => FetchKey::DagRuns(dag_id.clone()),
            Fetched::TaskInstances { run, .. } => FetchKey::TaskInstances(run.clone()),
            Fetched::TaskGraph { dag_id, .. } => FetchKey::TaskGraph(dag_id.clone()),
            Fetched::TaskLogs { task_instance, .. } => FetchKey::TaskLogs(task_instance.clone()),
        })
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
    next_ticket: u64,
    next_patch: u64,
}

impl EnvironmentStateContainer {
    pub fn new() -> Self {
        Self {
            environments: HashMap::new(),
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
    /// whether it was stored: a result older than the stored one is dropped.
    pub fn apply(&mut self, ticket: &FetchTicket, fetched: Fetched) -> bool {
        let Some(env) = self.environments.get_mut(ticket.environment()) else {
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
        env.pending.give_way(&fetched, ticket.started);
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
                query,
                mut dag_runs,
            } => {
                env.run_queries.insert(dag_id.clone(), query);
                // Newest first. Airflow 3 runs can lack a logical date; those
                // are placed by `run_after`, which a queued run has too.
                dag_runs.sort_by_key(|run| Reverse(run.logical_date.or(run.run_after)));
                env.fetched_dag_runs.insert(dag_id, dag_runs.into());
            }
            Fetched::TaskInstances {
                run,
                mut task_instances,
            } => {
                if let Some(graph) = env.task_graphs.get(&run.dag_id) {
                    sort_task_instances(&mut task_instances, graph);
                }
                env.fetched_task_instances
                    .insert(run, task_instances.into());
            }
            Fetched::TaskGraph { dag_id, graph } => env.replace_task_graph(&dag_id, graph),
            Fetched::TaskLogs {
                task_instance,
                logs,
            } => {
                let merged = env
                    .task_logs
                    .get(&task_instance)
                    .cloned()
                    .unwrap_or_default()
                    .merge(ticket.started, logs);
                env.task_logs.insert(task_instance, merged);
            }
        }
        env.rebuild_views();
        true
    }

    /// Show a change in `environment` before the server confirms it.
    pub fn patch(&mut self, environment: &str, patch: Patch) -> PatchId {
        self.next_patch += 1;
        let id = PatchId(self.next_patch);
        if let Some(env) = self.environments.get_mut(environment) {
            env.show(&patch);
            env.pending.push(id, patch);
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
        if env.pending.settle(id, succeeded, now) {
            env.rebuild_views();
        }
    }

    /// Whether the server has yet to answer a change in `environment`.
    pub fn has_unsettled(&self, environment: &str) -> bool {
        let env = self.environments.get(environment);
        env.is_some_and(|env| env.pending.has_unsettled())
    }

    /// Take the failed runs fetched with `ticket`, without those the user has
    /// marked with another state since. Returns whether to show them: a result
    /// older than the last one is dropped, also if it is a failure (`None`).
    pub fn take_failed_runs(
        &mut self,
        ticket: &FetchTicket,
        failed_runs: Option<&mut DagRunList>,
    ) -> bool {
        let Some(env) = self.environments.get_mut(ticket.environment()) else {
            return false;
        };
        if ticket.started < env.newest_failed_runs {
            return false;
        }
        env.newest_failed_runs = ticket.started;
        if let Some(runs) = failed_runs {
            let fetched = runs.dag_runs.len();
            runs.dag_runs.retain(|run| {
                let run = DagRunKey::new(run.dag_id.clone(), run.dag_run_id.clone());
                !env.pending.hides_failure(&run, ticket.started)
            });
            let marked = fetched - runs.dag_runs.len();
            runs.total = runs.total.saturating_sub(marked);
        }
        true
    }

    /// The DAGs of `environment`, by `dag_id`, once fetched.
    pub fn dags(&self, environment: &str) -> Option<Arc<[Dag]>> {
        self.environments
            .get(environment)
            .filter(|env| env.newest_fetch.contains_key(&FetchKey::Dags))
            .map(|env| Arc::clone(&env.dags))
    }

    /// The DAG statistics of `environment`, per DAG.
    pub fn dag_stats(&self, environment: &str) -> Arc<HashMap<DagId, Vec<DagStatistic>>> {
        self.environments
            .get(environment)
            .map(|env| Arc::clone(&env.dag_stats))
            .unwrap_or_default()
    }

    /// The runs of `dag_id` in `environment`, newest first, once fetched.
    pub fn dag_runs(&self, environment: &str, dag_id: &DagId) -> Option<Arc<[DagRun]>> {
        self.environments
            .get(environment)
            .and_then(|env| env.dag_runs.get(dag_id))
            .cloned()
    }

    /// Which runs [`Self::dag_runs`] holds, once fetched.
    pub fn run_query(&self, environment: &str, dag_id: &DagId) -> Option<&RunQuery> {
        self.environments
            .get(environment)
            .and_then(|env| env.run_queries.get(dag_id))
    }

    /// The task instances of one DAG run in `environment`, once fetched, in
    /// task graph order once the DAG's graph is known.
    pub fn task_instances(
        &self,
        environment: &str,
        run: &DagRunKey,
    ) -> Option<Arc<[TaskInstance]>> {
        self.environments
            .get(environment)
            .and_then(|env| env.task_instances.get(run))
            .cloned()
    }

    /// The task graph of `dag_id` in `environment`, once fetched.
    pub fn task_graph(&self, environment: &str, dag_id: &DagId) -> Option<Arc<TaskGraph>> {
        self.environments
            .get(environment)
            .and_then(|env| env.task_graphs.get(dag_id))
            .cloned()
    }

    /// The logs of a task instance in `environment`, one per try.
    pub fn task_logs(&self, environment: &str, task_instance: &TaskInstanceKey) -> Arc<[Log]> {
        self.environments
            .get(environment)
            .and_then(|env| env.task_logs.get(task_instance))
            .map(TaskLogs::logs)
            .unwrap_or_default()
    }

    /// The user opened the logs of a task instance in `environment`: fetch
    /// every try again (see [`TaskLogs::open`]).
    pub fn open_logs(&mut self, environment: &str, task_instance: &TaskInstanceKey) {
        let opened = self.next_ticket;
        let Some(env) = self.environments.get_mut(environment) else {
            return;
        };
        env.task_logs
            .entry(task_instance.clone())
            .or_default()
            .open(opened);
    }

    /// The tries, up to `latest_try`, of a task instance in `environment`
    /// whose logs still need fetching (see [`TaskLogs::tries_to_fetch`]).
    pub fn log_tries_to_fetch(
        &self,
        environment: &str,
        task_instance: &TaskInstanceKey,
        latest_try: u32,
    ) -> Vec<LogTry> {
        let env = self.environments.get(environment);
        let stored = env.and_then(|env| env.task_logs.get(task_instance));
        // The server's view, not one with the user's pending changes on top.
        let finished = env
            .and_then(|env| env.fetched_task_instances.get(&task_instance.run))
            .and_then(|instances| {
                instances.iter().find(|instance| {
                    instance.task_id == task_instance.task_id
                        && instance.map_index == task_instance.map_index
                })
            })
            .and_then(|instance| instance.state.as_ref())
            .is_some_and(TaskInstanceState::is_finished);
        stored
            .unwrap_or(&TaskLogs::default())
            .tries_to_fetch(latest_try, finished)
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

    /// Create the client for `config`'s environment, unless it has one.
    pub fn connect(&mut self, config: &AirflowConfig) -> anyhow::Result<()> {
        let key = EnvironmentKey::from(config.name.clone());
        if self.environments.contains_key(&key) {
            return Ok(());
        }
        let client = FlowrsClient::new(config)
            .map_err(|e| anyhow::anyhow!("Failed to connect to '{key}': {e}"))?;
        self.environments
            .insert(key, EnvironmentData::new(Arc::new(client)));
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
    use time::macros::datetime;

    use super::*;
    use crate::airflow::model::common::Task;
    use crate::app::state::fixtures::{cache, fetch_runs, monday, run, task_instance};

    fn run_ids(cache: &EnvironmentStateContainer, environment: &str) -> Vec<String> {
        cache
            .dag_runs(environment, &"a".into())
            .unwrap_or_default()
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
                query: RunQuery::default(),
                dag_runs: vec![
                    run("monday", datetime!(2026-10-05 00:00 UTC)),
                    run("tuesday", datetime!(2026-10-06 00:00 UTC)),
                ],
            },
        );

        assert_eq!(run_ids(&cache, "prod"), ["tuesday", "monday"]);
    }

    #[test]
    fn a_result_is_stored_only_in_the_environment_that_requested_it() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("dev");

        let stored = cache.apply(
            &ticket,
            Fetched::DagRuns {
                dag_id: "a".into(),
                query: RunQuery::default(),
                dag_runs: vec![run("from_dev", datetime!(2026-10-05 00:00 UTC))],
            },
        );

        assert!(stored);
        assert_eq!(run_ids(&cache, "prod"), Vec::<String>::new());
        assert_eq!(run_ids(&cache, "dev"), ["from_dev"]);
    }

    #[test]
    fn task_instances_follow_the_task_graph_even_when_it_arrives_later() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("prod");
        cache.apply(
            &ticket,
            Fetched::TaskInstances {
                run: monday(),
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
            .task_instances("prod", &monday())
            .unwrap()
            .iter()
            .map(|ti| ti.task_id.to_string())
            .collect();
        assert_eq!(order, ["extract", "load"]);
    }

    #[test]
    fn a_queued_dag_run_without_a_logical_date_is_placed_by_when_it_may_start() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("prod");
        let manual = DagRun {
            dag_id: "a".into(),
            dag_run_id: "manual".into(),
            run_after: Some(datetime!(2026-10-06 00:00 UTC)),
            ..Default::default()
        };

        fetch_runs(
            &mut cache,
            &ticket,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC)), manual],
        );

        assert_eq!(run_ids(&cache, "prod"), ["manual", "monday"]);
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

        assert_eq!(run_ids(&cache, "prod"), ["tuesday", "monday"]);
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
                query: RunQuery::default(),
                dag_runs: vec![DagRun {
                    dag_id: "b".into(),
                    dag_run_id: "run_b".into(),
                    ..Default::default()
                }],
            },
        );

        assert_eq!(cache.dag_runs("prod", &"b".into()).unwrap().len(), 1);
    }
}
