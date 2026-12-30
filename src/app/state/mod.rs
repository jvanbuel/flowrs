mod breadcrumb;
mod outcome;
mod sync;

pub mod environment_state;
#[cfg(test)]
mod fixtures;
pub mod pending;
pub mod task_logs;

pub use outcome::Outcome;

use std::collections::HashMap;

use crate::airflow::model::common::DagRunState;
use crate::app::events::custom::FlowrsEvent;
use crate::app::model::dagruns::DagRunModel;
use crate::app::model::dags::DagModel;
use crate::app::model::popup::confirm::ConfirmPopup;
use crate::app::model::popup::warning::WarningPopup;
use crate::app::model::Panel;
use crate::app::navigation::{Level, Move, Navigation, Path, Selection};
use crate::app::worker::{Refresh, WorkerMessage};
use environment_state::{EnvironmentStateContainer, FetchTicket, Fetched, RunWindow};
use flowrs_airflow::managed_services::expand::Discovery;
use flowrs_airflow::AirflowError;
use flowrs_config::{AirflowConfig, FlowrsConfig};
use pending::{Patch, PatchId};
use throbber_widgets_tui::ThrobberState;

use super::model::{config::ConfigModel, logs::LogModel, taskinstances::TaskInstanceModel};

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
    pub throbber_state: ThrobberState,
    /// Global warning popup shown on startup (e.g., legacy config conflict)
    pub warning_popup: Option<WarningPopup>,
    /// Asks whether to quit while changes have not finished
    pub quit_popup: Option<ConfirmPopup>,
    /// Whether the terminal window has focus (used to pause refreshes when unfocused)
    pub focused: bool,
}

impl App {
    #[allow(dead_code, reason = "constructor used only in tests")]
    pub fn new(config: FlowrsConfig) -> Self {
        Self::new_with_discovery_and_warnings(config, Discovery::default(), vec![])
    }

    /// `config` holds the servers in the config file, and `discovery` those of
    /// managed services; the environments panel lists both.
    pub fn new_with_discovery_and_warnings(
        config: FlowrsConfig,
        discovery: Discovery,
        warnings: Vec<String>,
    ) -> Self {
        let servers = with_discovered(config.servers.clone(), discovery.servers);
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

        let mut app = Self {
            config,
            environment_state: EnvironmentStateContainer::new(),
            navigation: Navigation::new(active_server),
            dags: DagModel::default(),
            configs: ConfigModel::new(&servers),
            dagruns: DagRunModel::default(),
            task_instances: TaskInstanceModel::default(),
            logs: LogModel::default(),
            ticks: 0,
            poll_tick_multiplier,
            // Due at once, so the first tick loads the level flowrs opens on.
            ticks_since_poll: poll_tick_multiplier,
            throbber_state: ThrobberState::default(),
            warning_popup,
            quit_popup: None,
            focused: true,
        };
        // Startup errors (such as a managed service that could not be
        // discovered) show on whichever panel the app opens on.
        if !discovery.errors.is_empty() {
            app.show_error(discovery.errors);
        }
        app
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
            let refreshes = self.navigation.poll_refreshes();
            return (
                Some(FlowrsEvent::Tick),
                refreshes.into_iter().map(Into::into).collect(),
            );
        }

        let window = self.dagruns.window();
        let (panel, path) = self.active_panel();
        let (event, mut messages) = panel.update(event, path);
        // Another state in the filter, or scrolling down, needs other runs.
        self.dagruns.update_limit(&window);
        if self.dagruns.window() != window {
            self.sync_panel(Level::DagRuns);
            if let Some(dag_id) = self.navigation.path().dag_id().cloned() {
                messages.push(Refresh::DagRuns { dag_id }.into());
            }
        }
        (event, messages)
    }

    /// Which runs to fetch when `refresh` fetches DAG runs: those the runs
    /// panel needs if it shows this DAG, otherwise the newest.
    pub fn run_window(&self, environment: &str, refresh: &Refresh) -> Option<RunWindow> {
        let Refresh::DagRuns { dag_id } = refresh else {
            return None;
        };
        let selected = self.navigation.path().dag_id() == Some(dag_id);
        Some(if selected && self.is_showing(environment) {
            self.dagruns.window()
        } else {
            RunWindow::default()
        })
    }

    /// The panel on screen, and the path to what it shows.
    pub fn active_panel(&mut self) -> (&mut dyn Panel, &Path) {
        let panel: &mut dyn Panel = match self.navigation.level() {
            Level::Environments => &mut self.configs,
            Level::Dags => &mut self.dags,
            Level::DagRuns => &mut self.dagruns,
            Level::TaskInstances => &mut self.task_instances,
            Level::Logs => &mut self.logs,
        };
        (panel, self.navigation.path())
    }

    /// `text` with the credentials of any URL in it hidden, so that an error
    /// quoting a configured endpoint such as `http://user:secret@host/` can be
    /// logged and shown without the secret.
    pub fn redact_url_credentials(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find("://") {
            let (head, tail) = rest.split_at(at + 3);
            out.push_str(head);
            let end = tail
                .find(|c: char| c.is_whitespace() || c == '\'' || c == '"')
                .unwrap_or(tail.len());
            let (url, after) = tail.split_at(end);
            match url.rfind('@') {
                Some(at_sign) => {
                    out.push_str("***@");
                    out.push_str(&url[at_sign + 1..]);
                }
                None => out.push_str(url),
            }
            rest = after;
        }
        out.push_str(rest);
        out
    }

    /// Why a request failed, in one line, for where there is no room for the
    /// whole error.
    pub fn short_reason(error: &anyhow::Error) -> String {
        let cause = error.root_cause();
        let reason = match error.downcast_ref() {
            // A wrong endpoint can answer with a web page.
            _ if cause.is::<serde_json::Error>() => {
                "the answer is not from the Airflow API".to_string()
            }
            Some(AirflowError::Status { status, detail, .. }) => {
                let reason = match serde_json::from_str::<serde_json::Value>(detail) {
                    Ok(body) => ["detail", "title"]
                        .iter()
                        .find_map(|key| body.get(key)?.as_str())
                        .map_or_else(|| body.to_string(), ToString::to_string),
                    Err(_) if detail.trim_start().starts_with('<') => String::new(),
                    Err(_) => detail.clone(),
                };
                let separator = if reason.is_empty() { "" } else { ": " };
                format!("HTTP {status}{separator}{reason}")
            }
            // The error itself only says that sending failed.
            Some(AirflowError::Http { .. }) => cause.to_string(),
            _ => error.to_string(),
        };
        let reason = Self::redact_url_credentials(&reason);
        reason.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Call once the clients are built. When the client of the active server
    /// flowrs opened on could not be built (`failures` holds why, by server
    /// name) there is no environment to show, so open the environment list
    /// and say why, instead of a DAG list that polls with no environment.
    pub fn leave_unusable_server(&mut self, failures: &HashMap<String, String>) {
        let Some(name) = self.navigation.path().environment().cloned() else {
            return;
        };
        if self
            .environment_state
            .environments
            .contains_key(name.as_str())
        {
            return;
        }
        self.navigation = Navigation::new(None);
        let reason = failures
            .get(&name)
            .map_or_else(|| "no client was built".to_string(), Clone::clone);
        self.show_error(vec![format!("Failed to connect to '{name}': {reason}")]);
    }

    /// Show an error popup on whichever panel is currently active.
    pub fn show_error(&mut self, errors: Vec<String>) {
        self.active_panel().0.show_error(errors);
    }

    /// Move forward onto the item under the active panel's cursor, and
    /// return the refreshes the new level needs.
    pub fn go_forward(&mut self) -> Vec<Refresh> {
        let Some(selection) = self.active_panel().0.selection() else {
            return vec![];
        };

        if let Selection::Environment(name)
        | Selection::FailedRun {
            environment: name, ..
        } = &selection
        {
            if let Err(e) = self.connect(name) {
                self.configs.popup.show_error(vec![e.to_string()]);
                return vec![];
            }
        }

        let step = self.navigation.select(&selection);
        self.apply(&step);
        if let Selection::FailedRun { run, .. } = selection {
            // For when the user goes back through the levels this skipped.
            self.dags.table.reset_cursor_to(run.dag_id.to_string());
            self.dagruns
                .table
                .reset_cursor_to(run.dag_run_id.to_string());
        }
        step.refreshes
    }

    /// Move back one level. The next tick polls it, since it was never loaded
    /// if the user opened a failed run from the environments.
    pub fn go_back(&mut self) {
        let step = self.navigation.back();
        self.apply(&step);
        self.ticks_since_poll = self.poll_tick_multiplier;
    }

    /// Store a fetch result in the environment that requested it, and show it
    /// if that environment is on screen.
    pub fn apply_fetched(&mut self, ticket: &FetchTicket, fetched: Fetched) {
        let level = match &fetched {
            Fetched::Dags(_) | Fetched::DagStats(_) => Level::Dags,
            Fetched::DagRuns { .. } => Level::DagRuns,
            Fetched::TaskInstances { .. } | Fetched::TaskGraph { .. } => Level::TaskInstances,
            Fetched::TaskLogs { .. } => Level::Logs,
        };
        if self.environment_state.apply(ticket, fetched) && self.is_showing(ticket.environment()) {
            self.sync_panel(level);
        }
    }

    /// Show a change the user made before the server confirms it. Pass the
    /// returned id to `settle` with the server's answer.
    pub fn patch(&mut self, environment: &str, patch: Patch) -> PatchId {
        let level = patch_level(&patch);
        if let Patch::DagRunState { run, state } = &patch {
            if *state != DagRunState::Failed {
                self.configs.remove_failed_run(environment, run);
            }
        }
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

    /// Whether `environment` is the one on screen. On the environment list that
    /// is the one last opened. A worker result for any other environment must
    /// not reach the panels or popups.
    pub fn is_showing(&self, environment: &str) -> bool {
        self.navigation
            .path()
            .environment()
            .is_some_and(|name| name == environment)
    }

    /// Create the client of the environment `name` if it has none, so it can
    /// be entered.
    fn connect(&mut self, name: &str) -> anyhow::Result<()> {
        let config = self
            .configs
            .table
            .all()
            .iter()
            .find(|config| config.name == name)
            .ok_or_else(|| anyhow::anyhow!("Configuration '{name}' not found"))?;
        self.environment_state.connect(config)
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
            if let (Some(environment), Some(task_instance)) =
                (path.environment(), path.task_instance_key())
            {
                self.environment_state.open_logs(environment, task_instance);
            }
        }
        self.sync_panel(self.navigation.level());
    }
}

/// `servers` followed by the `discovered` ones. One whose name is taken gets
/// its service added to the name, such as `prod (MWAA)`: clients are looked up
/// by name, so two servers sharing one would send actions to the wrong server.
fn with_discovered(
    mut servers: Vec<AirflowConfig>,
    discovered: Vec<AirflowConfig>,
) -> Vec<AirflowConfig> {
    for mut server in discovered {
        let name = server.name.clone();
        let service = server
            .managed
            .map_or_else(|| "discovered".to_string(), |service| service.to_string());
        let mut count = 1;
        while servers.iter().any(|other| other.name == server.name) {
            server.name = if count == 1 {
                format!("{name} ({service})")
            } else {
                format!("{name} ({service} {count})")
            };
            count += 1;
        }
        servers.push(server);
    }
    servers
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
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use flowrs_airflow::managed_services::expand::Discovery;
    use flowrs_airflow::AirflowError;
    use flowrs_config::{FlowrsConfig, ManagedService};
    use ratatui::buffer::{Buffer, Cell};
    use ratatui::layout::Rect;

    use super::{App, Outcome};
    use crate::airflow::graph::TaskGraph;
    use crate::airflow::model::common::{Dag, DagRun, DagRunKey, DagRunList, DagRunState};
    use crate::app::events::custom::FlowrsEvent;
    use crate::app::model::{Panel, Popup};
    use crate::app::navigation::Level;
    use crate::app::state::environment_state::{Fetched, RunQuery, RunWindow};
    use crate::app::state::pending::Patch;
    use crate::app::worker::{Refresh, WorkerMessage};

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
        app.environment_state.connect(&prod).unwrap();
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
                query: RunQuery::default(),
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
    fn going_back_from_a_failed_run_loads_the_levels_it_skipped() {
        let mut app = App::new(FlowrsConfig::parse_toml(CONFIG).unwrap());
        let prod = app.configs.table.all()[0].clone();
        app.environment_state.connect(&prod).unwrap();
        // Read before the run existed.
        fetch_runs(&mut app, "b", vec![dag_run("b", "run_b1")]);
        app.go_back();
        put_cursor_on(&mut app, 2);
        let failed_runs = DagRunList {
            dag_runs: vec![dag_run("b", "run_b2")],
            total: 1,
        };
        let ticket = app.environment_state.begin_fetch("prod");
        app.receive("prod", Outcome::FailedRuns(ticket, Ok(failed_runs)));
        let space = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE);
        app.update_active_panel(&FlowrsEvent::Key(space));

        app.go_forward();
        assert_eq!(app.navigation.level(), Level::TaskInstances);
        let run = DagRunKey::new("b", "run_b2");
        assert_eq!(app.navigation.path().dag_run_key(), Some(&run));

        // Each level is fetched on the next tick, and has the cursor on the
        // item that leads to the run.
        app.go_back();
        let (_, polled) = app.update_active_panel(&FlowrsEvent::Tick);
        assert!(matches!(
            polled.as_slice(),
            [WorkerMessage::Refresh(Refresh::DagRuns { dag_id })] if &**dag_id == "b"
        ));
        let runs = vec![dag_run("b", "run_b1"), dag_run("b", "run_b2")];
        fetch_runs(&mut app, "b", runs);
        let current = app.dagruns.table.current().map(|run| &*run.dag_run_id);
        assert_eq!(current, Some("run_b2"));

        app.go_back();
        let (_, polled) = app.update_active_panel(&FlowrsEvent::Tick);
        assert!(matches!(
            polled.as_slice(),
            [WorkerMessage::Refresh(Refresh::Dags)]
        ));
        fetch(&mut app, Fetched::Dags(vec![dag("a"), dag("b")]));
        let current = app.dags.table.current().map(|dag| &*dag.dag_id);
        assert_eq!(current, Some("b"));
    }

    #[test]
    fn the_cursor_follows_its_row_while_the_row_to_go_to_is_not_loaded() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.dagruns.table.reset_cursor_to("old".to_string());
        let current = |app: &App| {
            let run = app.dagruns.table.current().unwrap();
            run.dag_run_id.to_string()
        };

        fetch_runs(&mut app, "a", vec![dag_run("a", "run_1")]);
        assert_eq!(current(&app), "run_1");
        let newer = vec![dag_run("a", "run_2"), dag_run("a", "run_1")];
        fetch_runs(&mut app, "a", newer.clone());
        assert_eq!(current(&app), "run_1");

        fetch_runs(&mut app, "a", [newer, vec![dag_run("a", "old")]].concat());
        assert_eq!(current(&app), "old");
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

    /// An app on the runs of DAG `a`: the newest 2 of 9, one of them failed.
    fn app_on_runs() -> App {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        fetch_runs_in(&mut app, None, 9, &["ok", "failed_new"]);
        app
    }

    /// Deliver runs of DAG `a` fetched for `state`; those whose id starts with
    /// `failed` have failed.
    fn fetch_runs_in(app: &mut App, state: Option<DagRunState>, total: usize, ids: &[&str]) {
        fetch(app, runs_in(state, total, ids));
    }

    fn runs_in(state: Option<DagRunState>, total: usize, ids: &[&str]) -> Fetched {
        let run = |id: &&str| DagRun {
            state: if id.starts_with("failed") {
                DagRunState::Failed
            } else {
                DagRunState::Success
            },
            ..dag_run("a", id)
        };
        Fetched::DagRuns {
            dag_id: "a".into(),
            query: RunQuery { state, total },
            dag_runs: ids.iter().map(run).collect(),
        }
    }

    /// Press keys on the panel on screen, and return the messages they send.
    fn press(app: &mut App, codes: impl IntoIterator<Item = KeyCode>) -> Vec<WorkerMessage> {
        codes
            .into_iter()
            .flat_map(|code| {
                let key = KeyEvent::new(code, KeyModifiers::NONE);
                app.update_active_panel(&FlowrsEvent::Key(key)).1
            })
            .collect()
    }

    fn type_text(app: &mut App, text: &str) -> Vec<WorkerMessage> {
        press(app, text.chars().map(KeyCode::Char))
    }

    fn shown_runs(app: &App) -> Vec<&str> {
        let runs = app.dagruns.table.items();
        runs.map(|run| &*run.dag_run_id).collect()
    }

    /// The runs panel as drawn.
    fn drawn_runs(app: &mut App) -> String {
        let area = Rect::new(0, 0, 160, 10);
        let mut buf = Buffer::empty(area);
        app.dagruns.render(area, &mut buf);
        buf.content().iter().map(Cell::symbol).collect()
    }

    #[test]
    fn a_complete_state_in_the_filter_fetches_the_runs_in_it() {
        let mut app = app_on_runs();
        let refresh = Refresh::DagRuns { dag_id: "a".into() };

        assert!(type_text(&mut app, "/:state faile").is_empty());
        assert_eq!(app.run_window("prod", &refresh), Some(RunWindow::default()));
        let messages = type_text(&mut app, "d");

        assert!(
            matches!(messages.as_slice(), [WorkerMessage::Refresh(sent)] if *sent == refresh),
            "{messages:?}"
        );
        assert_eq!(
            app.run_window("prod", &refresh),
            Some(RunWindow {
                state: Some(DagRunState::Failed),
                limit: 50
            })
        );
        // The filter is that of the DAG and environment on screen.
        let other = Refresh::DagRuns { dag_id: "b".into() };
        assert_eq!(app.run_window("prod", &other), Some(RunWindow::default()));
        assert_eq!(app.run_window("dev", &refresh), Some(RunWindow::default()));
        assert!(press(&mut app, [KeyCode::Enter]).is_empty());
    }

    #[test]
    fn adding_another_condition_keeps_the_state_on_the_server() {
        let mut app = app_on_runs();
        type_text(&mut app, "/:state failed");

        for key in " run_type manual".chars() {
            assert!(type_text(&mut app, &key.to_string()).is_empty(), "{key:?}");
            assert_eq!(
                app.dagruns.state_filter(),
                Some(DagRunState::Failed),
                "{key:?}"
            );
        }
        let filter = app.dagruns.table.filter().filter_display();
        assert_eq!(filter.as_deref(), Some("state:failed run_type:manual"));
    }

    #[test]
    fn a_task_state_in_the_run_filter_is_not_sent() {
        let mut app = app_on_runs();
        assert!(type_text(&mut app, "/:state up_for_retry").is_empty());
        assert_eq!(app.dagruns.state_filter(), None);
    }

    #[test]
    fn failed_runs_already_loaded_show_while_the_server_is_asked_for_the_rest() {
        let mut app = app_on_runs();
        assert!(drawn_runs(&mut app).contains("2 of 9 runs loaded"));

        type_text(&mut app, "/:state failed");
        press(&mut app, [KeyCode::Enter]);
        assert_eq!(shown_runs(&app), ["failed_new"]);
        assert!(drawn_runs(&mut app).contains("Searching for older failed runs"));

        let failed = Some(DagRunState::Failed);
        fetch_runs_in(&mut app, failed, 4, &["failed_new", "failed_old"]);
        assert_eq!(shown_runs(&app), ["failed_new", "failed_old"]);
        assert!(drawn_runs(&mut app).contains("2 of 4 failed runs loaded"));
    }

    #[test]
    fn a_dag_without_failed_runs_says_so() {
        let mut app = app_on_runs();
        fetch_runs_in(&mut app, None, 9, &["ok"]);
        type_text(&mut app, "/:state failed");
        press(&mut app, [KeyCode::Enter]);
        assert!(drawn_runs(&mut app).contains("Searching for failed runs..."));

        fetch_runs_in(&mut app, Some(DagRunState::Failed), 0, &[]);

        let drawn = drawn_runs(&mut app);
        assert!(drawn.contains("No failed runs"), "{drawn}");
    }

    #[test]
    fn failed_runs_are_not_shown_as_all_runs_once_the_filter_is_cleared() {
        let mut app = app_on_runs();
        type_text(&mut app, "/:state failed");
        let ticket = app.environment_state.begin_fetch("prod");
        press(&mut app, [KeyCode::Backspace]);

        // The answer for the filter the user has just changed.
        let late = runs_in(Some(DagRunState::Failed), 1, &["failed_new"]);
        app.apply_fetched(&ticket, late);
        assert_eq!(app.dagruns.table.all(), []);
        assert!(drawn_runs(&mut app).contains("Loading..."));

        fetch_runs_in(&mut app, None, 2, &["ok", "failed_new"]);
        assert_eq!(app.dagruns.table.all().len(), 2);
        assert_eq!(app.dagruns.table.selected_position(), Some(0));
    }

    /// Deliver the newest `loaded` of `total` runs of DAG `a`.
    fn fetch_newest(app: &mut App, state: Option<DagRunState>, loaded: usize, total: usize) {
        let ids: Vec<String> = (0..loaded).map(|i| format!("failed_{i:03}")).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        fetch_runs_in(app, state, total, &ids);
    }

    #[test]
    fn scrolling_near_the_last_run_loads_more_until_all_are_loaded() {
        let mut app = app_on_runs();
        fetch_newest(&mut app, None, 50, 120);
        put_cursor_on(&mut app, 38);
        assert!(press(&mut app, [KeyCode::Char('j')]).is_empty());

        let messages = press(&mut app, [KeyCode::Char('j')]);

        assert!(
            matches!(
                messages.as_slice(),
                [WorkerMessage::Refresh(Refresh::DagRuns { .. })]
            ),
            "{messages:?}"
        );
        assert_eq!(app.dagruns.window().limit, 100);
        assert!(drawn_runs(&mut app).contains("50 of 120 runs loaded, loading more"));

        // Until they arrive, nothing more is asked for and the cursor waits on
        // the last row.
        let down = [KeyCode::Char('G'), KeyCode::Char('j')];
        assert!(press(&mut app, down).is_empty());
        assert_eq!(app.dagruns.table.selected_position(), Some(49));

        fetch_newest(&mut app, None, 100, 120);
        assert_eq!(app.dagruns.table.selected_position(), Some(49));
        assert!(drawn_runs(&mut app).contains("100 of 120 runs loaded "));

        assert_eq!(press(&mut app, [KeyCode::Char('G')]).len(), 1);
        fetch_newest(&mut app, None, 120, 120);
        assert!(press(&mut app, down).is_empty());
        assert_eq!(app.dagruns.table.selected_position(), Some(0));
    }

    #[test]
    fn another_state_or_dag_starts_again_at_the_newest_runs() {
        let mut app = app_on_runs();
        let failed = Some(DagRunState::Failed);
        fetch_newest(&mut app, None, 50, 120);
        press(&mut app, [KeyCode::Char('G')]);
        assert_eq!(app.dagruns.window().limit, 100);

        type_text(&mut app, "/:state failed");
        press(&mut app, [KeyCode::Enter]);
        assert_eq!(app.dagruns.window().limit, 50);
        // The runs on screen are not yet those the server found.
        assert!(press(&mut app, [KeyCode::Char('G')]).is_empty());

        fetch_newest(&mut app, failed.clone(), 50, 63);
        // A run marked with another state is no reason to load more.
        let run = DagRunKey::new("a", "failed_000");
        let state = DagRunState::Success;
        let mark = app.patch("prod", Patch::DagRunState { run, state });
        assert!(drawn_runs(&mut app).contains("49 of 62 failed runs loaded "));
        app.settle("prod", mark, false);
        assert_eq!(press(&mut app, [KeyCode::Char('G')]).len(), 1);
        let expected = RunWindow {
            state: failed,
            limit: 100,
        };
        assert_eq!(app.dagruns.window(), expected);

        app.go_back();
        put_cursor_on(&mut app, 1);
        app.go_forward();
        assert_eq!(app.dagruns.window().limit, 50);
    }

    #[test]
    fn moving_down_loads_more_when_no_loaded_run_matches_the_filter() {
        let mut app = app_on_runs();
        fetch_newest(&mut app, None, 50, 120);
        type_text(&mut app, "/older");
        press(&mut app, [KeyCode::Enter]);
        assert_eq!(shown_runs(&app), [] as [&str; 0]);

        assert_eq!(press(&mut app, [KeyCode::Char('j')]).len(), 1);
    }

    #[test]
    fn a_failed_run_marked_success_leaves_the_failed_runs_unless_rejected() {
        let mut app = app_on_runs();
        let failed = Some(DagRunState::Failed);
        type_text(&mut app, "/:state failed");
        fetch_runs_in(&mut app, failed.clone(), 1, &["failed_new"]);
        let mark = || Patch::DagRunState {
            run: DagRunKey::new("a", "failed_new"),
            state: DagRunState::Success,
        };

        let rejected = app.patch("prod", mark());
        assert_eq!(shown_runs(&app), [] as [&str; 0]);
        app.settle("prod", rejected, false);
        assert_eq!(shown_runs(&app), ["failed_new"]);

        let accepted = app.patch("prod", mark());
        app.settle("prod", accepted, true);
        fetch_runs_in(&mut app, failed, 0, &[]);
        assert_eq!(shown_runs(&app), [] as [&str; 0]);
    }

    #[test]
    fn a_failed_run_marked_success_no_longer_counts_as_failed() {
        let mut app = app_on_runs();
        type_text(&mut app, "/:state failed");
        press(&mut app, [KeyCode::Enter]);
        let ids = ["failed_new", "failed_old"];
        fetch_runs_in(&mut app, Some(DagRunState::Failed), 3, &ids);
        let mark = |id: &str| Patch::DagRunState {
            run: DagRunKey::new("a", id),
            state: DagRunState::Success,
        };

        app.patch("prod", mark("failed_new"));
        let drawn = drawn_runs(&mut app);
        assert!(drawn.contains("1 of 2 failed runs loaded"), "{drawn}");

        // One failed run is left on the server, so this is not the end.
        app.patch("prod", mark("failed_old"));
        let drawn = drawn_runs(&mut app);
        assert!(drawn.contains("0 of 1 failed runs loaded"), "{drawn}");
        assert!(!drawn.contains("No failed runs"), "{drawn}");
    }

    /// The refreshes the next poll of the level on screen sends.
    fn next_poll(app: &mut App) -> Vec<Refresh> {
        for _ in 1..app.poll_tick_multiplier {
            let (_, messages) =
                app.update_active_panel(&crate::app::events::custom::FlowrsEvent::Tick);
            assert!(messages.is_empty(), "polled before the interval ended");
        }
        let (_, messages) = app.update_active_panel(&crate::app::events::custom::FlowrsEvent::Tick);
        messages
            .into_iter()
            .map(|message| match message {
                WorkerMessage::Refresh(refresh) => refresh,
                WorkerMessage::Action(action) => panic!("polling sent {action:?}"),
            })
            .collect()
    }

    #[test]
    fn the_level_on_screen_is_polled_once_per_interval() {
        let mut app = app_on_dag_list();
        let tick = crate::app::events::custom::FlowrsEvent::Tick;
        let (_, at_startup) = app.update_active_panel(&tick);
        assert!(
            matches!(
                at_startup.as_slice(),
                [WorkerMessage::Refresh(Refresh::Dags)]
            ),
            "the first tick does not wait for the interval: {at_startup:?}"
        );
        assert_eq!(next_poll(&mut app), [Refresh::Dags]);

        put_cursor_on(&mut app, 0);
        app.go_forward();
        assert_eq!(
            next_poll(&mut app),
            [Refresh::DagRuns { dag_id: "a".into() }]
        );

        // The task list changes only with the DAG, so only entering the run
        // fetches it.
        put_cursor_on(&mut app, 0);
        let task_instances = Refresh::TaskInstances {
            run: DagRunKey::new("a", "run_a"),
        };
        assert_eq!(
            app.go_forward(),
            [
                Refresh::Tasks { dag_id: "a".into() },
                task_instances.clone()
            ]
        );
        assert_eq!(next_poll(&mut app), [task_instances]);
    }

    #[test]
    fn discovered_servers_are_listed_under_a_name_of_their_own() {
        let config = CONFIG.replace("active_server = \"prod\"", "active_server = \"new\"");
        let config = FlowrsConfig::parse_toml(&config).unwrap();
        let discovered = |name: &str| {
            let mut server = config.servers[0].clone();
            server.name = name.to_string();
            server.managed = Some(ManagedService::Mwaa);
            server
        };
        let discovery = Discovery {
            servers: vec![discovered("prod"), discovered("prod"), discovered("new")],
            errors: vec![],
        };

        let app = App::new_with_discovery_and_warnings(config, discovery, vec![]);

        let names: Vec<_> = app
            .configs
            .table
            .all()
            .iter()
            .map(|server| server.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "prod",
                "dev",
                "broken",
                "prod (MWAA)",
                "prod (MWAA 2)",
                "new"
            ]
        );
        // The active server can be a discovered one.
        assert!(app.is_showing("new"));
        assert_eq!(app.config.servers.len(), 3, "the config is as in the file");
    }

    #[test]
    fn startup_errors_show_on_the_panel_the_app_opens_on() {
        let app = App::new_with_discovery_and_warnings(
            FlowrsConfig::parse_toml(CONFIG).unwrap(),
            Discovery {
                servers: vec![],
                errors: vec!["MWAA discovery failed: no credentials".into()],
            },
            vec![],
        );
        assert_eq!(app.navigation.level(), Level::Dags);
        assert_eq!(
            shown_error(&app),
            Some(vec!["MWAA discovery failed: no credentials".to_string()])
        );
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
        let refreshes = app.go_forward();

        assert_eq!(app.navigation.level(), Level::Dags);
        assert!(app.is_showing("dev"));
        assert_eq!(
            app.navigation.path().environment().map(String::as_str),
            Some("dev")
        );
        assert_eq!(app.dags.table.all(), []);
        assert_eq!(app.navigation.path().dag_id(), None);
        assert_eq!(refreshes, [Refresh::Dags]);
    }

    #[test]
    fn an_environment_whose_client_cannot_be_built_is_not_entered() {
        let mut app = app_on_dag_list();
        app.go_back();

        put_cursor_on(&mut app, 2);
        let refreshes = app.go_forward();

        assert_eq!(refreshes, []);
        assert_eq!(app.navigation.level(), Level::Environments);
        assert!(app.is_showing("prod"));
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
                run: DagRunKey::new("a", "run_a"),
                state: DagRunState::Failed,
            },
        );
        app.apply_fetched(
            &in_flight,
            Fetched::DagRuns {
                dag_id: "a".into(),
                query: RunQuery::default(),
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
            Level::Logs => popup_errors(&app.logs.popup),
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
    fn a_browser_failure_for_an_environment_shows_only_on_the_environments_panel() {
        let mut app = app_on_dag_list();
        let failure = || Outcome::EnvironmentNotOpened("no browser".into());
        app.receive(
            "prod",
            Outcome::DagParams {
                dag_id: "a".into(),
                params: Some(serde_json::json!({})),
            },
        );
        app.receive("prod", Outcome::TriggerForm { dag_id: "a".into() });

        app.receive("prod", failure());
        assert!(
            matches!(app.dags.popup, Popup::Custom(_)),
            "the trigger form stays open"
        );

        app.go_back();
        assert_eq!(app.navigation.level(), Level::Environments);
        // `broken` has no client and is not the environment last opened.
        app.receive("broken", failure());
        assert_eq!(shown_error(&app), Some(vec!["no browser".to_string()]));
    }

    #[test]
    fn an_active_server_whose_client_cannot_be_built_opens_the_environment_list() {
        let config = CONFIG.replace("active_server = \"prod\"", "active_server = \"broken\"");
        let mut app = App::new(FlowrsConfig::parse_toml(&config).unwrap());
        assert_eq!(app.navigation.level(), Level::Dags);
        let failures = std::collections::HashMap::from([(
            "broken".to_string(),
            "cookie over http".to_string(),
        )]);

        app.leave_unusable_server(&failures);

        assert_eq!(app.navigation.level(), Level::Environments);
        assert_eq!(app.navigation.path().environment(), None);
        assert!(!app.is_showing("broken"));
        assert_eq!(
            shown_error(&app),
            Some(vec![
                "Failed to connect to 'broken': cookie over http".to_string()
            ])
        );
    }

    #[test]
    fn url_credentials_are_hidden_in_a_message() {
        let redact = App::redact_url_credentials;

        assert_eq!(
            redact("refusing to send a session credential over plaintext http to 'http://alice:s3cret@airflow.example/x'; use https"),
            "refusing to send a session credential over plaintext http to 'http://***@airflow.example/x'; use https"
        );
        assert_eq!(
            redact("see http://a:p@one and https://b:q@two/"),
            "see http://***@one and https://***@two/"
        );
        // Nothing to hide: the message is unchanged.
        assert_eq!(
            redact("to 'http://airflow.example/' ok"),
            "to 'http://airflow.example/' ok"
        );
        assert_eq!(redact("no url here"), "no url here");
    }

    #[test]
    fn a_failed_request_has_a_reason_of_one_line() {
        let status = |status, detail: &str| {
            let error = AirflowError::Status {
                method: "GET".to_string(),
                path: "/api/v2/dags/~/dagRuns?state=failed".to_string(),
                status,
                detail: detail.to_string(),
            };
            App::short_reason(&error.into())
        };
        assert_eq!(
            status(401, r#"{"detail":"Token Expired"}"#),
            "HTTP 401: Token Expired"
        );
        // Airflow 2
        let body = "{\n  \"detail\": null,\n  \"title\": \"Unauthorized\"\n}";
        assert_eq!(status(401, body), "HTTP 401: Unauthorized");
        assert_eq!(status(404, "Not Found"), "HTTP 404: Not Found");
        assert_eq!(status(500, "two\n  lines"), "HTTP 500: two lines");
        assert_eq!(
            status(422, r#"{"detail": [1]}"#),
            r#"HTTP 422: {"detail":[1]}"#
        );
        assert_eq!(status(502, "\n<html>Bad Gateway</html>"), "HTTP 502");

        // The server can quote a URL too, with its slashes escaped or not.
        for body in [
            r#"{"detail":"no route to http://alice:s3cret@host/x"}"#,
            r#"{"detail":"no route to http:\/\/alice:s3cret@host\/x"}"#,
            "no route to http://alice:s3cret@host/x",
        ] {
            assert_eq!(status(404, body), "HTTP 404: no route to http://***@host/x");
        }
        assert_eq!(
            status(422, r#"{"errors":["http:\/\/alice:s3cret@host"]}"#),
            r#"HTTP 422: {"errors":["http://***@host"]}"#
        );

        // Any other error is kept as it is.
        let error = AirflowError::Auth {
            provider: "Cookie",
            message: "not over http to 'http://alice:s3cret@host'".to_string(),
        };
        assert_eq!(
            App::short_reason(&error.into()),
            "Cookie authentication failed: not over http to 'http://***@host'"
        );
    }

    #[test]
    fn an_active_server_with_a_client_opens_on_its_dag_list() {
        let mut app = App::new(FlowrsConfig::parse_toml(CONFIG).unwrap());
        let prod = app.configs.table.all()[0].clone();
        app.environment_state.connect(&prod).unwrap();

        app.leave_unusable_server(&std::collections::HashMap::new());

        assert_eq!(app.navigation.level(), Level::Dags);
        assert!(app.is_showing("prod"));
        assert_eq!(shown_error(&app), None);
    }

    #[test]
    fn dag_code_shows_only_while_its_environment_is_on_screen() {
        let mut app = app_on_dag_list();

        app.receive(
            "dev",
            Outcome::DagCode {
                dag_id: "a".into(),
                code: "from dev".into(),
            },
        );
        assert!(app.dags.dag_code.is_none());

        app.receive(
            "prod",
            Outcome::DagCode {
                dag_id: "a".into(),
                code: "from prod".into(),
            },
        );
        assert!(app.dags.dag_code.is_some());
    }

    #[test]
    fn a_result_for_another_dag_is_not_shown_on_the_dag_the_user_moved_to() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 1);
        app.go_forward();
        assert_eq!(app.navigation.level(), Level::DagRuns);
        assert_eq!(app.navigation.path().dag_id(), Some(&"b".into()));
        app.receive(
            "prod",
            Outcome::DagParams {
                dag_id: "a".into(),
                params: Some(serde_json::json!({})),
            },
        );

        // Both were requested on DAG `a` before the user moved to `b`.
        app.receive(
            "prod",
            Outcome::DagCode {
                dag_id: "a".into(),
                code: "dag a".into(),
            },
        );
        app.receive("prod", Outcome::TriggerForm { dag_id: "a".into() });

        assert!(app.dagruns.dag_code.is_none());
        assert!(matches!(app.dagruns.popup, Popup::None));

        app.receive(
            "prod",
            Outcome::DagCode {
                dag_id: "b".into(),
                code: "dag b".into(),
            },
        );
        assert!(app.dagruns.dag_code.is_some());
    }

    #[test]
    fn a_graph_shows_only_over_the_run_it_was_requested_for() {
        use crate::airflow::graph::TaskGraph;
        use crate::app::model::taskinstances::popup::graph::DagGraphPopup;

        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        fetch_runs(
            &mut app,
            "a",
            vec![dag_run("a", "run_a"), dag_run("a", "run_b")],
        );
        put_cursor_on(&mut app, 0);
        assert_eq!(app.navigation.level(), Level::DagRuns);
        let graph_for = |dag_run_id: &str| Outcome::DagGraph {
            run: DagRunKey::new("a", dag_run_id),
            graph: DagGraphPopup::new(&TaskGraph::from_tasks(&[]), &[]),
        };

        // The cursor moved off the run the graph was requested for.
        app.receive("prod", graph_for("run_b"));
        assert!(matches!(app.dagruns.popup, Popup::None));

        app.receive("prod", graph_for("run_a"));
        assert!(matches!(app.dagruns.popup, Popup::Custom(_)));
    }

    #[test]
    fn a_late_graph_does_not_replace_a_popup_the_user_opened() {
        use crate::airflow::graph::TaskGraph;
        use crate::app::model::taskinstances::popup::graph::DagGraphPopup;

        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        put_cursor_on(&mut app, 0);
        app.receive("prod", Outcome::Failed(vec!["a request failed".into()]));

        app.receive(
            "prod",
            Outcome::DagGraph {
                run: DagRunKey::new("a", "run_a"),
                graph: DagGraphPopup::new(&TaskGraph::from_tasks(&[]), &[]),
            },
        );

        assert_eq!(shown_error(&app), Some(vec!["a request failed".into()]));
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
    fn a_late_trigger_form_does_not_replace_a_popup_the_user_opened() {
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
        app.receive("prod", Outcome::Failed(vec!["a request failed".into()]));

        app.receive("prod", Outcome::TriggerForm { dag_id: "a".into() });

        assert_eq!(shown_error(&app), Some(vec!["a request failed".into()]));
    }

    #[test]
    fn params_of_an_environment_the_user_left_are_still_cached() {
        let mut app = app_on_dag_list();
        let dev = app.configs.table.all()[1].clone();
        app.environment_state.connect(&dev).unwrap();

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
        let ticket = app.environment_state.begin_fetch("prod");
        let gantt_for = |dag_run_id: &str| Outcome::TaskInstances {
            ticket: ticket.clone(),
            task_instances: vec![],
            run: DagRunKey::new("a", dag_run_id),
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
        use crate::airflow::model::common::{
            Log, TaskInstance, TaskInstanceKey, TaskInstanceState,
        };
        use crate::app::state::task_logs::LogTry;

        let mut app = app_on_dag_list();
        let extract = TaskInstanceKey::new(DagRunKey::new("a", "run_a"), "extract", -1);
        fetch(
            &mut app,
            Fetched::TaskInstances {
                run: DagRunKey::new("a", "run_a"),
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
                task_instance: extract.clone(),
                logs: vec![(
                    complete,
                    Log {
                        try_number: 1,
                        content: "*** Could not read served logs".into(),
                    },
                )],
            },
        );
        let tries_to_fetch = |app: &App| {
            app.environment_state
                .log_tries_to_fetch("prod", &extract, 1)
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
