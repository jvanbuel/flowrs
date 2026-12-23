use crossterm::event::KeyCode;
use strum::Display;

use crate::airflow::model::common::{DagRunKey, TaskId, TaskInstanceKey, TaskInstanceState};
use crate::app::{
    events::custom::FlowrsEvent,
    model::Model,
    worker::{Action, WorkerMessage},
};

#[derive(Debug)]
pub struct MarkTaskInstancePopup {
    pub run: DagRunKey,
    pub status: MarkState,
    /// `(task_id, map_index)` pairs to mark.
    pub marked: Vec<(TaskId, i64)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Display)]
pub enum MarkState {
    #[strum(to_string = "success")]
    Success,
    #[strum(to_string = "failed")]
    Failed,
    #[strum(to_string = "skipped")]
    Skipped,
}

impl From<&MarkState> for TaskInstanceState {
    fn from(state: &MarkState) -> Self {
        match state {
            MarkState::Success => Self::Success,
            MarkState::Failed => Self::Failed,
            MarkState::Skipped => Self::Skipped,
        }
    }
}

impl MarkTaskInstancePopup {
    pub const fn new(marked: Vec<(TaskId, i64)>, run: DagRunKey) -> Self {
        Self {
            run,
            status: MarkState::Success,
            marked,
        }
    }

    pub const fn next_state(&mut self) {
        self.status = match self.status {
            MarkState::Success => MarkState::Failed,
            MarkState::Failed => MarkState::Skipped,
            MarkState::Skipped => MarkState::Success,
        };
    }

    pub const fn previous_state(&mut self) {
        self.status = match self.status {
            MarkState::Success => MarkState::Skipped,
            MarkState::Failed => MarkState::Success,
            MarkState::Skipped => MarkState::Failed,
        };
    }
}

impl Model for MarkTaskInstancePopup {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        _ctx: &crate::app::navigation::Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        if let FlowrsEvent::Key(key_event) = event {
            match key_event.code {
                KeyCode::Enter => {
                    // On Enter, we always return the key event, so the parent can close the popup
                    return (
                        Some(FlowrsEvent::Key(*key_event)),
                        self.marked
                            .iter()
                            .map(|(task_id, map_index)| {
                                Action::MarkTaskInstance {
                                    task_instance: TaskInstanceKey::new(
                                        self.run.clone(),
                                        task_id.clone(),
                                        *map_index,
                                    ),
                                    status: self.status.clone(),
                                }
                                .into()
                            })
                            .collect(),
                    );
                }
                KeyCode::Char('j' | 'h') | KeyCode::Down | KeyCode::Left => {
                    self.previous_state();
                    return (None, vec![]);
                }
                KeyCode::Char('k' | 'l') | KeyCode::Up | KeyCode::Right => {
                    self.next_state();
                    return (None, vec![]);
                }
                KeyCode::Char('q') | KeyCode::Esc => {
                    // On Esc, we always return the key event, so the parent can close the popup, without clearing the dag run
                    return (Some(FlowrsEvent::Key(*key_event)), vec![]);
                }
                _ => {}
            }
        }
        (Some(event.clone()), vec![])
    }
}
