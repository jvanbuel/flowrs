mod breadcrumb;
mod outcome;
mod sync;

pub mod environment_state;

pub use outcome::Outcome;

use crate::app::events::custom::FlowrsEvent;
use crate::app::model::dagruns::DagRunModel;
use crate::app::model::dags::DagModel;
use crate::app::model::popup::error::ErrorPopup;
use crate::app::model::popup::warning::WarningPopup;
use crate::app::model::Model;
use crate::app::navigation::{Level, Move, Navigation, Selection};
use crate::app::worker::{Request, WorkerMessage};
use environment_state::{EnvironmentStateContainer, FetchTicket, Fetched, Patch, PatchId};
use flowrs_config::FlowrsConfig;
use throbber_widgets_tui::ThrobberState;

use super::model::config::FailedRun;
use super::model::{config::ConfigModel, logs::LogModel, taskinstances::TaskInstanceModel};

/// Ticks between two health checks of every environment: 30 seconds at the
/// 200 ms tick. Under the 60 seconds a token or cookie command's output is
/// cached for, so those commands run on every other check at most.
const HEALTH_POLL_TICKS: u32 = 150;

#[derive(Debug)]
pub struct App {
    pub config: FlowrsConfig,
    pub environment_state: EnvironmentStateContainer,
    pub navigation: Navigation,
    pub dags: DagModel,
    pub configs: ConfigModel,
    pub dagruns: DagRunModel,
    pub task_instances: TaskInstanceModel,
    pub logs: LogModel,
    pub ticks: u32,
    /// Ticks between two polls of the level on screen.
    poll_tick_multiplier: u32,
    /// Ticks since the level on screen was last polled.
    ticks_since_poll: u32,
    /// Ticks since the environments' health was last checked.
    ticks_since_health_poll: u32,
    pub loading: bool,
    pub throbber_state: ThrobberState,
    /// Global warning popup shown on startup (e.g., legacy config conflict)
    pub warning_popup: Option<WarningPopup>,
    /// Whether the terminal window has focus (used to pause refreshes when unfocused)
    pub focused: bool,
}

impl App {
    #[allow(dead_code, reason = "constructor used only in tests")]
    pub fn new(config: FlowrsConfig) -> Self {
        Self::new_with_errors_and_warnings(config, vec![], vec![])
    }

    pub fn new_with_errors_and_warnings(
        config: FlowrsConfig,
        errors: Vec<String>,
        warnings: Vec<String>,
    ) -> Self {
        let servers = config.servers.clone();
        let active_server = config
            .active_server
            .clone()
            .filter(|name| servers.iter().any(|server| &server.name == name));

        let warning_popup = if warnings.is_empty() {
            None
        } else {
            Some(WarningPopup::new(warnings))
        };

        let poll_tick_multiplier = config.poll_tick_multiplier();

        Self {
            config,
            environment_state: EnvironmentStateContainer::new(),
            navigation: Navigation::new(active_server),
            dags: DagModel::default(),
            configs: ConfigModel::new_with_errors(&servers, errors),
            dagruns: DagRunModel::default(),
            task_instances: TaskInstanceModel::default(),
            logs: LogModel::default(),
            ticks: 0,
            poll_tick_multiplier,
            ticks_since_poll: 0,
            // Due at once, so the first tick on the environments level checks.
            ticks_since_health_poll: HEALTH_POLL_TICKS,
            loading: true,
            throbber_state: ThrobberState::default(),
            warning_popup,
            focused: true,
        }
    }

    /// Route an event to the currently active panel's `update`. Every
    /// `poll_tick_multiplier`th tick also polls the level on screen.
    pub fn update_active_panel(
        &mut self,
        event: &FlowrsEvent,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        if matches!(event, FlowrsEvent::Tick) {
            self.ticks_since_poll += 1;
            if self.ticks_since_poll < self.poll_tick_multiplier {
                return (Some(FlowrsEvent::Tick), vec![]);
            }
            self.ticks_since_poll = 0;
            return (Some(FlowrsEvent::Tick), self.navigation.poll_messages());
        }

        // Taking `&mut self` lets the panel field and `navigation` be borrowed
        // as disjoint fields, so the path does not need to be cloned per event.
        let path = self.navigation.path();
        match self.navigation.level() {
            Level::Environments => self.configs.update(event, path),
            Level::Dags => self.dags.update(event, path),
            Level::DagRuns => self.dagruns.update(event, path),
            Level::TaskInstances => self.task_instances.update(event, path),
            Level::Logs => self.logs.update(event, path),
        }
    }

    /// A health check for every environment that has a client, each bound to
    /// its own environment. Due every `HEALTH_POLL_TICKS` ticks, and sent
    /// only while the environments level is on screen.
    pub fn poll_health(&mut self, event: &FlowrsEvent) -> Vec<Request> {
        if !matches!(event, FlowrsEvent::Tick) {
            return vec![];
        }
        self.ticks_since_health_poll = self.ticks_since_health_poll.saturating_add(1);
        if self.navigation.level() != Level::Environments
            || self.ticks_since_health_poll < HEALTH_POLL_TICKS
        {
            return vec![];
        }
        self.ticks_since_health_poll = 0;
        self.environment_state
            .environments
            .keys()
            .map(|environment| Request {
                environment: Some(environment.to_string()),
                message: WorkerMessage::CheckHealth,
            })
            .collect()
    }

    /// Show an error popup on whichever panel is currently active.
    pub fn show_error(&mut self, errors: Vec<String>) {
        match self.navigation.level() {
            Level::Environments => self.configs.popup.show_error(errors),
            Level::Dags => self.dags.popup.show_error(errors),
            Level::DagRuns => self.dagruns.popup.show_error(errors),
            Level::TaskInstances => self.task_instances.popup.show_error(errors),
            Level::Logs => self.logs.error_popup = Some(ErrorPopup::from_strings(errors)),
        }
    }

    /// Move forward onto the item under the active panel's cursor, and
    /// return the refreshes the new level needs.
    pub fn go_forward(&mut self) -> Vec<WorkerMessage> {
        if self.navigation.level() == Level::Environments {
            if let Some(failed) = self.configs.failed_run().cloned() {
                return self.go_to_failed_run(&failed);
            }
        }
        let selection = match self.navigation.level() {
            Level::Environments => self.configs.selection(),
            Level::Dags => self.dags.selection(),
            Level::DagRuns => self.dagruns.selection(),
            Level::TaskInstances => self.task_instances.selection(),
            Level::Logs => None,
        };
        let Some(selection) = selection else {
            return vec![];
        };

        if let Selection::Environment(name) = &selection {
            if let Err(e) = self.activate_environment(name) {
                self.configs.popup.show_error(vec![e.to_string()]);
                return vec![];
            }
        }

        let step = self.navigation.select(&selection);
        self.apply(&step);
        step.messages
    }

    /// Move from the failed runs of all environments onto one of them: walk
    /// down its environment, DAG and DAG run, as the user would, and return
    /// the refreshes of every level passed. Stays put, with an error, if the
    /// environment cannot be activated.
    fn go_to_failed_run(&mut self, failed: &FailedRun) -> Vec<WorkerMessage> {
        if let Err(e) = self.activate_environment(&failed.environment) {
            self.configs.popup.show_error(vec![e.to_string()]);
            return vec![];
        }
        let mut messages = vec![];
        for selection in [
            Selection::Environment(failed.environment.clone()),
            Selection::Dag(failed.run.dag_id.clone()),
            Selection::DagRun(failed.run.dag_run_id.clone()),
        ] {
            let step = self.navigation.select(&selection);
            self.apply(&step);
            messages.extend(step.messages);
        }
        messages
    }

    /// Move back one level.
    pub fn go_back(&mut self) {
        let step = self.navigation.back();
        self.apply(&step);
    }

    /// Store a fetch result in the environment that requested it, and show it
    /// if that environment is the active one.
    pub fn apply_fetched(&mut self, ticket: &FetchTicket, fetched: Fetched) {
        let level = match &fetched {
            Fetched::Dags(_) | Fetched::DagStats(_) => Level::Dags,
            Fetched::DagRuns { .. } => Level::DagRuns,
            Fetched::TaskInstances { .. } | Fetched::TaskGraph { .. } => Level::TaskInstances,
            Fetched::TaskLogs { .. } => Level::Logs,
        };
        if self.environment_state.apply(ticket, fetched) {
            self.sync_panel(level);
        }
    }

    /// Show a change the user made before the server confirms it. Pass the
    /// returned id to `settle` with the server's answer.
    pub fn patch(&mut self, environment: &str, patch: Patch) -> PatchId {
        let level = patch_level(&patch);
        let id = self.environment_state.patch(environment, patch);
        if self.is_showing(environment) {
            self.sync_panel(level);
        }
        id
    }

    /// Record the server's answer to a patched change; a rejected change is
    /// undone on screen.
    pub fn settle(&mut self, environment: &str, id: PatchId, succeeded: bool) {
        self.environment_state.settle(environment, id, succeeded);
        if self.is_showing(environment) {
            self.sync_panel(self.navigation.level());
        }
    }

    /// Whether `environment` is the one on screen. A worker result for any
    /// other environment must not reach the panels or popups.
    pub fn is_showing(&self, environment: &str) -> bool {
        self.environment_state.active_environment.as_deref() == Some(environment)
    }

    /// Make the environment the active one, creating its client if needed.
    fn activate_environment(&mut self, name: &str) -> anyhow::Result<()> {
        let config = self
            .configs
            .table
            .all()
            .iter()
            .find(|config| config.name == name)
            .ok_or_else(|| anyhow::anyhow!("Configuration '{name}' not found"))?;
        self.environment_state.activate(config)?;
        self.config.active_server = Some(name.to_string());
        Ok(())
    }

    /// Reset the view state of every level the move changed, then show the
    /// current level from the cache.
    fn apply(&mut self, step: &Move) {
        if let Some(changed_at) = step.changed_at {
            if changed_at <= Level::Dags {
                self.dags.reset_view();
            }
            if changed_at <= Level::DagRuns {
                self.dagruns.reset_view();
            }
            if changed_at <= Level::TaskInstances {
                self.task_instances.reset_view();
            }
            if changed_at <= Level::Logs {
                self.logs.reset_view();
            }
        }
        if self.navigation.level() == Level::Logs {
            let path = self.navigation.path();
            if let (Some(dag_id), Some(dag_run_id), Some(task_id), Some(map_index)) = (
                path.dag_id(),
                path.dag_run_id(),
                path.task_id(),
                path.map_index(),
            ) {
                self.environment_state
                    .open_logs(dag_id, dag_run_id, task_id, map_index);
            }
        }
        self.sync_panel(self.navigation.level());
    }
}

/// The level whose rows a patch changes.
const fn patch_level(patch: &Patch) -> Level {
    match patch {
        Patch::DagPaused { .. } => Level::Dags,
        Patch::DagRunState { .. } => Level::DagRuns,
        Patch::TaskInstanceState { .. } => Level::TaskInstances,
    }
}

#[cfg(test)]
mod tests {
    use flowrs_config::FlowrsConfig;

    use super::{App, Outcome};
    use crate::airflow::graph::TaskGraph;
    use crate::airflow::model::common::{Dag, DagRun, DagRunState};
    use crate::app::model::Popup;
    use crate::app::navigation::Level;
    use crate::app::state::environment_state::{Fetched, Patch};

    const CONFIG: &str = r#"
        active_server = "prod"

        [[servers]]
        name = "prod"
        endpoint = "http://localhost:8080"
        [servers.auth.Basic]
        username = "airflow"
        password = "airflow"

        [[servers]]
        name = "dev"
        endpoint = "http://localhost:8081"
        [servers.auth.Basic]
        username = "airflow"
        password = "airflow"

        [[servers]]
        name = "broken"
        endpoint = "http://airflow.example.com"
        [servers.auth.Cookie]
        cookie = "session=abc123"
    "#;

    fn dag(dag_id: &str) -> Dag {
        Dag {
            dag_id: dag_id.into(),
            ..Default::default()
        }
    }

    fn dag_run(dag_id: &str, dag_run_id: &str) -> DagRun {
        DagRun {
            dag_id: dag_id.into(),
            dag_run_id: dag_run_id.into(),
            ..Default::default()
        }
    }

    /// An app on the DAG list of `prod`, whose cache holds DAGs `a` and `b`,
    /// each with one run.
    fn app_on_dag_list() -> App {
        let mut app = App::new(FlowrsConfig::parse_toml(CONFIG).unwrap());
        let prod = app.configs.table.all()[0].clone();
        app.environment_state.activate(&prod).unwrap();
        fetch(&mut app, Fetched::Dags(vec![dag("a"), dag("b")]));
        fetch_runs(&mut app, "a", vec![dag_run("a", "run_a")]);
        fetch_runs(&mut app, "b", vec![dag_run("b", "run_b")]);
        app
    }

    /// Deliver a fetch result for `prod`, as the worker does.
    fn fetch(app: &mut App, fetched: Fetched) {
        let ticket = app.environment_state.begin_fetch("prod");
        app.apply_fetched(&ticket, fetched);
    }

    fn fetch_runs(app: &mut App, dag_id: &str, dag_runs: Vec<DagRun>) {
        fetch(
            app,
            Fetched::DagRuns {
                dag_id: dag_id.into(),
                dag_runs,
            },
        );
    }

    fn put_cursor_on(app: &mut App, row: usize) {
        let table_state = match app.navigation.level() {
            Level::Environments => app.configs.table.state_mut(),
            Level::Dags => app.dags.table.state_mut(),
            Level::DagRuns => app.dagruns.table.state_mut(),
            Level::TaskInstances => app.task_instances.table.state_mut(),
            Level::Logs => unreachable!("the log view has no rows"),
        };
        table_state.select(Some(row));
    }

    #[test]
    fn entering_another_dag_does_not_show_the_previous_dags_task_graph() {
        let mut app = app_on_dag_list();
        fetch(
            &mut app,
            Fetched::TaskGraph {
                dag_id: "a".into(),
                graph: TaskGraph::default(),
            },
        );
        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.go_forward();
        assert!(app.task_instances.task_graph.is_some());

        app.go_back();
        app.go_back();
        put_cursor_on(&mut app, 1);
        app.go_forward();
        app.go_forward();

        assert_eq!(
            app.navigation.path().dag_run_id().map(|id| &**id),
            Some("run_b")
        );
        assert!(app.task_instances.task_graph.is_none());
    }

    #[test]
    fn entering_a_dag_puts_the_cursor_on_its_first_run() {
        let mut app = app_on_dag_list();
        fetch_runs(
            &mut app,
            "b",
            vec![dag_run("b", "run_b1"), dag_run("b", "run_b2")],
        );
        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.go_back();

        put_cursor_on(&mut app, 1);
        app.go_forward();

        assert_eq!(app.dagruns.table.selected_position(), Some(0));
    }

    #[test]
    fn results_for_an_environment_the_user_left_are_not_shown() {
        let mut app = app_on_dag_list();
        assert!(app.is_showing("prod"));
        app.go_back();
        put_cursor_on(&mut app, 1);
        app.go_forward();

        assert!(!app.is_showing("prod"));
        assert!(app.is_showing("dev"));
    }

    #[test]
    fn health_is_checked_per_environment_while_the_environments_are_on_screen() {
        use crate::app::events::custom::FlowrsEvent;

        let mut app = app_on_dag_list();
        let dev = app.configs.table.all()[1].clone();
        app.environment_state.activate(&dev).unwrap();

        // On the DAG list nothing is checked.
        assert!(app.poll_health(&FlowrsEvent::Tick).is_empty());

        app.go_back();
        let mut checked: Vec<String> = app
            .poll_health(&FlowrsEvent::Tick)
            .into_iter()
            .map(|request| format!("{:?} for {:?}", request.message, request.environment))
            .collect();
        checked.sort();
        assert_eq!(
            checked,
            [
                r#"CheckHealth for Some("dev")"#,
                r#"CheckHealth for Some("prod")"#
            ]
        );
        // The next check waits for the interval.
        assert!(app.poll_health(&FlowrsEvent::Tick).is_empty());
    }

    #[test]
    fn health_of_an_environment_that_is_not_active_reaches_its_row() {
        use crate::airflow::model::common::Health;

        let mut app = app_on_dag_list();
        let dev = app.configs.table.all()[1].clone();
        app.environment_state.activate(&dev).unwrap();
        app.environment_state.set_active_environment("prod".into());

        app.receive("dev", Outcome::Health(Health::Unreachable, vec![]));

        assert_eq!(app.configs.health.get("dev"), Some(&Health::Unreachable));
        assert_eq!(app.configs.health.get("prod"), Some(&Health::Loading));
        // "broken" has no client, so it has no entry and shows as down.
        assert_eq!(app.configs.health.get("broken"), None);
        assert_eq!(shown_error(&app), None);
    }

    /// A run of `dag_id` that failed at `hour` o'clock.
    fn failed(dag_id: &str, dag_run_id: &str, hour: u8) -> DagRun {
        DagRun {
            end_date: Some(
                time::macros::datetime!(2026-01-01 0:00 UTC)
                    .replace_hour(hour)
                    .unwrap(),
            ),
            state: DagRunState::Failed,
            ..dag_run(dag_id, dag_run_id)
        }
    }

    /// An app on the environment list, where health checks found failed
    /// runs `r2` and `r1` of DAG `a` in `prod` and `r3` of DAG `b` in `dev`.
    fn app_with_failed_runs() -> App {
        use crate::airflow::model::common::Health;

        let mut app = app_on_dag_list();
        let dev = app.configs.table.all()[1].clone();
        app.environment_state.activate(&dev).unwrap();
        app.environment_state.set_active_environment("prod".into());
        app.go_back();
        let found = |count| Health::Reachable {
            failed_runs: Some(count),
            running_runs: Some(0),
            import_errors: Some(0),
        };
        app.receive(
            "prod",
            Outcome::Health(found(2), vec![failed("a", "r2", 10), failed("a", "r1", 8)]),
        );
        app.receive("dev", Outcome::Health(found(1), vec![failed("b", "r3", 9)]));
        app
    }

    fn listed_failed_runs(app: &App) -> Vec<(String, String)> {
        app.configs
            .failed_runs
            .all()
            .iter()
            .map(|failed| {
                (
                    failed.environment.clone(),
                    failed.run.dag_run_id.to_string(),
                )
            })
            .collect()
    }

    fn row(environment: &str, dag_run_id: &str) -> (String, String) {
        (environment.to_string(), dag_run_id.to_string())
    }

    #[test]
    fn failed_runs_of_all_environments_are_listed_latest_first() {
        let app = app_with_failed_runs();
        assert_eq!(
            listed_failed_runs(&app),
            [row("prod", "r2"), row("dev", "r3"), row("prod", "r1")]
        );
    }

    #[test]
    fn an_unreachable_environment_lists_nothing_and_leaves_the_others() {
        use crate::airflow::model::common::Health;

        let mut app = app_with_failed_runs();
        app.receive("dev", Outcome::Health(Health::Unreachable, vec![]));

        assert_eq!(
            listed_failed_runs(&app),
            [row("prod", "r2"), row("prod", "r1")]
        );
    }

    #[test]
    fn the_cursor_returns_when_the_failed_runs_come_back() {
        use crate::airflow::model::common::Health;

        let mut app = app_with_failed_runs();
        app.configs.showing_failed_runs = true;
        assert!(app.configs.failed_run().is_some());

        for environment in ["prod", "dev"] {
            app.receive(environment, Outcome::Health(Health::Unreachable, vec![]));
        }
        assert_eq!(app.configs.failed_run(), None);
        app.receive(
            "dev",
            Outcome::Health(Health::Loading, vec![failed("b", "r3", 9)]),
        );

        assert!(app.configs.failed_run().is_some());
    }

    #[test]
    fn entering_a_failed_run_walks_down_to_its_task_instances() {
        let mut app = app_with_failed_runs();
        app.configs.showing_failed_runs = true;
        app.configs.failed_runs.state_mut().select(Some(1));

        let messages: Vec<String> = app.go_forward().iter().map(|m| format!("{m:?}")).collect();

        assert_eq!(app.navigation.level(), Level::TaskInstances);
        let path = app.navigation.path();
        assert_eq!(path.environment().map(String::as_str), Some("dev"));
        assert_eq!(path.dag_id().map(|id| &**id), Some("b"));
        assert_eq!(path.dag_run_id().map(|id| &**id), Some("r3"));
        assert!(app.is_showing("dev"));
        assert_eq!(app.config.active_server.as_deref(), Some("dev"));
        // Every level passed is refreshed, as if the user had walked there.
        let kinds: Vec<&str> = messages
            .iter()
            .map(|m| m.split([' ', '{']).next().unwrap())
            .collect();
        assert_eq!(
            kinds,
            [
                "UpdateDagsAndStats",
                "UpdateDagRuns",
                "UpdateTasks",
                "UpdateTaskInstances"
            ]
        );

        // Esc walks back up the normal way, to the view the user left.
        app.go_back();
        assert_eq!(app.navigation.level(), Level::DagRuns);
        app.go_back();
        assert_eq!(app.navigation.level(), Level::Dags);
        app.go_back();
        assert_eq!(app.navigation.level(), Level::Environments);
        assert!(app.configs.showing_failed_runs);
    }

    #[test]
    fn a_failed_run_of_an_environment_that_cannot_be_activated_is_not_entered() {
        use crate::app::model::config::FailedRun;

        let mut app = app_with_failed_runs();
        app.configs.showing_failed_runs = true;
        // "broken" has no client, so only a row put here can name it.
        app.configs.failed_runs.set_items(vec![FailedRun {
            environment: "broken".to_string(),
            run: failed("a", "r1", 8),
        }]);

        let messages = app.go_forward();

        assert!(messages.is_empty());
        assert_eq!(app.navigation.level(), Level::Environments);
        assert!(app.is_showing("prod"));
        assert!(matches!(app.configs.popup, Popup::Error(_)));
    }

    /// The messages the next poll of the level on screen sends.
    fn next_poll(app: &mut App) -> Vec<String> {
        for _ in 1..app.poll_tick_multiplier {
            let (_, messages) =
                app.update_active_panel(&crate::app::events::custom::FlowrsEvent::Tick);
            assert!(messages.is_empty(), "polled before the interval ended");
        }
        let (_, messages) = app.update_active_panel(&crate::app::events::custom::FlowrsEvent::Tick);
        messages.iter().map(|m| format!("{m:?}")).collect()
    }

    #[test]
    fn the_level_on_screen_is_polled_once_per_interval() {
        let mut app = app_on_dag_list();
        assert_eq!(next_poll(&mut app), ["UpdateDagsAndStats"]);

        put_cursor_on(&mut app, 0);
        app.go_forward();
        assert_eq!(
            next_poll(&mut app),
            [r#"UpdateDagRuns { dag_id: DagId("a") }"#]
        );

        // The task list changes only with the DAG, so only entering the run
        // fetches it.
        put_cursor_on(&mut app, 0);
        let entered: Vec<String> = app.go_forward().iter().map(|m| format!("{m:?}")).collect();
        assert!(entered[0].starts_with("UpdateTasks"), "{entered:?}");
        let polled = next_poll(&mut app);
        assert_eq!(polled.len(), 1, "{polled:?}");
        assert!(polled[0].starts_with("UpdateTaskInstances"), "{polled:?}");
    }

    #[test]
    fn switching_environment_activates_it_and_shows_its_dags() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.go_back();
        app.go_back();
        assert_eq!(app.navigation.level(), Level::Environments);

        put_cursor_on(&mut app, 1);
        let messages = app.go_forward();

        assert_eq!(app.navigation.level(), Level::Dags);
        assert_eq!(
            app.environment_state.active_environment.as_deref(),
            Some("dev")
        );
        assert_eq!(app.config.active_server.as_deref(), Some("dev"));
        assert_eq!(app.dags.table.all(), []);
        assert_eq!(app.navigation.path().dag_id(), None);
        assert_eq!(
            messages
                .iter()
                .map(|m| format!("{m:?}"))
                .collect::<Vec<_>>(),
            ["UpdateDagsAndStats"]
        );
    }

    #[test]
    fn an_environment_whose_client_cannot_be_built_is_not_entered() {
        let mut app = app_on_dag_list();
        app.go_back();

        put_cursor_on(&mut app, 2);
        let messages = app.go_forward();

        assert!(messages.is_empty());
        assert_eq!(app.navigation.level(), Level::Environments);
        assert_eq!(
            app.environment_state.active_environment.as_deref(),
            Some("prod")
        );
        assert!(matches!(app.configs.popup, Popup::Error(_)));
    }

    #[test]
    fn a_marked_run_stays_marked_on_screen_when_a_stale_refresh_arrives() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        let in_flight = app.environment_state.begin_fetch("prod");

        app.patch(
            "prod",
            Patch::DagRunState {
                dag_id: "a".into(),
                dag_run_id: "run_a".into(),
                state: DagRunState::Failed,
            },
        );
        app.apply_fetched(
            &in_flight,
            Fetched::DagRuns {
                dag_id: "a".into(),
                dag_runs: vec![dag_run("a", "run_a")],
            },
        );

        let shown = app.dagruns.table.current().map(|run| run.state.clone());
        assert_eq!(shown, Some(DagRunState::Failed));
    }

    /// The error popup on the panel the user is on, if one is open.
    fn shown_error(app: &App) -> Option<Vec<String>> {
        fn popup_errors<T>(popup: &Popup<T>) -> Option<Vec<String>> {
            match popup {
                Popup::Error(error) => Some(error.errors.clone()),
                _ => None,
            }
        }
        match app.navigation.level() {
            Level::Environments => popup_errors(&app.configs.popup),
            Level::Dags => popup_errors(&app.dags.popup),
            Level::DagRuns => popup_errors(&app.dagruns.popup),
            Level::TaskInstances => popup_errors(&app.task_instances.popup),
            Level::Logs => app.logs.error_popup.as_ref().map(|e| e.errors.clone()),
        }
    }

    #[test]
    fn a_failure_shows_on_the_panel_the_user_is_on() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();

        app.receive("prod", Outcome::Failed(vec!["mark failed".into()]));

        assert_eq!(app.navigation.level(), Level::DagRuns);
        assert_eq!(shown_error(&app), Some(vec!["mark failed".to_string()]));
    }

    #[test]
    fn a_failure_in_an_environment_the_user_left_is_not_shown() {
        let mut app = app_on_dag_list();

        app.receive("dev", Outcome::Failed(vec!["dev is down".into()]));

        assert_eq!(shown_error(&app), None);
    }

    #[test]
    fn dag_code_shows_only_while_its_environment_is_on_screen() {
        let mut app = app_on_dag_list();

        app.receive("dev", Outcome::DagCode("from dev".into()));
        assert!(app.dags.dag_code.is_none());

        app.receive("prod", Outcome::DagCode("from prod".into()));
        assert!(app.dags.dag_code.is_some());
    }

    #[test]
    fn the_trigger_form_opens_on_the_panel_the_user_is_on() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.receive(
            "prod",
            Outcome::DagParams {
                dag_id: "a".into(),
                params: Some(serde_json::json!({})),
            },
        );

        app.receive("prod", Outcome::TriggerForm { dag_id: "a".into() });

        assert!(matches!(app.dagruns.popup, Popup::Custom(_)));
        assert!(matches!(app.dags.popup, Popup::None));
    }

    #[test]
    fn params_of_an_environment_the_user_left_are_still_cached() {
        let mut app = app_on_dag_list();
        let dev = app.configs.table.all()[1].clone();
        app.environment_state.activate(&dev).unwrap();
        app.environment_state.active_environment = Some("prod".into());

        app.receive(
            "dev",
            Outcome::DagParams {
                dag_id: "a".into(),
                params: Some(serde_json::json!({ "day": "monday" })),
            },
        );

        let dev_params = &app.environment_state.environments["dev"].dag_params;
        assert!(dev_params.contains_key(&crate::airflow::model::common::DagId::from("a")));
    }

    #[test]
    fn a_gantt_chart_shows_only_for_the_run_on_screen() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.go_forward();
        assert_eq!(app.navigation.level(), Level::TaskInstances);
        let gantt_for = |dag_run_id: &str| Outcome::Gantt {
            dag_id: "a".into(),
            dag_run_id: dag_run_id.into(),
            gantt: crate::airflow::model::common::GanttData::from_task_instances(&[
                crate::airflow::model::common::TaskInstance {
                    task_id: "extract".into(),
                    ..Default::default()
                },
            ]),
        };

        app.receive("prod", gantt_for("another_run"));
        assert!(app.task_instances.gantt_data.task_tries.is_empty());

        app.receive("prod", gantt_for("run_a"));
        assert!(!app.task_instances.gantt_data.task_tries.is_empty());
    }

    #[test]
    fn opening_a_task_instances_logs_fetches_its_complete_tries_again() {
        use crate::airflow::model::common::{Log, TaskInstance, TaskInstanceState};
        use crate::app::state::environment_state::LogTry;

        let mut app = app_on_dag_list();
        fetch(
            &mut app,
            Fetched::TaskInstances {
                dag_id: "a".into(),
                dag_run_id: "run_a".into(),
                task_instances: vec![TaskInstance {
                    dag_id: "a".into(),
                    dag_run_id: "run_a".into(),
                    task_id: "extract".into(),
                    map_index: -1,
                    try_number: 1,
                    state: Some(TaskInstanceState::Success),
                    ..Default::default()
                }],
            },
        );
        let complete = LogTry {
            try_number: 1,
            complete: true,
        };
        fetch(
            &mut app,
            Fetched::TaskLogs {
                dag_id: "a".into(),
                dag_run_id: "run_a".into(),
                task_id: "extract".into(),
                map_index: -1,
                logs: vec![(
                    complete,
                    Log {
                        continuation_token: None,
                        content: "*** Could not read served logs".into(),
                    },
                )],
            },
        );
        let tries_to_fetch = |app: &App| {
            app.environment_state.log_tries_to_fetch(
                "prod",
                &"a".into(),
                &"run_a".into(),
                &"extract".into(),
                -1,
                1,
            )
        };
        assert_eq!(tries_to_fetch(&app), []);

        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.go_forward();
        app.go_forward();

        assert_eq!(app.navigation.level(), Level::Logs);
        assert_eq!(tries_to_fetch(&app), [complete]);
    }
}
