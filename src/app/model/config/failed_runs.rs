//! The failed DAG runs of every environment: the second view of the
//! environments panel, with its own table and the panel's popup.

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Borders, Row, StatefulWidget, Table};

use super::commands::CONFIG_COMMAND_POP_UP;
use super::ConfigModel;
use crate::airflow::model::common::{calculate_duration, format_duration, DagRun, Health};
use crate::app::model::dagruns::ROW_TIME_FORMAT;
use crate::app::model::table_panel::TablePanel;
use crate::app::model::{FilterableTable, KeyResult, Popup};
use crate::app::navigation::Path;
use crate::impl_filterable;
use crate::ui::common::create_headers;
use crate::ui::theme::theme;

/// The narrowest area that still shows a 36 character run id whole.
const RUN_ID_MIN_WIDTH: u16 = 110;

/// A failed DAG run and the environment it ran in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedRun {
    pub environment: String,
    pub run: DagRun,
}

impl_filterable! {
    FailedRun,
    primary: dag_id => |s: &FailedRun| Some(s.run.dag_id.to_string()),
    fields: [
        environment => |s: &FailedRun| Some(s.environment.clone()),
        dag_run_id => |s: &FailedRun| Some(s.run.dag_run_id.to_string()),
    ],
    // Run ids repeat across DAGs, and DAG ids across environments.
    row_key: |s: &FailedRun| format!("{}/{}/{}", s.environment, s.run.dag_id, s.run.dag_run_id),
}

/// The failed runs view as a table panel, so it gets the key handling every
/// table panel shares. Borrowed from the [`ConfigModel`] for one event.
pub(super) struct FailedRunsPanel<'a> {
    pub table: &'a mut FilterableTable<FailedRun>,
    pub popup: &'a mut Popup,
    pub showing: &'a mut bool,
}

impl TablePanel for FailedRunsPanel<'_> {
    type Row = FailedRun;
    type PopUp = ();
    const VISUAL_MODE: bool = false;

    fn table_and_popup(&mut self) -> (&mut FilterableTable<FailedRun>, &mut Popup) {
        (self.table, self.popup)
    }

    fn handle_keys(&mut self, key: KeyCode, _ctx: &Path) -> KeyResult {
        match key {
            KeyCode::Char('f') => {
                *self.showing = false;
                KeyResult::Consumed
            }
            KeyCode::Char('?') => {
                self.popup.show_commands(&CONFIG_COMMAND_POP_UP);
                KeyResult::Consumed
            }
            _ => KeyResult::PassThrough,
        }
    }
}

impl ConfigModel {
    /// How many DAG runs failed in the last 24 hours, over the environments
    /// that answered. More than the rows of the failed runs view when an
    /// environment has more than a health check returns.
    pub(super) fn failed_total(&self) -> u64 {
        self.health
            .values()
            .map(|health| match health {
                Health::Reachable { failed_runs, .. } => failed_runs.unwrap_or(0),
                Health::Loading | Health::Unreachable => 0,
            })
            .sum()
    }

    pub(super) fn render_failed_runs(&mut self, area: Rect, buf: &mut Buffer) {
        let content_area = self.failed_runs.render_with_filter(area, buf);
        let t = theme();

        let headers = ["Environment", "DAG", "Run id", "Ended", "Duration"];
        let header = Row::new(create_headers(headers)).style(t.table_header_style);

        let rows: Vec<Row> = self
            .failed_runs
            .items()
            .enumerate()
            .map(|(idx, item)| {
                let ended = item.run.end_date.map_or_else(
                    || "-".to_string(),
                    |date| {
                        date.format(&ROW_TIME_FORMAT)
                            .expect("Date formatting with TIME_FORMAT should succeed")
                    },
                );
                let duration =
                    calculate_duration(&item.run).map_or_else(|| "-".to_string(), format_duration);
                Row::new([
                    Line::from(item.environment.clone()),
                    Line::from(item.run.dag_id.to_string()),
                    Line::from(item.run.dag_run_id.to_string()),
                    Line::from(ended),
                    Line::from(duration).right_aligned(),
                ])
                .style(self.failed_runs.row_style(idx))
            })
            .collect();

        // The list is cut when an environment has more failed runs than a
        // health check returns.
        let listed = self.failed_runs.all().len() as u64;
        let total = self.failed_total();
        let count = if total > listed {
            format!("{listed} of {total}")
        } else {
            listed.to_string()
        };
        // A wide panel shows a scheduled run id whole; a narrow one gives the
        // room to the DAG id, which says more.
        let run_id = if area.width >= RUN_ID_MIN_WIDTH {
            Constraint::Length(36)
        } else {
            Constraint::Fill(1)
        };
        let table = Table::new(
            rows,
            [
                Constraint::Percentage(15),
                Constraint::Fill(3),
                run_id,
                Constraint::Length(19),
                Constraint::Length(9),
            ],
        )
        .header(header)
        .block({
            let block = Block::default()
                .border_type(BorderType::Rounded)
                .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
                .border_style(t.border_style)
                .title(format!(
                    " Failed runs, last 24h: {count} | <f> environments | <?> commands "
                ));
            if let Some(title) = self.failed_runs.status_title() {
                block.title_bottom(title)
            } else {
                block
            }
        })
        .row_highlight_style(t.selected_row_style);
        StatefulWidget::render(table, content_area, buf, self.failed_runs.state_mut());
    }
}
