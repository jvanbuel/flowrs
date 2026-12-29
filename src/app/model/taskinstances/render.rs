use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Widget, Wrap};

use crate::airflow::model::common::{calculate_duration, format_duration};
use crate::ui::common::state_symbol;
use crate::ui::constants::AirflowStateColor;
use crate::ui::gantt::{create_gantt_bar, gantt_legend_line};

use super::commands::COMMANDS;
use super::TaskInstanceModel;

impl TaskInstanceModel {
    pub(super) fn draw_task_instances(&mut self, area: Rect, buf: &mut Buffer) {
        // The legend wraps onto as many rows as the panel width requires; reserve
        // exactly that height at the bottom and let the table fill the rest.
        let legend = Paragraph::new(gantt_legend_line(self.table.items(), &self.gantt_data))
            .wrap(Wrap { trim: true })
            .alignment(Alignment::Center);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "value is bounded by terminal/layout dimensions and stays well within the target integer range"
        )]
        let legend_height = legend.line_count(area.width) as u16;

        let [content_area, legend_area] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(legend_height)]).areas(area);

        // Calculate the width available for the Gantt column (capped at half the panel)
        let table_inner_width = content_area.width.saturating_sub(2); // Subtract borders
        let gantt_width = (table_inner_width / 2).max(10);

        let duration = if self.table.is_longest_first() {
            "Duration ↓"
        } else {
            "Duration"
        };
        let columns = [
            ("Task ID", Constraint::Fill(1)),
            (duration, Constraint::Length(10)),
            ("State", Constraint::Length(5)),
            ("Tries", Constraint::Length(5)),
            ("Gantt", Constraint::Length(gantt_width)),
        ];
        self.table
            .render_rows(content_area, buf, &COMMANDS, columns, |item| {
                [
                    Line::from(if item.map_index >= 0 {
                        match item.rendered_map_index.as_deref() {
                            Some(name) if !name.is_empty() => {
                                format!("{}[{name}]", item.task_id)
                            }
                            _ => format!("{}[{}]", item.task_id, item.map_index),
                        }
                    } else {
                        item.task_id.to_string()
                    }),
                    Line::from(
                        calculate_duration(item).map_or_else(|| "-".to_string(), format_duration),
                    ),
                    Line::from(state_symbol(
                        item.state
                            .as_ref()
                            .map_or(AirflowStateColor::None, AirflowStateColor::from),
                    )),
                    Line::from(item.try_number.to_string()),
                    create_gantt_bar(
                        &self.gantt_data,
                        &item.task_id,
                        item.map_index,
                        gantt_width.into(),
                    ),
                ]
            });

        legend.render(legend_area, buf);
    }
}
