use std::collections::HashMap;

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::Line;

use crate::app::model::popup::commands_help::{PanelCommands, TABLE_COMMANDS};
use crate::app::navigation::{Path, Selection};
use crate::app::worker::Action;
use flowrs_config::AirflowConfig;

use super::table_panel::TablePanel;
use super::{FilterableTable, KeyResult, Popup};

#[derive(Debug)]
pub struct ConfigModel {
    /// Filterable table containing all configs and filtered view
    pub table: FilterableTable<AirflowConfig>,
    /// Unified popup state (error, commands, or none for this model)
    pub popup: Popup,
    /// How many runs failed in the last 24 hours, by environment name; `None`
    /// if that could not be read, and missing until it is known.
    pub failed_runs: HashMap<String, Option<i64>>,
}

impl ConfigModel {
    pub fn new(configs: &[AirflowConfig]) -> Self {
        let mut table = FilterableTable::new();
        table.set_items(configs.to_vec());

        Self {
            table,
            popup: Popup::None,
            failed_runs: HashMap::new(),
        }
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
            ("Version", Constraint::Length(8)),
            ("Failed 24h", Constraint::Length(10)),
        ];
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
                        Some(Some(count)) => count.to_string(),
                        Some(None) => "error".to_string(),
                        None => "...".to_string(),
                    }),
                ]
            });
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyEvent, KeyModifiers};
    use flowrs_config::FlowrsConfig;

    use super::*;
    use crate::app::events::custom::FlowrsEvent;
    use crate::app::model::Model;
    use crate::app::worker::WorkerMessage;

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
