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
    /// Unified popup state (error, commands, or none for this model)
    pub popup: Popup,
}

impl ConfigModel {
    pub fn new(configs: &[AirflowConfig]) -> Self {
        let mut table = FilterableTable::new();
        table.set_items(configs.to_vec());
        let config_names: Vec<String> = configs.iter().map(|c| c.name.clone()).collect();
        table.filter_mut().set_primary_values("name", config_names);

        Self {
            table,
            health: HashMap::new(),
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

    /// The environment under the cursor, as a navigation selection.
    pub fn selection(&self) -> Option<Selection> {
        self.table
            .current()
            .map(|config| Selection::Environment(config.name.clone()))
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
        let content_area = self.table.render_with_filter(area, buf);
        let t = theme();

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
                    .title(" Press <?> to see available commands ");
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
