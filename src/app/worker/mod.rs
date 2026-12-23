use std::collections::HashMap;
use std::sync::Arc;

use super::model::dagruns::popup::mark::MarkState;
use super::model::taskinstances::popup::mark::MarkState as TaskMarkState;
use super::state::environment_state::{FetchTicket, Patch};
use super::state::{App, Outcome};
use crate::airflow::client::FlowrsClient;
use crate::airflow::model::common::{
    DagId, DagRunId, DagRunState, OpenItem, TaskId, TaskInstanceState,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::task::{Id, JoinSet};

mod browser;
mod dagruns;
mod dags;
mod logs;
mod taskinstances;
mod tasks;

#[derive(Debug)]
pub enum WorkerMessage {
    UpdateDagsAndStats,
    ToggleDag {
        dag_id: DagId,
        is_paused: bool,
    },
    UpdateDagRuns {
        dag_id: DagId,
    },
    UpdateTaskInstances {
        dag_id: DagId,
        dag_run_id: DagRunId,
    },
    GetDagCode {
        dag_id: DagId,
    },
    GetDagParams {
        dag_id: DagId,
    },
    ClearDagRun {
        dag_run_id: DagRunId,
        dag_id: DagId,
    },
    UpdateTaskLogs {
        dag_id: DagId,
        dag_run_id: DagRunId,
        task_id: TaskId,
        /// `-1` for unmapped tasks, as in the Airflow API.
        map_index: i64,
        task_try: u32,
    },
    MarkDagRun {
        dag_run_id: DagRunId,
        dag_id: DagId,
        status: MarkState,
    },
    ClearTaskInstance {
        task_id: TaskId,
        map_index: i64,
        dag_id: DagId,
        dag_run_id: DagRunId,
    },
    MarkTaskInstance {
        task_id: TaskId,
        map_index: i64,
        dag_id: DagId,
        dag_run_id: DagRunId,
        status: TaskMarkState,
    },
    TriggerDagRun {
        dag_id: DagId,
        conf: Option<serde_json::Value>,
    },
    UpdateTasks {
        dag_id: DagId,
    },
    ShowDagGraph {
        dag_id: DagId,
        dag_run_id: DagRunId,
    },
    OpenItem(OpenItem),
    /// Open the web UI of the environment `name`, active or not.
    OpenEnvironment {
        name: String,
        endpoint: String,
    },
}

impl WorkerMessage {
    /// Returns a dedup key for periodic refresh messages.
    /// One-off user actions (mark, clear, trigger, toggle, etc.) return `None`
    /// so they are never deduplicated.
    pub(crate) fn dedup_key(&self) -> Option<String> {
        match self {
            Self::UpdateDagsAndStats => Some("UpdateDagsAndStats".to_string()),
            Self::UpdateDagRuns { dag_id } => Some(format!("UpdateDagRuns:{dag_id}")),
            Self::UpdateTaskInstances { dag_id, dag_run_id } => {
                Some(format!("UpdateTaskInstances:{dag_id}:{dag_run_id}"))
            }
            Self::UpdateTaskLogs {
                dag_id,
                dag_run_id,
                task_id,
                map_index,
                ..
            } => Some(format!(
                "UpdateTaskLogs:{dag_id}:{dag_run_id}:{task_id}:{map_index}"
            )),
            Self::UpdateTasks { dag_id } => Some(format!("UpdateTasks:{dag_id}")),
            // Params are stored without a `FetchTicket`, so two requests for
            // one DAG must not overlap: the older answer could arrive last
            // and replace the newer schema.
            Self::GetDagParams { dag_id } => Some(format!("GetDagParams:{dag_id}")),
            // One-off operations should never be deduplicated
            _ => None,
        }
    }
}

/// Refreshes for the same data in the same environment are duplicates; the
/// same refresh for another environment is not.
///
/// The environment and the message's key stay separate fields, so no
/// environment name can make one request look like another.
fn dedup_key(environment: &str, message: &WorkerMessage) -> Option<(String, String)> {
    Some((environment.to_string(), message.dedup_key()?))
}

/// What a request produced, and the environment it was sent for.
pub type RequestResult = (String, Outcome);

/// What every handler needs, read from the app when the request is sent: a
/// handler runs in a task of its own and never sees the app.
#[derive(Debug)]
pub struct Context {
    client: Arc<FlowrsClient>,
    /// Orders the result against later fetches and the user's pending changes.
    ticket: FetchTicket,
    results: UnboundedSender<RequestResult>,
}

impl Context {
    /// Send a result to the event loop, which hands it to [`App::receive`].
    fn report(&self, outcome: Outcome) {
        // The receiver is gone only while flowrs quits.
        let _ = self
            .results
            .send((self.ticket.environment().to_string(), outcome));
    }
}

/// Runs every request in a task of its own, and collects the results for the
/// event loop, which owns it together with the app.
#[derive(Debug)]
pub struct Dispatcher {
    tasks: JoinSet<()>,
    /// The environment and dedup key of the running requests that have one.
    in_flight: HashMap<Id, (String, String)>,
    /// Unbounded, so a handler never waits for the event loop.
    results_tx: UnboundedSender<RequestResult>,
    results_rx: UnboundedReceiver<RequestResult>,
}

impl Default for Dispatcher {
    fn default() -> Self {
        let (results_tx, results_rx) = unbounded_channel();
        Self {
            tasks: JoinSet::new(),
            in_flight: HashMap::new(),
            results_tx,
            results_rx,
        }
    }
}

impl Dispatcher {
    /// Start a request for the active environment, unless the same refresh is
    /// still running.
    pub fn send(&mut self, app: &mut App, message: WorkerMessage) {
        // This needs no client, so it also works for an environment that is
        // not the active one, or whose client was not built.
        if let WorkerMessage::OpenEnvironment { name, endpoint } = message {
            let results = self.results_tx.clone();
            self.tasks.spawn_blocking(move || {
                browser::handle_open_environment(&results, name, &endpoint);
            });
            return;
        }
        let Some(environment) = app.environment_state.active_environment.clone() else {
            app.show_error(vec!["No active environment selected".into()]);
            return;
        };
        self.remove_finished();
        // A finished refresh no longer counts as a duplicate, so its result has
        // to be in the cache before deciding what to fetch.
        if let Ok(result) = self.results_rx.try_recv() {
            self.deliver(app, result);
        }
        if let Some(key) = dedup_key(&environment, &message) {
            if self.in_flight.values().any(|running| *running == key) {
                log::debug!("Skipping duplicate in-flight message: {key:?}");
                return;
            }
        }
        self.start(app, &environment, message);
    }

    /// Whether any request is still running.
    pub fn is_loading(&mut self) -> bool {
        self.remove_finished();
        !self.tasks.is_empty()
    }

    /// Wait for the next result. Cancelling this loses none.
    pub async fn next_result(&mut self) -> Option<RequestResult> {
        self.results_rx.recv().await
    }

    /// Hand a result to the app, and every other one that has arrived, so a
    /// burst of results is drawn once.
    pub fn deliver(&mut self, app: &mut App, result: RequestResult) {
        let mut next = Some(result);
        while let Some((environment, outcome)) = next {
            if let Some(refresh) = app.receive(&environment, outcome) {
                // Not deduplicated: a refresh that is already running may
                // have started before the change this one is to show.
                self.start(app, &environment, refresh);
            }
            next = self.results_rx.try_recv().ok();
        }
    }

    fn remove_finished(&mut self) {
        while let Some(result) = self.tasks.try_join_next_with_id() {
            let id = match result {
                Ok((id, ())) => id,
                Err(e) => {
                    log::error!("Task panicked: {e}");
                    e.id()
                }
            };
            self.in_flight.remove(&id);
        }
    }

    /// Start a request for `environment`. What the handler needs from the app
    /// is read here, and a change the user made shows at once.
    fn start(&mut self, app: &mut App, environment: &str, message: WorkerMessage) {
        let Some(env) = app.environment_state.environments.get(environment) else {
            log::error!("No client for {environment}, not sending {message:?}");
            return;
        };
        let context = Context {
            client: Arc::clone(&env.client),
            ticket: app.environment_state.begin_fetch(environment),
            results: self.results_tx.clone(),
        };
        let dedup_key = dedup_key(environment, &message);
        let tasks = &mut self.tasks;

        let task = match message {
            // DAG operations
            WorkerMessage::UpdateDagsAndStats => {
                let dag_ids = app.environment_state.dag_ids(environment);
                tasks.spawn(dags::handle_update_dags_and_stats(context, dag_ids))
            }
            WorkerMessage::ToggleDag { dag_id, is_paused } => {
                let patch = app.patch(
                    environment,
                    Patch::DagPaused {
                        dag_id: dag_id.clone(),
                        is_paused: !is_paused,
                    },
                );
                tasks.spawn(dags::handle_toggle_dag(context, dag_id, is_paused, patch))
            }
            WorkerMessage::GetDagCode { dag_id } => {
                let Some(dag) = app.environment_state.dag(environment, &dag_id) else {
                    app.show_error(vec!["DAG not found".to_string()]);
                    return;
                };
                tasks.spawn(dags::handle_get_dag_code(context, dag))
            }
            WorkerMessage::GetDagParams { dag_id } => {
                tasks.spawn(dags::handle_get_dag_params(context, dag_id))
            }
            // DAG run operations
            WorkerMessage::UpdateDagRuns { dag_id } => {
                tasks.spawn(dagruns::handle_update_dag_runs(context, dag_id))
            }
            WorkerMessage::ClearDagRun { dag_run_id, dag_id } => {
                tasks.spawn(dagruns::handle_clear_dag_run(context, dag_id, dag_run_id))
            }
            WorkerMessage::MarkDagRun {
                dag_run_id,
                dag_id,
                status,
            } => {
                let patch = app.patch(
                    environment,
                    Patch::DagRunState {
                        dag_id: dag_id.clone(),
                        dag_run_id: dag_run_id.clone(),
                        state: DagRunState::from(&status),
                    },
                );
                tasks.spawn(dagruns::handle_mark_dag_run(
                    context, dag_id, dag_run_id, status, patch,
                ))
            }
            WorkerMessage::TriggerDagRun { dag_id, conf } => {
                tasks.spawn(dagruns::handle_trigger_dag_run(context, dag_id, conf))
            }
            // Task instance operations
            WorkerMessage::UpdateTaskInstances { dag_id, dag_run_id } => tasks.spawn(
                taskinstances::handle_update_task_instances(context, dag_id, dag_run_id),
            ),
            WorkerMessage::ClearTaskInstance {
                task_id,
                map_index,
                dag_id,
                dag_run_id,
            } => tasks.spawn(taskinstances::handle_clear_task_instance(
                context, dag_id, dag_run_id, task_id, map_index,
            )),
            WorkerMessage::MarkTaskInstance {
                task_id,
                map_index,
                dag_id,
                dag_run_id,
                status,
            } => {
                let patch = app.patch(
                    environment,
                    Patch::TaskInstanceState {
                        dag_id: dag_id.clone(),
                        dag_run_id: dag_run_id.clone(),
                        task_id: task_id.clone(),
                        map_index,
                        state: TaskInstanceState::from(&status),
                    },
                );
                tasks.spawn(taskinstances::handle_mark_task_instance(
                    context, dag_id, dag_run_id, task_id, map_index, status, patch,
                ))
            }
            // Log operations
            WorkerMessage::UpdateTaskLogs {
                dag_id,
                dag_run_id,
                task_id,
                map_index,
                task_try,
            } => {
                let tries = app.environment_state.log_tries_to_fetch(
                    environment,
                    &dag_id,
                    &dag_run_id,
                    &task_id,
                    map_index,
                    task_try,
                );
                if tries.is_empty() {
                    log::debug!("Logs of {task_id}[{map_index}] are complete up to try {task_try}");
                    return;
                }
                tasks.spawn(logs::handle_update_task_logs(
                    context, dag_id, dag_run_id, task_id, map_index, tries,
                ))
            }
            // Task operations
            WorkerMessage::UpdateTasks { dag_id } => {
                tasks.spawn(tasks::handle_update_tasks(context, dag_id))
            }
            WorkerMessage::ShowDagGraph { dag_id, dag_run_id } => {
                tasks.spawn(tasks::handle_show_dag_graph(context, dag_id, dag_run_id))
            }
            // Browser operations
            WorkerMessage::OpenItem(item) => {
                tasks.spawn_blocking(move || browser::handle_open_item(&context, &item))
            }
            WorkerMessage::OpenEnvironment { .. } => {
                unreachable!("needs no client, so `send` starts it")
            }
        };
        if let Some(key) = dedup_key {
            self.in_flight.insert(task.id(), key);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use flowrs_config::FlowrsConfig;
    use serde_json::{json, Value};
    use tokio::time::sleep;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::airflow::model::common::{Dag, TaskInstance};
    use crate::app::model::Popup;
    use crate::app::navigation::Level;
    use crate::app::state::environment_state::Fetched;

    #[test]
    fn refreshes_for_different_environments_are_not_duplicates() {
        let refresh_for =
            |environment: &str| dedup_key(environment, &WorkerMessage::UpdateDagsAndStats);

        assert_ne!(refresh_for("prod"), refresh_for("dev"));
        assert_eq!(refresh_for("prod"), refresh_for("prod"));
    }

    #[test]
    fn param_requests_for_one_dag_do_not_overlap() {
        let params_for = |environment: &str, dag_id: &str| {
            let dag_id = dag_id.into();
            dedup_key(environment, &WorkerMessage::GetDagParams { dag_id })
        };

        assert_eq!(params_for("prod", "a"), params_for("prod", "a"));
        assert_ne!(params_for("prod", "a"), params_for("prod", "b"));
        assert_ne!(params_for("prod", "a"), params_for("dev", "a"));
    }

    #[test]
    fn an_environment_name_cannot_make_two_requests_look_alike() {
        let params = dedup_key("e", &WorkerMessage::GetDagParams { dag_id: "d".into() });
        let tasks = dedup_key("e:GetDagParams", &tasks_of("d"));
        let colliding = dedup_key("e", &tasks_of("x"));

        assert_ne!(params, tasks);
        assert_ne!(params, colliding);
    }

    /// Answer `verb /api/v1/{at}` on the fake Airflow server after `delay`.
    fn answer(verb: &str, at: &str, status: u16, body: Value, delay: Duration) -> Mock {
        Mock::given(method(verb))
            .and(path(format!("/api/v1/{at}")))
            .respond_with(
                ResponseTemplate::new(status)
                    .set_body_json(body)
                    .set_delay(delay),
            )
    }

    /// Serve one task for `dag_id` after `delay`.
    async fn serve_tasks(server: &MockServer, dag_id: &str, delay: Duration) {
        let body = json!({
            "tasks": [{ "task_id": "load", "downstream_task_ids": [] }],
            "total_entries": 1,
        });
        answer("GET", &format!("dags/{dag_id}/tasks"), 200, body, delay)
            .mount(server)
            .await;
    }

    /// An app on the DAG list of `prod`, the fake server.
    fn app_for(server: &MockServer) -> App {
        let config = FlowrsConfig::parse_toml(&format!(
            r#"
            active_server = "prod"
            [[servers]]
            name = "prod"
            endpoint = "{}"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"
            "#,
            server.uri()
        ))
        .unwrap();
        let prod = config.servers[0].clone();
        let mut app = App::new(config);
        app.environment_state.activate(&prod).unwrap();
        app
    }

    fn tasks_of(dag_id: &str) -> WorkerMessage {
        WorkerMessage::UpdateTasks {
            dag_id: dag_id.into(),
        }
    }

    fn has_tasks(app: &App, dag_id: &str) -> bool {
        app.environment_state.task_graph(&dag_id.into()).is_some()
    }

    /// Store rows as if they had been fetched.
    fn cache(app: &mut App, fetched: Fetched) {
        let ticket = app.environment_state.begin_fetch("prod");
        app.apply_fetched(&ticket, fetched);
    }

    async fn requests_received(server: &MockServer) -> usize {
        server.received_requests().await.unwrap().len()
    }

    /// Deliver results, as the event loop does, until no request is running.
    async fn finish(dispatcher: &mut Dispatcher, app: &mut App) {
        loop {
            let is_loading = dispatcher.is_loading();
            if let Ok(result) = dispatcher.results_rx.try_recv() {
                dispatcher.deliver(app, result);
            } else if is_loading {
                sleep(Duration::from_millis(5)).await;
            } else {
                return;
            }
        }
    }

    #[tokio::test]
    async fn the_app_is_loading_until_the_last_request_finishes() {
        let server = MockServer::start().await;
        serve_tasks(&server, "slow", Duration::from_millis(500)).await;
        serve_tasks(&server, "fast", Duration::ZERO).await;
        let mut app = app_for(&server);
        let mut dispatcher = Dispatcher::default();
        assert!(!dispatcher.is_loading(), "nothing requested yet");

        dispatcher.send(&mut app, tasks_of("slow"));
        dispatcher.send(&mut app, tasks_of("fast"));
        dispatcher.send(&mut app, tasks_of("slow"));
        let first = dispatcher.next_result().await.unwrap();
        dispatcher.deliver(&mut app, first);
        assert!(has_tasks(&app, "fast") && !has_tasks(&app, "slow"));
        assert!(dispatcher.is_loading(), "a request is still running");

        finish(&mut dispatcher, &mut app).await;
        assert!(has_tasks(&app, "slow"));
        assert_eq!(requests_received(&server).await, 2, "duplicate was sent");
    }

    #[tokio::test]
    async fn a_request_that_panics_does_not_keep_the_app_loading() {
        let mut app = App::new(FlowrsConfig::parse_toml("").unwrap());
        let mut dispatcher = Dispatcher::default();
        dispatcher.tasks.spawn(async { panic!("handler bug") });

        finish(&mut dispatcher, &mut app).await;

        assert!(!dispatcher.is_loading());
    }

    #[tokio::test]
    async fn a_refresh_runs_again_once_the_last_one_finished() {
        let server = MockServer::start().await;
        serve_tasks(&server, "etl", Duration::ZERO).await;
        let mut app = app_for(&server);
        let mut dispatcher = Dispatcher::default();

        for _ in 0..2 {
            dispatcher.send(&mut app, tasks_of("etl"));
            finish(&mut dispatcher, &mut app).await;
        }

        assert_eq!(requests_received(&server).await, 2);
    }

    #[tokio::test]
    async fn a_paused_dag_shows_at_once_and_is_undone_when_the_server_rejects_it() {
        let server = MockServer::start().await;
        answer("PATCH", "dags/etl", 403, json!({}), Duration::ZERO)
            .mount(&server)
            .await;
        let mut app = app_for(&server);
        let etl = Dag {
            dag_id: "etl".into(),
            ..Default::default()
        };
        cache(&mut app, Fetched::Dags(vec![etl]));
        let mut dispatcher = Dispatcher::default();

        dispatcher.send(
            &mut app,
            WorkerMessage::ToggleDag {
                dag_id: "etl".into(),
                is_paused: false,
            },
        );
        assert!(app.dags.table.all()[0].is_paused);

        finish(&mut dispatcher, &mut app).await;
        assert!(!app.dags.table.all()[0].is_paused);
        assert!(matches!(app.dags.popup, Popup::Error(_)));
    }

    #[tokio::test]
    async fn a_triggered_run_shows_even_if_an_older_refresh_is_still_running() {
        let server = MockServer::start().await;
        let run = json!({ "dag_id": "etl", "dag_run_id": "new", "state": "queued", "run_type": "manual", "external_trigger": true });
        let before = json!({ "dag_runs": [], "total_entries": 0 });
        let after = json!({ "dag_runs": [run], "total_entries": 1 });
        answer(
            "GET",
            "dags/etl/dagRuns",
            200,
            before,
            Duration::from_millis(500),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
        answer("GET", "dags/etl/dagRuns", 200, after, Duration::ZERO)
            .mount(&server)
            .await;
        answer("POST", "dags/etl/dagRuns", 200, json!({}), Duration::ZERO)
            .mount(&server)
            .await;
        let mut app = app_for(&server);
        let mut dispatcher = Dispatcher::default();
        let dag_id = DagId::from("etl");

        dispatcher.send(
            &mut app,
            WorkerMessage::UpdateDagRuns {
                dag_id: dag_id.clone(),
            },
        );
        while requests_received(&server).await < 1 {
            sleep(Duration::from_millis(5)).await;
        }
        dispatcher.send(
            &mut app,
            WorkerMessage::TriggerDagRun {
                dag_id: dag_id.clone(),
                conf: None,
            },
        );
        finish(&mut dispatcher, &mut app).await;

        assert_eq!(requests_received(&server).await, 3);
        assert_eq!(app.environment_state.dag_runs(&dag_id).len(), 1);
    }

    #[tokio::test]
    async fn opening_logs_while_they_are_fetched_fetches_them_once_more() {
        let server = MockServer::start().await;
        let logs_path = "dags/etl/dagRuns/monday/taskInstances/load/logs/1";
        let log = json!({ "content": "[('host', 'done')]", "continuation_token": null });
        answer("GET", logs_path, 200, log, Duration::from_millis(100))
            .mount(&server)
            .await;
        let mut app = app_for(&server);
        let (dag_id, dag_run_id, task_id) = (
            DagId::from("etl"),
            DagRunId::from("monday"),
            TaskId::from("load"),
        );
        cache(
            &mut app,
            Fetched::TaskInstances {
                dag_id: dag_id.clone(),
                dag_run_id: dag_run_id.clone(),
                task_instances: vec![TaskInstance {
                    task_id: task_id.clone(),
                    map_index: -1,
                    try_number: 1,
                    state: Some(TaskInstanceState::Success),
                    ..Default::default()
                }],
            },
        );
        let refresh = || WorkerMessage::UpdateTaskLogs {
            dag_id: dag_id.clone(),
            dag_run_id: dag_run_id.clone(),
            task_id: task_id.clone(),
            map_index: -1,
            task_try: 1,
        };
        let mut dispatcher = Dispatcher::default();

        dispatcher.send(&mut app, refresh());
        app.environment_state
            .open_logs(&dag_id, &dag_run_id, &task_id, -1);
        dispatcher.send(&mut app, refresh());
        finish(&mut dispatcher, &mut app).await;
        assert_eq!(requests_received(&server).await, 1);

        // The fetch from before the opening left the log incomplete.
        dispatcher.send(&mut app, refresh());
        while dispatcher.is_loading() {
            sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(requests_received(&server).await, 2);

        // The result has arrived, but the event loop has not delivered it yet.
        dispatcher.send(&mut app, refresh());
        assert!(!dispatcher.is_loading(), "the log is complete");
    }

    #[tokio::test]
    async fn without_an_environment_a_request_shows_an_error_and_starts_nothing() {
        let mut app = App::new(FlowrsConfig::parse_toml("").unwrap());
        let mut dispatcher = Dispatcher::default();

        dispatcher.send(&mut app, WorkerMessage::UpdateDagsAndStats);

        assert_eq!(app.navigation.level(), Level::Environments);
        assert!(matches!(app.configs.popup, Popup::Error(_)));
        assert!(!dispatcher.is_loading());
    }

    #[tokio::test]
    async fn dags_are_reported_before_their_statistics() {
        let server = MockServer::start().await;
        let dag = json!({
            "dag_id": "etl",
            "is_paused": false,
            "is_subdag": false,
            "fileloc": "/dags/etl.py",
            "file_token": "token",
            "owners": [],
        });
        let dags = json!({ "dags": [dag], "total_entries": 1 });
        let dag_stats = json!({ "dags": [{ "dag_id": "etl", "stats": [] }], "total_entries": 1 });
        answer("GET", "dags", 200, dags, Duration::ZERO)
            .mount(&server)
            .await;
        answer("GET", "dagStats", 200, dag_stats, Duration::ZERO)
            .mount(&server)
            .await;
        let mut cached = app_for(&server).environment_state;
        let (results, mut received) = unbounded_channel();
        let context = Context {
            client: Arc::clone(&cached.environments["prod"].client),
            ticket: cached.begin_fetch("prod"),
            results,
        };

        dags::handle_update_dags_and_stats(context, vec![]).await;

        let mut next = || received.try_recv().map(|(_, outcome)| outcome);
        assert!(matches!(
            next(),
            Ok(Outcome::Fetched(_, Fetched::Dags(dags))) if dags.len() == 1
        ));
        assert!(matches!(
            next(),
            Ok(Outcome::Fetched(_, Fetched::DagStats(stats))) if stats.len() == 1
        ));
    }
}
