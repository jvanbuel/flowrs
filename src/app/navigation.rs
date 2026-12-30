//! Where the user is: what they have selected (the [`Path`]) and which part of
//! it they are looking at (the [`Level`]).
//!
//! Panels report what is under their cursor as a [`Selection`]; [`Navigation`]
//! decides how the path changes, and returns a [`Move`] saying which levels
//! now show different content and which refreshes to request.

use log::debug;

use crate::airflow::model::common::{DagId, DagRunId, DagRunKey, TaskId, TaskInstanceKey};
use crate::app::worker::Refresh;

/// Which part of the path the user is looking at, from the outside in.
///
/// Ordered so that `a <= b` means `a` is at or above `b`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Environments,
    Dags,
    DagRuns,
    TaskInstances,
    Logs,
}

impl Level {
    const fn deeper(self) -> Self {
        match self {
            Level::Environments => Level::Dags,
            Level::Dags => Level::DagRuns,
            Level::DagRuns => Level::TaskInstances,
            Level::TaskInstances | Level::Logs => Level::Logs,
        }
    }

    const fn shallower(self) -> Self {
        match self {
            Level::Environments | Level::Dags => Level::Environments,
            Level::DagRuns => Level::Dags,
            Level::TaskInstances => Level::DagRuns,
            Level::Logs => Level::TaskInstances,
        }
    }
}

/// What the user has selected. Encoded as an enum to enforce the strict
/// hierarchy: environment > dag > `dag_run` > task instance. It is impossible
/// to have, e.g., a `task_id` without a `dag_id`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Path {
    #[default]
    None,
    Environment {
        environment: String,
    },
    Dag {
        environment: String,
        dag_id: DagId,
    },
    DagRun {
        environment: String,
        run: DagRunKey,
    },
    TaskInstance {
        environment: String,
        task_instance: TaskInstanceKey,
        /// The task instance's latest try when it was selected; logs are
        /// fetched for every try up to this one.
        try_number: u32,
    },
}

impl Path {
    pub fn environment(&self) -> Option<&String> {
        match self {
            Path::None => Option::None,
            Path::Environment { environment, .. }
            | Path::Dag { environment, .. }
            | Path::DagRun { environment, .. }
            | Path::TaskInstance { environment, .. } => Some(environment),
        }
    }

    pub fn dag_id(&self) -> Option<&DagId> {
        match self {
            Path::None | Path::Environment { .. } => Option::None,
            Path::Dag { dag_id, .. } => Some(dag_id),
            Path::DagRun { run, .. } => Some(&run.dag_id),
            Path::TaskInstance { task_instance, .. } => Some(&task_instance.run.dag_id),
        }
    }

    pub fn dag_run_key(&self) -> Option<&DagRunKey> {
        match self {
            Path::None | Path::Environment { .. } | Path::Dag { .. } => Option::None,
            Path::DagRun { run, .. } => Some(run),
            Path::TaskInstance { task_instance, .. } => Some(&task_instance.run),
        }
    }

    pub fn dag_run_id(&self) -> Option<&DagRunId> {
        self.dag_run_key().map(|run| &run.dag_run_id)
    }

    pub fn task_instance_key(&self) -> Option<&TaskInstanceKey> {
        match self {
            Path::TaskInstance { task_instance, .. } => Some(task_instance),
            _ => Option::None,
        }
    }

    pub fn task_id(&self) -> Option<&TaskId> {
        self.task_instance_key().map(|key| &key.task_id)
    }

    pub fn try_number(&self) -> Option<u32> {
        match self {
            Path::TaskInstance { try_number, .. } => Some(*try_number),
            _ => Option::None,
        }
    }

    /// What is selected from the list shown at `level`, if anything.
    fn selection_at(&self, level: Level) -> Option<Selection> {
        match level {
            Level::Environments => self.environment().cloned().map(Selection::Environment),
            Level::Dags => self.dag_id().cloned().map(Selection::Dag),
            Level::DagRuns => self.dag_run_id().cloned().map(Selection::DagRun),
            Level::TaskInstances => {
                let key = self.task_instance_key()?;
                Some(Selection::TaskInstance {
                    task_id: key.task_id.clone(),
                    map_index: key.map_index,
                    try_number: self.try_number()?,
                })
            }
            Level::Logs => Option::None,
        }
    }

    /// This path up to the selection's level, followed by the selection;
    /// `None` if the path lacks an ancestor the selection needs.
    fn with(&self, selection: Selection) -> Option<Path> {
        let environment = || self.environment().cloned();
        Some(match selection {
            Selection::Environment(environment) => Path::Environment { environment },
            Selection::FailedRun { environment, run } => Path::DagRun { environment, run },
            Selection::Dag(dag_id) => Path::Dag {
                environment: environment()?,
                dag_id,
            },
            Selection::DagRun(dag_run_id) => Path::DagRun {
                environment: environment()?,
                run: DagRunKey::new(self.dag_id()?.clone(), dag_run_id),
            },
            Selection::TaskInstance {
                task_id,
                map_index,
                try_number,
            } => Path::TaskInstance {
                environment: environment()?,
                task_instance: TaskInstanceKey::new(
                    self.dag_run_key()?.clone(),
                    task_id,
                    map_index,
                ),
                try_number,
            },
        })
    }
}

/// What a panel has under its cursor when the user moves forward.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Environment(String),
    /// A failed run listed under an environment, which opens that run.
    FailedRun {
        environment: String,
        run: DagRunKey,
    },
    Dag(DagId),
    DagRun(DagRunId),
    TaskInstance {
        task_id: TaskId,
        map_index: i64,
        try_number: u32,
    },
}

impl Selection {
    /// The level whose list this selection is made from.
    const fn level(&self) -> Level {
        match self {
            Selection::Environment(_) | Selection::FailedRun { .. } => Level::Environments,
            Selection::Dag(_) => Level::Dags,
            Selection::DagRun(_) => Level::DagRuns,
            Selection::TaskInstance { .. } => Level::TaskInstances,
        }
    }

    /// The level that selecting this opens.
    const fn opens(&self) -> Level {
        match self {
            Selection::FailedRun { .. } => Level::TaskInstances,
            _ => self.level().deeper(),
        }
    }
}

/// The outcome of a navigation step.
#[derive(Debug, Default)]
pub struct Move {
    /// The shallowest level whose content changed. Every level at or below
    /// it must drop what it was showing; `None` means nothing changed.
    pub changed_at: Option<Level>,
    /// Refreshes to request for the level the user arrived at.
    pub refreshes: Vec<Refresh>,
}

#[derive(Debug)]
pub struct Navigation {
    path: Path,
    level: Level,
}

impl Navigation {
    /// Start in `environment` if one is given, otherwise at the environment list.
    pub fn new(environment: Option<String>) -> Self {
        match environment {
            Some(environment) => Self {
                path: Path::Environment { environment },
                level: Level::Dags,
            },
            None => Self {
                path: Path::None,
                level: Level::Environments,
            },
        }
    }

    pub const fn path(&self) -> &Path {
        &self.path
    }

    pub const fn level(&self) -> Level {
        self.level
    }

    /// Move deeper by selecting the item under the cursor: one level, or to
    /// the task instances for a failed run.
    ///
    /// Selecting the item the user came back from keeps what was selected
    /// below it; selecting a different item drops it. A selection that does
    /// not belong to the current level is ignored.
    pub fn select(&mut self, selection: &Selection) -> Move {
        if selection.level() != self.level {
            debug!("Ignoring {selection:?} at level {:?}", self.level);
            return Move::default();
        }

        let Some(path) = self.path.with(selection.clone()) else {
            debug!(
                "Ignoring {selection:?}: the path does not reach {:?}",
                self.level
            );
            return Move::default();
        };
        let changed_at = [
            Level::Environments,
            Level::Dags,
            Level::DagRuns,
            Level::TaskInstances,
        ]
        .into_iter()
        .find(|&level| {
            let selected = path.selection_at(level);
            selected.is_some() && selected != self.path.selection_at(level)
        })
        .map(Level::deeper);
        if changed_at.is_some() {
            self.path = path;
        }
        self.level = selection.opens();
        Move {
            changed_at,
            refreshes: self.refreshes().unwrap_or_default(),
        }
    }

    /// Move one level up. The path is kept, so moving forward onto the same
    /// item again finds the deeper selections where the user left them.
    pub fn back(&mut self) -> Move {
        self.level = self.level.shallower();
        Move::default()
    }

    /// The fetches that keep the current level up to date while it is on
    /// screen: its refresh, less the DAG's task list, which changes only when
    /// the DAG does.
    pub fn poll_refreshes(&self) -> Vec<Refresh> {
        let mut refreshes = self.refreshes().unwrap_or_default();
        refreshes.retain(|refresh| !matches!(refresh, Refresh::Tasks { .. }));
        refreshes
    }

    /// The fetches that load the content of the current level. `None` only
    /// if the path does not reach the level, which `select` never allows.
    fn refreshes(&self) -> Option<Vec<Refresh>> {
        let path = &self.path;
        Some(match self.level {
            Level::Environments => vec![],
            Level::Dags => vec![Refresh::Dags],
            Level::DagRuns => vec![Refresh::DagRuns {
                dag_id: path.dag_id()?.clone(),
            }],
            Level::TaskInstances => {
                let run = path.dag_run_key()?;
                vec![
                    Refresh::Tasks {
                        dag_id: run.dag_id.clone(),
                    },
                    Refresh::TaskInstances { run: run.clone() },
                ]
            }
            Level::Logs => vec![Refresh::TaskLogs {
                task_instance: path.task_instance_key()?.clone(),
                latest_try: path.try_number()?,
            }],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dag_runs_of(dag_id: &str) -> Refresh {
        Refresh::DagRuns {
            dag_id: dag_id.into(),
        }
    }

    fn task(task_id: &str, try_number: u32) -> Selection {
        Selection::TaskInstance {
            task_id: task_id.into(),
            map_index: -1,
            try_number,
        }
    }

    /// Navigation already inside DAG run `run_1` of `dag_a` in `prod`.
    fn in_dag_run() -> Navigation {
        let mut nav = Navigation::new(Some("prod".to_string()));
        nav.select(&Selection::Dag("dag_a".into()));
        nav.select(&Selection::DagRun("run_1".into()));
        nav
    }

    #[test]
    fn each_selection_goes_one_level_deeper_and_requests_its_content() {
        let mut nav = Navigation::new(None);
        let run = DagRunKey::new("dag_a", "run_1");
        let steps = [
            (
                Selection::Environment("prod".to_string()),
                Level::Dags,
                vec![Refresh::Dags],
            ),
            (
                Selection::Dag("dag_a".into()),
                Level::DagRuns,
                vec![dag_runs_of("dag_a")],
            ),
            (
                Selection::DagRun("run_1".into()),
                Level::TaskInstances,
                vec![
                    Refresh::Tasks {
                        dag_id: "dag_a".into(),
                    },
                    Refresh::TaskInstances { run: run.clone() },
                ],
            ),
            (
                task("extract", 2),
                Level::Logs,
                vec![Refresh::TaskLogs {
                    task_instance: TaskInstanceKey::new(run.clone(), "extract", -1),
                    latest_try: 2,
                }],
            ),
        ];

        for (selection, level, expected) in steps {
            let step = nav.select(&selection);
            assert_eq!((nav.level(), step.changed_at), (level, Some(level)));
            assert_eq!(step.refreshes, expected);
        }
        assert_eq!(nav.path().try_number(), Some(2));
    }

    #[test]
    fn going_back_keeps_the_path_and_changes_nothing() {
        let mut nav = in_dag_run();
        let path = nav.path().clone();

        let step = nav.back();
        assert_eq!(nav.level(), Level::DagRuns);
        assert_eq!(step.changed_at, None);
        assert_eq!(step.refreshes, []);
        assert_eq!(nav.path(), &path);
    }

    #[test]
    fn reselecting_the_same_item_keeps_the_deeper_path() {
        let mut nav = in_dag_run();
        nav.back();
        nav.back();

        let step = nav.select(&Selection::Dag("dag_a".into()));

        assert_eq!(step.changed_at, None);
        assert_eq!(nav.path().dag_run_id().map(|id| &**id), Some("run_1"));
        // The level's content is still refreshed.
        assert_eq!(step.refreshes, [dag_runs_of("dag_a")]);
    }

    #[test]
    fn selecting_a_different_item_drops_the_deeper_path() {
        let mut nav = in_dag_run();
        nav.back();
        nav.back();

        let step = nav.select(&Selection::Dag("dag_b".into()));

        assert_eq!(step.changed_at, Some(Level::DagRuns));
        assert_eq!(nav.path().dag_id().map(|id| &**id), Some("dag_b"));
        assert_eq!(nav.path().dag_run_id(), None);
    }

    #[test]
    fn a_failed_run_opens_its_task_instances_from_the_environments() {
        let failed = |environment: &str, dag_id: &str, run_id: &str| Selection::FailedRun {
            environment: environment.to_string(),
            run: DagRunKey::new(dag_id, run_id),
        };
        let mut nav = Navigation::new(None);
        let mut changed_at = |selection: Selection| {
            let step = nav.select(&selection);
            assert_eq!(nav.level(), Level::TaskInstances);
            assert_eq!(step.refreshes.len(), 2, "{:?}", step.refreshes);
            for _ in 0..3 {
                nav.back();
            }
            step.changed_at
        };

        let first = failed("prod", "dag_a", "run_1");
        assert_eq!(changed_at(first.clone()), Some(Level::Dags));
        assert_eq!(changed_at(first), None);
        let other_run = failed("prod", "dag_a", "run_2");
        assert_eq!(changed_at(other_run), Some(Level::TaskInstances));
        let other_dag = failed("prod", "dag_b", "run_2");
        assert_eq!(changed_at(other_dag), Some(Level::DagRuns));
        let other_environment = failed("dev", "dag_b", "run_2");
        assert_eq!(changed_at(other_environment), Some(Level::Dags));
    }

    #[test]
    fn a_new_try_of_the_same_task_counts_as_a_different_selection() {
        let mut nav = in_dag_run();
        nav.select(&task("extract", 1));
        nav.back();

        assert_eq!(nav.select(&task("extract", 1)).changed_at, None);
        nav.back();
        assert_eq!(
            nav.select(&task("extract", 2)).changed_at,
            Some(Level::Logs)
        );
    }

    #[test]
    fn a_selection_from_another_level_is_ignored() {
        let mut nav = in_dag_run();
        let path = nav.path().clone();

        let step = nav.select(&Selection::Dag("dag_b".into()));

        assert_eq!(nav.level(), Level::TaskInstances);
        assert_eq!(nav.path(), &path);
        assert_eq!(step.changed_at, None);
        assert_eq!(step.refreshes, []);
    }

    #[test]
    fn a_selection_whose_ancestors_are_missing_is_ignored() {
        // Not reachable through `new`/`select`; guards the invariant they keep.
        let mut nav = Navigation {
            path: Path::None,
            level: Level::Dags,
        };

        let step = nav.select(&Selection::Dag("dag_a".into()));

        assert_eq!(nav.path(), &Path::None);
        assert_eq!(nav.level(), Level::Dags);
        assert_eq!(step.changed_at, None);
    }
}
