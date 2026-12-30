use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::state::environment_state::{FetchTicket, RunWindow};
use super::state::pending::{Patch, PatchId};
use super::state::{App, Outcome};
use crate::airflow::client::FlowrsClient;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::task::{Id, JoinSet};

mod browser;
mod dagruns;
mod dags;
mod logs;
mod message;
mod taskinstances;
mod tasks;

pub use message::{Action, Refresh, WorkerMessage};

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

    /// Report the server's answer to a change that already shows: a rejected
    /// change is undone, and the user sees why.
    fn settle(&self, patch: PatchId, result: anyhow::Result<()>) {
        let error = result.err().map(|e| e.to_string());
        self.report(Outcome::Settled { patch, error });
    }
}

/// A refresh that is running.
#[derive(Debug)]
struct Running {
    environment: String,
    refresh: Refresh,
    /// Which DAG runs it fetches; with another window the same refresh fetches
    /// other rows.
    run_window: Option<RunWindow>,
}

/// Runs every request in a task of its own, and collects the results for the
/// event loop, which owns it together with the app.
#[derive(Debug)]
pub struct Dispatcher {
    tasks: JoinSet<()>,
    /// The running refreshes, of each only the latest.
    in_flight: HashMap<Id, Running>,
    /// The marks and clears that have not finished: only a few are sent at a
    /// time, so of many most are waiting.
    changes: HashSet<Id>,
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
            changes: HashSet::new(),
            results_tx,
            results_rx,
        }
    }
}

impl Dispatcher {
    /// Start a request for the environment on screen, unless the same refresh is
    /// still running.
    pub fn send(&mut self, app: &mut App, message: impl Into<WorkerMessage>) {
        let message = message.into();
        // This needs no client, so it also works for an environment that is
        // not on screen, or whose client was not built.
        if let WorkerMessage::Action(Action::OpenEnvironment { name, endpoint }) = message {
            let results = self.results_tx.clone();
            self.tasks.spawn_blocking(move || {
                browser::handle_open_environment(&results, name, &endpoint);
            });
            return;
        }
        if let WorkerMessage::Refresh(Refresh::FailedRuns) = message {
            self.remove_finished();
            let environments = app.environment_state.environments.keys();
            for environment in environments.map(ToString::to_string).collect::<Vec<_>>() {
                // Not deduplicated: one that is already running may have
                // started before the user marked a run.
                self.start(app, &environment, Refresh::FailedRuns.into());
            }
            return;
        }
        // The environment on screen is the one last opened, if any, and not
        // the one the run is in.
        if let WorkerMessage::Action(Action::MarkFailedRun {
            environment,
            run,
            status,
        }) = message
        {
            self.remove_finished();
            self.start(app, &environment, Action::MarkDagRun { run, status }.into());
            return;
        }
        let Some(environment) = app.navigation.path().environment().cloned() else {
            app.show_error(vec!["No active environment selected".into()]);
            return;
        };
        self.remove_finished();
        // A finished refresh no longer counts as a duplicate, so its result has
        // to be in the cache before deciding what to fetch.
        if let Ok(result) = self.results_rx.try_recv() {
            self.deliver(app, result);
        }
        if let WorkerMessage::Refresh(refresh) = &message {
            let run_window = app.run_window(&environment, refresh);
            if self.is_running(&environment, refresh, run_window.as_ref()) {
                log::debug!("Already running for {environment}: {refresh:?}");
                return;
            }
        }
        self.start(app, &environment, message);
    }

    /// Whether a refresh of the same data is running for `environment`.
    fn is_running(
        &self,
        environment: &str,
        refresh: &Refresh,
        run_window: Option<&RunWindow>,
    ) -> bool {
        self.in_flight.values().any(|running| {
            running.environment == environment
                && refresh.overlaps(&running.refresh)
                && running.run_window.as_ref() == run_window
        })
    }

    /// Whether any request is still running.
    pub fn is_loading(&mut self) -> bool {
        self.remove_finished();
        !self.tasks.is_empty()
    }

    /// How many marks and clears would be lost, or left unconfirmed, by
    /// quitting now.
    pub fn unfinished_changes(&mut self) -> usize {
        self.remove_finished();
        self.changes.len()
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
                self.start(app, &environment, refresh.into());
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
            self.changes.remove(&id);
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
        match message {
            WorkerMessage::Refresh(refresh) => self.start_refresh(app, context, refresh),
            WorkerMessage::Action(action) => self.start_action(app, context, action),
        }
    }

    fn start_refresh(&mut self, app: &App, context: Context, refresh: Refresh) {
        let environment = context.ticket.environment().to_string();
        let run_window = app.run_window(&environment, &refresh);
        let tasks = &mut self.tasks;
        let task = match refresh.clone() {
            Refresh::FailedRuns => tasks.spawn(dagruns::handle_list_failed_runs(context)),
            Refresh::Dags => {
                let dag_ids = app.environment_state.dag_ids(&environment);
                tasks.spawn(dags::handle_update_dags_and_stats(context, dag_ids))
            }
            Refresh::DagRuns { dag_id } => tasks.spawn(dagruns::handle_update_dag_runs(
                context,
                dag_id,
                run_window.clone().unwrap_or_default(),
            )),
            Refresh::TaskInstances { run } => {
                tasks.spawn(taskinstances::handle_update_task_instances(context, run))
            }
            Refresh::Tasks { dag_id } => tasks.spawn(tasks::handle_update_tasks(context, dag_id)),
            Refresh::TaskLogs {
                task_instance,
                latest_try,
            } => {
                let tries = app.environment_state.log_tries_to_fetch(
                    &environment,
                    &task_instance,
                    latest_try,
                );
                if tries.is_empty() {
                    log::debug!("Logs of {task_instance} are complete up to try {latest_try}");
                    return;
                }
                tasks.spawn(logs::handle_update_task_logs(context, task_instance, tries))
            }
            Refresh::DagParams { dag_id } => {
                tasks.spawn(dags::handle_get_dag_params(context, dag_id))
            }
        };
        // A later refresh makes the result of an earlier one stale, so that one
        // no longer counts as running.
        self.in_flight.retain(|_, running| {
            running.environment != environment || !refresh.overlaps(&running.refresh)
        });
        self.in_flight.insert(
            task.id(),
            Running {
                environment,
                refresh,
                run_window,
            },
        );
    }

    fn start_action(&mut self, app: &mut App, context: Context, action: Action) {
        let environment = context.ticket.environment().to_string();
        let tasks = &mut self.tasks;
        match action {
            Action::ToggleDag { dag_id, is_paused } => {
                let patch = app.patch(
                    &environment,
                    Patch::DagPaused {
                        dag_id: dag_id.clone(),
                        is_paused: !is_paused,
                    },
                );
                tasks.spawn(dags::handle_toggle_dag(context, dag_id, is_paused, patch));
            }
            Action::ShowDagCode { dag_id } => {
                let Some(dag) = app.environment_state.dag(&environment, &dag_id) else {
                    app.show_error(vec!["DAG not found".to_string()]);
                    return;
                };
                tasks.spawn(dags::handle_get_dag_code(context, dag));
            }
            Action::ShowDagGraph { run } => {
                tasks.spawn(tasks::handle_show_dag_graph(context, run));
            }
            Action::TriggerDagRun { dag_id, conf } => {
                tasks.spawn(dagruns::handle_trigger_dag_run(context, dag_id, conf));
            }
            Action::ClearDagRun { run } => {
                let task = tasks.spawn(dagruns::handle_clear_dag_run(context, run));
                self.changes.insert(task.id());
            }
            Action::MarkDagRun { run, status } => {
                let patch = app.patch(
                    &environment,
                    Patch::DagRunState {
                        run: run.clone(),
                        state: status.clone(),
                    },
                );
                let task = tasks.spawn(dagruns::handle_mark_dag_run(context, run, status, patch));
                self.changes.insert(task.id());
            }
            Action::ClearTaskInstance { task_instance } => {
                let task = tasks.spawn(taskinstances::handle_clear_task_instance(
                    context,
                    task_instance,
                ));
                self.changes.insert(task.id());
            }
            Action::MarkTaskInstance {
                task_instance,
                status,
            } => {
                let patch = app.patch(
                    &environment,
                    Patch::TaskInstanceState {
                        task_instance: task_instance.clone(),
                        state: status.clone(),
                    },
                );
                let task = tasks.spawn(taskinstances::handle_mark_task_instance(
                    context,
                    task_instance,
                    status,
                    patch,
                ));
                self.changes.insert(task.id());
            }
            // Opening a browser can block.
            Action::OpenItem(item) => {
                tasks.spawn_blocking(move || browser::handle_open_item(&context, &item));
            }
            Action::OpenEnvironment { .. } | Action::MarkFailedRun { .. } => {
                unreachable!("not for the environment on screen, so `send` starts it")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use flowrs_config::FlowrsConfig;
    use ratatui::buffer::{Buffer, Cell};
    use ratatui::layout::Rect;
    use serde_json::{json, Value};
    use tokio::time::sleep;
    use wiremock::matchers::{any, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::airflow::model::common::{
        Dag, DagId, DagRunKey, DagRunState, TaskInstance, TaskInstanceKey, TaskInstanceState,
    };
    use crate::app::events::custom::FlowrsEvent;
    use crate::app::model::{Panel, Popup};
    use crate::app::navigation::Level;
    use crate::app::state::environment_state::Fetched;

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
        app.environment_state.connect(&prod).unwrap();
        app
    }

    fn tasks_of(dag_id: &str) -> Refresh {
        Refresh::Tasks {
            dag_id: dag_id.into(),
        }
    }

    fn has_tasks(app: &App, dag_id: &str) -> bool {
        app.environment_state
            .task_graph("prod", &dag_id.into())
            .is_some()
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
    async fn a_running_refresh_does_not_hold_up_another_environment() {
        let server = MockServer::start().await;
        serve_tasks(&server, "etl", Duration::from_millis(500)).await;
        let mut app = app_for(&server);
        let mut dispatcher = Dispatcher::default();

        dispatcher.send(&mut app, tasks_of("etl"));

        assert!(dispatcher.is_running("prod", &tasks_of("etl"), None));
        assert!(!dispatcher.is_running("dev", &tasks_of("etl"), None));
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
            Action::ToggleDag {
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
    async fn changes_to_many_rows_are_sent_two_at_a_time() {
        let run = |i| DagRunKey::new("etl", format!("run_{i}").as_str());
        let task = |i| TaskInstanceKey::new(run(i), "load", -1);
        let changes: [(&str, &dyn Fn(usize) -> Action); 4] = [
            ("mark runs", &|i| Action::MarkDagRun {
                run: run(i),
                status: DagRunState::Success,
            }),
            ("clear runs", &|i| Action::ClearDagRun { run: run(i) }),
            ("mark tasks", &|i| Action::MarkTaskInstance {
                task_instance: task(i),
                status: TaskInstanceState::Success,
            }),
            ("clear tasks", &|i| Action::ClearTaskInstance {
                task_instance: task(i),
            }),
        ];
        for (name, change) in changes {
            let server = MockServer::start().await;
            Mock::given(any())
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({}))
                        .set_delay(Duration::from_millis(400)),
                )
                .mount(&server)
                .await;
            let mut app = app_for(&server);
            let mut dispatcher = Dispatcher::default();

            for i in 0..5 {
                dispatcher.send(&mut app, change(i));
            }
            sleep(Duration::from_millis(200)).await;
            assert_eq!(requests_received(&server).await, 2, "{name}");
            assert_eq!(dispatcher.unfinished_changes(), 5, "{name}");

            finish(&mut dispatcher, &mut app).await;
            assert_eq!(requests_received(&server).await, 5, "{name}");
            assert_eq!(dispatcher.unfinished_changes(), 0, "{name}");
        }
    }

    #[tokio::test]
    async fn a_refresh_keeps_marks_that_are_still_waiting_to_be_sent() {
        let server = MockServer::start().await;
        let runs: Vec<Value> = (0..5)
            .map(|i| json!({ "dag_id": "etl", "dag_run_id": format!("run_{i}"), "state": "failed", "run_type": "manual", "external_trigger": true }))
            .collect();
        let runs = json!({ "dag_runs": runs, "total_entries": 5 });
        answer("GET", "dags/etl/dagRuns", 200, runs, Duration::ZERO)
            .mount(&server)
            .await;
        Mock::given(method("PATCH"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({}))
                    .set_delay(Duration::from_millis(400)),
            )
            .mount(&server)
            .await;
        let mut app = app_for(&server);
        let mut dispatcher = Dispatcher::default();
        let dag_id = DagId::from("etl");
        let refresh = || Refresh::DagRuns {
            dag_id: "etl".into(),
        };
        dispatcher.send(&mut app, refresh());
        finish(&mut dispatcher, &mut app).await;
        let marked = |app: &App| {
            let runs = app.environment_state.dag_runs("prod", &dag_id).unwrap();
            runs.iter()
                .filter(|run| run.state == DagRunState::Success)
                .count()
        };
        assert_eq!(marked(&app), 0);

        for i in 0..5 {
            dispatcher.send(
                &mut app,
                Action::MarkDagRun {
                    run: DagRunKey::new("etl", format!("run_{i}").as_str()),
                    status: DagRunState::Success,
                },
            );
        }
        dispatcher.send(&mut app, refresh());
        let refreshed = dispatcher.next_result().await.unwrap();
        assert!(matches!(refreshed.1, Outcome::Fetched(..)));
        dispatcher.deliver(&mut app, refreshed);

        // The server still says "failed" for all five.
        assert_eq!(dispatcher.unfinished_changes(), 5);
        assert_eq!(marked(&app), 5);

        // Once the marks are confirmed, the next refresh decides again.
        finish(&mut dispatcher, &mut app).await;
        assert_eq!(marked(&app), 5);
        dispatcher.send(&mut app, refresh());
        finish(&mut dispatcher, &mut app).await;
        assert_eq!(marked(&app), 0);
    }

    #[tokio::test]
    async fn a_new_state_filter_fetches_runs_while_the_old_refresh_is_running() {
        let server = MockServer::start().await;
        let runs = json!({ "dag_runs": [], "total_entries": 0 });
        let delay = Duration::from_millis(200);
        answer("GET", "dags/etl/dagRuns", 200, runs, delay)
            .mount(&server)
            .await;
        let mut app = app_for(&server);
        let etl = Dag {
            dag_id: "etl".into(),
            ..Default::default()
        };
        cache(&mut app, Fetched::Dags(vec![etl]));
        app.dags.table.state_mut().select(Some(0));
        let mut dispatcher = Dispatcher::default();
        for refresh in app.go_forward() {
            dispatcher.send(&mut app, refresh);
        }

        for key in "/:state failed".chars() {
            let key = KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE);
            for message in app.update_active_panel(&FlowrsEvent::Key(key)).1 {
                dispatcher.send(&mut app, message);
            }
        }
        // A poll with the same filter is a duplicate.
        let dag_id = DagId::from("etl");
        dispatcher.send(&mut app, Refresh::DagRuns { dag_id });
        finish(&mut dispatcher, &mut app).await;

        let requests = server.received_requests().await.unwrap();
        let filtered = requests
            .iter()
            .filter(|request| request.url.query().unwrap().contains("state=failed"));
        assert_eq!((requests.len(), filtered.count()), (2, 1));

        // Scrolling down raises the limit, which the next request carries.
        app.dagruns.limit = 100;
        let dag_id = DagId::from("etl");
        dispatcher.send(&mut app, Refresh::DagRuns { dag_id });
        finish(&mut dispatcher, &mut app).await;
        let requests = server.received_requests().await.unwrap();
        let query = requests.last().unwrap().url.query().unwrap();
        assert!(query.contains("limit=100"), "{query}");
    }

    #[tokio::test]
    async fn clearing_the_state_filter_fetches_all_runs_while_the_first_refresh_runs() {
        let server = MockServer::start().await;
        let runs = json!({ "dag_runs": [], "total_entries": 0 });
        let delay = Duration::from_millis(200);
        answer("GET", "dags/etl/dagRuns", 200, runs, delay)
            .mount(&server)
            .await;
        let mut app = app_for(&server);
        let etl = Dag {
            dag_id: "etl".into(),
            ..Default::default()
        };
        cache(&mut app, Fetched::Dags(vec![etl]));
        app.dags.table.state_mut().select(Some(0));
        let mut dispatcher = Dispatcher::default();
        for refresh in app.go_forward() {
            dispatcher.send(&mut app, refresh);
        }

        let filter = "/:state failed".chars().map(KeyCode::Char);
        for code in filter.chain([KeyCode::Backspace]) {
            let key = KeyEvent::new(code, KeyModifiers::NONE);
            for message in app.update_active_panel(&FlowrsEvent::Key(key)).1 {
                dispatcher.send(&mut app, message);
            }
        }
        finish(&mut dispatcher, &mut app).await;

        assert_eq!(requests_received(&server).await, 3);
        let dag_id = DagId::from("etl");
        let query = app.environment_state.run_query("prod", &dag_id).unwrap();
        assert_eq!(query.state, None);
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
            Refresh::DagRuns {
                dag_id: dag_id.clone(),
            },
        );
        while requests_received(&server).await < 1 {
            sleep(Duration::from_millis(5)).await;
        }
        dispatcher.send(
            &mut app,
            Action::TriggerDagRun {
                dag_id: dag_id.clone(),
                conf: None,
            },
        );
        finish(&mut dispatcher, &mut app).await;

        assert_eq!(requests_received(&server).await, 3);
        assert_eq!(
            app.environment_state
                .dag_runs("prod", &dag_id)
                .unwrap()
                .len(),
            1
        );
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
        let run = DagRunKey::new("etl", "monday");
        let load = TaskInstanceKey::new(run.clone(), "load", -1);
        cache(
            &mut app,
            Fetched::TaskInstances {
                run,
                task_instances: vec![TaskInstance {
                    task_id: load.task_id.clone(),
                    map_index: -1,
                    try_number: 1,
                    state: Some(TaskInstanceState::Success),
                    ..Default::default()
                }],
            },
        );
        let refresh = || Refresh::TaskLogs {
            task_instance: load.clone(),
            latest_try: 1,
        };
        let mut dispatcher = Dispatcher::default();

        dispatcher.send(&mut app, refresh());
        app.environment_state.open_logs("prod", &load);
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

        dispatcher.send(&mut app, Refresh::Dags);

        assert_eq!(app.navigation.level(), Level::Environments);
        assert!(matches!(app.configs.popup, Popup::Error(_)));
        assert!(!dispatcher.is_loading());
    }

    #[tokio::test]
    async fn failed_runs_are_counted_in_every_environment() {
        let server = MockServer::start().await;
        let count = json!({ "dag_runs": [], "total_entries": 312 });
        answer("GET", "dags/~/dagRuns", 200, count, Duration::ZERO)
            .mount(&server)
            .await;
        let config = FlowrsConfig::parse_toml(&format!(
            r#"
            [[servers]]
            name = "prod"
            endpoint = "{0}"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"

            [[servers]]
            name = "dev"
            endpoint = "{0}/nothing-here"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"
            "#,
            server.uri()
        ))
        .unwrap();
        let servers = config.servers.clone();
        let mut app = App::new(config);
        for server in &servers {
            app.environment_state.connect(server).unwrap();
        }
        let mut dispatcher = Dispatcher::default();
        // The last cell before the border.
        let count_of = |app: &mut App, name: &str| {
            let area = Rect::new(0, 0, 120, 8);
            let mut buf = Buffer::empty(area);
            app.configs.render(area, &mut buf);
            let cells: Vec<&str> = buf.content().iter().map(Cell::symbol).collect();
            let rows = cells.chunks(120).map(<[&str]>::concat);
            let row = rows.into_iter().find(|row| row.contains(name)).unwrap();
            row.split_whitespace().nth_back(1).unwrap().to_string()
        };

        dispatcher.send(&mut app, Refresh::FailedRuns);
        assert_eq!(count_of(&mut app, "prod"), "...");
        finish(&mut dispatcher, &mut app).await;

        assert_eq!(count_of(&mut app, "prod"), "312");
        assert_eq!(count_of(&mut app, "dev"), "error");
        assert!(matches!(app.configs.popup, Popup::None), "no error popup");
    }

    #[tokio::test]
    async fn unreadable_failed_runs_say_why() {
        let server = MockServer::start().await;
        let at = |environment: &str| format!("/{environment}/api/v1/dags/~/dagRuns");
        // As Airflow 2 answers.
        let rejected = json!({ "detail": null, "status": 401, "title": "Unauthorized" });
        let leaking = json!({ "detail": "no route to http://alice:s3cret@db/x" });
        for (environment, answer) in [
            (
                "expired",
                ResponseTemplate::new(401).set_body_json(rejected),
            ),
            (
                "page",
                ResponseTemplate::new(200).set_body_string("<!doctype html>\n<html>"),
            ),
            ("leaking", ResponseTemplate::new(500).set_body_json(leaking)),
        ] {
            Mock::given(path(at(environment)))
                .respond_with(answer)
                .mount(&server)
                .await;
        }
        // Nothing listens on a port that was just given back.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let down = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);

        for (endpoint, reason) in [
            (
                format!("{}/expired", server.uri()),
                "HTTP 401: Unauthorized",
            ),
            (
                format!("{}/page", server.uri()),
                "the answer is not from the Airflow API",
            ),
            (
                format!("{}/leaking", server.uri()),
                "HTTP 500: no route to http://***@db/x",
            ),
            // The rest differs between systems.
            (down, "refused"),
        ] {
            let mut app = app_for(&server);
            let mut config = app.configs.table.all()[0].clone();
            config.endpoint = endpoint;
            app.environment_state.environments.clear();
            app.environment_state.connect(&config).unwrap();
            let mut dispatcher = Dispatcher::default();
            dispatcher.send(&mut app, Refresh::FailedRuns);
            finish(&mut dispatcher, &mut app).await;

            let area = Rect::new(0, 0, 160, 12);
            let mut buf = Buffer::empty(area);
            app.configs.render(area, &mut buf);
            let screen: String = buf.content().iter().map(Cell::symbol).collect();
            let shown = screen.split("could not be read: ").nth(1).unwrap();
            let shown = shown.split("  ").next().unwrap();
            if reason == "refused" {
                assert!(shown.contains(reason), "{shown}");
            } else {
                assert_eq!(shown, reason);
            }
            assert!(!screen.contains("s3cret"), "{screen}");
        }
    }

    #[tokio::test]
    async fn an_older_answer_on_failed_runs_does_not_replace_a_newer_one() {
        for (older, newer) in [(200, 200), (500, 200), (200, 500)] {
            older_failed_runs_are_dropped(older, newer).await;
        }
    }

    async fn older_failed_runs_are_dropped(older: u16, newer: u16) {
        let server = MockServer::start().await;
        let runs = |total| json!({ "dag_runs": [], "total_entries": total });
        let at = "dags/~/dagRuns";
        answer("GET", at, older, runs(5), Duration::from_millis(500))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        answer("GET", at, newer, runs(4), Duration::ZERO)
            .mount(&server)
            .await;
        let mut app = app_for(&server);
        let mut dispatcher = Dispatcher::default();

        dispatcher.send(&mut app, Refresh::FailedRuns);
        while requests_received(&server).await < 1 {
            sleep(Duration::from_millis(5)).await;
        }
        dispatcher.send(&mut app, Refresh::FailedRuns);
        finish(&mut dispatcher, &mut app).await;

        assert_eq!(requests_received(&server).await, 2);
        let shown = app.configs.failed_runs["prod"].as_ref();
        let total = shown.ok().map(|runs| runs.total);
        assert_eq!(total, (newer == 200).then_some(4), "{older} {newer}");
    }

    #[tokio::test]
    async fn a_failed_run_is_marked_in_its_own_environment() {
        for status in [200, 403] {
            let (prod, dev) = (MockServer::start().await, MockServer::start().await);
            let run = |id: &str| json!({ "dag_id": "etl", "dag_run_id": id, "state": "failed", "run_type": "manual", "external_trigger": true });
            let both = json!({ "dag_runs": [run("a"), run("b")], "total_entries": 2 });
            let only_b = json!({ "dag_runs": [run("b")], "total_entries": 1 });
            let at = "dags/~/dagRuns";
            // The second one starts before the mark, and is answered after it.
            answer("GET", at, 200, both.clone(), Duration::ZERO)
                .up_to_n_times(1)
                .mount(&dev)
                .await;
            answer("GET", at, 200, both.clone(), Duration::from_millis(300))
                .up_to_n_times(1)
                .mount(&dev)
                .await;
            let after = if status == 200 { only_b } else { both };
            answer("GET", at, 200, after, Duration::ZERO)
                .mount(&dev)
                .await;
            let mark = "dags/etl/dagRuns/a";
            answer("PATCH", mark, status, json!({}), Duration::from_millis(600))
                .expect(1)
                .mount(&dev)
                .await;

            // `prod` is the environment last opened.
            let mut app = app_for(&prod);
            let mut config = app.configs.table.all()[0].clone();
            config.name = "dev".to_string();
            config.endpoint = dev.uri();
            app.environment_state.connect(&config).unwrap();
            app.configs.table.set_items(vec![config]);
            app.go_back();
            assert_eq!(app.navigation.level(), Level::Environments);
            let failed = |app: &App| {
                let runs = app.configs.failed_runs["dev"].as_ref().unwrap();
                let ids = runs.dag_runs.iter().map(|run| run.dag_run_id.to_string());
                (ids.collect::<Vec<_>>().join(" "), runs.total)
            };
            let mut dispatcher = Dispatcher::default();
            dispatcher.send(&mut app, Refresh::FailedRuns);
            finish(&mut dispatcher, &mut app).await;
            assert_eq!(failed(&app), ("a b".to_string(), 2));

            dispatcher.send(&mut app, Refresh::FailedRuns);
            let mark = Action::MarkFailedRun {
                environment: "dev".to_string(),
                run: DagRunKey::new("etl", "a"),
                status: DagRunState::Success,
            };
            dispatcher.send(&mut app, mark);
            assert_eq!(failed(&app), ("b".to_string(), 1), "at once");
            assert_eq!(dispatcher.unfinished_changes(), 1);
            loop {
                let result = dispatcher.next_result().await.unwrap();
                let is_from_dev = result.0 == "dev";
                dispatcher.deliver(&mut app, result);
                if is_from_dev {
                    break;
                }
            }
            assert_eq!(failed(&app), ("b".to_string(), 1), "still marked");

            finish(&mut dispatcher, &mut app).await;
            let is_error = matches!(app.configs.popup, Popup::Error(_));
            if status == 200 {
                assert_eq!(failed(&app), ("b".to_string(), 1));
                assert!(!is_error);
            } else {
                assert_eq!(failed(&app), ("a b".to_string(), 2));
                assert!(is_error, "the user sees that it was rejected");
            }
            let patches = prod.received_requests().await.unwrap();
            assert!(patches.iter().all(|r| r.method.as_str() == "GET"));
        }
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
