use std::sync::Arc;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyModifiers};
use events::{custom::FlowrsEvent, generator::EventGenerator};
use flowrs_config::FlowrsConfig;
use log::debug;
use ratatui::{prelude::Backend, Terminal};
use state::App;
use worker::Dispatcher;

use crate::airflow::client::FlowrsClient;
use crate::airflow::model::common::EnvironmentKey;

use crate::ui::draw_ui;

pub mod events;
pub mod model;
pub mod navigation;
pub mod state;
pub mod worker;

pub async fn run_app<B: Backend>(terminal: &mut Terminal<B>, mut app: App) -> Result<()>
where
    <B as Backend>::Error: 'static + std::marker::Send + std::marker::Sync,
{
    let mut events = EventGenerator::new(200);
    let mut dispatcher = Dispatcher::default();

    log::info!("Initializing environment state");
    // Clone servers to avoid borrow checker issues
    let servers = app.configs.table.all().to_vec();

    // Initialize all environments with their clients
    let mut failures = std::collections::HashMap::new();
    for server_config in servers {
        match FlowrsClient::new(&server_config) {
            Ok(client) => {
                let env_data = state::environment_state::EnvironmentData::new(Arc::new(client));
                app.environment_state
                    .environments
                    .insert(EnvironmentKey::from(server_config.name.clone()), env_data);
            }
            Err(e) => {
                // The error can quote the endpoint, which may carry credentials.
                let reason = App::redact_url_credentials(&e.to_string());
                log::error!(
                    "Failed to create client for server '{}'; skipping: {reason}",
                    server_config.name
                );
                failures.insert(server_config.name.clone(), reason);
            }
        }
    }

    app.leave_unusable_server(&failures);
    // What the config file names as the active server.
    let mut saved_active_server = app.config.active_server.clone();

    loop {
        let is_loading = dispatcher.is_loading();
        terminal.draw(|f| {
            debug!("Drawing UI");
            draw_ui(f, &mut app, is_loading);
        })?;

        let event = tokio::select! {
            Some(result) = dispatcher.next_result() => {
                dispatcher.deliver(&mut app, result);
                continue;
            }
            Some(event) = events.next() => event,
        };

        // Handle focus changes first
        match &event {
            FlowrsEvent::FocusGained => {
                app.focused = true;
                continue;
            }
            FlowrsEvent::FocusLost => {
                app.focused = false;
                continue;
            }
            _ => {}
        }

        // Skip tick processing when unfocused (no automatic refreshes)
        if matches!(&event, FlowrsEvent::Tick) && !app.focused {
            continue;
        }

        // First check if global warning popup is showing and handle its dismissal
        if let FlowrsEvent::Key(key) = &event {
            if app.warning_popup.is_some() {
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => {
                        app.warning_popup = None;
                    }
                    _ => (),
                }
                // Consume the event when warning popup is showing
                continue;
            }
        }

        // Then handle panel specific events. A navigation key the panel
        // did not consume moves forward or back.
        let (fall_through_event, mut messages) = app.update_active_panel(&event);
        if let Some(FlowrsEvent::Key(key)) = &fall_through_event {
            match key.code {
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                    messages.extend(app.go_forward().into_iter().map(Into::into));
                }
                KeyCode::Esc | KeyCode::Left | KeyCode::Char('h') => app.go_back(),
                _ => {}
            }
        }

        if let Some(name) = active_server_to_save(&app, saved_active_server.as_deref()) {
            if let Some(path) = &app.config.path {
                if let Err(e) = FlowrsConfig::save_active_server(path, &name) {
                    log::error!("Failed to save the active server: {e:#}");
                }
            }
            saved_active_server = Some(name);
        }

        // The messages are for the environment that is on screen now: after a
        // switch, the new one.
        for message in messages {
            dispatcher.send(&mut app, message);
        }
        if fall_through_event.is_none() {
            continue;
        }

        // then handle generic events
        if fall_through_event == Some(FlowrsEvent::Tick) {
            app.ticks += 1;
            app.throbber_state.calc_next();
        }
        if let FlowrsEvent::Key(key) = event {
            // Handle exit key events
            if key.modifiers == KeyModifiers::CONTROL {
                if let KeyCode::Char('c' | 'd') = key.code {
                    return Ok(());
                }
            }
            if key.code == KeyCode::Char('q') {
                return Ok(());
            }
        }
    }
}

/// The environment the user is in, if the config file names another one or
/// none (`saved`) as the active server. Without an environment there is
/// nothing to save, so a server that is unavailable this time stays saved.
fn active_server_to_save(app: &App, saved: Option<&str>) -> Option<String> {
    app.navigation
        .path()
        .environment()
        .filter(|name| Some(name.as_str()) != saved)
        .cloned()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// An app started with `active_server` in its config, where `prod` and
    /// `dev` have a client and `broken` cannot get one.
    fn started_with(active_server: Option<&str>) -> App {
        let mut config = FlowrsConfig::parse_toml(
            r#"
            [[servers]]
            name = "prod"
            endpoint = "http://localhost:8080"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"

            [[servers]]
            name = "dev"
            endpoint = "http://localhost:8081"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"

            [[servers]]
            name = "broken"
            endpoint = "http://airflow.example.com"
            [servers.auth.Cookie]
            cookie = "session=abc123"
            "#,
        )
        .unwrap();
        config.active_server = active_server.map(str::to_string);
        let servers = config.servers.clone();
        let mut app = App::new(config);
        for server in &servers[..2] {
            app.environment_state.connect(server).unwrap();
        }
        app.leave_unusable_server(&HashMap::new());
        app
    }

    #[test]
    fn the_active_server_is_saved_only_when_the_user_enters_another_one() {
        // `gone` is not among the servers, like a discovered one that was not
        // found this time.
        for saved in [Some("prod"), Some("broken"), Some("gone"), None] {
            let mut app = started_with(saved);
            assert_eq!(active_server_to_save(&app, saved), None, "{saved:?}");

            if app.navigation.level() != navigation::Level::Environments {
                app.go_back();
            }
            assert_eq!(active_server_to_save(&app, saved), None, "{saved:?}");

            app.configs.table.state_mut().select(Some(1));
            app.go_forward();
            assert_eq!(
                active_server_to_save(&app, saved).as_deref(),
                Some("dev"),
                "{saved:?}"
            );
            assert_eq!(active_server_to_save(&app, Some("dev")), None);
        }
    }
}
