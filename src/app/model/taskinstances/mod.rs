pub mod commands;
pub mod popup;
mod render;

use commands::COMMANDS;
use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use std::sync::Arc;
use std::time::Duration;

use crate::airflow::graph::TaskGraph;
use crate::airflow::model::common::{
    calculate_duration, DagRunKey, GanttData, TaskId, TaskInstance,
};
use crate::app::model::popup::commands_help::PanelCommands;
use crate::app::navigation::{Path, Selection};

use super::table_panel::TablePanel;
use super::{FilterableTable, KeyResult, Popup};
use crate::airflow::model::common::OpenItem;
use crate::app::worker::Action;
use popup::graph::DagGraphPopup;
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

    /// Returns selected `(task_id, map_index)` pairs for passing to mark/clear popups
    fn selected_task_ids(&self) -> Vec<(TaskId, i64)> {
        self.table
            .selected_ids(|item| (item.task_id.clone(), item.map_index))
    }

    /// Names the selected task instances of `run` in a mark/clear popup.
    fn target(&self, environment: &str, run: &DagRunKey) -> String {
        let tasks = match self.table.selected_ids(TaskInstance::label).as_slice() {
            [task] => task.clone(),
            tasks => format!("{} task instances", tasks.len()),
        };
        let DagRunKey { dag_id, dag_run_id } = run;
        format!("{tasks} of {dag_run_id} of {dag_id} in {environment}")
    }
}

impl TaskInstanceModel {
    /// Handle model-specific keys
    fn keys(&mut self, key_code: KeyCode, ctx: &Path) -> KeyResult {
        match key_code {
            KeyCode::Char('m') => {
                let task_ids = self.selected_task_ids();
                if !task_ids.is_empty() {
                    if let (Some(environment), Some(run)) = (ctx.environment(), ctx.dag_run_key()) {
                        let target = self.target(environment, run);
                        self.popup
                            .show_custom(TaskInstancePopUp::mark(&target, run, &task_ids));
                    }
                }
                KeyResult::Consumed
            }
            KeyCode::Char('c') => {
                let task_ids = self.selected_task_ids();
                if let (Some(environment), Some(run)) = (ctx.environment(), ctx.dag_run_key()) {
                    if !task_ids.is_empty() {
                        let target = self.target(environment, run);
                        self.popup.show_custom(TaskInstancePopUp::clear(
                            &target,
                            run,
                            &task_ids,
                            self.clears_single_map_index,
                        ));
                    }
                }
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
            KeyCode::Char('s') => {
                self.table.toggle_longest_first(|item| {
                    Duration::try_from_secs_f64(calculate_duration(item)?).ok()
                });
                KeyResult::Consumed
            }
            KeyCode::Char('o') => {
                if let Some(task_instance) = self.table.current() {
                    KeyResult::PassWith(vec![Action::OpenItem(OpenItem::TaskInstance {
                        dag_id: task_instance.dag_id.clone(),
                        dag_run_id: task_instance.dag_run_id.clone(),
                        task_id: task_instance.task_id.clone(),
                    })
                    .into()])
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
    const COMMANDS: &'static PanelCommands = &COMMANDS;

    fn table_and_popup(
        &mut self,
    ) -> (
        &mut FilterableTable<TaskInstance>,
        &mut Popup<TaskInstancePopUp>,
    ) {
        (&mut self.table, &mut self.popup)
    }

    fn selection(&self) -> Option<Selection> {
        self.table.current().map(|ti| Selection::TaskInstance {
            task_id: ti.task_id.clone(),
            map_index: ti.map_index,
            try_number: ti.try_number,
        })
    }

    fn handle_keys(&mut self, key: KeyCode, ctx: &Path) -> KeyResult {
        self.keys(key, ctx)
    }

    fn draw_table(&mut self, area: Rect, buf: &mut Buffer) {
        self.draw_task_instances(area, buf);
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyEvent, KeyModifiers};
    use time::OffsetDateTime;

    use super::*;
    use crate::app::events::custom::FlowrsEvent;
    use crate::app::model::{Model, Panel};

    #[test]
    fn clear_and_mark_name_what_they_act_on() {
        let task = |map_index, name: Option<&str>| TaskInstance {
            task_id: "load".into(),
            map_index,
            rendered_map_index: name.map(Into::into),
            ..TaskInstance::default()
        };
        let path = Path::DagRun {
            environment: "prod".into(),
            run: DagRunKey::new("etl", "monday"),
        };
        for (task, keys, question) in [
            (task(-1, None), "c", "Clear load of monday of etl in prod?"),
            (
                task(2, None),
                "m",
                "Mark load[2] of monday of etl in prod as",
            ),
            (
                task(2, Some("be")),
                "c",
                "Clear load[be] of monday of etl in prod?",
            ),
            (
                task(2, None),
                "Vjc",
                "Clear 2 task instances of monday of etl in prod?",
            ),
            (
                task(2, None),
                "Vjm",
                "Mark 2 task instances of monday of etl in prod as",
            ),
        ] {
            let other = TaskInstance {
                task_id: "other".into(),
                ..TaskInstance::default()
            };
            let mut tasks = TaskInstanceModel::default();
            tasks.table.set_items(vec![task, other]);
            tasks.table.state_mut().select(Some(0));
            for key in keys.chars() {
                let key = KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE);
                tasks.update(&FlowrsEvent::Key(key), &path);
            }
            let area = Rect::new(0, 0, 160, 20);
            let mut buf = Buffer::empty(area);
            tasks.render(area, &mut buf);
            let screen: String = buf
                .content()
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect();
            assert!(screen.contains(question), "{question} in {screen}");
        }
    }

    #[test]
    fn s_sorts_by_duration_and_marks_the_column() {
        let task = |id: &str, seconds: Option<i64>| TaskInstance {
            task_id: id.into(),
            start_date: seconds.map(|_| OffsetDateTime::UNIX_EPOCH),
            end_date: seconds.map(|s| OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(s)),
            ..TaskInstance::default()
        };
        let mut tasks = TaskInstanceModel::default();
        tasks.table.set_items(vec![
            task("waiting", None),
            task("short", Some(3)),
            task("long", Some(60)),
        ]);
        let mut press_s = || {
            let key = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE);
            tasks.update(&FlowrsEvent::Key(key), &Path::None);
            let area = Rect::new(0, 0, 100, 10);
            let mut buf = Buffer::empty(area);
            tasks.render(area, &mut buf);
            let screen: String = buf
                .content()
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect();
            let ids: Vec<String> = tasks.table.items().map(|t| t.task_id.to_string()).collect();
            (ids, screen.contains("Duration ↓"))
        };

        let sorted = ["long", "short", "waiting"].map(String::from).to_vec();
        assert_eq!(press_s(), (sorted, true));
        let graph_order = ["waiting", "short", "long"].map(String::from).to_vec();
        assert_eq!(press_s(), (graph_order, false));
    }
}
