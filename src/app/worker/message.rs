//! The requests a panel or navigation can ask the worker for.

use crate::airflow::model::common::{
    DagId, DagRunKey, DagRunState, OpenItem, TaskInstanceKey, TaskInstanceState,
};

#[derive(Debug)]
pub enum WorkerMessage {
    Refresh(Refresh),
    Action(Action),
}

impl From<Refresh> for WorkerMessage {
    fn from(refresh: Refresh) -> Self {
        Self::Refresh(refresh)
    }
}

impl From<Action> for WorkerMessage {
    fn from(action: Action) -> Self {
        Self::Action(action)
    }
}

/// Fetches data flowrs keeps. Polling repeats these, so one is dropped while
/// the same refresh is still running; see [`Refresh::overlaps`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// How many runs failed lately, in every environment and not only the one
    /// on screen.
    FailedRuns,
    /// The DAG list and the run statistics of its DAGs.
    Dags,
    DagRuns {
        dag_id: DagId,
    },
    TaskInstances {
        run: DagRunKey,
    },
    /// The task list of a DAG, which gives its task graph.
    Tasks {
        dag_id: DagId,
    },
    TaskLogs {
        task_instance: TaskInstanceKey,
        /// Logs are fetched for every try up to this one.
        latest_try: u32,
    },
    /// The param schema of a DAG, to open its trigger form with. The user asks
    /// for it, but it is stored without a `FetchTicket`: of two overlapping
    /// requests the older answer could arrive last and replace the newer one.
    DagParams {
        dag_id: DagId,
    },
}

impl Refresh {
    /// Whether this refresh must not run while `running` does, in the same
    /// environment: they fetch the same data. The logs of a task instance are
    /// the same data whatever the latest try.
    pub fn overlaps(&self, running: &Self) -> bool {
        match (self, running) {
            (
                Self::TaskLogs {
                    task_instance: a, ..
                },
                Self::TaskLogs {
                    task_instance: b, ..
                },
            ) => a == b,
            _ => self == running,
        }
    }
}

/// Something the user asked for with a key press: runs once, and is never
/// dropped.
#[derive(Debug)]
pub enum Action {
    ToggleDag {
        dag_id: DagId,
        is_paused: bool,
    },
    ShowDagCode {
        dag_id: DagId,
    },
    ShowDagGraph {
        run: DagRunKey,
    },
    TriggerDagRun {
        dag_id: DagId,
        conf: Option<serde_json::Value>,
    },
    ClearDagRun {
        run: DagRunKey,
    },
    MarkDagRun {
        run: DagRunKey,
        status: DagRunState,
    },
    /// Mark a run of `environment`, active or not.
    MarkFailedRun {
        environment: String,
        run: DagRunKey,
        status: DagRunState,
    },
    ClearTaskInstance {
        task_instance: TaskInstanceKey,
    },
    MarkTaskInstance {
        task_instance: TaskInstanceKey,
        status: TaskInstanceState,
    },
    OpenItem(OpenItem),
    /// Open the web UI of the environment `name`, active or not.
    OpenEnvironment {
        name: String,
        endpoint: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_refreshes_of_the_same_data_overlap() {
        let params = |dag_id: &str| Refresh::DagParams {
            dag_id: dag_id.into(),
        };
        let tasks = Refresh::Tasks { dag_id: "a".into() };

        assert!(params("a").overlaps(&params("a")));
        assert!(!params("a").overlaps(&params("b")));
        assert!(!params("a").overlaps(&tasks));
    }

    #[test]
    fn log_refreshes_of_one_task_instance_overlap_whatever_the_try() {
        let logs = |map_index, latest_try| Refresh::TaskLogs {
            task_instance: TaskInstanceKey::new(DagRunKey::new("a", "monday"), "load", map_index),
            latest_try,
        };

        assert!(logs(0, 2).overlaps(&logs(0, 1)));
        assert!(!logs(0, 1).overlaps(&logs(1, 1)));
    }
}
