use std::sync::Arc;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use events::{custom::FlowrsEvent, generator::EventGenerator};
use flowrs_config::FlowrsConfig;
use log::debug;
use model::{popup::confirm::ConfirmPopup, table_panel::PanelPopup};
use navigation::Level;
use ratatui::{prelude::Backend, Terminal};
use state::App;
use worker::{Dispatcher, Refresh};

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
                app.configs
                    .failed_runs
                    .insert(server_config.name.clone(), None);
                failures.insert(server_config.name.clone(), reason);
            }
        }
    }

    app.leave_unusable_server(&failures);
    // What the config file names as the active server.
    let mut saved_active_server = app.config.active_server.clone();

    let mut was_on_environments = false;
    loop {
        // List the failed runs each time the environments panel opens, at
        // startup too. They are not polled, as that would keep every
        // environment busy.
        let on_environments = app.navigation.level() == Level::Environments;
        if on_environments && !was_on_environments {
            dispatcher.send(&mut app, Refresh::FailedRuns);
        }
        was_on_environments = on_environments;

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

        // First check if a global popup is showing: it takes every key
        if let FlowrsEvent::Key(key) = &event {
            if app.quit_popup.is_some() {
                if answer_quit(&mut app, key) {
                    return Ok(());
                }
                continue;
            }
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
            if (is_interrupt(&key) || key.code == KeyCode::Char('q'))
                && may_quit(&mut app, dispatcher.unfinished_changes())
            {
                return Ok(());
            }
        }
    }
}

/// Whether `key` is Ctrl-c or Ctrl-d.
fn is_interrupt(key: &KeyEvent) -> bool {
    key.modifiers == KeyModifiers::CONTROL && matches!(key.code, KeyCode::Char('c' | 'd'))
}

/// Whether flowrs can quit at once. If changes have not finished, the user is
/// asked first, since quitting drops those not sent yet.
fn may_quit(app: &mut App, unfinished_changes: usize) -> bool {
    let changes = match unfinished_changes {
        0 => return true,
        1 => "1 change has".to_string(),
        n => format!("{n} changes have"),
    };
    app.quit_popup = Some(ConfirmPopup::yes_no(
        format!("{changes} not finished and may be lost. Quit anyway?"),
        vec![],
    ));
    false
}

/// Hand `key` to the quit popup. Returns whether to quit, which only "Yes" does:
/// holding Ctrl-c sends it again, so a second one may not be meant as an answer.
fn answer_quit(app: &mut App, key: &KeyEvent) -> bool {
    let Some(popup) = &mut app.quit_popup else {
        return false;
    };
    match key.code {
        KeyCode::Enter if popup.is_first_selected() => return true,
        KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') => app.quit_popup = None,
        _ => {
            popup.update(&FlowrsEvent::Key(*key), app.navigation.path());
        }
    }
    false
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

    /// Whether flowrs quits when `keys` are pressed in the quit popup, and
    /// whether the popup is still open.
    fn after_asking(keys: &[KeyEvent]) -> (bool, bool) {
        let mut app = started_with(None);
        assert!(!may_quit(&mut app, 3), "should ask first");
        let quits = keys.iter().any(|key| answer_quit(&mut app, key));
        (quits, app.quit_popup.is_some())
    }

    #[test]
    fn quitting_asks_first_only_while_changes_are_unfinished() {
        let mut app = started_with(None);
        assert!(may_quit(&mut app, 0));
        assert!(app.quit_popup.is_none());

        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        let enter = key(KeyCode::Enter);
        // "No" is selected at first.
        assert_eq!(after_asking(&[enter]), (false, false));
        assert_eq!(after_asking(&[key(KeyCode::Esc)]), (false, false));
        assert_eq!(after_asking(&[key(KeyCode::Char('q'))]), (false, false));
        assert_eq!(after_asking(&[key(KeyCode::Char('x'))]), (false, true));
        assert!(after_asking(&[key(KeyCode::Left), enter]).0);
        // Holding Ctrl-c sends it again: that is no answer.
        assert_eq!(after_asking(&[ctrl_c]), (false, true));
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
