//! The key handling and drawing every table panel shares.
//!
//! The DAG, DAG run, task instance and environment panels all show a
//! [`FilterableTable`] with popups and, on some, a full-screen view over it.
//! [`update`] decides which of those gets a key, topmost first:
//!
//! 1. the panel's own popup (trigger, mark, clear, graph), which takes every key
//! 2. the error or commands popup, which takes every key
//! 3. a full-screen view over the table, such as DAG code
//! 4. the table filter (`/`, or every key while it is being edited)
//! 5. visual selection (`V`, `Esc`), on panels that have it
//! 6. table navigation (`j`, `k`, `G`, `gg`)
//! 7. the help popup (`?`)
//! 8. the panel's own keys
//!
//! A key none of them consumes falls through to the app, which moves between
//! panels on Enter and Esc.
//!
//! [`Panel::render`] draws the same parts, topmost last.

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::widgets::Widget;

use super::filter::Filterable;
use super::popup::commands_help::PanelCommands;
use super::{FilterableTable, KeyResult, Model, Panel, Popup};
use crate::app::events::custom::FlowrsEvent;
use crate::app::navigation::{Path, Selection};
use crate::app::worker::WorkerMessage;

/// A popup a panel opens over its table. While open it gets every key; it
/// closes when it hands back Enter, Esc or `q`.
pub trait PanelPopup {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>);

    fn render(&mut self, area: Rect, buf: &mut Buffer);

    /// Whether the popup acts on the table's visual selection, which then
    /// ends when it closes.
    fn acts_on_selection(&self) -> bool {
        false
    }
}

/// For the logs panel, which has no popup of its own.
impl PanelPopup for () {
    fn update(&mut self, _: &FlowrsEvent, _: &Path) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        (None, vec![])
    }

    fn render(&mut self, _: Rect, _: &mut Buffer) {}
}

/// A panel built around a [`FilterableTable`]; [`update`] handles its keys, and
/// it is a [`Panel`] through the methods here.
pub trait TablePanel {
    type Row: Filterable;
    type PopUp: PanelPopup;

    /// Whether `V` starts a visual selection.
    const VISUAL_MODE: bool;

    /// The panel's own keys, for the help popup.
    const COMMANDS: &'static PanelCommands;

    fn table_and_popup(&mut self) -> (&mut FilterableTable<Self::Row>, &mut Popup<Self::PopUp>);

    /// Give the key to a full-screen view over the table, if one is open.
    fn overlay_key(&mut self, _key: KeyCode) -> KeyResult {
        KeyResult::Ignored
    }

    /// End the visual selection, after a popup that acted on it.
    fn end_selection(&mut self) {
        self.table_and_popup().0.clear_visual_mode();
    }

    /// The row under the cursor, as a navigation selection.
    fn selection(&self) -> Option<Selection>;

    /// The panel's own keys, once nothing above them took the key.
    fn handle_keys(&mut self, key: KeyCode, ctx: &Path) -> KeyResult;

    /// Draw the table in `area`, which leaves out the filter input.
    fn draw_table(&mut self, area: Rect, buf: &mut Buffer);

    /// Draw the full-screen view over the table, if one is open.
    fn draw_overlay(&mut self, _area: Rect, _buf: &mut Buffer) {}
}

impl<P: TablePanel> Model for P {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        update(self, event, ctx)
    }
}

impl<P: TablePanel> Panel for P {
    fn selection(&self) -> Option<Selection> {
        TablePanel::selection(self)
    }

    fn show_error(&mut self, errors: Vec<String>) {
        self.table_and_popup().1.show_error(errors);
    }

    /// Draw the table, with whatever is open on top of it.
    fn render(&mut self, area: Rect, buf: &mut Buffer) -> Option<Position> {
        let table_area = self.table_and_popup().0.render_with_filter(area, buf);
        self.draw_table(table_area, buf);
        self.draw_overlay(area, buf);
        let (table, popup) = self.table_and_popup();
        popup.render(area, buf);
        let filter = table.filter();
        filter.is_active().then_some(filter.cursor_position)
    }
}

/// Handle an event for a table panel. Only keys are handled; ticks and other
/// events fall through to the app.
fn update<P: TablePanel>(
    panel: &mut P,
    event: &FlowrsEvent,
    ctx: &Path,
) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
    let FlowrsEvent::Key(key) = event else {
        return (Some(event.clone()), vec![]);
    };

    let (table, popup) = panel.table_and_popup();
    // `gg` needs two `g` presses with nothing in between, whoever takes it.
    let after_g = table.take_pending_g();

    if let Some(custom) = popup.custom_mut() {
        let (back, messages) = custom.update(event, ctx);
        let closes = matches!(
            back,
            Some(FlowrsEvent::Key(k)) if matches!(k.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q'))
        );
        if closes {
            let ends_selection = custom.acts_on_selection();
            popup.close();
            if ends_selection {
                panel.end_selection();
            }
        }
        return (None, messages);
    }

    let result = popup
        .handle_dismiss(key.code)
        .or_else(|| panel.overlay_key(key.code))
        .or_else(|| panel.table_and_popup().0.handle_filter_key(key))
        .or_else(|| {
            if P::VISUAL_MODE {
                panel.table_and_popup().0.handle_visual_mode_key(key.code)
            } else {
                KeyResult::Ignored
            }
        })
        .or_else(|| {
            panel
                .table_and_popup()
                .0
                .handle_navigation(key.code, after_g)
        })
        .or_else(|| {
            if key.code == KeyCode::Char('?') {
                panel.table_and_popup().1.show_commands(P::COMMANDS);
                KeyResult::Consumed
            } else {
                KeyResult::Ignored
            }
        })
        .or_else(|| panel.handle_keys(key.code, ctx));
    result.into_result(event)
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    use crate::airflow::model::common::{Dag, DagRun};
    use crate::app::events::custom::FlowrsEvent;
    use crate::app::model::config::ConfigModel;
    use crate::app::model::dagruns::popup::trigger::TriggerDagRunPopUp;
    use crate::app::model::dagruns::popup::DagRunPopUp;
    use crate::app::model::dagruns::{DagCodeView, DagRunModel};
    use crate::app::model::dags::DagModel;
    use crate::app::model::taskinstances::TaskInstanceModel;
    use crate::app::model::{Model, Panel};
    use crate::app::navigation::Path;

    fn press(model: &mut impl Model, code: KeyCode) {
        let key = FlowrsEvent::Key(KeyEvent::new(code, KeyModifiers::NONE));
        model.update(&key, &Path::None);
    }

    #[test]
    fn a_table_panel_draws_its_rows_with_the_popup_on_top() {
        let drawn = |runs: &mut DagRunModel| {
            let area = Rect::new(0, 0, 120, 12);
            let mut buf = Buffer::empty(area);
            runs.render(area, &mut buf);
            let text: String = buf
                .content()
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect();
            text
        };
        let mut runs = DagRunModel::default();
        runs.table.set_items(vec![DagRun {
            dag_run_id: "manual_1".into(),
            ..DagRun::default()
        }]);
        press(&mut runs, KeyCode::Char('j'));
        press(&mut runs, KeyCode::Char('V'));

        let table = drawn(&mut runs);
        for part in ["DAG Run ID", "manual_1", "VISUAL (1 selected)"] {
            assert!(table.contains(part), "{part} in {table}");
        }

        runs.popup.show_custom(DagRunPopUp::clear(
            "dev",
            &"dag".into(),
            &["manual_1".into()],
        ));
        assert!(drawn(&mut runs).contains("Clear manual_1 of dag in dev?"));
    }

    #[test]
    fn a_slash_while_an_error_is_shown_does_not_open_the_filter_behind_it() {
        let mut dags = DagModel::default();
        dags.popup.show_error(vec!["boom".into()]);
        press(&mut dags, KeyCode::Char('/'));
        assert!(!dags.table.filter().is_active(), "dags");

        let mut runs = DagRunModel::default();
        runs.popup.show_error(vec!["boom".into()]);
        press(&mut runs, KeyCode::Char('/'));
        assert!(!runs.table.filter().is_active(), "dag runs");

        let mut tasks = TaskInstanceModel::default();
        tasks.popup.show_error(vec!["boom".into()]);
        press(&mut tasks, KeyCode::Char('/'));
        assert!(!tasks.table.filter().is_active(), "task instances");

        let mut configs = ConfigModel::new(&[]);
        configs.popup.show_error(vec!["boom".into()]);
        press(&mut configs, KeyCode::Char('/'));
        assert!(!configs.table.filter().is_active(), "environments");
    }

    #[test]
    fn a_slash_while_dag_code_is_shown_does_not_open_the_filter_behind_it() {
        let mut dags = DagModel {
            dag_code: Some(DagCodeView::new("print('hi')")),
            ..DagModel::default()
        };
        press(&mut dags, KeyCode::Char('/'));
        assert!(!dags.table.filter().is_active(), "dags");

        let mut runs = DagRunModel {
            dag_code: Some(DagCodeView::new("print('hi')")),
            ..DagRunModel::default()
        };
        press(&mut runs, KeyCode::Char('/'));
        assert!(!runs.table.filter().is_active(), "dag runs");
    }

    #[test]
    fn gg_jumps_to_the_top_only_when_the_presses_are_consecutive() {
        let dag = |id: &str| Dag {
            dag_id: id.into(),
            ..Dag::default()
        };
        let mut dags = DagModel::default();
        dags.table.set_items(vec![dag("a"), dag("b"), dag("c")]);
        press(&mut dags, KeyCode::Char('G'));

        press(&mut dags, KeyCode::Char('g'));
        press(&mut dags, KeyCode::Char('k'));
        press(&mut dags, KeyCode::Char('g'));
        assert_eq!(dags.table.selected_position(), Some(1), "g k g is not gg");

        press(&mut dags, KeyCode::Char('g'));
        assert_eq!(dags.table.selected_position(), Some(0), "gg");
    }

    #[test]
    fn closing_a_clear_or_mark_popup_ends_the_visual_selection() {
        let selected_after = |popup: DagRunPopUp| {
            let mut runs = DagRunModel::default();
            let run = |id: &str| DagRun {
                dag_run_id: id.into(),
                ..DagRun::default()
            };
            runs.table.set_items(vec![run("a"), run("b")]);
            for key in ['j', 'V', 'j'] {
                press(&mut runs, KeyCode::Char(key));
            }
            assert_eq!(runs.table.visual_selection_count(), 2);
            runs.popup.show_custom(popup);
            press(&mut runs, KeyCode::Esc);
            assert!(runs.popup.is_none());
            runs.table.selected_ids(|run| run.dag_run_id.clone()).len()
        };
        let (dag_id, ids) = ("dag".into(), ["a".into(), "b".into()]);

        assert_eq!(selected_after(DagRunPopUp::clear("dev", &dag_id, &ids)), 1);
        assert_eq!(selected_after(DagRunPopUp::mark("dev", &dag_id, &ids)), 1);
        let trigger = DagRunPopUp::Trigger(TriggerDagRunPopUp::new("dev", dag_id, None));
        assert_eq!(selected_after(trigger), 2);
    }
}
