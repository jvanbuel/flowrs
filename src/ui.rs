use crate::app::state::App;
use init_screen::render_init_screen;
use ratatui::layout::{Constraint, Layout};
use ratatui::widgets::Widget;
use ratatui::Frame;

pub mod common;
pub mod constants;
pub mod gantt;
mod init_screen;
mod path_line;
pub mod theme;

pub const TIME_FORMAT: &str = "[year]-[month]-[day] [hour]:[minute]:[second]";

pub fn draw_ui(f: &mut Frame, app: &mut App, is_loading: bool) {
    // The quit popup takes every key, so it must not stay hidden.
    if app.ticks <= 10 && app.quit_popup.is_none() {
        render_init_screen(f, app.ticks);
        return;
    }

    let [line_area, panel_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(f.area());
    path_line::draw(f, app, line_area, is_loading);

    // Only frame has the ability to set the cursor position, so we need to control the cursor filter from here
    let (panel, _) = app.active_panel();
    if let Some(position) = panel.render(panel_area, f.buffer_mut()) {
        f.set_cursor_position(position);
    }

    // Render global warning popup on top of all panels
    if let Some(warning_popup) = &app.warning_popup {
        warning_popup.render(panel_area, f.buffer_mut());
    }
    if let Some(quit_popup) = &app.quit_popup {
        quit_popup.render(panel_area, f.buffer_mut());
    }
}

#[cfg(test)]
mod tests {
    use flowrs_config::FlowrsConfig;
    use ratatui::{backend::TestBackend, Terminal};

    use super::*;
    use crate::app::model::popup::confirm::ConfirmPopup;

    #[test]
    fn the_quit_popup_shows_during_the_start_screen() {
        let mut app = App::new(FlowrsConfig::parse_toml("").unwrap());
        app.quit_popup = Some(ConfirmPopup::yes_no("Quit anyway?", vec![]));
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();

        terminal.draw(|f| draw_ui(f, &mut app, false)).unwrap();

        let screen = terminal.backend().to_string();
        assert!(screen.contains("Quit anyway?"), "{screen}");
    }
}
