use std::collections::HashMap;

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Paragraph, Row, StatefulWidget, Table, TableState, Widget, Wrap,
};
use time::OffsetDateTime;

use crate::airflow::model::common::{DagRunKey, DagRunList};
use crate::app::model::popup::commands_help::{Command, PanelCommands, TABLE_COMMANDS};
use crate::app::navigation::{Path, Selection};
use crate::app::worker::Action;
use crate::ui::common::{create_headers, truncate_cols};
use crate::ui::constants::AirflowStateColor;
use crate::ui::theme::theme;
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
    /// The failed run the cursor is on, while the user is in the list below the
    /// environments. A key and not a position, since a refresh can move the run.
    failed_run: Option<DagRunKey>,
}

/// The keys shown below the failed runs while the user is in there.
const FAILED_RUN_HINTS: PanelCommands = PanelCommands {
    title: "",
    commands: &[Command::main("Space", "environments", "")],
    shared: &[
        Command::main("Enter", "open", ""),
        Command::main("?", "help", ""),
    ],
};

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
            failed_run: None,
        }
    }

    /// The failed runs of the environment under the cursor, once known.
    fn current_failed_runs(&self) -> Option<&DagRunList> {
        self.failed_runs.get(&self.table.current()?.name)?.as_ref()
    }

    /// The keys of the failed runs of the environment under the cursor.
    fn failed_run_keys(&self) -> Vec<DagRunKey> {
        let runs = self.current_failed_runs().map(|runs| &*runs.dag_runs);
        runs.unwrap_or_default()
            .iter()
            .map(|run| DagRunKey::new(run.dag_id.clone(), run.dag_run_id.clone()))
            .collect()
    }

    /// Where the cursor is in the list of failed runs, if it is in there.
    fn failed_run_position(&self) -> Option<usize> {
        let selected = self.failed_run.as_ref()?;
        self.failed_run_keys()
            .iter()
            .position(|key| key == selected)
    }

    /// Handle a key while the cursor is in the list of failed runs.
    fn failed_run_key(&mut self, key: KeyCode) -> KeyResult {
        let Some(position) = self.failed_run_position() else {
            return KeyResult::Ignored;
        };
        let keys = self.failed_run_keys();
        let last = keys.len() - 1;
        let position = match key {
            KeyCode::Down | KeyCode::Char('j') => (position + 1) % keys.len(),
            KeyCode::Up | KeyCode::Char('k') => position.checked_sub(1).unwrap_or(last),
            KeyCode::Char('g') => 0,
            KeyCode::Char('G') => last,
            KeyCode::Char(' ' | 'h') | KeyCode::Esc | KeyCode::Left => {
                self.failed_run = None;
                return KeyResult::Consumed;
            }
            // Not the environment, which the cursor is not on.
            KeyCode::Char('o') => return KeyResult::Consumed,
            // The filter is for the environments.
            KeyCode::Char('/') => {
                self.failed_run = None;
                return KeyResult::Ignored;
            }
            _ => return KeyResult::Ignored,
        };
        self.failed_run = keys.into_iter().nth(position);
        KeyResult::Consumed
    }

    /// Split `area` into the environments and the failed runs below them. The
    /// failed runs take the lines they need, but no more than the environments
    /// leave or two fifths. Without room for both, only the list the user is in
    /// shows.
    fn split(&self, area: Rect) -> (Rect, Rect) {
        let lines = |count: usize| u16::try_from(count).unwrap_or(u16::MAX);
        // The header and the bottom border. All environments count, so that
        // typing a filter does not move the list below.
        let environments = lines(self.table.all().len() + 2);
        // The borders and a message, or the borders, the header and the runs.
        let (needed, least) = match self.current_failed_runs() {
            Some(runs) if !runs.dag_runs.is_empty() => (lines(runs.dag_runs.len() + 3), 4),
            _ => (3, 3),
        };
        let free = area.height.saturating_sub(environments);
        let room = free.max(area.height.saturating_mul(2) / 5);
        let below = if room >= least {
            needed.min(room)
        } else if self.failed_run_position().is_some() {
            area.height
        } else {
            0
        };
        let [top, bottom] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(below)]).areas(area);
        (top, bottom)
    }

    /// Draw the latest failed runs of the environment under the cursor.
    fn draw_failed_runs(&self, area: Rect, buf: &mut Buffer) {
        let Some(environment) = self.table.current().filter(|_| !area.is_empty()) else {
            return;
        };
        let t = theme();
        let position = self.failed_run_position();
        let title_style = if position.is_some() {
            Style::default().fg(t.accent).add_modifier(Modifier::BOLD)
        } else {
            t.default_style
        };
        let title = format!(" Failed in {}, last 24h ", environment.name);
        let mut block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(t.border_style)
            .title(Span::styled(title, title_style));
        if position.is_some() {
            let hints = FAILED_RUN_HINTS.hints(usize::from(area.width).saturating_sub(3));
            block = block.title_bottom(hints.right_aligned());
        }

        let message = match self.failed_runs.get(&environment.name) {
            None => "Loading...",
            Some(None) => "The failed runs could not be loaded",
            Some(Some(runs)) if runs.dag_runs.is_empty() => "No failed runs",
            Some(Some(runs)) => {
                let shown = runs.dag_runs.len();
                if runs.total > shown {
                    let count = format!(" latest {shown} of {} ", runs.total);
                    let count = Line::styled(count, Style::default().fg(t.text_muted));
                    block = block.title(count.right_aligned());
                }
                // The ids share what the borders (2), the gaps (6) and the age
                // (8, to keep it off the border) leave. Run ids are usually the longer ones.
                let room = usize::from(area.width).saturating_sub(16);
                let dag_width = room * 2 / 5;
                let run_width = room - dag_width;
                let rows = runs.dag_runs.iter().enumerate().map(|(i, run)| {
                    let ended = run.end_date.map(time_since).unwrap_or_default();
                    Row::new([
                        truncate_cols(&run.dag_id, dag_width),
                        truncate_cols(&run.dag_run_id, run_width),
                        ended,
                    ])
                    .style(if i.is_multiple_of(2) {
                        t.default_style
                    } else {
                        t.alt_row_style
                    })
                });
                let widths = [
                    Constraint::Length(u16::try_from(dag_width).unwrap_or(u16::MAX)),
                    Constraint::Fill(1),
                    Constraint::Length(8),
                ];
                let header = Row::new(create_headers(["DAG", "DAG Run ID", "Ended"]));
                let table = Table::new(rows, widths)
                    .header(header.style(t.table_header_style))
                    .column_spacing(3)
                    .block(block)
                    .row_highlight_style(t.selected_row_style);
                let mut state = TableState::default().with_selected(position);
                StatefulWidget::render(table, area, buf, &mut state);
                return;
            }
        };
        Paragraph::new(message)
            .style(Style::default().fg(t.text_muted))
            .centered()
            .wrap(Wrap { trim: true })
            .block(block)
            .render(area, buf);
    }

    /// Handle model-specific keys
    fn keys(&mut self, key: KeyCode) -> KeyResult {
        match key {
            KeyCode::Char(' ') => {
                self.failed_run = self.failed_run_keys().into_iter().next();
                KeyResult::Consumed
            }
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
        commands: &[Command::main(
            "Space",
            "failed runs",
            "Go to the failed runs of the environment, or back",
        )],
        shared: TABLE_COMMANDS,
    };

    fn table_and_popup(&mut self) -> (&mut FilterableTable<AirflowConfig>, &mut Popup) {
        (&mut self.table, &mut self.popup)
    }

    fn overlay_key(&mut self, key: KeyCode) -> KeyResult {
        self.failed_run_key(key)
    }

    fn selection(&self) -> Option<Selection> {
        let environment = self.table.current()?.name.clone();
        Some(match (&self.failed_run, self.failed_run_position()) {
            (Some(run), Some(_)) => Selection::FailedRun {
                environment,
                run: run.clone(),
            },
            _ => Selection::Environment(environment),
        })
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
        let (area, failed_runs_area) = self.split(area);
        self.draw_failed_runs(failed_runs_area, buf);
        if area.is_empty() {
            return;
        }
        self.table.set_focused(self.failed_run_position().is_none());
        self.table
            .render_rows(area, buf, Self::COMMANDS, columns, |item| {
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
            });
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
    fn the_failed_runs_are_those_of_the_environment_under_the_cursor() {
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
            let area = Rect::new(0, 0, 100, 14);
            let mut buf = Buffer::empty(area);
            model.render(area, &mut buf);
            let cells: Vec<&str> = buf.content().iter().map(Cell::symbol).collect();
            let rows = cells.chunks(100).map(<[&str]>::concat);
            rows.map(|row| row.replace(['│', '─', '╭', '╮', '╰', '╯'], " "))
                .map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|row| !row.is_empty())
                .skip_while(|row| !row.starts_with("Failed in"))
                .collect::<Vec<_>>()
        };

        assert_eq!(
            rows_at(0),
            [
                "Failed in prod, last 24h latest 2 of 6",
                "DAG DAG Run ID Ended",
                "etl run_of_etl 5m ago",
                "load run_of_load 2h ago",
            ]
        );
        assert_eq!(
            rows_at(1),
            [
                "Failed in dev, last 24h",
                "DAG DAG Run ID Ended",
                "report run_of_report 1h ago",
            ]
        );
        assert_eq!(rows_at(2), ["Failed in test, last 24h", "No failed runs"]);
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
            let area = Rect::new(0, 0, 60, 10);
            let mut buf = Buffer::empty(area);
            model.render(area, &mut buf);
            let cells: Vec<&str> = buf.content().iter().map(Cell::symbol).collect();
            let mut rows = cells.chunks(60).map(<[&str]>::concat);
            rows.find(|row| row.contains("2h ago")).unwrap()
        };
        let (long_dag, long_run) = ("d".repeat(100), "r".repeat(100));

        let line = line_for(&long_dag, &long_run);
        assert!(line.contains("d…   rrr"), "{line}");
        assert!(line.contains("r…   2h ago"), "{line}");
    }

    #[test]
    fn space_goes_into_the_failed_runs_and_back() {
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
        let runs = |ids: std::ops::Range<usize>| DagRunList {
            dag_runs: ids
                .map(|i| DagRun {
                    dag_id: "etl".into(),
                    dag_run_id: format!("run_{i}").into(),
                    ..DagRun::default()
                })
                .collect(),
            total: 12,
        };
        let press = |model: &mut ConfigModel, code| {
            let key = FlowrsEvent::Key(KeyEvent::new(code, KeyModifiers::NONE));
            model.update(&key, &Path::None).0.is_some()
        };
        let selected = |model: &ConfigModel| match Panel::selection(model) {
            Some(Selection::FailedRun { run, .. }) => run.dag_run_id.to_string(),
            other => format!("{other:?}"),
        };
        // The text on screen, and the text of the highlighted lines.
        let draw = |model: &mut ConfigModel, height: u16| {
            let area = Rect::new(0, 0, 100, height);
            let mut buf = Buffer::empty(area);
            model.render(area, &mut buf);
            let highlight = crate::ui::theme::theme().selected_row_style.bg;
            let text = |cells: &mut dyn Iterator<Item = &Cell>| -> String {
                cells.map(Cell::symbol).collect()
            };
            let cells = buf.content();
            let highlighted = |cell: &&Cell| Some(cell.bg) == highlight;
            (
                text(&mut cells.iter()),
                text(&mut cells.iter().filter(highlighted)),
            )
        };
        let environment = r#"Some(Environment("prod"))"#;

        // Nothing to go into yet.
        press(&mut model, KeyCode::Char(' '));
        assert_eq!(selected(&model), environment);

        let known = Some(runs(0..10));
        model.failed_runs.insert("prod".to_string(), known);
        let (screen, highlighted) = draw(&mut model, 20);
        assert!(screen.contains("run_9") && screen.contains("latest 10 of 12"));
        assert!(screen.contains("Space failed runs"));
        assert!(highlighted.contains("http://prod"), "{highlighted}");

        press(&mut model, KeyCode::Char(' '));
        press(&mut model, KeyCode::Char('j'));
        assert_eq!(selected(&model), "run_1");
        let (screen, highlighted) = draw(&mut model, 20);
        assert!(screen.contains("Space environments"));
        assert!(!screen.contains("Space failed runs"));
        assert!(highlighted.contains("run_1"), "{highlighted}");
        assert!(!highlighted.contains("http://prod"), "{highlighted}");

        // Enter is for the app, which opens the selection.
        assert!(press(&mut model, KeyCode::Enter));

        // A newer failure moves the run down, and the cursor with it.
        let mut newer = runs(0..10);
        newer.dag_runs.rotate_right(1);
        model.failed_runs.insert("prod".to_string(), Some(newer));
        assert_eq!(selected(&model), "run_1");

        // The last run stays in view on a short terminal, which has no room
        // for the environments as well.
        press(&mut model, KeyCode::Char('G'));
        assert_eq!(selected(&model), "run_8");
        let (screen, highlighted) = draw(&mut model, 6);
        assert!(highlighted.contains("run_8"), "{highlighted}");
        assert!(!screen.contains("http://prod"), "{screen}");

        // Esc leaves the list, and is not passed on.
        assert!(!press(&mut model, KeyCode::Esc));
        assert_eq!(selected(&model), environment);
        let (screen, _) = draw(&mut model, 6);
        assert!(screen.contains("http://prod"), "{screen}");

        // A space typed in the filter is not for the list.
        press(&mut model, KeyCode::Char('/'));
        press(&mut model, KeyCode::Char(' '));
        assert!(model.failed_run.is_none());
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
