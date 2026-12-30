//! The first line of the screen: the level, the path to it, the version and
//! the loading indicator. It is also the top edge of the panel below it.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Block;
use ratatui::Frame;
use throbber_widgets_tui::{Throbber, BRAILLE_SIX};
use unicode_width::UnicodeWidthStr;

use super::common::truncate_cols;
use super::theme::theme;
use crate::app::navigation::Level;
use crate::app::state::App;

const SEPARATOR: &str = " › ";
const VERSION: &str = concat!("flowrs ", env!("CARGO_PKG_VERSION"));

const fn level_name(level: Level) -> &'static str {
    match level {
        Level::Environments => "Environments",
        Level::Dags => "DAGs",
        Level::DagRuns => "Runs",
        Level::TaskInstances => "Tasks",
        Level::Logs => "Logs",
    }
}

pub fn draw(f: &mut Frame, app: &mut App, area: Rect, is_loading: bool) {
    let t = theme();
    let bar = Style::default().fg(t.header_fg).bg(t.header_bg);
    let block = Style::default().fg(t.header_bg).bg(t.header_fg);

    let level = Span::styled(
        format!(" {} ", level_name(app.navigation.level())),
        block.add_modifier(Modifier::BOLD),
    );
    // The indicator keeps its column, so nothing moves when it shows.
    let [level_area, _, path_area, _, loading_area, _] = Layout::horizontal([
        Constraint::Length(u16::try_from(level.width()).unwrap_or(u16::MAX)),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    let room = usize::from(path_area.width);
    let path = Line::raw(fit(&app.path_parts(), room));
    // The version goes before any id is cut.
    let version_fits = path.width() + VERSION.width() < room;

    f.render_widget(Block::default().style(bar), area);
    f.render_widget(level, level_area);
    f.render_widget(path, path_area);
    if version_fits {
        f.render_widget(Line::raw(VERSION).right_aligned(), path_area);
    }
    if is_loading {
        let throbber = Throbber::default()
            .style(bar.add_modifier(Modifier::BOLD))
            .throbber_set(BRAILLE_SIX);
        f.render_stateful_widget(throbber, loading_area, &mut app.throbber_state);
    }
}

/// Join `parts` in at most `room` columns. Only the longest ones are cut, so
/// that short ones such as the date stay whole.
fn fit(parts: &[String], room: usize) -> String {
    let separators = parts.len().saturating_sub(1) * SEPARATOR.width();
    let longest = parts.iter().map(|part| part.width()).max().unwrap_or(0);
    let cut_to = (1..=longest)
        .rev()
        .find(|&most| {
            let parts = parts.iter().map(|part| part.width().min(most));
            parts.sum::<usize>() + separators <= room
        })
        .unwrap_or(1);
    let parts: Vec<String> = parts
        .iter()
        .map(|part| truncate_cols(part, cut_to))
        .collect();
    parts.join(SEPARATOR)
}

#[cfg(test)]
mod tests {
    use flowrs_config::FlowrsConfig;
    use ratatui::{backend::TestBackend, buffer::Cell, Terminal};

    use super::*;
    use crate::app::navigation::Selection;

    /// The line at `width` columns, opened down to `level`.
    fn line(level: Level, width: u16, is_loading: bool) -> String {
        let mut app = App::new(FlowrsConfig::parse_toml("").unwrap());
        for selection in [
            Selection::Environment("prod".into()),
            Selection::Dag("etl_orders".into()),
            Selection::DagRun("monday".into()),
            Selection::TaskInstance {
                task_id: "load".into(),
                map_index: -1,
                try_number: 1,
            },
        ] {
            if app.navigation.level() < level {
                app.navigation.select(&selection);
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(width, 1)).unwrap();
        terminal
            .draw(|f| draw(f, &mut app, f.area(), is_loading))
            .unwrap();
        let buffer = terminal.backend().buffer();
        buffer.content().iter().map(Cell::symbol).collect()
    }

    #[test]
    fn every_panel_shows_its_level_and_the_path_to_it() {
        for (level, start) in [
            (Level::Environments, " Environments   "),
            (Level::Dags, " DAGs  prod  "),
            (Level::DagRuns, " Runs  prod › etl_orders  "),
            (Level::TaskInstances, " Tasks  prod › etl_orders › monday  "),
            (Level::Logs, " Logs  prod › etl_orders › monday › load  "),
        ] {
            let line = line(level, 80, false);
            assert!(line.starts_with(start), "{line:?}");
            assert!(line.ends_with(&format!(" {VERSION}   ")), "{line:?}");
        }
    }

    #[test]
    fn the_line_is_filled_around_the_block_with_the_level() {
        let t = theme();
        let mut app = App::new(FlowrsConfig::parse_toml("").unwrap());
        let mut terminal = Terminal::new(TestBackend::new(40, 1)).unwrap();
        terminal
            .draw(|f| draw(f, &mut app, f.area(), false))
            .unwrap();

        let cells = terminal.backend().buffer().content();
        let (level, rest) = cells.split_at(" Environments ".len());
        assert!(level.iter().all(|cell| cell.bg == t.header_fg));
        assert!(rest.iter().all(|cell| cell.bg == t.header_bg));
    }

    #[test]
    fn the_loading_indicator_moves_nothing() {
        let idle = line(Level::Logs, 80, false);
        let loading = line(Level::Logs, 80, true);
        let changed: Vec<usize> = idle
            .chars()
            .zip(loading.chars())
            .enumerate()
            .filter_map(|(column, (before, after))| (before != after).then_some(column))
            .collect();
        assert_eq!(changed, [78]);
    }

    #[test]
    fn the_version_goes_before_an_id_is_cut_and_the_level_stays() {
        assert_eq!(
            line(Level::Logs, 44, false),
            " Logs  prod › etl_orders › monday › load    "
        );
        assert_eq!(
            line(Level::Logs, 40, false),
            " Logs  prod › etl_or… › monday › load   "
        );
        assert!(line(Level::Logs, 12, true).starts_with(" Logs  "));
    }

    #[test]
    fn only_the_longest_parts_are_cut() {
        let fit = |parts: &[&str], room| {
            let parts: Vec<String> = parts.iter().map(ToString::to_string).collect();
            fit(&parts, room)
        };
        assert_eq!(fit(&[], 20), "");
        assert_eq!(fit(&["prod", "etl_orders"], 17), "prod › etl_orders");
        assert_eq!(
            fit(&["prod", "a_long_dag_id", "2026-12-30", "load"], 38),
            "prod › a_long_dag… › 2026-12-30 › load"
        );
        // Two columns per character
        assert_eq!(fit(&["prod", "日本語テスト"], 13), "prod › 日本…");
        assert_eq!(fit(&["prod", "日本語テスト"], 14), "prod › 日本語…");
    }
}
