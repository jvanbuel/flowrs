//! Opening the command palette and going where the user picks.

use crossterm::event::KeyEvent;

use super::App;
use crate::app::model::popup::palette::{Action, Palette, Target};
use crate::app::navigation::{Level, Selection};
use crate::app::worker::WorkerMessage;

impl App {
    /// What the palette offers from here: the levels the path reaches, every
    /// configured environment, and the cached DAGs of the active environment.
    fn palette_targets(&self) -> Vec<Target> {
        let path = self.navigation.path();
        let levels = [
            Level::Environments,
            Level::Dags,
            Level::DagRuns,
            Level::TaskInstances,
            Level::Logs,
        ]
        .into_iter()
        .filter(|level| path.reaches(*level))
        .map(Target::Level);
        let environments = self
            .configs
            .table
            .all()
            .iter()
            .map(|config| Target::Environment(config.name.clone()));
        let dags = self.environment_state.dags();
        let dags = dags.iter().map(|dag| Target::Dag(dag.dag_id.clone()));
        levels.chain(environments).chain(dags).collect()
    }

    pub(super) fn open_palette(&mut self) {
        self.palette = Some(Palette::new(self.palette_targets()));
    }

    /// Offer what the cache holds now, if the palette is open.
    pub(super) fn refresh_palette(&mut self) {
        if self.palette.is_some() {
            let targets = self.palette_targets();
            if let Some(palette) = self.palette.as_mut() {
                palette.set_targets(targets);
            }
        }
    }

    /// Give a key to the open palette, and return the refreshes for where
    /// the user went, if they picked a target.
    pub(super) fn palette_key(&mut self, key: &KeyEvent) -> Vec<WorkerMessage> {
        let Some(palette) = self.palette.as_mut() else {
            return vec![];
        };
        match palette.update(key) {
            Action::Stay => vec![],
            Action::Close => {
                self.palette = None;
                vec![]
            }
            Action::Run(target) => {
                self.palette = None;
                self.go_to(&target)
            }
        }
    }

    /// Move to a palette target. An environment or DAG is selected from its
    /// list, exactly as if the user had gone there and pressed Enter on it,
    /// so that list's cursor is put on it too.
    fn go_to(&mut self, target: &Target) -> Vec<WorkerMessage> {
        let step = match target {
            Target::Level(level) => self.navigation.go_to(*level),
            Target::Environment(name) => {
                if let Err(e) = self.activate_environment(name) {
                    self.show_error(vec![e.to_string()]);
                    return vec![];
                }
                self.navigation.go_to(Level::Environments);
                self.navigation
                    .select(&Selection::Environment(name.clone()))
            }
            Target::Dag(dag_id) => {
                self.navigation.go_to(Level::Dags);
                self.navigation.select(&Selection::Dag(dag_id.clone()))
            }
        };
        self.apply(&step);
        match target {
            Target::Level(_) => {}
            Target::Environment(name) => self.configs.table.select_key(name),
            Target::Dag(dag_id) => self.dags.table.select_key(dag_id),
        }
        step.messages
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::super::tests::{app_on_dag_list, dag, fetch, put_cursor_on, shown_error};
    use super::{App, Level, Target};
    use crate::app::events::custom::FlowrsEvent;
    use crate::app::model::logs::LogModel;
    use crate::app::model::Model;
    use crate::app::navigation::Path;
    use crate::app::state::environment_state::Fetched;

    fn key(code: KeyCode) -> FlowrsEvent {
        FlowrsEvent::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    /// Press a key; nothing typed into the palette may fall through to the
    /// global keys. Returns the worker messages as debug strings.
    fn press(app: &mut App, code: KeyCode) -> Vec<String> {
        let was_open = app.palette.is_some();
        let (fall_through, messages) = app.update_active_panel(&key(code));
        if was_open {
            assert_eq!(fall_through, None);
        }
        messages.iter().map(|m| format!("{m:?}")).collect()
    }

    /// Open the palette, type `query`, move `down` rows and press Enter.
    fn run(app: &mut App, query: &str, down: usize) -> Vec<String> {
        press(app, KeyCode::Char(':'));
        assert!(app.palette.is_some(), "the palette did not open");
        for c in query.chars() {
            press(app, KeyCode::Char(c));
        }
        for _ in 0..down {
            press(app, KeyCode::Down);
        }
        let messages = press(app, KeyCode::Enter);
        assert!(app.palette.is_none(), "the palette did not close");
        messages
    }

    fn offered(app: &App) -> Vec<Target> {
        app.palette_targets()
    }

    fn dag_id(app: &App) -> Option<&str> {
        app.navigation.path().dag_id().map(|id| &**id)
    }

    #[test]
    fn only_levels_the_path_reaches_are_offered() {
        let mut app = app_on_dag_list();
        let environments = ["prod", "dev", "broken"].map(|name| Target::Environment(name.into()));
        let dags = ["a", "b"].map(|dag_id| Target::Dag(dag_id.into()));
        let with_levels = |levels: &[Level]| {
            let mut targets: Vec<Target> = levels.iter().copied().map(Target::Level).collect();
            targets.extend(environments.iter().cloned());
            targets.extend(dags.iter().cloned());
            targets
        };

        assert_eq!(
            offered(&app),
            with_levels(&[Level::Environments, Level::Dags])
        );

        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.go_forward();
        // Going back keeps the path, so the deeper levels stay on offer.
        app.go_back();
        app.go_back();
        assert_eq!(
            offered(&app),
            with_levels(&[
                Level::Environments,
                Level::Dags,
                Level::DagRuns,
                Level::TaskInstances
            ])
        );
    }

    #[test]
    fn an_environment_target_activates_it_and_lands_on_its_dags() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        assert_eq!(app.navigation.level(), Level::DagRuns);

        let messages = run(&mut app, "dev", 0);

        assert_eq!(app.navigation.level(), Level::Dags);
        assert_eq!(
            app.navigation.path(),
            &Path::Environment {
                environment: "dev".into()
            }
        );
        assert!(app.is_showing("dev"));
        assert_eq!(app.config.active_server.as_deref(), Some("dev"));
        assert_eq!(app.dags.table.all(), []);
        assert_eq!(messages, ["UpdateDagsAndStats"]);
    }

    #[test]
    fn an_environment_whose_client_cannot_be_built_is_not_entered() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        let path = app.navigation.path().clone();

        let messages = run(&mut app, "broken", 0);

        assert_eq!(messages, Vec::<String>::new());
        assert_eq!(app.navigation.level(), Level::DagRuns);
        assert_eq!(app.navigation.path(), &path);
        assert!(app.is_showing("prod"));
        assert!(shown_error(&app).is_some());
    }

    #[test]
    fn a_dag_target_lands_on_that_dags_runs() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.go_forward();
        assert_eq!(app.navigation.level(), Level::TaskInstances);

        // "b" matches the environment `broken` first, then DAG `b`.
        let messages = run(&mut app, "b", 1);

        assert_eq!(app.navigation.level(), Level::DagRuns);
        assert_eq!(dag_id(&app), Some("b"));
        assert_eq!(app.navigation.path().dag_run_id(), None);
        assert_eq!(messages, [r#"UpdateDagRuns { dag_id: DagId("b") }"#]);
        let shown: Vec<&str> = app.dagruns.table.all().iter().map(|r| &*r.dag_id).collect();
        assert_eq!(shown, ["b"]);
    }

    #[test]
    fn a_level_target_shows_that_level_and_keeps_the_path() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);
        app.go_forward();
        app.go_forward();
        let path = app.navigation.path().clone();

        assert_eq!(run(&mut app, "environments", 0), Vec::<String>::new());
        assert_eq!(app.navigation.level(), Level::Environments);

        let messages = run(&mut app, "taskinstances", 0);
        assert_eq!(app.navigation.level(), Level::TaskInstances);
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(messages[1].starts_with("UpdateTaskInstances"));

        assert_eq!(run(&mut app, "dags", 0), ["UpdateDagsAndStats"]);
        assert_eq!(app.navigation.level(), Level::Dags);
        assert_eq!(app.navigation.path(), &path);

        // No task instance is selected, so `logs` is not on offer.
        press(&mut app, KeyCode::Char(':'));
        for c in "logs".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Enter);
        assert!(app.palette.is_some());
        assert_eq!(app.navigation.level(), Level::Dags);
    }

    #[test]
    fn a_jump_puts_the_list_cursor_on_the_item_jumped_to() {
        let mut app = app_on_dag_list();
        put_cursor_on(&mut app, 0);

        run(&mut app, "b", 1);
        app.go_back();
        assert_eq!(app.dags.table.current().map(|d| &*d.dag_id), Some("b"));

        run(&mut app, "dev", 0);
        app.go_back();
        let environment = app.configs.table.current().map(|c| c.name.as_str());
        assert_eq!(environment, Some("dev"));
    }

    #[test]
    fn a_jump_to_a_dag_the_filter_hides_clears_that_filter() {
        let mut app = app_on_dag_list();
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('a'));
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.dags.table.len(), 1);

        run(&mut app, "b", 1);
        app.go_back();

        assert_eq!(app.dags.table.len(), 2);
        assert_eq!(app.dags.table.current().map(|d| &*d.dag_id), Some("b"));
    }

    #[test]
    fn dags_fetched_while_the_palette_is_open_are_offered() {
        let mut app = app_on_dag_list();
        press(&mut app, KeyCode::Char(':'));
        press(&mut app, KeyCode::Char('b'));
        press(&mut app, KeyCode::Down);

        fetch(
            &mut app,
            Fetched::Dags(vec![dag("a"), dag("b"), dag("abc"), dag("c")]),
        );

        // Still narrowed by "b", with the cursor still on DAG `b`.
        let palette = app.palette.as_ref().unwrap();
        assert_eq!(
            palette.matches(),
            [
                &Target::Environment("broken".into()),
                &Target::Dag("abc".into()),
                &Target::Dag("b".into()),
            ]
        );
        press(&mut app, KeyCode::Enter);
        assert_eq!(dag_id(&app), Some("b"));
    }

    #[test]
    fn escape_closes_the_palette_without_moving() {
        let mut app = app_on_dag_list();
        press(&mut app, KeyCode::Char(':'));
        // `q` is typed into the query; it does not quit.
        press(&mut app, KeyCode::Char('q'));

        press(&mut app, KeyCode::Esc);

        assert!(app.palette.is_none());
        assert_eq!(app.navigation.level(), Level::Dags);
    }

    #[test]
    fn the_palette_does_not_open_over_a_filter_being_typed() {
        let mut app = app_on_dag_list();
        press(&mut app, KeyCode::Char('/'));

        press(&mut app, KeyCode::Char(':'));
        assert!(app.palette.is_none());

        // An applied filter no longer has focus.
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Enter);
        assert!(!app.dags.table.filter().is_active());
        press(&mut app, KeyCode::Char(':'));
        assert!(app.palette.is_some());
    }

    #[test]
    fn the_palette_does_not_open_over_a_popup() {
        let mut app = app_on_dag_list();
        app.show_error(vec!["boom".into()]);

        press(&mut app, KeyCode::Char(':'));

        assert!(app.palette.is_none());
    }

    #[test]
    fn a_log_search_being_typed_keeps_the_colon() {
        let mut logs = LogModel::default();
        logs.update(&key(KeyCode::Char('/')), &Path::None);

        let (fall_through, _) = logs.update(&key(KeyCode::Char(':')), &Path::None);
        assert_eq!(fall_through, None);

        logs.update(&key(KeyCode::Esc), &Path::None);
        let (fall_through, _) = logs.update(&key(KeyCode::Char(':')), &Path::None);
        assert_eq!(fall_through, Some(key(KeyCode::Char(':'))));
    }
}
