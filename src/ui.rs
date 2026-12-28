use crate::app::navigation::Level;
use crate::app::state::App;
use crate::ui::tabs::{TabBar, TAB_BAR_HEIGHT};
use crate::ui::theme::theme;
use init_screen::render_init_screen;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Widget};
use ratatui::Frame;
use throbber_widgets_tui::Throbber;

pub mod common;
pub mod constants;
pub mod gantt;
mod init_screen;
pub mod tabs;
pub mod theme;

pub const TIME_FORMAT: &str = "[year]-[month]-[day] [hour]:[minute]:[second]";

pub fn draw_ui(f: &mut Frame, app: &mut App, is_loading: bool) {
    // The quit popup takes every key, so it must not stay hidden.
    if app.ticks <= 10 && app.quit_popup.is_none() {
        render_init_screen(f, app.ticks);
        return;
    }

    let t = theme();

    // Split area vertically: header (1 line), tab bar (3 lines), panel (remaining)
    let [top_line, tab_area, panel_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(TAB_BAR_HEIGHT),
        Constraint::Min(0),
    ])
    .areas(f.area());

    // First, fill the entire top line with header background
    let header_bg_block = Block::default().style(Style::default().bg(t.header_bg));
    f.render_widget(header_bg_block, top_line);

    // Split top line horizontally to align throbber to the right
    let [app_info, throbber_area] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(20)]).areas(top_line);

    // Render app name and version on the left, with breadcrumb - prominent purple header
    let version = env!("CARGO_PKG_VERSION");
    let breadcrumb = app.breadcrumb();

    let header_line = if let Some(ref crumb) = breadcrumb {
        Line::from(vec![
            Span::styled(
                format!(" Flowrs v{version} "),
                Style::default().fg(t.header_fg).bg(t.header_bg),
            ),
            Span::styled(
                format!(" {crumb} "),
                Style::default()
                    .fg(t.header_fg)
                    .bg(t.header_bg)
                    .add_modifier(Modifier::ITALIC),
            ),
        ])
    } else {
        Line::from(Span::styled(
            format!(" Flowrs v{version} "),
            Style::default().fg(t.header_fg).bg(t.header_bg),
        ))
    };

    f.render_widget(
        Paragraph::new(header_line).style(Style::default().bg(t.header_bg)),
        app_info,
    );

    // Render throbber only when loading
    if is_loading {
        let throbber = Throbber::default()
            .label("Fetching data...")
            .style(Style::default().fg(t.header_fg).bg(t.header_bg))
            .throbber_set(throbber_widgets_tui::OGHAM_C);
        f.render_stateful_widget(throbber, throbber_area, &mut app.throbber_state);
    }

    // Render tab bar
    let active_tab_index = match app.navigation.level() {
        Level::Environments => 0,
        Level::Dags => 1,
        Level::DagRuns => 2,
        Level::TaskInstances => 3,
        Level::Logs => 4,
    };
    let tab_bar = TabBar::new(active_tab_index);
    f.render_widget(tab_bar, tab_area);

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
