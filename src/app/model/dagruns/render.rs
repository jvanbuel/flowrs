use std::sync::LazyLock;

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use time::{format_description, UtcOffset};

use crate::airflow::model::common::{calculate_duration, format_duration};
use crate::ui::common::state_symbol;
use crate::ui::constants::AirflowStateColor;
use crate::ui::TIME_FORMAT;

use super::commands::COMMANDS;
use super::DagRunModel;

// Parse the row time format once rather than on every row of every frame.
static ROW_TIME_FORMAT: LazyLock<format_description::OwnedFormatItem> = LazyLock::new(|| {
    format_description::parse_owned::<2>(TIME_FORMAT)
        .expect("TIME_FORMAT constant should be a valid time format")
});

impl DagRunModel {
    pub(super) fn draw_runs(&mut self, area: Rect, buf: &mut Buffer) {
        // Calculate max duration for normalization
        let max_duration = self
            .table
            .items()
            .filter_map(calculate_duration)
            .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or(1.0);

        // Calculate the width available for the bar column
        // Total width - borders(2) - state(6) - dag_run_id(variable) - logical_date(20) - type(11) - duration(10)
        let table_inner_width = area.width.saturating_sub(2); // Subtract borders
        let fixed_columns_width = 6 + 20 + 11 + 10 + 10; // State + Logical Date + Type + Duration + spacing
        let dag_run_id_width = 30; // Fixed width for dag_run_id
        let gauge_width = table_inner_width
            .saturating_sub(fixed_columns_width + dag_run_id_width)
            .max(10) as usize;

        let columns = [
            ("State", Constraint::Length(6)),
            ("DAG Run ID", Constraint::Length(30)),
            ("Logical Date (UTC)", Constraint::Length(20)),
            ("Type", Constraint::Length(11)),
            // A bar of the duration next to it, which has no width left in 80 columns
            ("", Constraint::Fill(1)),
            ("Duration", Constraint::Length(10)),
        ];
        self.table
            .render_rows(area, buf, &COMMANDS, columns, |item| {
                let state = AirflowStateColor::from(&item.state);
                let state_color: Color = state.into();

                let (bar_cell, duration_cell) = if let Some(duration) = calculate_duration(item) {
                    (
                        DagRunModel::create_duration_gauge(
                            duration,
                            max_duration,
                            state_color,
                            gauge_width,
                        ),
                        Line::from(format_duration(duration)),
                    )
                } else {
                    (Line::default(), Line::from("-"))
                };

                [
                    Line::from(state_symbol(state)),
                    Line::from(Span::styled(
                        item.dag_run_id.to_string(),
                        Style::default().add_modifier(Modifier::BOLD),
                    )),
                    Line::from(if let Some(date) = item.logical_date {
                        date.to_offset(UtcOffset::UTC)
                            .format(&ROW_TIME_FORMAT)
                            .expect("Date formatting with TIME_FORMAT should succeed")
                    } else {
                        "-".to_string()
                    }),
                    Line::from(item.run_type.to_string()),
                    bar_cell,
                    duration_cell,
                ]
            });
    }
}
