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
    let servers = app.config.servers.clone();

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

    // Open on the active server if one was configured and it can be used
    app.enter_active_server(&failures);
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

        if app.config.active_server != saved_active_server {
            saved_active_server.clone_from(&app.config.active_server);
            if let (Some(path), Some(name)) = (&app.config.path, &saved_active_server) {
                if let Err(e) = FlowrsConfig::save_active_server(path, name) {
                    log::error!("Failed to save the active server: {e:#}");
                }
            }
        }

        // The messages are for the environment that is active now: after a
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
