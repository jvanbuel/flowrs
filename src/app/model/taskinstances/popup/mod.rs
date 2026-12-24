pub mod graph;
mod render;

use graph::DagGraphPopup;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;

use crate::airflow::model::common::{DagRunKey, TaskId, TaskInstanceKey, TaskInstanceState};
use crate::app::events::custom::FlowrsEvent;
use crate::app::model::popup::confirm::ConfirmPopup;
use crate::app::model::table_panel::PanelPopup;
use crate::app::model::Model;
use crate::app::navigation::Path;
use crate::app::worker::{Action, WorkerMessage};

#[derive(Debug)]
pub enum TaskInstancePopUp {
    /// Clear or mark the selected task instances.
    Confirm(ConfirmPopup),
    Graph(DagGraphPopup),
}

impl TaskInstancePopUp {
    /// Ask whether to clear `tasks`, given as `(task_id, map_index)` pairs.
    /// Warns when the API will clear more map indices than were selected.
    pub fn clear(run: &DagRunKey, tasks: &[(TaskId, i64)], clears_single_map_index: bool) -> Self {
        let message = match tasks {
            [_] => "Clear this Task Instance?".to_string(),
            _ => format!("Clear {} Task Instances?", tasks.len()),
        };
        let clear = tasks
            .iter()
            .map(|(task_id, map_index)| {
                let task_instance = TaskInstanceKey::new(run.clone(), task_id.clone(), *map_index);
                Action::ClearTaskInstance { task_instance }.into()
            })
            .collect();
        let warning = map_index_warning(tasks, clears_single_map_index);
        Self::Confirm(ConfirmPopup::yes_no(message, clear).with_warning(warning))
    }

    /// Ask which state to mark `tasks` as, given as `(task_id, map_index)`
    /// pairs.
    pub fn mark(run: &DagRunKey, tasks: &[(TaskId, i64)]) -> Self {
        let mark_as = |status: TaskInstanceState| {
            tasks
                .iter()
                .map(|(task_id, map_index)| {
                    Action::MarkTaskInstance {
                        task_instance: TaskInstanceKey::new(
                            run.clone(),
                            task_id.clone(),
                            *map_index,
                        ),
                        status: status.clone(),
                    }
                    .into()
                })
                .collect()
        };
        Self::Confirm(ConfirmPopup::choose(
            "Mark status as",
            vec![
                ("Success", mark_as(TaskInstanceState::Success)),
                ("Failed", mark_as(TaskInstanceState::Failed)),
                ("Skipped", mark_as(TaskInstanceState::Skipped)),
            ],
        ))
    }
}

/// The warning for clearing mapped tasks through an API that clears every map
/// index of a task.
fn map_index_warning(tasks: &[(TaskId, i64)], clears_single_map_index: bool) -> Option<String> {
    if clears_single_map_index {
        return None;
    }
    let mut names: Vec<&str> = tasks
        .iter()
        .filter(|(_, map_index)| *map_index >= 0)
        .map(|(task_id, _)| task_id.as_ref())
        .collect();
    names.sort_unstable();
    names.dedup();
    (!names.is_empty())
        .then(|| format!("Airflow 2 clears all map indices of: {}", names.join(", ")))
}

impl PanelPopup for TaskInstancePopUp {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        match self {
            TaskInstancePopUp::Confirm(p) => p.update(event, ctx),
            TaskInstancePopUp::Graph(p) => p.update(event, ctx),
        }
    }

    fn render(&mut self, area: Rect, buf: &mut Buffer) {
        match self {
            TaskInstancePopUp::Confirm(p) => p.render(area, buf),
            TaskInstancePopUp::Graph(p) => p.render(area, buf),
        }
    }

    fn acts_on_selection(&self) -> bool {
        matches!(self, TaskInstancePopUp::Confirm(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_only_for_mapped_tasks_when_api_clears_all_indices() {
        let tasks = [("a".into(), 0), ("a".into(), 1), ("b".into(), -1)];
        assert_eq!(
            map_index_warning(&tasks, false).as_deref(),
            Some("Airflow 2 clears all map indices of: a")
        );
        assert_eq!(map_index_warning(&tasks, true), None);
        assert_eq!(map_index_warning(&[("b".into(), -1)], false), None);
    }
}
