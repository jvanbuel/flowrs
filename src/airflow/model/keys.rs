//! Keys that identify one row across every DAG of an environment.

use std::fmt;

use super::newtype_id::{DagId, DagRunId, TaskId};

/// Identifies a DAG run: its id is unique only within its DAG.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DagRunKey {
    pub dag_id: DagId,
    pub dag_run_id: DagRunId,
}

impl DagRunKey {
    pub fn new(dag_id: impl Into<DagId>, dag_run_id: impl Into<DagRunId>) -> Self {
        Self {
            dag_id: dag_id.into(),
            dag_run_id: dag_run_id.into(),
        }
    }
}

impl fmt::Display for DagRunKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.dag_id, self.dag_run_id)
    }
}

/// Identifies a task instance, whichever try it is on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TaskInstanceKey {
    pub run: DagRunKey,
    pub task_id: TaskId,
    /// `-1` for unmapped tasks, as in the Airflow API.
    pub map_index: i64,
}

impl TaskInstanceKey {
    pub fn new(run: DagRunKey, task_id: impl Into<TaskId>, map_index: i64) -> Self {
        Self {
            run,
            task_id: task_id.into(),
            map_index,
        }
    }
}

impl fmt::Display for TaskInstanceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}[{}]", self.run, self.task_id, self.map_index)
    }
}
