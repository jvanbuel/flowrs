//! Rendering of the trigger popup: a simple confirmation when the DAG has no
//! params, or an editable param table when it does.

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::Span,
    widgets::{Cell, Clear, Paragraph, Row, StatefulWidget, Table, Widget, Wrap},
};

use crate::{
    app::model::popup::{centered_rect, render_buttons, shorten_middle},
    ui::common::popup_block,
    ui::theme::theme,
};

use super::table::{desc_cell, value_cell};
use super::{FocusZone, TriggerDagRunPopUp};

/// Popup width as a percent of the screen; the height grows with content.
const PARAMS_POPUP_WIDTH_PCT: u16 = 75;
/// Cap on popup height as a percent of the screen (content scrolls beyond it).
const PARAMS_POPUP_MAX_H_PCT: u16 = 85;

impl Widget for &mut TriggerDagRunPopUp {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        if let Some(confirm) = &self.confirm {
            confirm.render(area, buffer);
        } else {
            self.render_with_params(area, buffer);
        }
    }
}

impl TriggerDagRunPopUp {
    fn render_with_params(&mut self, area: Rect, buffer: &mut Buffer) {
        let t = theme();

        // Fixed width (percent of screen); the height grows with the content.
        let popup_w = area.width.saturating_mul(PARAMS_POPUP_WIDTH_PCT) / 100;
        let inner_w = popup_w.saturating_sub(2) as usize;

        let (key_col, value_col, desc_col) = self.param_columns(inner_w);

        let active = self.active_param;
        let editing = self.editing && self.focus == FocusZone::Params;

        // Build the rows up front: descriptions and enum values wrap, so each
        // row is as tall as its tallest cell and the total sizes the popup.
        let mut rows = Vec::with_capacity(self.params.len());
        let mut total_rows_h: u16 = 0;
        for (i, entry) in self.params.iter().enumerate() {
            let value = value_cell(entry, editing && i == active, self.cursor_pos, value_col);
            let desc = desc_cell(entry, desc_col);
            let height = u16::try_from(value.height().max(desc.height())).unwrap_or(1);
            total_rows_h = total_rows_h.saturating_add(height);
            rows.push(
                Row::new(vec![
                    // Parameter names in the accent color to set them apart
                    // from the (neutral) values.
                    Cell::from(Span::styled(
                        entry.key.clone(),
                        Style::default().fg(t.accent),
                    )),
                    Cell::from(value),
                    Cell::from(desc),
                ])
                .height(height),
            );
        }

        let max_h = (area.height.saturating_mul(PARAMS_POPUP_MAX_H_PCT) / 100).max(10);
        let text_w = popup_w.saturating_sub(2);
        // The question leaves room for the chrome below and one param.
        let max_question_h = max_h.min(area.height).saturating_sub(9).max(1);
        let question = Paragraph::new(shorten_middle(&self.question, text_w, max_question_h))
            .style(t.default_style)
            .centered()
            .wrap(Wrap { trim: true });
        let question_h = u16::try_from(question.line_count(text_w)).unwrap_or(1);

        // chrome = spacer(1) + buttons(3) + legend(1) + table header(1) + borders(2)
        let desired_h = total_rows_h.saturating_add(question_h).saturating_add(8);
        let popup_h = desired_h.clamp(10, max_h);
        let area = centered_rect(area, popup_w, popup_h);

        let popup_block = popup_block().title(Span::styled(
            " Trigger DAG Run ",
            Style::default()
                .fg(t.text_primary)
                .add_modifier(Modifier::BOLD),
        ));
        let inner = popup_block.inner(area);

        // question · param table · spacer · buttons · key legend. The table gets
        // `Fill` (lowest priority) so that on very short screens it shrinks
        // first and the buttons keep their 3 rows — with `Min(3)` the solver
        // squeezed the buttons instead, rendering them as empty boxes.
        let [question_area, table_area, _, buttons_area, legend_area] = Layout::vertical([
            Constraint::Length(question_h),
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .areas(inner);

        Clear.render(area, buffer);
        popup_block.render(area, buffer);

        question.render(question_area, buffer);

        let header_row =
            Row::new(["Parameter", "Value", "Description"]).style(t.table_header_style);
        let table = Table::new(
            rows,
            [
                Constraint::Length(u16::try_from(key_col).unwrap_or(u16::MAX)),
                Constraint::Length(u16::try_from(value_col).unwrap_or(u16::MAX)),
                Constraint::Fill(1),
            ],
        )
        .header(header_row)
        .column_spacing(1)
        .row_highlight_style(t.selected_row_style);

        self.table_state.select(Some(active));
        StatefulWidget::render(table, table_area, buffer, &mut self.table_state);

        // Buttons (highlight only when the buttons zone is focused).
        let selected = usize::from(!self.selected_button.is_yes());
        render_buttons(
            buttons_area,
            buffer,
            &["Yes", "No"],
            (self.focus == FocusZone::Buttons).then_some(selected),
        );

        // Context-aware key legend (the controls aren't otherwise discoverable).
        let legend = match (self.editing, self.focus) {
            (true, _) => "type to edit  ·  Enter/Esc/Tab done",
            (false, FocusZone::Params) => {
                "↑↓ move  ·  Enter edit  ·  Space toggle/cycle  ·  Tab → buttons  ·  Esc cancel"
            }
            (false, FocusZone::Buttons) => "←→ Yes/No  ·  Enter confirm  ·  Tab/Esc → params",
        };
        Paragraph::new(legend)
            .style(Style::default().fg(t.text_muted))
            .centered()
            .render(legend_area, buffer);
    }
}

#[cfg(test)]
mod tests {
    use crate::airflow::model::common::DagId;
    use crate::app::model::dagruns::popup::trigger::TriggerDagRunPopUp;
    use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};

    fn buffer_text(buf: &Buffer) -> String {
        let area = buf.area;
        let mut out = String::new();
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn yes_no_buttons_survive_cramped_heights() {
        // Regression: on short screens the layout solver used to squeeze the
        // buttons row below 3 lines, so the bordered Yes/No boxes rendered as
        // empty borders with no label.
        crate::ui::theme::init_theme(flowrs_config::Theme::Dark);

        let schema = serde_json::json!({
            "a": {"value": "1", "schema": {"type": "string"}},
            "b": {"value": "2", "schema": {"type": "string"}},
            "c": {"value": "3", "schema": {"type": "string"}},
        });
        let mut popup = TriggerDagRunPopUp::new("dev", DagId::from("d"), Some(&schema));

        for height in [6u16, 8, 10, 12, 24] {
            let area = Rect::new(0, 0, 60, height);
            let mut buf = Buffer::empty(area);
            (&mut popup).render(area, &mut buf);
            let text = buffer_text(&buf);
            assert!(text.contains("Yes"), "no Yes button at height {height}");
            assert!(text.contains("No"), "no No button at height {height}");
        }
    }

    #[test]
    fn the_form_names_the_dag_and_the_environment() {
        let schema = serde_json::json!({
            "country": {"value": "BE", "schema": {"type": "string"}},
        });
        let long = "orders_of_every_country_from_the_warehouse_to_the_monthly_report";
        for (dag_id, width, height) in [
            ("etl_orders", 80, 18),
            (long, 80, 18),
            (long, 40, 14),
            (long, 40, 10),
        ] {
            let mut popup =
                TriggerDagRunPopUp::new("production", DagId::from(dag_id), Some(&schema));
            let area = Rect::new(0, 0, width, height);
            let mut buf = Buffer::empty(area);
            (&mut popup).render(area, &mut buf);

            let text = buffer_text(&buf);
            for part in ["Trigger ", "in production?", "country", "Yes"] {
                assert!(text.contains(part), "{part} at {width}x{height}\n{text}");
            }
            // Only the small screens have no room for the whole id.
            assert_eq!(text.contains('…'), width == 40, "{text}");
        }
    }

    #[test]
    fn editing_the_longest_value_keeps_its_first_character_in_view() {
        crate::ui::theme::init_theme(flowrs_config::Theme::Dark);

        let schema = serde_json::json!({
            "key": {"value": "example_value", "schema": {"type": "string"}},
        });
        let mut popup = TriggerDagRunPopUp::new("dev", DagId::from("d"), Some(&schema));
        popup.editing = true;
        popup.cursor_pos = "example_value".len();

        let area = Rect::new(0, 0, 80, 24);
        let mut buf = Buffer::empty(area);
        (&mut popup).render(area, &mut buf);

        assert!(buffer_text(&buf).contains(" example_value"));
    }

    #[test]
    fn renders_param_table_without_panicking() {
        crate::ui::theme::init_theme(flowrs_config::Theme::Dark);

        let schema = serde_json::json!({
            "flag": {"value": true, "description": "a flag", "schema": {"type": "boolean"}},
            "name": {"value": "abc", "schema": {"type": "string"}},
            "mode": {"value": "a", "schema": {"enum": ["a", "b", "c"]}},
            "long": {
                "value": "x",
                "description": "A deliberately long description that must wrap across \
                    several lines so the multi-line description column and the row \
                    height calculation get exercised by the smoke test.",
                "schema": {"type": "string"}
            },
        });
        let mut popup = TriggerDagRunPopUp::new("dev", DagId::from("d"), Some(&schema));

        // Render at a normal size and a cramped one (where the width math is
        // most likely to underflow), plus in editing mode.
        for area in [Rect::new(0, 0, 80, 24), Rect::new(0, 0, 12, 6)] {
            let mut buf = Buffer::empty(area);
            (&mut popup).render(area, &mut buf);
        }
        popup.editing = true;
        popup.cursor_pos = 0;
        let area = Rect::new(0, 0, 80, 24);
        let mut buf = Buffer::empty(area);
        (&mut popup).render(area, &mut buf);
    }
}
