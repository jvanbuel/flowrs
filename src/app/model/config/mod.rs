use std::collections::HashMap;

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use time::OffsetDateTime;

use crate::airflow::model::common::DagRunList;
use crate::app::model::popup::commands_help::{PanelCommands, TABLE_COMMANDS};
use crate::app::navigation::{Path, Selection};
use crate::app::worker::Action;
use crate::ui::common::truncate_cols;
use crate::ui::constants::AirflowStateColor;
use flowrs_config::AirflowConfig;

use super::table_panel::TablePanel;
use super::{FilterableTable, KeyResult, Popup};

#[derive(Debug)]
pub struct ConfigModel {
    /// Filterable table containing all configs and filtered view
    pub table: FilterableTable<AirflowConfig>,
    /// Unified popup state (error, commands, or none for this model)
    pub popup: Popup,
    /// The latest runs that failed in the last 24 hours, by environment name;
    /// `None` if they could not be read, and missing until they are known.
    pub failed_runs: HashMap<String, Option<DagRunList>>,
}

impl ConfigModel {
    pub fn new(configs: &[AirflowConfig]) -> Self {
        let mut table = FilterableTable::new();
        table.set_items(configs.to_vec());
        // Long endpoints would otherwise run into the next column.
        table.set_column_spacing(3);

        Self {
            table,
            popup: Popup::None,
            failed_runs: HashMap::new(),
        }
    }

    /// The latest failed runs of the environment under the cursor, as a tree
    /// below it, in a panel of `width` columns. Empty until they are known.
    fn failed_run_lines(&self, width: u16) -> Vec<Line<'static>> {
        let selected = self.table.current();
        let Some(Some(runs)) = selected.and_then(|config| self.failed_runs.get(&config.name))
        else {
            return vec![];
        };
        let shown = &runs.dag_runs;
        let longest = |lengths: &mut dyn Iterator<Item = usize>| lengths.max().unwrap_or(0);
        let dag_width = longest(&mut shown.iter().map(|run| run.dag_id.chars().count()));
        let run_width = longest(&mut shown.iter().map(|run| run.dag_run_id.chars().count()));
        // The ids share what the borders (2), the branch (4), the gaps (6) and
        // the age (7) leave. One gets more than half if the other needs less.
        let room = usize::from(width).saturating_sub(19);
        let dag_width = dag_width.min((room / 2).max(room.saturating_sub(run_width)));
        let run_width = run_width.min(room - dag_width);
        let mut lines: Vec<String> = shown
            .iter()
            .map(|run| {
                let dag_id = truncate_cols(&run.dag_id, dag_width);
                let dag_run_id = truncate_cols(&run.dag_run_id, run_width);
                let ended = run.end_date.map(time_since).unwrap_or_default();
                format!("{dag_id:<dag_width$}   {dag_run_id:<run_width$}   {ended}")
            })
            .collect();
        match runs.total.saturating_sub(shown.len()) {
            0 if shown.is_empty() => lines.push("no failed runs".to_string()),
            0 => {}
            more => lines.push(format!("{more} more")),
        }
        let last = lines.len() - 1;
        lines
            .into_iter()
            .enumerate()
            .map(|(i, line)| Line::from(format!("  {} {line}", if i == last { "└" } else { "├" })))
            .collect()
    }

    /// Handle model-specific keys
    fn keys(&mut self, key: KeyCode) -> KeyResult {
        match key {
            KeyCode::Char('o') => {
                if let Some(item) = self.table.current() {
                    return KeyResult::PassWith(vec![Action::OpenEnvironment {
                        name: item.name.clone(),
                        endpoint: item.endpoint.clone(),
                    }
                    .into()]);
                }
                KeyResult::PassThrough
            }
            _ => KeyResult::PassThrough,
        }
    }
}

impl TablePanel for ConfigModel {
    type Row = AirflowConfig;
    type PopUp = ();
    const VISUAL_MODE: bool = false;
    const COMMANDS: &'static PanelCommands = &PanelCommands {
        title: "Environment keys",
        commands: &[],
        shared: TABLE_COMMANDS,
    };

    fn table_and_popup(&mut self) -> (&mut FilterableTable<AirflowConfig>, &mut Popup) {
        (&mut self.table, &mut self.popup)
    }

    fn selection(&self) -> Option<Selection> {
        self.table
            .current()
            .map(|config| Selection::Environment(config.name.clone()))
    }

    fn handle_keys(&mut self, key: KeyCode, _ctx: &Path) -> KeyResult {
        self.keys(key)
    }

    fn draw_table(&mut self, area: Rect, buf: &mut Buffer) {
        let columns = [
            ("Name", Constraint::Percentage(20)),
            ("Endpoint", Constraint::Fill(1)),
            ("Managed", Constraint::Percentage(15)),
            ("Version", Constraint::Length(7)),
            // One wider than its title, to keep it off the border.
            ("Failed 24h", Constraint::Length(11)),
        ];
        let details = self.failed_run_lines(area.width);
        self.table.render_rows_with_details(
            area,
            buf,
            Self::COMMANDS,
            columns,
            |item| {
                [
                    Line::from(item.name.clone()),
                    Line::from(item.endpoint.clone()),
                    Line::from(
                        item.managed
                            .as_ref()
                            .map_or_else(|| "-".to_string(), ToString::to_string),
                    ),
                    Line::from(match item.version {
                        flowrs_config::AirflowVersion::V2 => "v2",
                        flowrs_config::AirflowVersion::V3 => "v3",
                    }),
                    Line::from(match self.failed_runs.get(&item.name) {
                        Some(Some(runs)) => {
                            let color = if runs.total == 0 {
                                AirflowStateColor::Success
                            } else {
                                AirflowStateColor::Failed
                            };
                            Span::styled(runs.total.to_string(), Style::default().fg(color.into()))
                        }
                        Some(None) => Span::raw("error"),
                        None => Span::raw("..."),
                    }),
                ]
            },
            details,
        );
    }
}

/// How long ago `time` was, in whole hours, or minutes within the hour.
fn time_since(time: OffsetDateTime) -> String {
    let minutes = (OffsetDateTime::now_utc() - time).whole_minutes().max(0);
    if minutes < 60 {
        format!("{minutes}m ago")
    } else {
        format!("{}h ago", minutes / 60)
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyEvent, KeyModifiers};
    use flowrs_config::FlowrsConfig;
    use ratatui::buffer::Cell;

    use super::*;
    use crate::airflow::model::common::DagRun;
    use crate::app::events::custom::FlowrsEvent;
    use crate::app::model::{Model, Panel};
    use crate::app::worker::WorkerMessage;

    #[test]
    fn no_failed_runs_is_green_and_any_is_red() {
        let config = FlowrsConfig::parse_toml(
            r#"
            [[servers]]
            name = "prod"
            endpoint = "http://prod"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"
            "#,
        )
        .unwrap();
        let mut model = ConfigModel::new(&config.servers);
        let mut color_of = |total: usize| {
            let runs = DagRunList {
                dag_runs: vec![],
                total,
            };
            model.failed_runs.insert("prod".to_string(), Some(runs));
            let area = Rect::new(0, 0, 100, 5);
            let mut buf = Buffer::empty(area);
            model.render(area, &mut buf);
            let digit = total.to_string();
            let cell = buf.content().iter().find(|cell| cell.symbol() == digit);
            cell.unwrap().fg
        };

        assert_eq!(color_of(0), AirflowStateColor::Success.into());
        assert_eq!(color_of(1), AirflowStateColor::Failed.into());
    }

    #[test]
    fn only_the_environment_under_the_cursor_lists_its_failed_runs() {
        let server = |name: &str| {
            format!(
                r#"
                [[servers]]
                name = "{name}"
                endpoint = "http://{name}"
                [servers.auth.Basic]
                username = "airflow"
                password = "airflow"
                "#
            )
        };
        let toml = server("prod") + &server("dev") + &server("test");
        let config = FlowrsConfig::parse_toml(&toml).unwrap();
        let mut model = ConfigModel::new(&config.servers);
        let ended = |minutes| Some(OffsetDateTime::now_utc() - time::Duration::minutes(minutes));
        let run = |dag_id: &str, end_date| DagRun {
            dag_id: dag_id.into(),
            dag_run_id: format!("run_of_{dag_id}").into(),
            end_date,
            ..DagRun::default()
        };
        let prod = DagRunList {
            dag_runs: vec![run("etl", ended(5)), run("load", ended(150))],
            total: 6,
        };
        let dev = DagRunList {
            dag_runs: vec![run("report", ended(60))],
            total: 1,
        };
        model.failed_runs.insert("prod".to_string(), Some(prod));
        model.failed_runs.insert("dev".to_string(), Some(dev));
        let none = DagRunList::default();
        model.failed_runs.insert("test".to_string(), Some(none));
        let mut rows_at = |cursor: usize| {
            model.table.state_mut().select(Some(cursor));
            let area = Rect::new(0, 0, 100, 9);
            let mut buf = Buffer::empty(area);
            model.render(area, &mut buf);
            let cells: Vec<&str> = buf.content().iter().map(Cell::symbol).collect();
            // Without the header and the bottom border.
            let rows = cells.chunks(100).skip(1).take(7).map(<[&str]>::concat);
            rows.map(|row| row.replace('│', " "))
                .map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|row| !row.is_empty())
                .collect::<Vec<_>>()
        };

        assert_eq!(
            rows_at(0),
            [
                "prod http://prod - v2 6",
                "├ etl run_of_etl 5m ago",
                "├ load run_of_load 2h ago",
                "└ 4 more",
                "dev http://dev - v2 1",
                "test http://test - v2 0",
            ]
        );
        assert_eq!(
            rows_at(1),
            [
                "prod http://prod - v2 6",
                "dev http://dev - v2 1",
                "└ report run_of_report 1h ago",
                "test http://test - v2 0",
            ]
        );
        assert_eq!(
            rows_at(2),
            [
                "prod http://prod - v2 6",
                "dev http://dev - v2 1",
                "test http://test - v2 0",
                "└ no failed runs",
            ]
        );
    }

    #[test]
    fn a_short_panel_still_shows_the_environment_under_the_cursor() {
        let config = FlowrsConfig::parse_toml(
            r#"
            [[servers]]
            name = "prod"
            endpoint = "http://prod"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"
            "#,
        )
        .unwrap();
        let mut model = ConfigModel::new(&config.servers);
        let runs = DagRunList {
            dag_runs: vec![DagRun::default(); 3],
            total: 7,
        };
        model.failed_runs.insert("prod".to_string(), Some(runs));
        model.table.state_mut().select(Some(0));

        // Room for the header, three lines and the border.
        let area = Rect::new(0, 0, 100, 5);
        let mut buf = Buffer::empty(area);
        model.render(area, &mut buf);

        let screen: String = buf.content().iter().map(Cell::symbol).collect();
        assert!(screen.contains("http://prod"), "{screen}");
    }

    #[test]
    fn long_ids_leave_room_for_each_other_and_the_age() {
        let config = FlowrsConfig::parse_toml(
            r#"
            [[servers]]
            name = "prod"
            endpoint = "http://prod"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"
            "#,
        )
        .unwrap();
        let mut model = ConfigModel::new(&config.servers);
        model.table.state_mut().select(Some(0));
        let mut line_for = |dag_id: &str, dag_run_id: &str| {
            let run = DagRun {
                dag_id: dag_id.into(),
                dag_run_id: dag_run_id.into(),
                end_date: Some(OffsetDateTime::now_utc() - time::Duration::minutes(150)),
                ..DagRun::default()
            };
            let runs = DagRunList {
                dag_runs: vec![run],
                total: 1,
            };
            model.failed_runs.insert("prod".to_string(), Some(runs));
            let area = Rect::new(0, 0, 60, 6);
            let mut buf = Buffer::empty(area);
            model.render(area, &mut buf);
            let cells: Vec<&str> = buf.content().iter().map(Cell::symbol).collect();
            cells.chunks(60).nth(2).unwrap().concat()
        };
        let (long_dag, long_run) = ("d".repeat(100), "r".repeat(100));

        let line = line_for(&long_dag, "manual_1");
        assert!(line.contains("d…   manual_1   2h ago"), "{line}");
        let line = line_for("etl", &long_run);
        assert!(line.contains("etl   rrr"), "{line}");
        assert!(line.contains("r…   2h ago"), "{line}");
        let line = line_for(&long_dag, &long_run);
        assert!(line.contains("d…   rrr"), "{line}");
        assert!(line.contains("r…   2h ago"), "{line}");
    }

    #[test]
    fn o_opens_the_environment_under_the_cursor() {
        let config = FlowrsConfig::parse_toml(
            r#"
            active_server = "prod"

            [[servers]]
            name = "prod"
            endpoint = "http://prod:8080"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"

            [[servers]]
            name = "dev"
            endpoint = "http://dev:8080"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"
            "#,
        )
        .unwrap();
        let mut model = ConfigModel::new(&config.servers);
        model.table.state_mut().select(Some(1));

        let key = FlowrsEvent::Key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        let (_, messages) = model.update(&key, &Path::None);

        assert!(
            matches!(
                messages.as_slice(),
                [WorkerMessage::Action(Action::OpenEnvironment { name, endpoint })]
                    if name == "dev" && endpoint == "http://dev:8080"
            ),
            "{messages:?}"
        );
    }
}
