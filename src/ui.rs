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
use std::sync::{Arc, Mutex};
use throbber_widgets_tui::Throbber;

pub mod common;
pub mod constants;
pub mod gantt;
mod init_screen;
pub mod tabs;
pub mod theme;

pub const TIME_FORMAT: &str = "[year]-[month]-[day] [hour]:[minute]:[second]";

pub fn draw_ui(f: &mut Frame, app: &Arc<Mutex<App>>) {
    let mut app = app.lock().unwrap();
    if app.ticks <= 10 {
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
    if app.loading {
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
    match app.navigation.level() {
        Level::Environments => {
            app.configs.render(panel_area, f.buffer_mut());
            if app.configs.table.filter().is_active() {
                f.set_cursor_position(app.configs.table.filter().cursor_position);
            }
        }
        Level::Dags => {
            app.dags.render(panel_area, f.buffer_mut());
            if app.dags.table.filter().is_active() {
                f.set_cursor_position(app.dags.table.filter().cursor_position);
            }
        }
        Level::DagRuns => {
            app.dagruns.render(panel_area, f.buffer_mut());
            if app.dagruns.table.filter().is_active() {
                f.set_cursor_position(app.dagruns.table.filter().cursor_position);
            }
        }
        Level::TaskInstances => {
            app.task_instances.render(panel_area, f.buffer_mut());
            if app.task_instances.table.filter().is_active() {
                f.set_cursor_position(app.task_instances.table.filter().cursor_position);
            }
        }
        Level::Logs => {
            app.logs.render(panel_area, f.buffer_mut());
            if let Some(position) = app.logs.search_cursor_position {
                f.set_cursor_position(position);
            }
        }
    }

    // The command palette goes over whichever panel is shown.
    if let Some(palette) = &app.palette {
        let cursor = palette.render(panel_area, f.buffer_mut());
        f.set_cursor_position(cursor);
    }

    // Render global warning popup on top of all panels
    if let Some(warning_popup) = &app.warning_popup {
        warning_popup.render(panel_area, f.buffer_mut());
    }
}
