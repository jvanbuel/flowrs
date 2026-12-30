use std::fmt;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::duration::TimeBounded;
use super::{DagId, DagRunId, TaskId};

/// State of a task instance as reported by the Airflow API.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskInstanceState {
    Success,
    Running,
    Failed,
    Queued,
    UpForRetry,
    UpForReschedule,
    Skipped,
    Deferred,
    Removed,
    Restarting,
    UpstreamFailed,
    Scheduled,
    /// Catch-all for unknown/future states returned by the API.
    #[default]
    #[serde(other)]
    Unknown,
}

impl TaskInstanceState {
    /// Whether the task instance is done and will not run again on its own.
    /// An unknown state counts as not finished.
    pub const fn is_finished(&self) -> bool {
        matches!(
            self,
            Self::Success | Self::Failed | Self::Skipped | Self::UpstreamFailed | Self::Removed
        )
    }
}

impl fmt::Display for TaskInstanceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Success => write!(f, "success"),
            Self::Running => write!(f, "running"),
            Self::Failed => write!(f, "failed"),
            Self::Queued => write!(f, "queued"),
            Self::UpForRetry => write!(f, "up_for_retry"),
            Self::UpForReschedule => write!(f, "up_for_reschedule"),
            Self::Skipped => write!(f, "skipped"),
            Self::Deferred => write!(f, "deferred"),
            Self::Removed => write!(f, "removed"),
            Self::Restarting => write!(f, "restarting"),
            Self::UpstreamFailed => write!(f, "upstream_failed"),
            Self::Scheduled => write!(f, "scheduled"),
            Self::Unknown => write!(f, "unknown"),
        }
    }
}

impl From<&str> for TaskInstanceState {
    fn from(s: &str) -> Self {
        match s {
            "success" => Self::Success,
            "running" => Self::Running,
            "failed" => Self::Failed,
            "queued" => Self::Queued,
            "up_for_retry" => Self::UpForRetry,
            "up_for_reschedule" => Self::UpForReschedule,
            "skipped" => Self::Skipped,
            "deferred" => Self::Deferred,
            "removed" => Self::Removed,
            "restarting" => Self::Restarting,
            "upstream_failed" => Self::UpstreamFailed,
            "scheduled" => Self::Scheduled,
            _ => Self::Unknown,
        }
    }
}

/// Common `TaskInstance` model used by the application
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskInstance {
    pub task_id: TaskId,
    pub dag_id: DagId,
    pub dag_run_id: DagRunId,
    pub logical_date: Option<OffsetDateTime>,
    pub start_date: Option<OffsetDateTime>,
    pub end_date: Option<OffsetDateTime>,
    pub state: Option<TaskInstanceState>,
    pub try_number: u32,
    pub map_index: i64,
    /// Name of a mapped instance from the task's `map_index_template`, if set.
    pub rendered_map_index: Option<String>,
    pub operator: Option<String>,
    pub queued_when: Option<OffsetDateTime>,
    /// When the scheduler moved the task to the `scheduled` state.
    /// Only available from the Airflow v3 (`/api/v2`) API; `None` for v2 servers.
    pub scheduled_when: Option<OffsetDateTime>,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskInstanceList {
    pub task_instances: Vec<TaskInstance>,
}

impl TaskInstance {
    /// The task's id, with which mapped instance of it this is.
    pub fn label(&self) -> String {
        if self.map_index < 0 {
            return self.task_id.to_string();
        }
        match self.rendered_map_index.as_deref() {
            Some(name) if !name.is_empty() => format!("{}[{name}]", self.task_id),
            _ => format!("{}[{}]", self.task_id, self.map_index),
        }
    }
}

impl TimeBounded for TaskInstance {
    fn start_date(&self) -> Option<OffsetDateTime> {
        self.start_date
    }

    fn end_date(&self) -> Option<OffsetDateTime> {
        self.end_date
    }

    fn is_running(&self) -> bool {
        matches!(
            self.state,
            Some(
                TaskInstanceState::Running
                    | TaskInstanceState::Queued
                    | TaskInstanceState::Scheduled
                    | TaskInstanceState::Deferred
                    | TaskInstanceState::Restarting
                    | TaskInstanceState::UpForReschedule
                    | TaskInstanceState::UpForRetry
            )
        )
    }
}
