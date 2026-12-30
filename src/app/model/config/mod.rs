use std::cmp::Reverse;
use std::collections::HashMap;

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use time::OffsetDateTime;

use crate::airflow::model::common::{DagRun, DagRunKey, DagRunList, DagRunState};
use crate::app::model::popup::commands_help::{Command, PanelCommands, TABLE_COMMANDS};
use crate::app::model::popup::confirm::ConfirmPopup;
use crate::app::navigation::{Path, Selection};
use crate::app::worker::Action;
use crate::ui::common::truncate_cols;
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
    /// why they could not be read instead, and missing until either is known.
    pub failed_runs: HashMap<String, Result<DagRunList, String>>,
    /// The failed runs of the environments in view, newest first. The cursor is
    /// here while a row is selected, and otherwise among the environments.
    listed_runs: FilterableTable<FailedRun>,
}

/// A failed run and the environment it is in.
#[derive(Clone, Debug)]
pub struct FailedRun {
    pub environment: String,
    pub run: DagRun,
}

impl FailedRun {
    pub fn key(&self) -> DagRunKey {
        DagRunKey::new(self.run.dag_id.clone(), self.run.dag_run_id.clone())
    }
}

/// The lines above the failed runs: a blank one, the title and the header. The
/// environments that could not be read come between the last two.
const FAILED_RUNS_HEADING: u16 = 3;

/// The most lines for environments that could not be read, so that they leave
/// room for the failed runs when no server can be reached.
const MAX_UNREADABLE: usize = 3;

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
        let mut listed_runs = FilterableTable::new();
        listed_runs.set_column_spacing(3);

        Self {
            table,
            popup: Popup::None,
            failed_runs: HashMap::new(),
            listed_runs,
        }
    }

    /// Store the failed runs of `environment`, or why they could not be read.
    pub fn set_failed_runs(&mut self, environment: &str, runs: Result<DagRunList, String>) {
        self.failed_runs.insert(environment.to_string(), runs);
        self.list_failed_runs();
    }

    /// Take a run that no longer counts as failed off the list.
    pub fn remove_failed_run(&mut self, environment: &str, key: &DagRunKey) {
        let Some(Ok(runs)) = self.failed_runs.get_mut(environment) else {
            return;
        };
        let listed = runs.dag_runs.len();
        runs.dag_runs
            .retain(|run| run.dag_id != key.dag_id || run.dag_run_id != key.dag_run_id);
        let removed = listed - runs.dag_runs.len();
        runs.total = runs.total.saturating_sub(removed);
        self.list_failed_runs();
    }

    /// List the failed runs of the environments in view.
    fn list_failed_runs(&mut self) {
        let mut listed = Vec::new();
        for config in self.table.items() {
            if let Some(Ok(runs)) = self.failed_runs.get(&config.name) {
                listed.extend(runs.dag_runs.iter().map(|run| FailedRun {
                    environment: config.name.clone(),
                    run: run.clone(),
                }));
            }
        }
        listed.sort_by_key(|failed| Reverse(failed.run.end_date));
        self.listed_runs.set_items(listed);
    }

    /// The names of the environments in view whose failed runs could not be
    /// read, and why, in at most [`MAX_UNREADABLE`] lines.
    fn unreadable(&self) -> Vec<(String, String)> {
        let mut lines: Vec<_> = self
            .table
            .items()
            .filter_map(|config| {
                let reason = self.failed_runs.get(&config.name)?.as_ref().err()?;
                Some((config.name.clone(), format!("could not be read: {reason}")))
            })
            .collect();
        if lines.len() > MAX_UNREADABLE {
            let more = lines.split_off(MAX_UNREADABLE - 1).len();
            lines.push((format!("and {more} more"), String::new()));
        }
        lines
    }

    /// Whether the cursor is among the failed runs.
    fn is_in_failed_runs(&self) -> bool {
        self.listed_runs.current().is_some()
    }

    /// Handle a key while the cursor is among the failed runs.
    fn failed_run_key(&mut self, key: KeyCode) -> KeyResult {
        let after_g = self.listed_runs.take_pending_g();
        if !self.is_in_failed_runs() {
            return KeyResult::Ignored;
        }
        match key {
            KeyCode::Char('m') => self.ask_mark(),
            // Not the environment, which the cursor is not on.
            KeyCode::Char('o') => {}
            KeyCode::Char(' ' | 'h') | KeyCode::Left => self.leave_failed_runs(),
            // The filter is for the environments.
            KeyCode::Char('/') => {
                self.leave_failed_runs();
                return KeyResult::Ignored;
            }
            KeyCode::Esc if self.listed_runs.visual_selection().is_none() => {
                self.leave_failed_runs();
            }
            _ => {
                let runs = &mut self.listed_runs;
                return runs
                    .handle_visual_mode_key(key)
                    .or_else(|| runs.handle_navigation(key, after_g));
            }
        }
        KeyResult::Consumed
    }

    /// Go back to the environments.
    fn leave_failed_runs(&mut self) {
        self.listed_runs.clear_visual_mode();
        self.listed_runs.state_mut().select(None);
    }

    /// Ask which state to mark the selected failed runs as, or the one under
    /// the cursor.
    fn ask_mark(&mut self) {
        let runs = self
            .listed_runs
            .selected_ids(|failed| (failed.environment.clone(), failed.key()));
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

    /// The main keys for where the cursor is.
    fn hints(&self) -> &'static PanelCommands {
        if self.is_in_failed_runs() {
            &FAILED_RUN_HINTS
        } else if self.listed_runs.is_empty() {
            &NO_FAILED_RUNS_HINTS
        } else {
            Self::COMMANDS
        }
    }

    /// How many of the `height` lines inside the border the failed runs take,
    /// with the environments that could not be read. They follow the
    /// environments, but get half if there are too many of those. Without room
    /// for both, only the list with the cursor shows.
    fn failed_runs_height(&self, height: u16) -> u16 {
        let lines = |count: usize| u16::try_from(count).unwrap_or(u16::MAX);
        let runs = lines(self.listed_runs.len());
        let unreadable = lines(self.unreadable().len());
        let (needed, least) = match (runs, unreadable) {
            (0, 0) => return 0,
            // There is no header without failed runs.
            (0, _) => {
                let all = FAILED_RUNS_HEADING - 1 + unreadable;
                (all, all)
            }
            _ => (
                runs.saturating_add(FAILED_RUNS_HEADING + unreadable),
                FAILED_RUNS_HEADING + 1,
            ),
        };
        // The environments have a header.
        let free = height.saturating_sub(lines(self.table.len() + 1));
        match needed.min(free.max(height / 2)) {
            // All that is left below the environments, so that they stay on top.
            enough if enough >= least => enough.max(free),
            _ if self.is_in_failed_runs() => height,
            _ => 0,
        }
    }

    /// Draw the failed runs of all environments in `area`, below the
    /// environments that could not be read.
    fn draw_failed_runs(&mut self, area: Rect, buf: &mut Buffer) {
        let listed = self.listed_runs.len();
        let mut unreadable = self.unreadable();
        if area.is_empty() || (listed == 0 && unreadable.is_empty()) {
            return;
        }
        // The failed runs, where the cursor can be, go first.
        let room = usize::from(area.height.saturating_sub(FAILED_RUNS_HEADING + 1));
        if listed > 0 && unreadable.len() > room {
            unreadable.clear();
        }
        let fixed = |width: usize| Constraint::Length(u16::try_from(width).unwrap_or(u16::MAX));
        let t = theme();
        let [_, title_area, unreadable_area, table_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            fixed(unreadable.len()),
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
            .filter_map(|config| self.failed_runs.get(&config.name)?.as_ref().ok())
            .map(|runs| runs.total)
            .sum();
        if listed > 0 && total > listed {
            Line::styled(format!("latest {listed} of {total} "), muted)
                .right_aligned()
                .render(title_area, buf);
        }
        let since = if listed > 0 {
            "  failed in the last 24h"
        } else {
            ""
        };
        Line::from(vec![
            Span::styled("Needs attention", title),
            Span::styled(since, muted),
        ])
        .render(title_area, buf);

        // The first and last column line up with those of the environments. The
        // ids share the rest, less the gaps. Run ids are usually the longer ones.
        let width = usize::from(area.width);
        let name_width = (width + 2) / 5;
        let reason_width = width.saturating_sub(name_width + 3);
        for (row, (name, reason)) in unreadable_area.rows().zip(unreadable) {
            let [name_area, reason_area] =
                Layout::horizontal([fixed(name_width), Constraint::Fill(1)])
                    .spacing(3)
                    .areas(row);
            Line::styled(truncate_cols(&name, name_width), muted).render(name_area, buf);
            Line::styled(truncate_cols(&reason, reason_width), muted).render(reason_area, buf);
        }
        if listed == 0 {
            return;
        }
        let room = width.saturating_sub(name_width + 11 + 3 * 3);
        let dag_width = room * 2 / 5;
        let columns = [
            ("Environment", fixed(name_width)),
            ("DAG", fixed(dag_width)),
            ("DAG Run ID", Constraint::Fill(1)),
            ("Ended", Constraint::Length(11)),
        ];
        self.listed_runs
            .render_table(table_area, buf, columns, |failed| {
                [
                    truncate_cols(&failed.environment, name_width).into(),
                    truncate_cols(&failed.run.dag_id, dag_width).into(),
                    truncate_cols(&failed.run.dag_run_id, room - dag_width).into(),
                    failed
                        .run
                        .end_date
                        .map(time_since)
                        .unwrap_or_default()
                        .into(),
                ]
            });
    }

    /// Handle model-specific keys
    fn keys(&mut self, key: KeyCode) -> KeyResult {
        match key {
            KeyCode::Char(' ') => {
                self.listed_runs.state_mut().select_first();
                self.list_failed_runs();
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
        self.listed_runs.clear_visual_mode();
    }

    fn overlay_key(&mut self, key: KeyCode) -> KeyResult {
        self.failed_run_key(key)
    }

    fn selection(&self) -> Option<Selection> {
        if let Some(failed) = self.listed_runs.current() {
            return Some(Selection::FailedRun {
                environment: failed.environment.clone(),
                run: failed.key(),
            });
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
        // The filter may have changed which environments are in view.
        self.list_failed_runs();
        let below = self.failed_runs_height(inside.height);
        self.table.set_space_below(below);
        self.table.set_focused(!self.is_in_failed_runs());
        let status = self.listed_runs.status_title();
        let visual = status.map(|line| line.to_string().trim().to_string());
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
                    Some(Ok(runs)) => {
                        let color = if runs.total == 0 {
                            AirflowStateColor::Success
                        } else {
                            AirflowStateColor::Failed
                        };
                        Span::styled(runs.total.to_string(), Style::default().fg(color.into()))
                    }
                    Some(Err(_)) => {
                        Span::styled("error", Style::default().fg(theme().state_up_for_retry))
                    }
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
            model.set_failed_runs("prod", Ok(runs));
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
        model.set_failed_runs("prod", Ok(prod));
        model.set_failed_runs("dev", Ok(dev));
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
            *runs = Ok(DagRunList::default());
        }

        let (lines, _) = draw(&mut model, 100, 11);
        assert!(lines[3..].iter().all(String::is_empty), "{lines:?}");

        // The cursor goes round the environments as usual.
        press(&mut model, KeyCode::Char('k'));
        assert_eq!(draw(&mut model, 100, 11).1, "dev http://dev - v2 0");
    }

    /// Say that the failed runs of `environment` could not be read.
    fn unreadable(model: &mut ConfigModel, environment: &str, reason: &str) {
        model.set_failed_runs(environment, Err(reason.to_string()));
    }

    #[test]
    fn unreadable_environments_come_before_the_failed_runs() {
        let mut model = model_with_failed_runs();
        unreadable(&mut model, "dev", "HTTP 401: Token Expired");
        let expected = [
            "Name Endpoint Managed Version Failed 24h",
            "prod http://prod - v2 6",
            "dev http://dev - v2 error",
            "",
            "Needs attention failed in the last 24h latest 2 of 6",
            "dev could not be read: HTTP 401: Token Expired",
            "Environment DAG DAG Run ID Ended",
            "prod etl monday 5m ago",
            "prod load monday 2h ago",
            "",
        ];
        assert_eq!(draw(&mut model, 100, 11).0, expected);

        // The cursor goes past them.
        let mut after = |key: char| {
            press(&mut model, KeyCode::Char(key));
            draw(&mut model, 100, 11).1
        };
        assert_eq!(after(' '), "prod etl monday 5m ago");
        assert_eq!(after('k'), "prod load monday 2h ago");
        assert_eq!(after('j'), "prod etl monday 5m ago");
    }

    #[test]
    fn without_failed_runs_only_the_unreadable_environments_show() {
        let mut model = model_with_failed_runs();
        // Some of its failed runs are not listed.
        let unlisted = DagRunList {
            dag_runs: vec![],
            total: 4,
        };
        model.set_failed_runs("prod", Ok(unlisted));
        unreadable(&mut model, "dev", "HTTP 401: Token Expired");
        let expected = [
            "Name Endpoint Managed Version Failed 24h",
            "prod http://prod - v2 4",
            "dev http://dev - v2 error",
            "",
            "Needs attention",
            "dev could not be read: HTTP 401: Token Expired",
            "",
        ];
        assert_eq!(draw(&mut model, 100, 8).0, expected);

        // There is nothing to go to.
        press(&mut model, KeyCode::Char(' '));
        assert_eq!(draw(&mut model, 100, 8).1, "prod http://prod - v2 4");

        // `prod` is still loading.
        model.failed_runs.remove("prod");
        model.set_failed_runs("dev", Ok(DagRunList::default()));
        let (lines, _) = draw(&mut model, 100, 8);
        assert!(lines[3..].iter().all(String::is_empty), "{lines:?}");
    }

    #[test]
    fn error_has_the_color_of_a_warning() {
        let mut model = model_with_failed_runs();
        unreadable(&mut model, "dev", "HTTP 502");
        let area = Rect::new(0, 0, 100, 11);
        let mut buf = Buffer::empty(area);
        model.render(area, &mut buf);

        let cells = buf.content().windows(5);
        let mut words = cells.filter(|cells| {
            let word: String = cells.iter().map(Cell::symbol).collect();
            word == "error"
        });
        let error = words.next().unwrap();
        assert_eq!(error[0].fg, theme().state_up_for_retry);
    }

    #[test]
    fn unreadable_environments_follow_the_filter() {
        let mut model = model_with_failed_runs();
        unreadable(&mut model, "prod", "HTTP 502");
        unreadable(&mut model, "dev", "HTTP 401: Token Expired");
        for key in "/dev".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        press(&mut model, KeyCode::Enter);

        let (lines, _) = draw(&mut model, 100, 11);
        assert!(lines.contains(&"dev could not be read: HTTP 401: Token Expired".to_string()));
        assert!(!lines.iter().any(|line| line.contains("prod")), "{lines:?}");
    }

    #[test]
    fn many_unreadable_environments_take_three_lines() {
        let toml: String = (0..30).map(|i| server(&format!("env_{i}"))).collect();
        let config = FlowrsConfig::parse_toml(&toml).unwrap();
        let mut model = ConfigModel::new(&config.servers);
        let mut below_the_title = |count: usize| {
            for i in 0..count {
                unreadable(&mut model, &format!("env_{i}"), "HTTP 502");
            }
            let (lines, _) = draw(&mut model, 100, 21);
            let title = lines.iter().position(|line| line == "Needs attention");
            let after = lines[title.unwrap() + 1..].iter();
            after.filter(|line| !line.is_empty()).cloned().collect()
        };

        let three: Vec<String> = below_the_title(3);
        let line = |i: usize| format!("env_{i} could not be read: HTTP 502");
        assert_eq!(three, [line(0), line(1), line(2)]);
        let more: Vec<String> = below_the_title(12);
        assert_eq!(more, [line(0), line(1), "and 10 more".to_string()]);
    }

    #[test]
    fn a_long_reason_is_cut() {
        let mut model = model_with_failed_runs();
        unreadable(&mut model, "dev", &"r".repeat(200));
        for width in [80, 40] {
            let (lines, _) = draw(&mut model, width, 12);
            let line = lines.iter().find(|line| line.contains("rrr")).unwrap();
            assert!(line.starts_with("dev could not be read: r"), "{line}");
            assert!(line.ends_with("r…"), "{line}");
        }
    }

    #[test]
    fn unreadable_environments_never_hide_the_cursor() {
        let names = (0..8).map(|i| format!("env_{i}"));
        let toml: String = names.map(|name| server(&name)).collect();
        let config = FlowrsConfig::parse_toml(&toml).unwrap();
        let mut model = ConfigModel::new(&config.servers);
        model.table.state_mut().select(Some(7));
        for i in 0..5 {
            unreadable(&mut model, &format!("env_{i}"), "HTTP 502");
        }
        let on_environment = "env_7 http://env_7 - v2 ...";
        for height in 3..30 {
            assert_eq!(draw(&mut model, 100, height).1, on_environment, "{height}");
        }

        let runs = DagRunList {
            dag_runs: vec![failed("etl", "newest", 5), failed("etl", "oldest", 150)],
            total: 2,
        };
        model.set_failed_runs("env_6", Ok(runs));
        for height in 3..30 {
            assert_eq!(draw(&mut model, 100, height).1, on_environment, "{height}");
        }
        for key in " G".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        // The border, the heading and one row.
        for height in 5..30 {
            let cursor = draw(&mut model, 100, height).1;
            assert_eq!(cursor, "env_6 etl oldest 2h ago", "{height}");
        }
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
        assert_eq!(after('g'), oldest);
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

        for name in ["prod", "dev"] {
            model.set_failed_runs(name, Err("down".to_string()));
        }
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
        model.set_failed_runs("dev", Ok(newer));
        assert_eq!(Panel::selection(&model), in_dev);

        // Once it is gone, the cursor is on another one, and without any it is
        // back among the environments.
        model.set_failed_runs("dev", Ok(DagRunList::default()));
        assert!(model.is_in_failed_runs());
        model.set_failed_runs("prod", Ok(DagRunList::default()));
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
    fn a_visual_selection_is_marked_at_once_across_environments() {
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

        // A run that fails in between would be selected too, so that ends it.
        for key in "ggVj".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        assert!(status(&mut model).contains("VISUAL"));
        let dev = DagRunList {
            dag_runs: vec![failed("new", "tuesday", 30), failed("etl", "monday", 60)],
            total: 2,
        };
        model.set_failed_runs("dev", Ok(dev));
        assert!(!status(&mut model).contains("VISUAL"));
    }

    #[test]
    fn esc_ends_a_visual_selection_before_it_leaves_the_failed_runs() {
        let mut model = model_with_failed_runs();
        for key in " GVkk".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        assert_eq!(model.listed_runs.visual_selection(), Some(0..=2));
        press(&mut model, KeyCode::Char('j'));
        assert_eq!(model.listed_runs.visual_selection(), Some(1..=2));

        press(&mut model, KeyCode::Esc);
        assert!(model.listed_runs.visual_selection().is_none() && model.is_in_failed_runs());
        press(&mut model, KeyCode::Esc);
        assert!(!model.is_in_failed_runs());

        // Leaving with a selection ends it.
        for key in " V ".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        assert!(model.listed_runs.visual_selection().is_none() && !model.is_in_failed_runs());
    }

    #[test]
    fn keys_typed_in_the_filter_do_not_move_the_cursor() {
        let mut model = model_with_failed_runs();
        for key in " / ".chars() {
            press(&mut model, KeyCode::Char(key));
        }
        assert!(!model.is_in_failed_runs());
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
            model.set_failed_runs(&format!("env_{i}"), Ok(runs.clone()));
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
        model.set_failed_runs("dev", Ok(runs));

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
