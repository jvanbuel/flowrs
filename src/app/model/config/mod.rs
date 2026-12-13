use std::collections::HashMap;

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Borders, Row, StatefulWidget, Table, Widget};

use crate::airflow::model::common::{Health, OpenItem};
use crate::app::events::custom::FlowrsEvent;
use crate::app::navigation::{Path, Selection};
use crate::app::worker::WorkerMessage;
use crate::ui::theme::theme;
use flowrs_config::AirflowConfig;

mod commands;
mod failed_runs;

pub use failed_runs::FailedRun;
use failed_runs::FailedRunsPanel;

use super::filter::FilterStateMachine;
use super::table_panel::{self, TablePanel};
use super::{FilterableTable, KeyResult, Model, Popup};
use crate::ui::common::create_headers;
use commands::CONFIG_COMMAND_POP_UP;

#[derive(Debug)]
pub struct ConfigModel {
    /// Filterable table containing all configs and filtered view
    pub table: FilterableTable<AirflowConfig>,
    /// Health per environment name. An environment without an entry has no
    /// client, and shows as down.
    pub health: HashMap<String, Health>,
    /// The failed DAG runs of every environment, latest first.
    pub failed_runs: FilterableTable<FailedRun>,
    /// Whether the failed runs are on screen in place of the environments.
    pub showing_failed_runs: bool,
    /// Unified popup state (error, commands, or none for this model)
    pub popup: Popup,
}

impl ConfigModel {
    pub fn new(configs: &[AirflowConfig]) -> Self {
        let mut table = FilterableTable::new();
        table.set_items(configs.to_vec());
        let config_names: Vec<String> = configs.iter().map(|c| c.name.clone()).collect();
        table.filter_mut().set_primary_values("name", config_names);

        let mut failed_runs = FilterableTable::new();
        failed_runs.reset_cursor();

        Self {
            table,
            health: HashMap::new(),
            failed_runs,
            showing_failed_runs: false,
            popup: Popup::None,
        }
    }

    pub fn new_with_errors(configs: &[AirflowConfig], errors: Vec<String>) -> Self {
        let mut model = Self::new(configs);
        if !errors.is_empty() {
            model.popup.show_error(errors);
        }
        model
    }

    /// The environment under the cursor, as a navigation selection. `None`
    /// while the failed runs are on screen; see [`Self::failed_run`].
    pub fn selection(&self) -> Option<Selection> {
        if self.showing_failed_runs {
            return None;
        }
        self.table
            .current()
            .map(|config| Selection::Environment(config.name.clone()))
    }

    /// The failed run under the cursor, while the failed runs are on screen.
    pub fn failed_run(&self) -> Option<&FailedRun> {
        self.failed_runs
            .current()
            .filter(|_| self.showing_failed_runs)
    }

    /// The filter of the view on screen.
    pub fn filter(&self) -> &FilterStateMachine {
        if self.showing_failed_runs {
            self.failed_runs.filter()
        } else {
            self.table.filter()
        }
    }

    /// Handle model-specific keys
    fn keys(&mut self, key: KeyCode) -> KeyResult {
        match key {
            KeyCode::Char('o') => {
                if let Some(item) = self.table.current() {
                    return KeyResult::PassWith(vec![WorkerMessage::OpenItem(OpenItem::Config(
                        item.endpoint.clone(),
                    ))]);
                }
                KeyResult::PassThrough
            }
            KeyCode::Char('f') => {
                self.showing_failed_runs = true;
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

impl TablePanel for ConfigModel {
    type Row = AirflowConfig;
    type PopUp = ();
    const VISUAL_MODE: bool = false;

    fn table_and_popup(&mut self) -> (&mut FilterableTable<AirflowConfig>, &mut Popup) {
        (&mut self.table, &mut self.popup)
    }

    fn handle_keys(&mut self, key: KeyCode, _ctx: &Path) -> KeyResult {
        self.keys(key)
    }
}

impl Model for ConfigModel {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        if self.showing_failed_runs {
            let mut panel = FailedRunsPanel {
                table: &mut self.failed_runs,
                popup: &mut self.popup,
                showing: &mut self.showing_failed_runs,
            };
            return table_panel::update(&mut panel, event, ctx);
        }
        table_panel::update(self, event, ctx)
    }
}

/// The narrowest area that still shows the Managed column.
const MANAGED_MIN_WIDTH: u16 = 96;
/// The narrowest area that still shows the Version column.
const VERSION_MIN_WIDTH: u16 = 110;

/// The cells of one row, without those of the Managed (third) and Version
/// (fourth) columns when they are not shown.
fn shown<T>(cells: [T; 8], managed: bool, version: bool) -> Vec<T> {
    cells
        .into_iter()
        .enumerate()
        .filter(|(column, _)| match column {
            2 => managed,
            3 => version,
            _ => true,
        })
        .map(|(_, cell)| cell)
        .collect()
}

/// A health count, right-aligned: `-` when unknown, in `alert` when above zero.
fn count_cell(count: Option<u64>, alert: Color) -> Line<'static> {
    let line = match count {
        None => Line::from("-"),
        Some(0) => Line::from("0"),
        Some(count) => Line::styled(count.to_string(), Style::default().fg(alert)),
    };
    line.right_aligned()
}

impl Widget for &mut ConfigModel {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if self.showing_failed_runs {
            self.render_failed_runs(area, buf);
            (&self.popup).render(area, buf);
            return;
        }
        let content_area = self.table.render_with_filter(area, buf);
        let t = theme();
        let failed_total = self.failed_total();

        // Endpoint needs room first: a narrow area drops Version, then Managed.
        let managed = area.width >= MANAGED_MIN_WIDTH;
        let version = area.width >= VERSION_MIN_WIDTH;

        let headers = [
            "Name",
            "Endpoint",
            "Managed",
            "Version",
            "Status",
            "Failed 24h",
            "Running",
            "Import err",
        ];
        let header_row = create_headers(shown(headers, managed, version));
        let header = Row::new(header_row).style(t.table_header_style);

        let rows: Vec<Row> = self
            .table
            .items()
            .enumerate()
            .map(|(idx, item)| {
                let health = self
                    .health
                    .get(&item.name)
                    .copied()
                    .unwrap_or(Health::Unreachable);
                let (status, status_color, counts) = match health {
                    Health::Loading => ("loading", t.text_muted, [None; 3]),
                    Health::Unreachable => ("down", t.state_failed, [None; 3]),
                    Health::Reachable {
                        failed_runs,
                        running_runs,
                        import_errors,
                    } => (
                        "up",
                        t.state_success,
                        [failed_runs, running_runs, import_errors],
                    ),
                };
                let [failed_runs, running_runs, import_errors] = counts;
                let cells = [
                    Line::from(item.name.clone()),
                    Line::from(item.endpoint.clone()),
                    Line::from(
                        item.managed
                            .as_ref()
                            .map_or_else(|| "None".to_string(), ToString::to_string),
                    ),
                    Line::from(match item.version {
                        flowrs_config::AirflowVersion::V2 => "v2",
                        flowrs_config::AirflowVersion::V3 => "v3",
                    }),
                    Line::styled(status, status_color),
                    count_cell(failed_runs, t.state_failed),
                    count_cell(running_runs, t.state_running),
                    count_cell(import_errors, t.state_failed),
                ];
                Row::new(shown(cells, managed, version)).style(self.table.row_style(idx))
            })
            .collect();

        let widths = [
            Constraint::Percentage(18),
            Constraint::Fill(1),
            Constraint::Length(10),
            Constraint::Length(7),
            Constraint::Length(7),
            Constraint::Length(10),
            Constraint::Length(7),
            Constraint::Length(10),
        ];
        let t = Table::new(rows, shown(widths, managed, version))
            .header(header)
            .block({
                let block = Block::default()
                    .border_type(BorderType::Rounded)
                    .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
                    .border_style(t.border_style)
                    .title(format!(
                        " Environments | <f> failed runs: {failed_total} | <?> commands "
                    ));
                if let Some(title) = self.table.status_title() {
                    block.title_bottom(title)
                } else {
                    block
                }
            })
            .row_highlight_style(t.selected_row_style);
        StatefulWidget::render(t, content_area, buf, self.table.state_mut());

        // Render any active popup (error or commands)
        (&self.popup).render(area, buf);
    }
}

#[cfg(test)]
mod tests {
    use flowrs_config::FlowrsConfig;

    use super::*;

    const CONFIG: &str = r#"
        [[servers]]
        name = "prod"
        endpoint = "https://prod.example.com"
        [servers.auth.Basic]
        username = "airflow"
        password = "airflow"

        [[servers]]
        name = "dev"
        endpoint = "https://dev.example.com"
        [servers.auth.Basic]
        username = "airflow"
        password = "airflow"

        [[servers]]
        name = "new"
        endpoint = "https://new.example.com"
        [servers.auth.Basic]
        username = "airflow"
        password = "airflow"
    "#;

    /// The environments panel drawn `width` columns wide, line by line.
    fn rendered(width: u16) -> Vec<String> {
        let config = FlowrsConfig::parse_toml(CONFIG).unwrap();
        let mut model = ConfigModel::new(&config.servers);
        model.health.insert(
            "prod".to_string(),
            Health::Reachable {
                failed_runs: Some(3),
                running_runs: Some(0),
                import_errors: None,
            },
        );
        model.health.insert("new".to_string(), Health::Loading);

        let area = Rect::new(0, 0, width, 8);
        let mut buf = Buffer::empty(area);
        model.render(area, &mut buf);
        (0..area.height)
            .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect())
            .collect()
    }

    fn press(model: &mut ConfigModel, key: char) {
        use crossterm::event::{KeyEvent, KeyModifiers};
        let key = FlowrsEvent::Key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE));
        model.update(&key, &Path::None);
    }

    #[test]
    fn f_switches_between_the_environments_and_their_failed_runs() {
        let config = FlowrsConfig::parse_toml(CONFIG).unwrap();
        let mut model = ConfigModel::new(&config.servers);
        model.table.state_mut().select(Some(0));
        model.failed_runs.set_items(vec![failed_run()]);
        assert!(model.selection().is_some());
        assert_eq!(model.failed_run(), None);

        press(&mut model, 'f');
        assert!(model.showing_failed_runs);
        assert_eq!(model.selection(), None);
        assert_eq!(model.failed_run(), Some(&failed_run()));
        // The commands popup opens over this view too, and takes the key.
        press(&mut model, '?');
        press(&mut model, 'f');
        assert!(model.showing_failed_runs);
        press(&mut model, 'q');

        press(&mut model, 'f');
        assert!(!model.showing_failed_runs);

        // An `f` typed into the filter is text.
        press(&mut model, '/');
        press(&mut model, 'f');
        assert!(!model.showing_failed_runs);
    }

    #[test]
    fn the_failed_runs_view_filters_on_dag_id() {
        let config = FlowrsConfig::parse_toml(CONFIG).unwrap();
        let mut model = ConfigModel::new(&config.servers);
        let mut other = failed_run();
        other.run.dag_id = "export".into();
        model.failed_runs.set_items(vec![failed_run(), other]);
        press(&mut model, 'f');

        press(&mut model, '/');
        for key in "ware".chars() {
            press(&mut model, key);
        }

        assert!(model.filter().is_active());
        assert_eq!(model.failed_runs.len(), 1);
        assert_eq!(model.failed_run(), Some(&failed_run()));
        assert!(model.showing_failed_runs);
    }

    const DAG_ID: &str = "warehouse_daily_load_v2";
    const RUN_ID: &str = "scheduled__2026-01-01T09:55:00+00:00";

    fn failed_run() -> FailedRun {
        use time::macros::datetime;
        FailedRun {
            environment: "prod".to_string(),
            run: crate::airflow::model::common::DagRun {
                dag_id: DAG_ID.into(),
                dag_run_id: RUN_ID.into(),
                start_date: Some(datetime!(2026-01-01 09:55 UTC)),
                end_date: Some(datetime!(2026-01-01 10:00 UTC)),
                ..Default::default()
            },
        }
    }

    #[test]
    fn the_failed_runs_view_shows_each_run_and_how_many_are_left_out() {
        for width in [80, 120] {
            let config = FlowrsConfig::parse_toml(CONFIG).unwrap();
            let mut model = ConfigModel::new(&config.servers);
            model.health.insert(
                "prod".to_string(),
                Health::Reachable {
                    failed_runs: Some(212),
                    running_runs: None,
                    import_errors: None,
                },
            );
            model.failed_runs.set_items(vec![failed_run()]);
            model.showing_failed_runs = true;

            let area = Rect::new(0, 0, width, 8);
            let mut buf = Buffer::empty(area);
            model.render(area, &mut buf);
            let lines: Vec<String> = (0..area.height)
                .map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect())
                .collect();

            assert!(
                lines[0].contains("Failed runs, last 24h: 1 of 212"),
                "{lines:#?}"
            );
            for header in ["Environment", "DAG", "Run id", "Ended", "Duration"] {
                assert!(lines[1].contains(header), "{header} in {lines:#?}");
            }
            let row = &lines[2];
            for cell in ["prod", DAG_ID, "2026-01-01 10:00:00", "5m"] {
                assert!(row.contains(cell), "{cell} in {lines:#?}");
            }
            // The run id is cut on a narrow panel, and whole on a wide one.
            assert!(row.contains("scheduled"), "{lines:#?}");
            assert_eq!(row.contains(RUN_ID), width == 120, "{lines:#?}");
        }
    }

    /// The health cells of the row that shows `endpoint` in full.
    fn health_of(lines: &[String], endpoint: &str) -> String {
        let line = lines
            .iter()
            .find(|line| line.contains(endpoint))
            .unwrap_or_else(|| panic!("{endpoint} is cut off in {lines:#?}"));
        let words: Vec<&str> = line.trim_end_matches('│').split_whitespace().collect();
        words[words.len() - 4..].join(" ")
    }

    #[test]
    fn each_row_shows_its_environments_health() {
        for width in [80, 100, 120] {
            let lines = rendered(width);
            assert_eq!(health_of(&lines, "https://prod.example.com"), "up 3 0 -");
            assert_eq!(health_of(&lines, "https://dev.example.com"), "down - - -");
            assert_eq!(
                health_of(&lines, "https://new.example.com"),
                "loading - - -"
            );
        }
    }

    #[test]
    fn a_narrow_panel_drops_version_then_managed() {
        let header = |width| rendered(width)[1].clone();
        assert!(header(120).contains("Managed") && header(120).contains("Version"));
        assert!(header(100).contains("Managed") && !header(100).contains("Version"));
        assert!(!header(80).contains("Managed") && !header(80).contains("Version"));
    }
}
