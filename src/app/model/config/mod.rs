use std::cmp::Reverse;
use std::collections::HashMap;

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Row, StatefulWidget, Table, TableState, Widget};
use time::OffsetDateTime;

use crate::airflow::model::common::{DagRun, DagRunKey, DagRunList, DagRunState};
use crate::app::model::popup::commands_help::{Command, PanelCommands, TABLE_COMMANDS};
use crate::app::model::popup::confirm::ConfirmPopup;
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
    /// Unified popup state (error, commands, or marking a failed run)
    pub popup: Popup<ConfirmPopup>,
    /// The latest runs that failed in the last 24 hours, by environment name;
    /// `None` if they could not be read, and missing until they are known.
    pub failed_runs: HashMap<String, Option<DagRunList>>,
    /// The environment and key of the failed run the cursor is on, while it is
    /// below the environments. Not a position, since a refresh can move the run.
    failed_run: Option<FailedRun>,
    /// The failed runs in the visual selection, from where it started; empty
    /// without one. The runs and not their rows, so that a refresh cannot add
    /// one the user did not pick.
    picked: Vec<FailedRun>,
}

/// The environment and key of a failed run.
type FailedRun = (String, DagRunKey);

/// The lines above the failed runs: a blank one, the title and the header.
const FAILED_RUNS_HEADING: u16 = 3;

/// The hints while the cursor is among the failed runs.
const FAILED_RUN_HINTS: PanelCommands = PanelCommands {
    title: "",
    commands: &[
        Command::main("m", "mark", ""),
        Command::main("Space", "environments", ""),
    ],
    shared: TABLE_COMMANDS,
};

/// The hints while there are no failed runs to go to.
const NO_FAILED_RUNS_HINTS: PanelCommands = PanelCommands {
    title: "",
    commands: &[],
    shared: TABLE_COMMANDS,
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
            picked: Vec::new(),
        }
    }

    /// The latest failed runs of the environments in view, newest first, each
    /// with the name of its environment.
    fn listed_failed_runs(&self) -> Vec<(&str, &DagRun)> {
        let mut listed: Vec<_> = self
            .table
            .items()
            .filter_map(|config| {
                let runs = self.failed_runs.get(&config.name)?.as_ref()?;
                Some(runs.dag_runs.iter().map(|run| (config.name.as_str(), run)))
            })
            .flatten()
            .collect();
        listed.sort_by_key(|(_, run)| Reverse(run.end_date));
        listed
    }

    /// Where the cursor is among the failed runs, if it is there.
    fn failed_run_position(&self) -> Option<usize> {
        self.row_of(self.failed_run.as_ref()?)
    }

    /// The row of `run` among the failed runs, if it is listed.
    fn row_of(&self, (environment, key): &FailedRun) -> Option<usize> {
        self.listed_failed_runs()
            .iter()
            .position(|(name, run)| name == environment && run_key(run) == *key)
    }

    /// The rows of the visual selection.
    fn picked_rows(&self) -> Vec<usize> {
        let rows = self.picked.iter().filter_map(|run| self.row_of(run));
        rows.collect()
    }

    /// Handle a key while the cursor is among the failed runs.
    fn failed_run_key(&mut self, key: KeyCode) -> KeyResult {
        let Some(row) = self.failed_run_position() else {
            // Forget a run that is no longer listed.
            self.leave_failed_runs();
            return KeyResult::Ignored;
        };
        let last = self.listed_failed_runs().len() - 1;
        match key {
            KeyCode::Down | KeyCode::Char('j') => {
                self.move_among_failed_runs((row + 1) % (last + 1));
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.move_among_failed_runs(row.checked_sub(1).unwrap_or(last));
            }
            // The first `g` of `gg` is enough here, and the second changes nothing.
            KeyCode::Char('g') => self.move_among_failed_runs(0),
            KeyCode::Char('G') => self.move_among_failed_runs(last),
            KeyCode::Char('V') => self.picked = self.failed_run.iter().cloned().collect(),
            KeyCode::Esc if !self.picked.is_empty() => self.picked.clear(),
            KeyCode::Char(' ' | 'h') | KeyCode::Esc | KeyCode::Left => self.leave_failed_runs(),
            KeyCode::Char('m') => self.ask_mark(),
            // Not the environment, which the cursor is not on.
            KeyCode::Char('o') => {}
            // The filter is for the environments.
            KeyCode::Char('/') => {
                self.leave_failed_runs();
                return KeyResult::Ignored;
            }
            _ => return KeyResult::Ignored,
        }
        KeyResult::Consumed
    }

    /// Go back to the environments.
    fn leave_failed_runs(&mut self) {
        self.failed_run = None;
        self.picked.clear();
    }

    /// Put the cursor on the failed run at `row`, if there is one.
    fn go_to_failed_run(&mut self, row: usize) {
        let listed = self.listed_failed_runs();
        self.failed_run = listed.get(row).copied().map(failed_run);
    }

    /// Move the cursor to `row`. A visual selection then runs from where it
    /// started to there, or from the cursor if that run is no longer listed.
    fn move_among_failed_runs(&mut self, row: usize) {
        if let Some(start) = self.picked.first() {
            let start = self.row_of(start).or_else(|| self.failed_run_position());
            let start = start.unwrap_or(row);
            let listed = self.listed_failed_runs();
            let mut picked: Vec<_> = listed[start.min(row)..=start.max(row)]
                .iter()
                .copied()
                .map(failed_run)
                .collect();
            if row < start {
                picked.reverse();
            }
            self.picked = picked;
        }
        self.go_to_failed_run(row);
    }

    /// Ask which state to mark the selected failed runs as, or the one under
    /// the cursor.
    fn ask_mark(&mut self) {
        let listed = self.listed_failed_runs();
        let mut rows = self.picked_rows();
        if rows.is_empty() {
            rows.extend(self.failed_run_position());
        }
        let runs: Vec<FailedRun> = rows.iter().map(|&row| failed_run(listed[row])).collect();
        let question = match runs.as_slice() {
            [] => return,
            [(environment, run)] => format!(
                "Mark {} of {} in {environment} as",
                run.dag_run_id, run.dag_id
            ),
            _ => {
                let mut environments: Vec<&str> = runs.iter().map(|(name, _)| &**name).collect();
                environments.sort_unstable();
                environments.dedup();
                let environments = environments.join(", ");
                format!("Mark {} failed runs in {environments} as", runs.len())
            }
        };
        let mark_as = |status: DagRunState| {
            runs.iter()
                .map(|(environment, run)| {
                    Action::MarkFailedRun {
                        environment: environment.clone(),
                        run: run.clone(),
                        status: status.clone(),
                    }
                    .into()
                })
                .collect()
        };
        self.popup.show_custom(ConfirmPopup::choose(
            question,
            vec![
                ("Success", mark_as(DagRunState::Success)),
                ("Queued", mark_as(DagRunState::Queued)),
            ],
        ));
    }

    /// Take a run that no longer counts as failed off the list. If the cursor
    /// is on it, it goes to the run that takes its place.
    pub fn remove_failed_run(&mut self, environment: &str, key: &DagRunKey) {
        let row = self.failed_run_position();
        let Some(Some(runs)) = self.failed_runs.get_mut(environment) else {
            return;
        };
        let listed = runs.dag_runs.len();
        runs.dag_runs.retain(|run| run_key(run) != *key);
        let removed = listed - runs.dag_runs.len();
        runs.total = runs.total.saturating_sub(removed);
        if let (Some(row), None) = (row, self.failed_run_position()) {
            let last = self.listed_failed_runs().len().saturating_sub(1);
            self.go_to_failed_run(row.min(last));
        }
    }

    /// The main keys for where the cursor is.
    fn hints(&self) -> &'static PanelCommands {
        if self.failed_run_position().is_some() {
            &FAILED_RUN_HINTS
        } else if self.listed_failed_runs().is_empty() {
            &NO_FAILED_RUNS_HINTS
        } else {
            Self::COMMANDS
        }
    }

    /// How many of the `height` lines inside the border the failed runs take.
    /// They follow the environments, but get half if there are too many of
    /// those. Without room for both, only the list with the cursor shows.
    fn failed_runs_height(&self, height: u16) -> u16 {
        let lines = |count: usize| u16::try_from(count).unwrap_or(u16::MAX);
        let runs = lines(self.listed_failed_runs().len());
        if runs == 0 {
            return 0;
        }
        // The environments have a header.
        let free = height.saturating_sub(lines(self.table.len() + 1));
        let needed = runs.saturating_add(FAILED_RUNS_HEADING);
        match needed.min(free.max(height / 2)) {
            // All that is left below the environments, so that they stay on top.
            enough if enough > FAILED_RUNS_HEADING => enough.max(free),
            _ if self.failed_run_position().is_some() => height,
            _ => 0,
        }
    }

    /// Draw the failed runs of all environments in `area`.
    fn draw_failed_runs(&self, area: Rect, buf: &mut Buffer) {
        let runs = self.listed_failed_runs();
        if area.is_empty() || runs.is_empty() {
            return;
        }
        let t = theme();
        let [_, title_area, table_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(area);

        let muted = Style::default().fg(t.text_muted);
        let title = Style::default()
            .fg(AirflowStateColor::Failed.into())
            .add_modifier(Modifier::BOLD);
        // The count first, as its color covers the whole line.
        let total: usize = self
            .table
            .items()
            .filter_map(|config| self.failed_runs.get(&config.name)?.as_ref())
            .map(|runs| runs.total)
            .sum();
        if total > runs.len() {
            Line::styled(format!("latest {} of {total} ", runs.len()), muted)
                .right_aligned()
                .render(title_area, buf);
        }
        Line::from(vec![
            Span::styled("Needs attention", title),
            Span::styled("  failed in the last 24h", muted),
        ])
        .render(title_area, buf);

        // The first and last column line up with those of the environments. The
        // ids share the rest, less the gaps. Run ids are usually the longer ones.
        let width = usize::from(area.width);
        let name_width = (width + 2) / 5;
        let room = width.saturating_sub(name_width + 11 + 3 * 3);
        let dag_width = room * 2 / 5;
        let picked = self.picked_rows();
        let rows = runs.iter().enumerate().map(|(i, (name, run))| {
            Row::new([
                truncate_cols(name, name_width),
                truncate_cols(&run.dag_id, dag_width),
                truncate_cols(&run.dag_run_id, room - dag_width),
                run.end_date.map(time_since).unwrap_or_default(),
            ])
            .style(if picked.contains(&i) {
                t.marked_style
            } else if i.is_multiple_of(2) {
                t.default_style
            } else {
                t.alt_row_style
            })
        });
        let fixed = |width: usize| Constraint::Length(u16::try_from(width).unwrap_or(u16::MAX));
        let widths = [
            fixed(name_width),
            fixed(dag_width),
            Constraint::Fill(1),
            Constraint::Length(11),
        ];
        let header = Row::new(create_headers([
            "Environment",
            "DAG",
            "DAG Run ID",
            "Ended",
        ]));
        let table = Table::new(rows, widths)
            .header(header.style(t.table_header_style))
            .column_spacing(3)
            .row_highlight_style(t.selected_row_style);
        let mut state = TableState::default().with_selected(self.failed_run_position());
        StatefulWidget::render(table, table_area, buf, &mut state);
    }

    /// Handle model-specific keys
    fn keys(&mut self, key: KeyCode) -> KeyResult {
        match key {
            KeyCode::Char(' ') => {
                self.go_to_failed_run(0);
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
    type PopUp = ConfirmPopup;
    const VISUAL_MODE: bool = false;
    const COMMANDS: &'static PanelCommands = &PanelCommands {
        title: "Environment keys",
        commands: &[
            Command::main(
                "Space",
                "failed runs",
                "Go to the failed runs, or back to the environments",
            ),
            Command::new("m", "Mark the selected failed runs as success or queued"),
            Command::new("V", "Select several failed runs"),
        ],
        shared: TABLE_COMMANDS,
    };

    fn table_and_popup(
        &mut self,
    ) -> (
        &mut FilterableTable<AirflowConfig>,
        &mut Popup<ConfirmPopup>,
    ) {
        (&mut self.table, &mut self.popup)
    }

    fn end_selection(&mut self) {
        self.picked.clear();
    }

    fn overlay_key(&mut self, key: KeyCode) -> KeyResult {
        self.failed_run_key(key)
    }

    fn selection(&self) -> Option<Selection> {
        if self.failed_run_position().is_some() {
            let (environment, run) = self.failed_run.clone()?;
            return Some(Selection::FailedRun { environment, run });
        }
        let environment = self.table.current()?;
        Some(Selection::Environment(environment.name.clone()))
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
        // Inside the borders at the sides and the bottom.
        let inside = Rect {
            x: area.x + 1,
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(1),
            ..area
        };
        let below = self.failed_runs_height(inside.height);
        self.table.set_space_below(below);
        self.table.set_focused(self.failed_run_position().is_none());
        let picked = self.picked_rows().len();
        let visual = (picked > 0).then(|| format!("-- VISUAL ({picked} selected) --"));
        self.table.set_notes(visual, None);
        let hints = self.hints();
        self.table.render_rows(area, buf, hints, columns, |item| {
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
        let failed_runs_area = Rect {
            y: inside.bottom() - below,
            height: below,
            ..inside
        };
        self.draw_failed_runs(failed_runs_area, buf);
    }
}

fn failed_run((environment, run): (&str, &DagRun)) -> FailedRun {
    (environment.to_string(), run_key(run))
}

fn run_key(run: &DagRun) -> DagRunKey {
    DagRunKey::new(run.dag_id.clone(), run.dag_run_id.clone())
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

    fn server(name: &str) -> String {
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
    }

    /// A run of DAG `dag_id` that ended `minutes` ago.
    fn failed(dag_id: &str, dag_run_id: &str, minutes: i64) -> DagRun {
        DagRun {
            dag_id: dag_id.into(),
            dag_run_id: dag_run_id.into(),
            end_date: Some(OffsetDateTime::now_utc() - time::Duration::minutes(minutes)),
            ..DagRun::default()
        }
    }

    /// The environments `prod` and `dev`, with the cursor on `prod`. `etl` has
    /// failed in both, in runs with the same id.
    fn model_with_failed_runs() -> ConfigModel {
        let config = FlowrsConfig::parse_toml(&(server("prod") + &server("dev"))).unwrap();
        let mut model = ConfigModel::new(&config.servers);
        model.table.state_mut().select(Some(0));
        let prod = DagRunList {
            dag_runs: vec![failed("etl", "monday", 5), failed("load", "monday", 150)],
            total: 6,
        };
        let dev = DagRunList {
            dag_runs: vec![failed("etl", "monday", 60)],
            total: 1,
        };
        model.failed_runs.insert("prod".to_string(), Some(prod));
        model.failed_runs.insert("dev".to_string(), Some(dev));
        model
    }

    /// The lines on screen without borders and extra spaces, and the
    /// highlighted one.
    fn draw(model: &mut ConfigModel, width: u16, height: u16) -> (Vec<String>, String) {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        model.render(area, &mut buf);
        let highlight = crate::ui::theme::theme().selected_row_style.bg;
        let text = |row: &[Cell]| {
            let row: String = row.iter().map(Cell::symbol).collect();
            let row = row.replace('│', " ");
            row.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let rows = || buf.content().chunks(width.into());
        let highlighted = rows().find(|row| Some(row[1].bg) == highlight);
        let mut lines: Vec<String> = rows().map(text).collect();
        lines.pop();
        (lines, highlighted.map(text).unwrap_or_default())
    }

    fn press(model: &mut ConfigModel, code: KeyCode) {
        let key = FlowrsEvent::Key(KeyEvent::new(code, KeyModifiers::NONE));
        model.update(&key, &Path::None);
    }

    #[test]
    fn the_failed_runs_of_all_environments_follow_them_newest_first() {
        let mut model = model_with_failed_runs();
        let expected = [
            "Name Endpoint Managed Version Failed 24h",
            "prod http://prod - v2 6",
            "dev http://dev - v2 1",
            "",
            "Needs attention failed in the last 24h latest 3 of 7",
            "Environment DAG DAG Run ID Ended",
            "prod etl monday 5m ago",
            "dev etl monday 1h ago",
            "prod load monday 2h ago",
            "",
        ];
        assert_eq!(draw(&mut model, 100, 11).0, expected);

        // Filtering the environments filters their failed runs too.
        for key in "/dev".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        press(&mut model, KeyCode::Enter);
        let (lines, _) = draw(&mut model, 100, 11);
        assert!(lines.contains(&"dev etl monday 1h ago".to_string()));
        assert!(!lines.iter().any(|line| line.contains("prod")), "{lines:?}");
    }

    #[test]
    fn without_failed_runs_only_the_environments_show() {
        let mut model = model_with_failed_runs();
        for runs in model.failed_runs.values_mut() {
            *runs = Some(DagRunList::default());
        }

        let (lines, _) = draw(&mut model, 100, 11);
        assert!(lines[3..].iter().all(String::is_empty), "{lines:?}");

        // The cursor goes round the environments as usual.
        press(&mut model, KeyCode::Char('k'));
        assert_eq!(draw(&mut model, 100, 11).1, "dev http://dev - v2 0");
    }

    #[test]
    fn each_list_has_its_own_cursor_and_space_switches() {
        let mut model = model_with_failed_runs();
        let mut after = |key: char| {
            press(&mut model, KeyCode::Char(key));
            draw(&mut model, 100, 11).1
        };
        let prod = "prod http://prod - v2 6";
        let dev = "dev http://dev - v2 1";
        let newest = "prod etl monday 5m ago";
        let oldest = "prod load monday 2h ago";

        // Past the last environment comes the first one.
        assert_eq!(after('j'), dev);
        assert_eq!(after('j'), prod);
        assert_eq!(after('k'), dev);

        assert_eq!(after(' '), newest);
        assert_eq!(after('j'), "dev etl monday 1h ago");
        assert_eq!(after('j'), oldest);
        assert_eq!(after('j'), newest);
        assert_eq!(after('k'), oldest);
        assert_eq!(after('g'), newest);
        assert_eq!(after('G'), oldest);
        // Back on the environment the cursor was on.
        assert_eq!(after(' '), dev);

        // Esc goes back too, and is not passed on.
        press(&mut model, KeyCode::Char(' '));
        let esc = FlowrsEvent::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(model.update(&esc, &Path::None).0.is_none());
        assert_eq!(draw(&mut model, 100, 11).1, dev);
    }

    #[test]
    fn the_hints_say_where_space_goes() {
        let mut model = model_with_failed_runs();
        let hints = |model: &ConfigModel| model.hints().hints(80).to_string();

        assert!(hints(&model).contains("Space failed runs"));
        press(&mut model, KeyCode::Char(' '));
        assert!(hints(&model).contains("Space environments"));

        model.failed_runs.clear();
        assert!(!hints(&model).contains("Space"));
    }

    #[test]
    fn the_cursor_stays_on_its_failed_run_across_a_refresh() {
        let mut model = model_with_failed_runs();
        for key in " j".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        // The same ids failed in `prod` too.
        let in_dev = Some(Selection::FailedRun {
            environment: "dev".to_string(),
            run: DagRunKey::new("etl", "monday"),
        });
        assert_eq!(Panel::selection(&model), in_dev);

        let newer = DagRunList {
            dag_runs: vec![failed("report", "tuesday", 1), failed("etl", "monday", 60)],
            total: 2,
        };
        model.failed_runs.insert("dev".to_string(), Some(newer));
        assert_eq!(Panel::selection(&model), in_dev);

        // Once it is gone, the cursor is back among the environments.
        let none = Some(DagRunList::default());
        model.failed_runs.insert("dev".to_string(), none);
        let prod = Some(Selection::Environment("prod".to_string()));
        assert_eq!(Panel::selection(&model), prod);
    }

    #[test]
    fn m_asks_for_the_run_and_its_environment_and_the_cursor_goes_to_the_next() {
        let mut model = model_with_failed_runs();
        // Not while the cursor is on an environment.
        press(&mut model, KeyCode::Char('m'));
        assert!(model.popup.is_none());

        for key in " jm".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        let (lines, _) = draw(&mut model, 100, 20);
        let question = "Mark monday of etl in dev as";
        assert!(lines.iter().any(|l| l.contains(question)), "{lines:?}");

        let enter = FlowrsEvent::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let (passed_on, messages) = model.update(&enter, &Path::None);
        assert!(passed_on.is_none() && model.popup.is_none());
        let [WorkerMessage::Action(Action::MarkFailedRun {
            environment,
            run,
            status: DagRunState::Success,
        })] = messages.as_slice()
        else {
            panic!("{messages:?}");
        };
        assert_eq!(environment, "dev");

        model.remove_failed_run(environment, run);
        assert_eq!(draw(&mut model, 100, 11).1, "prod load monday 2h ago");
        model.remove_failed_run("prod", &DagRunKey::new("load", "monday"));
        assert_eq!(draw(&mut model, 100, 11).1, "prod etl monday 5m ago");
        model.remove_failed_run("prod", &DagRunKey::new("etl", "monday"));
        assert_eq!(draw(&mut model, 100, 11).1, "prod http://prod - v2 4");
    }

    #[test]
    fn a_visual_selection_marks_only_the_runs_the_user_picked() {
        let mut model = model_with_failed_runs();
        for key in " Vj".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        let status = |model: &mut ConfigModel| {
            let area = Rect::new(0, 0, 100, 11);
            let mut buf = Buffer::empty(area);
            model.render(area, &mut buf);
            let cells = buf.content().iter().map(Cell::symbol);
            cells.collect::<String>()
        };
        assert!(status(&mut model).contains("-- VISUAL (2 selected) --"));

        // A run that fails in between is not selected.
        let dev = DagRunList {
            dag_runs: vec![failed("new", "tuesday", 30), failed("etl", "monday", 60)],
            total: 2,
        };
        model.failed_runs.insert("dev".to_string(), Some(dev));
        press(&mut model, KeyCode::Char('m'));
        let (lines, _) = draw(&mut model, 100, 20);
        let question = "Mark 2 failed runs in dev, prod as";
        assert!(lines.iter().any(|l| l.contains(question)), "{lines:?}");

        let enter = FlowrsEvent::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let (_, messages) = model.update(&enter, &Path::None);
        let marked: Vec<String> = messages
            .iter()
            .map(|message| match message {
                WorkerMessage::Action(Action::MarkFailedRun {
                    environment, run, ..
                }) => format!("{environment}/{run}"),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(marked, ["prod/etl/monday", "dev/etl/monday"]);
        assert!(!status(&mut model).contains("VISUAL"));
    }

    #[test]
    fn esc_ends_a_visual_selection_before_it_leaves_the_failed_runs() {
        let mut model = model_with_failed_runs();
        for key in " GVkk".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        assert_eq!(model.picked_rows(), [2, 1, 0]);
        press(&mut model, KeyCode::Char('j'));
        assert_eq!(model.picked_rows(), [2, 1]);

        press(&mut model, KeyCode::Esc);
        assert!(model.picked.is_empty() && model.failed_run.is_some());
        press(&mut model, KeyCode::Esc);
        assert!(model.failed_run.is_none());

        // Leaving with a selection ends it.
        for key in " V ".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        assert!(model.picked.is_empty() && model.failed_run.is_none());
    }

    #[test]
    fn keys_typed_in_the_filter_do_not_move_the_cursor() {
        let mut model = model_with_failed_runs();
        for key in " / ".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        assert!(model.failed_run.is_none());
    }

    #[test]
    fn a_short_panel_shows_the_list_with_the_cursor() {
        let mut model = model_with_failed_runs();
        assert_eq!(draw(&mut model, 100, 5).1, "prod http://prod - v2 6");

        for key in " G".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        assert_eq!(draw(&mut model, 100, 5).1, "prod load monday 2h ago");
    }

    #[test]
    fn many_environments_leave_half_to_the_failed_runs() {
        let toml: String = (0..30).map(|i| server(&format!("env_{i}"))).collect();
        let config = FlowrsConfig::parse_toml(&toml).unwrap();
        let mut model = ConfigModel::new(&config.servers);
        let runs = DagRunList {
            dag_runs: (0..5)
                .map(|i| failed("etl", &format!("run_{i}"), i))
                .collect(),
            total: 5,
        };
        for i in 0..3 {
            model
                .failed_runs
                .insert(format!("env_{i}"), Some(runs.clone()));
        }

        let (lines, _) = draw(&mut model, 100, 21);
        let title = lines
            .iter()
            .position(|line| line.starts_with("Needs attention"));
        assert_eq!(title, Some(11), "{lines:?}");
    }

    #[test]
    fn long_ids_leave_room_for_each_other_and_the_age() {
        let mut model = model_with_failed_runs();
        let long = failed(&"d".repeat(100), &"r".repeat(100), 150);
        let runs = DagRunList {
            dag_runs: vec![long],
            total: 1,
        };
        model.failed_runs.insert("dev".to_string(), Some(runs));

        let (lines, _) = draw(&mut model, 80, 12);
        let line = lines.iter().find(|line| line.contains("ddd")).unwrap();
        assert!(line.starts_with("dev ddd"), "{line}");
        assert!(line.contains("d… rrr"), "{line}");
        assert!(line.ends_with("r… 2h ago"), "{line}");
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
