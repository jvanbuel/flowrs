pub mod commands;
pub mod popup;
mod render;

use commands::TASK_COMMAND_POP_UP;
use crossterm::event::KeyCode;

use std::sync::Arc;

use crate::airflow::graph::TaskGraph;
use crate::airflow::model::common::{GanttData, TaskId, TaskInstance};
use crate::app::events::custom::FlowrsEvent;
use crate::app::navigation::{Path, Selection};

use super::table_panel::{self, TablePanel};
use super::{FilterableTable, KeyResult, Model, Popup};
use crate::airflow::model::common::OpenItem;
use crate::app::worker::WorkerMessage;
use popup::clear::ClearTaskInstancePopup;
use popup::graph::DagGraphPopup;
use popup::mark::MarkTaskInstancePopup;
use popup::TaskInstancePopUp;

/// Model for the Task Instance panel, managing the list of task instances and their filtering.
#[derive(Debug)]
pub struct TaskInstanceModel {
    /// Filterable table containing all task instances and filtered view
    pub table: FilterableTable<TaskInstance>,
    /// Unified popup state (error, commands, or custom for this model)
    pub popup: Popup<TaskInstancePopUp>,
    /// Gantt chart data computed from task instances and their tries
    pub gantt_data: GanttData,
    /// The DAG's task graph, shared with the environment cache.
    pub task_graph: Option<Arc<TaskGraph>>,
    /// Whether the active API clears only the selected map index of a mapped task.
    pub clears_single_map_index: bool,
}

impl Default for TaskInstanceModel {
    fn default() -> Self {
        Self {
            table: FilterableTable::new(),
            popup: Popup::None,
            gantt_data: GanttData::default(),
            task_graph: None,
            clears_single_map_index: true,
        }
    }
}

impl TaskInstanceModel {
    /// Forget view state tied to the previously selected DAG run, including
    /// the gantt data, which is not cached per run.
    pub fn reset_view(&mut self) {
        self.table.reset_cursor();
        self.gantt_data = GanttData::default();
    }

    /// The task instance under the cursor, as a navigation selection.
    pub fn selection(&self) -> Option<Selection> {
        self.table.current().map(|ti| Selection::TaskInstance {
            task_id: ti.task_id.clone(),
            map_index: ti.map_index,
            try_number: ti.try_number,
        })
    }

    /// Returns selected `(task_id, map_index)` pairs for passing to mark/clear popups
    fn selected_task_ids(&self) -> Vec<(TaskId, i64)> {
        self.table
            .selected_ids(|item| (item.task_id.clone(), item.map_index))
    }
}

impl TaskInstanceModel {
    /// Handle model-specific keys
    fn keys(&mut self, key_code: KeyCode, ctx: &Path) -> KeyResult {
        match key_code {
            KeyCode::Char('m') => {
                let task_ids = self.selected_task_ids();
                if !task_ids.is_empty() {
                    if let (Some(dag_id), Some(dag_run_id)) = (ctx.dag_id(), ctx.dag_run_id()) {
                        self.popup.show_custom(TaskInstancePopUp::Mark(
                            MarkTaskInstancePopup::new(task_ids, dag_id, dag_run_id),
                        ));
                    }
                }
                KeyResult::Consumed
            }
            KeyCode::Char('c') => {
                let task_ids = self.selected_task_ids();
                if let (Some(dag_id), Some(dag_run_id)) = (ctx.dag_id(), ctx.dag_run_id()) {
                    if !task_ids.is_empty() {
                        self.popup.show_custom(TaskInstancePopUp::Clear(
                            ClearTaskInstancePopup::new(
                                dag_run_id,
                                dag_id,
                                task_ids,
                                self.clears_single_map_index,
                            ),
                        ));
                    }
                }
                KeyResult::Consumed
            }
            KeyCode::Char('?') => {
                self.popup.show_commands(&TASK_COMMAND_POP_UP);
                KeyResult::Consumed
            }
            KeyCode::Char('d') => {
                if let Some(graph) = &self.task_graph {
                    if !graph.is_empty() {
                        let popup = DagGraphPopup::new(graph, self.table.all());
                        self.popup.show_custom(TaskInstancePopUp::Graph(popup));
                    }
                }
                KeyResult::Consumed
            }
            KeyCode::Char('o') => {
                if let Some(task_instance) = self.table.current() {
                    KeyResult::PassWith(vec![WorkerMessage::OpenItem(OpenItem::TaskInstance {
                        dag_id: task_instance.dag_id.clone(),
                        dag_run_id: task_instance.dag_run_id.clone(),
                        task_id: task_instance.task_id.clone(),
                    })])
                } else {
                    KeyResult::Consumed
                }
            }
            _ => KeyResult::PassThrough,
        }
    }
}

impl TablePanel for TaskInstanceModel {
    type Row = TaskInstance;
    type PopUp = TaskInstancePopUp;
    const VISUAL_MODE: bool = true;

    fn table_and_popup(
        &mut self,
    ) -> (
        &mut FilterableTable<TaskInstance>,
        &mut Popup<TaskInstancePopUp>,
    ) {
        (&mut self.table, &mut self.popup)
    }

    fn handle_keys(&mut self, key: KeyCode, ctx: &Path) -> KeyResult {
        self.keys(key, ctx)
    }
}

impl Model for TaskInstanceModel {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        table_panel::update(self, event, ctx)
    }
}
