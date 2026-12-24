use ratatui::style::Color;

use crate::airflow::model::common::dagrun::DagRunState;
use crate::airflow::model::common::taskinstance::TaskInstanceState;

pub const ASCII_LOGO: &str = include_str!("logo/logo.ascii");

pub const ROTATING_LOGO: [&str; 16] = [
    include_str!("../../image/rotation/ascii/0.ascii"),
    include_str!("../../image/rotation/ascii/1.ascii"),
    include_str!("../../image/rotation/ascii/2.ascii"),
    include_str!("../../image/rotation/ascii/3.ascii"),
    include_str!("../../image/rotation/ascii/4.ascii"),
    include_str!("../../image/rotation/ascii/5.ascii"),
    include_str!("../../image/rotation/ascii/6.ascii"),
    include_str!("../../image/rotation/ascii/7.ascii"),
    include_str!("../../image/rotation/ascii/8.ascii"),
    include_str!("../../image/rotation/ascii/9.ascii"),
    include_str!("../../image/rotation/ascii/10.ascii"),
    include_str!("../../image/rotation/ascii/11.ascii"),
    include_str!("../../image/rotation/ascii/12.ascii"),
    include_str!("../../image/rotation/ascii/13.ascii"),
    include_str!("../../image/rotation/ascii/14.ascii"),
    include_str!("../../image/rotation/ascii/15.ascii"),
];

/// How a DAG run or task state looks: its color, and a symbol so that it can
/// be told apart without color.
#[derive(Debug, Clone, Copy)]
pub enum AirflowStateColor {
    Success,
    Failed,
    Running,
    Queued,
    Scheduled,
    UpForRetry,
    UpForReschedule,
    Skipped,
    UpstreamFailed,
    Deferred,
    Restarting,
    Removed,
    None,
}

impl AirflowStateColor {
    /// The state's symbol, one column wide.
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Success => "✓",
            Self::Failed => "✗",
            Self::Running => "▶",
            Self::Queued => "○",
            Self::Scheduled => "◷",
            Self::UpForRetry => "↻",
            Self::UpForReschedule => "⇄",
            Self::Skipped => "»",
            Self::UpstreamFailed => "↑",
            Self::Deferred => "‖",
            Self::Restarting => "↺",
            Self::Removed => "∅",
            Self::None => "-",
        }
    }
}

impl From<AirflowStateColor> for Color {
    fn from(state: AirflowStateColor) -> Self {
        use super::theme::theme;
        let t = theme();
        match state {
            AirflowStateColor::Success => t.state_success,
            AirflowStateColor::Failed => t.state_failed,
            AirflowStateColor::Running => t.state_running,
            AirflowStateColor::Queued => t.state_queued,
            AirflowStateColor::Scheduled => t.state_scheduled,
            AirflowStateColor::UpForRetry => t.state_up_for_retry,
            AirflowStateColor::UpForReschedule => t.state_up_for_reschedule,
            AirflowStateColor::Skipped => t.state_skipped,
            AirflowStateColor::UpstreamFailed => t.state_upstream_failed,
            AirflowStateColor::Deferred
            | AirflowStateColor::Restarting
            | AirflowStateColor::Removed
            | AirflowStateColor::None => Self::Reset,
        }
    }
}

impl From<&DagRunState> for AirflowStateColor {
    fn from(state: &DagRunState) -> Self {
        match state {
            DagRunState::Success => Self::Success,
            DagRunState::Running => Self::Running,
            DagRunState::Failed => Self::Failed,
            DagRunState::Queued => Self::Queued,
            DagRunState::UpForRetry => Self::UpForRetry,
            DagRunState::Unknown => Self::None,
        }
    }
}

impl From<&TaskInstanceState> for AirflowStateColor {
    fn from(state: &TaskInstanceState) -> Self {
        match state {
            TaskInstanceState::Success => Self::Success,
            TaskInstanceState::Running => Self::Running,
            TaskInstanceState::Failed => Self::Failed,
            TaskInstanceState::Queued => Self::Queued,
            TaskInstanceState::Scheduled => Self::Scheduled,
            TaskInstanceState::UpForRetry => Self::UpForRetry,
            TaskInstanceState::UpForReschedule => Self::UpForReschedule,
            TaskInstanceState::Skipped => Self::Skipped,
            TaskInstanceState::UpstreamFailed => Self::UpstreamFailed,
            TaskInstanceState::Deferred => Self::Deferred,
            TaskInstanceState::Restarting => Self::Restarting,
            TaskInstanceState::Removed => Self::Removed,
            TaskInstanceState::Unknown => Self::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use unicode_width::UnicodeWidthStr;

    use super::AirflowStateColor as State;

    #[test]
    fn every_state_has_its_own_symbol_of_one_column() {
        let symbols = [
            State::Success,
            State::Failed,
            State::Running,
            State::Queued,
            State::Scheduled,
            State::UpForRetry,
            State::UpForReschedule,
            State::Skipped,
            State::UpstreamFailed,
            State::Deferred,
            State::Restarting,
            State::Removed,
            State::None,
        ]
        .map(State::symbol);

        assert!(symbols.iter().all(|symbol| symbol.width() == 1));
        assert_eq!(HashSet::from(symbols).len(), symbols.len());
    }
}
