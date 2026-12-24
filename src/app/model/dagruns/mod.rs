pub mod commands;
mod dag_code_view;
pub mod popup;
mod render;

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::airflow::model::common::{DagRun, DagRunId, DagRunKey};
use crate::app::events::custom::FlowrsEvent;
use crate::app::navigation::{Path, Selection};

use super::table_panel::{self, TablePanel};
use super::{FilterableTable, KeyResult, Model, Popup};
use crate::airflow::model::common::OpenItem;
use crate::app::worker::{Action, Refresh, WorkerMessage};
use commands::DAGRUN_COMMAND_POP_UP;
use popup::DagRunPopUp;

pub use dag_code_view::DagCodeView;

/// Model for the DAG Run panel, managing the list of DAG runs and their filtering.
#[derive(Debug)]
pub struct DagRunModel {
    pub dag_code: Option<DagCodeView>,
    /// Filterable table containing all DAG runs and filtered view
    pub table: FilterableTable<DagRun>,
    /// Unified popup state (error, commands, or custom for this model)
    pub popup: Popup<DagRunPopUp>,
}

impl Default for DagRunModel {
    fn default() -> Self {
        Self {
            dag_code: None,
            table: FilterableTable::new(),
            popup: Popup::None,
        }
    }
}

impl DagRunModel {
    /// Create a text-based duration gauge line.
    /// The gauge normalizes durations to show relative progress within visible items.
    pub(crate) fn create_duration_gauge(
        duration_seconds: f64,
        max_duration: f64,
        color: ratatui::style::Color,
        width: usize,
    ) -> Line<'static> {
        const FILLED_CHAR: &str = "▃";
        const EMPTY_CHAR: &str = " ";

        // Calculate the ratio (0.0 to 1.0)
        let ratio = if max_duration > 0.0 {
            (duration_seconds / max_duration).min(1.0)
        } else {
            0.0
        };

        // Calculate how many characters should be filled
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "value is bounded by terminal/layout dimensions and stays well within the target integer range"
        )]
        let filled_width = (ratio * width as f64).round() as usize;
        let empty_width = width.saturating_sub(filled_width);

        // Create the gauge string
        let filled = FILLED_CHAR.repeat(filled_width);
        let empty = EMPTY_CHAR.repeat(empty_width);

        Line::from(vec![
            Span::styled(filled, Style::default().fg(color).bold()),
            Span::styled(empty, Style::default().fg(color).dim()),
        ])
    }

    /// Get the currently selected DAG run
    pub fn current(&self) -> Option<&DagRun> {
        self.table.current()
    }

    /// The DAG run under the cursor, as a navigation selection.
    pub fn selection(&self) -> Option<Selection> {
        self.current()
            .map(|dag_run| Selection::DagRun(dag_run.dag_run_id.clone()))
    }

    /// Forget view state tied to the previously selected DAG.
    pub fn reset_view(&mut self) {
        self.table.reset_cursor();
    }

    /// Returns selected DAG run IDs for passing to mark/clear popups
    fn selected_dag_run_ids(&self) -> Vec<DagRunId> {
        self.table.selected_ids(|item| item.dag_run_id.clone())
    }
}

impl DagRunModel {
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
    fn keys(&mut self, key_code: KeyCode, ctx: &Path) -> KeyResult {
        match key_code {
            KeyCode::Char('t') => {
                if let Some(dag_id) = ctx.dag_id() {
                    // The worker fetches a fresh param schema (falling back to
                    // the cached one) and opens the trigger popup once ready.
                    return KeyResult::ConsumedWith(vec![Refresh::DagParams {
                        dag_id: dag_id.clone(),
                    }
                    .into()]);
                }
                KeyResult::Consumed
            }
            KeyCode::Char('m') => {
                let dag_run_ids = self.selected_dag_run_ids();
                if let Some(dag_id) = ctx.dag_id() {
                    if !dag_run_ids.is_empty() {
                        self.popup
                            .show_custom(DagRunPopUp::mark(dag_id, &dag_run_ids));
                    }
                }
                KeyResult::Consumed
            }
            KeyCode::Char('?') => {
                self.popup.show_commands(&DAGRUN_COMMAND_POP_UP);
                KeyResult::Consumed
            }
            KeyCode::Char('d') => {
                if let (Some(dag_id), Some(dag_run)) = (ctx.dag_id(), &self.current()) {
                    KeyResult::ConsumedWith(vec![Action::ShowDagGraph {
                        run: DagRunKey::new(dag_id.clone(), dag_run.dag_run_id.clone()),
                    }
                    .into()])
                } else {
                    KeyResult::Consumed
                }
            }
            KeyCode::Char('v') => {
                if let Some(dag_id) = ctx.dag_id() {
                    KeyResult::ConsumedWith(vec![Action::ShowDagCode {
                        dag_id: dag_id.clone(),
                    }
                    .into()])
                } else {
                    KeyResult::Consumed
                }
            }
            KeyCode::Char('c') => {
                let dag_run_ids = self.selected_dag_run_ids();
                if let Some(dag_id) = ctx.dag_id() {
                    if !dag_run_ids.is_empty() {
                        self.popup
                            .show_custom(DagRunPopUp::clear(dag_id, &dag_run_ids));
                    }
                }
                KeyResult::Consumed
            }
            KeyCode::Char('o') => {
                if let (Some(dag_id), Some(dag_run)) = (ctx.dag_id(), &self.current()) {
                    KeyResult::PassWith(vec![Action::OpenItem(OpenItem::DagRun {
                        dag_id: dag_id.clone(),
                        dag_run_id: dag_run.dag_run_id.clone(),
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

impl TablePanel for DagRunModel {
    type Row = DagRun;
    type PopUp = DagRunPopUp;
    const VISUAL_MODE: bool = true;

    fn table_and_popup(&mut self) -> (&mut FilterableTable<DagRun>, &mut Popup<DagRunPopUp>) {
        (&mut self.table, &mut self.popup)
    }

    fn overlay_key(&mut self, key: KeyCode) -> KeyResult {
        self.handle_dag_code_viewer(key)
    }

    fn handle_keys(&mut self, key: KeyCode, ctx: &Path) -> KeyResult {
        self.keys(key, ctx)
    }

    fn draw_table(&mut self, area: Rect, buf: &mut Buffer) {
        self.draw_runs(area, buf);
    }

    fn draw_overlay(&mut self, area: Rect, buf: &mut Buffer) {
        if let Some(view) = &mut self.dag_code {
            view.render(area, buf);
        }
    }
}

impl Model for DagRunModel {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        table_panel::update(self, event, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_duration_gauge_ratios() {
        let gauge_full =
            DagRunModel::create_duration_gauge(100.0, 100.0, ratatui::style::Color::Green, 10);
        let gauge_half =
            DagRunModel::create_duration_gauge(50.0, 100.0, ratatui::style::Color::Green, 10);
        let gauge_empty =
            DagRunModel::create_duration_gauge(0.0, 100.0, ratatui::style::Color::Green, 10);

        assert_eq!(gauge_full.spans[0].content.chars().count(), 10);
        assert_eq!(gauge_half.spans[0].content.chars().count(), 5);
        assert_eq!(gauge_empty.spans[0].content.chars().count(), 0);
    }

    #[test]
    fn test_duration_gauge_edge_cases() {
        // Zero max should not panic
        let gauge = DagRunModel::create_duration_gauge(50.0, 0.0, ratatui::style::Color::Green, 10);
        assert_eq!(gauge.spans[0].content.chars().count(), 0);

        // Duration exceeding max should cap at 100%
        let gauge =
            DagRunModel::create_duration_gauge(150.0, 100.0, ratatui::style::Color::Green, 10);
        assert_eq!(gauge.spans[0].content.chars().count(), 10);
    }

    #[test]
    fn a_slash_typed_into_a_trigger_parameter_goes_into_the_parameter() {
        use crate::app::model::dagruns::popup::trigger::TriggerDagRunPopUp;
        use crate::app::model::dagruns::popup::DagRunPopUp;
        use crossterm::event::{KeyEvent, KeyModifiers};

        let schema = serde_json::json!({ "path": { "value": "", "schema": { "type": "string" } } });
        let mut trigger = TriggerDagRunPopUp::new("dag".into(), Some(&schema));
        trigger.editing = true;
        let mut model = DagRunModel::default();
        model.popup.show_custom(DagRunPopUp::Trigger(trigger));

        let slash = FlowrsEvent::Key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
        model.update(&slash, &crate::app::navigation::Path::None);

        let Some(DagRunPopUp::Trigger(trigger)) = model.popup.custom_mut() else {
            panic!("the trigger popup must stay open");
        };
        assert_eq!(trigger.params[0].value, "/");
    }
}
