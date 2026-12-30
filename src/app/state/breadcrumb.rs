use std::sync::LazyLock;

use time::{format_description::BorrowedFormatItem, UtcOffset};

use super::App;
use crate::app::navigation::Level;

/// Cached date format of the run in the path (YYYY-MM-DD)
static RUN_DATE_FORMAT: LazyLock<Vec<BorrowedFormatItem<'static>>> = LazyLock::new(|| {
    time::format_description::parse_borrowed::<2>("[year]-[month]-[day]")
        .expect("Invalid date format")
});

impl App {
    /// What is open above the level on screen, outermost first and uncut:
    /// nothing on the environments panel.
    pub fn path_parts(&self) -> Vec<String> {
        let path = self.navigation.path();
        let level = self.navigation.level();
        // The date once the task instances are loaded, and the run id until then
        // or for a run without one.
        let task_instance = self.task_instances.table.items().next();
        let run = task_instance
            .and_then(|task_instance| task_instance.logical_date)
            .and_then(|date| date.to_offset(UtcOffset::UTC).format(&RUN_DATE_FORMAT).ok())
            .or_else(|| path.dag_run_id().map(ToString::to_string));
        [
            (Level::Dags, path.environment().cloned()),
            (Level::DagRuns, path.dag_id().map(ToString::to_string)),
            (Level::TaskInstances, run),
            (Level::Logs, path.task_id().map(ToString::to_string)),
        ]
        .into_iter()
        .filter_map(|(shown_from, part)| part.filter(|_| level >= shown_from))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use flowrs_config::FlowrsConfig;
    use time::macros::datetime;

    use super::*;
    use crate::app::navigation::Selection;
    use crate::app::state::fixtures::task_instance;

    #[test]
    fn the_date_of_a_run_is_in_utc() {
        let mut app = App::new(FlowrsConfig::parse_toml("").unwrap());
        for selection in [
            Selection::Environment("prod".into()),
            Selection::Dag("a".into()),
            Selection::DagRun("monday".into()),
        ] {
            app.navigation.select(&selection);
        }
        let mut task = task_instance("extract");
        task.logical_date = Some(datetime!(2026-10-05 01:30 +2));
        app.task_instances.table.set_items(vec![task]);

        assert_eq!(app.path_parts(), ["prod", "a", "2026-10-04"]);
    }

    #[test]
    fn the_path_is_empty_after_going_back_to_the_environments() {
        let mut app = App::new(FlowrsConfig::parse_toml("").unwrap());
        app.navigation
            .select(&Selection::Environment("prod".into()));
        assert_eq!(app.path_parts(), ["prod"]);

        app.go_back();

        assert_eq!(app.navigation.level(), Level::Environments);
        assert_eq!(app.path_parts(), Vec::<String>::new());
    }
}
