pub mod commands;
pub mod popup;
mod render;

use std::collections::HashMap;
use std::sync::Arc;

use crossterm::event::KeyCode;
use log::debug;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::airflow::model::common::{Dag, DagId, DagStatistic};
use crate::app::events::custom::FlowrsEvent;
use crate::app::navigation::{Path, Selection};
use commands::DAG_COMMAND_POP_UP;

use super::dagruns::DagCodeView;
use super::table_panel::{self, TablePanel};
use super::{FilterableTable, KeyResult, Model, Popup};
use crate::airflow::model::common::OpenItem;
use crate::app::worker::{Action, Refresh, WorkerMessage};
use popup::DagPopUp;

/// Model for the DAG panel, managing the list of DAGs and their filtering.
#[derive(Debug)]
pub struct DagModel {
    /// Filterable table containing all DAGs and filtered view
    pub table: FilterableTable<Dag>,
    /// DAG statistics by `dag_id`, shared with the environment cache.
    pub dag_stats: Arc<HashMap<DagId, Vec<DagStatistic>>>,
    /// Unified popup state (error, commands, or custom for this model)
    pub popup: Popup<DagPopUp>,
    /// DAG source code viewer
    pub dag_code: Option<DagCodeView>,
}

impl Default for DagModel {
    fn default() -> Self {
        Self {
            table: FilterableTable::new(),
            dag_stats: Arc::default(),
            popup: Popup::None,
            dag_code: None,
        }
    }
}

impl DagModel {
    /// The DAG under the cursor, as a navigation selection.
    pub fn selection(&self) -> Option<Selection> {
        self.table
            .current()
            .map(|dag| Selection::Dag(dag.dag_id.clone()))
    }

    /// Forget view state tied to the previously selected environment.
    pub fn reset_view(&mut self) {
        self.table.reset_cursor();
    }

    /// Handle dag code viewer navigation
    fn handle_dag_code_viewer(&mut self, key_code: KeyCode) -> KeyResult {
        let Some(view) = self.dag_code.as_mut() else {
            return KeyResult::Ignored;
        };
        if view.update(key_code) {
            self.dag_code = None;
        }
        KeyResult::Consumed
    }

    /// Handle model-specific keys
    fn keys(&mut self, key_code: KeyCode) -> KeyResult {
        match key_code {
            KeyCode::Char('p') => {
                if let Some(dag) = self.table.current() {
                    KeyResult::ConsumedWith(vec![Action::ToggleDag {
                        dag_id: dag.dag_id.clone(),
                        is_paused: dag.is_paused,
                    }
                    .into()])
                } else {
                    self.popup
                        .show_error(vec!["No DAG selected to pause/resume".to_string()]);
                    KeyResult::Consumed
                }
            }
            KeyCode::Char('?') => {
                self.popup.show_commands(&DAG_COMMAND_POP_UP);
                KeyResult::Consumed
            }
            KeyCode::Char('o') => {
                if let Some(dag) = self.table.current() {
                    debug!("Selected dag: {}", dag.dag_id);
                    KeyResult::PassWith(vec![Action::OpenItem(OpenItem::Dag {
                        dag_id: dag.dag_id.clone(),
                    })
                    .into()])
                } else {
                    self.popup
                        .show_error(vec!["No DAG selected to open in the browser".to_string()]);
                    KeyResult::Consumed
                }
            }
            KeyCode::Char('v') => {
                if let Some(dag) = self.table.current() {
                    KeyResult::ConsumedWith(vec![Action::ShowDagCode {
                        dag_id: dag.dag_id.clone(),
                    }
                    .into()])
                } else {
                    self.popup
                        .show_error(vec!["No DAG selected to view code".to_string()]);
                    KeyResult::Consumed
                }
            }
            KeyCode::Char('t') => {
                if let Some(dag) = self.table.current() {
                    // The worker fetches a fresh param schema (falling back to
                    // the cached one) and opens the trigger popup once ready.
                    KeyResult::ConsumedWith(vec![Refresh::DagParams {
                        dag_id: dag.dag_id.clone(),
                    }
                    .into()])
                } else {
                    self.popup
                        .show_error(vec!["No DAG selected to trigger".to_string()]);
                    KeyResult::Consumed
                }
            }
            _ => KeyResult::PassThrough,
        }
    }
}

impl TablePanel for DagModel {
    type Row = Dag;
    type PopUp = DagPopUp;
    const VISUAL_MODE: bool = false;

    fn table_and_popup(&mut self) -> (&mut FilterableTable<Dag>, &mut Popup<DagPopUp>) {
        (&mut self.table, &mut self.popup)
    }

    fn overlay_key(&mut self, key: KeyCode) -> KeyResult {
        self.handle_dag_code_viewer(key)
    }

    fn handle_keys(&mut self, key: KeyCode, _ctx: &Path) -> KeyResult {
        self.keys(key)
    }

    fn draw_table(&mut self, area: Rect, buf: &mut Buffer) {
        self.draw_dags(area, buf);
    }

    fn draw_overlay(&mut self, area: Rect, buf: &mut Buffer) {
        if let Some(view) = &mut self.dag_code {
            view.render(area, buf);
        }
    }
}

impl Model for DagModel {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        table_panel::update(self, event, ctx)
    }
}
