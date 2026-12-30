use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Margin, Position, Rect},
    style::{Modifier, Style},
    text::Line,
    widgets::{
        Block, BorderType, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation,
        StatefulWidget, Tabs, Widget,
    },
};
use unicode_width::UnicodeWidthStr;

use crate::app::model::popup::commands_help::PanelCommands;
use crate::ui::common::truncate_cols;
use crate::ui::theme::theme;

use super::commands::{LOG_HINTS, MATCH_HINTS, NO_LOG_HINTS, NO_MATCH_HINTS, SEARCH_BAR_HINTS};
use super::search::Search;
use super::text::WRAP;
use super::{LogModel, ScrollMode};

impl Widget for &mut LogModel {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let t = theme();
        self.search_cursor_position = None;

        if self.all.is_empty() {
            let block = Block::default()
                .border_type(BorderType::Rounded)
                .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
                .border_style(t.border_style);
            Paragraph::new("No logs available")
                .style(t.default_style)
                .block(NO_LOG_HINTS.bottom_titles(block, Line::default(), area.width))
                .render(area, buffer);
            return;
        }

        let tab_titles = self.all.iter().map(|log| format!("Try {}", log.try_number));

        let tabs = Tabs::new(tab_titles)
            .block(
                Block::default()
                    .border_type(BorderType::Rounded)
                    .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
                    .border_style(t.border_style),
            )
            .select(self.current)
            .highlight_style(Style::default().fg(t.accent).add_modifier(Modifier::BOLD))
            .style(t.default_style);

        // Render the tabs
        tabs.render(area, buffer);

        // Define the layout for content under the tabs, with an extra
        // search input box at the bottom while the search bar is open,
        // styled like the filter boxes of the table panels
        let chunks = if self.search.is_editing() {
            Layout::default()
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(0),
                    Constraint::Length(3),
                ])
                .split(area)
        } else {
            Layout::default()
                .constraints([Constraint::Length(3), Constraint::Min(0)])
                .split(area)
        };

        // Measure the bottom after wrapping, not in source lines
        let inner = chunks[1].inner(Margin::new(1, 1)); // block borders
        self.text.wrap(inner.width);
        self.max_scroll = self.text.rows().saturating_sub(usize::from(inner.height));

        let scroll_pos = match self.scroll_mode {
            // Search jumps target a source line; resolve it to a wrapped
            // position now that the render width is known
            ScrollMode::SourceLine { line } => {
                let position = self.text.row_of(line).min(self.max_scroll);
                self.scroll_mode = ScrollMode::Manual { position };
                position
            }
            _ => self.scroll_mode.position(self.max_scroll),
        };

        // Only build the lines on screen, and scroll within the first one.
        // ponytail: `Paragraph::scroll` takes a u16, so a single line over
        // 65k wrapped rows still gets cut off
        let (content, above) = self
            .text
            .visible(scroll_pos, inner.height, self.search.data());
        let offset = u16::try_from(above).unwrap_or(u16::MAX);

        let block = Block::default()
            .border_type(BorderType::Rounded)
            .borders(Borders::ALL)
            .title(Line::styled(" Content ", t.title_style))
            .border_style(t.border_style)
            .title_style(t.default_style);
        let (status, hints) = self.status_and_hints(chunks[1].width);
        let paragraph = Paragraph::new(content)
            .wrap(WRAP)
            .style(t.default_style)
            .block(hints.bottom_titles(block, Line::from(status), chunks[1].width))
            .scroll((offset, 0));

        // Render the selected log's content
        paragraph.render(chunks[1], buffer);

        // One entry per scroll position, so the thumb reaches the end at the
        // bottom of the log. With nothing to scroll, zero hides the bar.
        let positions = if self.max_scroll == 0 {
            0
        } else {
            self.max_scroll + 1
        };
        self.vertical_scroll_state = self
            .vertical_scroll_state
            .content_length(positions)
            .viewport_content_length(usize::from(inner.height))
            .position(scroll_pos);

        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(Some("↑"))
            .end_symbol(Some("↓"));

        scrollbar.render(chunks[1], buffer, &mut self.vertical_scroll_state);

        if let Search::Editing(data) = &self.search {
            let bar = chunks[2];
            Clear.render(bar, buffer);
            Paragraph::new(Line::raw(data.query.as_str()))
                .block(
                    Block::default()
                        .border_type(BorderType::Rounded)
                        .borders(Borders::ALL)
                        .title("search")
                        .style(t.default_style),
                )
                .style(t.default_style)
                .render(bar, buffer);

            #[expect(
                clippy::cast_possible_truncation,
                reason = "value is bounded by terminal/layout dimensions and stays well within the target integer range"
            )]
            {
                self.search_cursor_position = Some(Position {
                    x: bar.x + 1 + data.query.width() as u16,
                    y: bar.y + 1,
                });
            }
        }
    }
}

impl LogModel {
    /// What the bottom border shows on `width` columns: the search or whether
    /// the log is followed, and the keys that go with it.
    fn status_and_hints(&self, width: u16) -> (String, &'static PanelCommands) {
        // Shorten a long query, not the count after it
        let search = |query: &str, count: &str| {
            let around = " Search:   ".width() + count.width() + 2; // the corners
            let query = truncate_cols(query, usize::from(width).saturating_sub(around));
            format!(" Search: {query} {count} ")
        };
        match &self.search {
            Search::Applied(data) if data.matches.is_empty() => {
                (search(&data.query, "(no matches)"), &NO_MATCH_HINTS)
            }
            Search::Applied(data) => {
                let count = format!("[{}/{}]", data.current + 1, data.matches.len());
                (search(&data.query, &count), &MATCH_HINTS)
            }
            Search::Editing(data) if !data.query.is_empty() => (
                format!(" {} matches ", data.matches.len()),
                &SEARCH_BAR_HINTS,
            ),
            _ => {
                let following = self.scroll_mode.is_following();
                let status = if following { "ON" } else { "OFF" };
                let hints = if self.search.is_editing() {
                    &SEARCH_BAR_HINTS
                } else {
                    &LOG_HINTS
                };
                (format!(" Follow: {status} "), hints)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model::logs::search::{find_matches, SearchData};

    fn search_data(content: &str, query: &str, current: usize) -> SearchData {
        SearchData {
            query: query.to_string(),
            matches: find_matches(content, query),
            current,
        }
    }

    #[test]
    fn render_with_open_search_bar_shows_query_and_cursor() {
        let mut model = LogModel::default();
        model.update_logs(vec![crate::airflow::model::common::Log {
            try_number: 1,
            content: "some error line".to_string(),
        }]);
        model.search = Search::Editing(search_data("some error line", "error", 0));

        let area = Rect::new(0, 0, 40, 12);
        let mut buffer = Buffer::empty(area);
        (&mut model).render(area, &mut buffer);

        // The query sits inside the bordered search box at the bottom
        let bar_row: String = (0..area.width)
            .map(|x| buffer[(x, area.height - 2)].symbol())
            .collect();
        assert!(bar_row.contains("error"));
        assert_eq!(model.search_cursor_position, Some(Position { x: 6, y: 10 }));

        // The matched text is styled with the current-match style
        let hit_x = (0..area.height)
            .flat_map(|y| (0..area.width).map(move |x| (x, y)))
            .find(|&(x, y)| {
                buffer[(x, y)].symbol() == "e"
                    && buffer[(x, y)].style().add_modifier
                        == theme().search_current_match_style.add_modifier
            });
        assert!(hit_x.is_some(), "no styled match cell found in buffer");
    }

    /// The bottom border of a log with two errors, without its line.
    fn bottom(search: Search, scroll_mode: ScrollMode, width: u16) -> String {
        let mut model = LogModel::default();
        model.update_logs(vec![crate::airflow::model::common::Log {
            try_number: 1,
            content: "error\nerror".to_string(),
        }]);
        model.search = search;
        model.scroll_mode = scroll_mode;
        let bar = if model.search.is_editing() { 3 } else { 0 };
        let area = Rect::new(0, 0, width, 12);
        let mut buffer = Buffer::empty(area);
        (&mut model).render(area, &mut buffer);
        let row: String = (0..width)
            .map(|x| buffer[(x, area.height - 1 - bar)].symbol())
            .collect();
        row.replace(['╰', '─', '╯'], "")
    }

    #[test]
    fn status_is_left_and_hints_are_right() {
        let log = |scroll_mode, width| bottom(Search::Inactive, scroll_mode, width);
        let manual = ScrollMode::Manual { position: 0 };
        assert_eq!(
            log(ScrollMode::Following, 80),
            " Follow: ON  / search  F follow  ? help  "
        );
        assert_eq!(
            log(manual, 80),
            " Follow: OFF  / search  F follow  ? help  "
        );
        // F gives way first, then the other keys, never the status
        assert_eq!(
            log(ScrollMode::Following, 36),
            " Follow: ON  / search  ? help  "
        );
        assert_eq!(log(ScrollMode::Following, 20), " Follow: ON ");
    }

    #[test]
    fn a_search_shows_its_count_and_keys() {
        let applied = |query: &str, width| {
            let data = search_data("error\nerror", query, 0);
            bottom(Search::Applied(data), ScrollMode::Following, width)
        };
        assert_eq!(
            applied("error", 80),
            " Search: error [1/2]  n/N next/prev  Esc clear  ? help  "
        );
        assert_eq!(
            applied("nope", 80),
            " Search: nope (no matches)  Esc clear  ? help  "
        );
        // A long query is shortened, so the count stays in view
        assert_eq!(applied("error", 21), " Search: er… [1/2] ");
        assert_eq!(
            applied(&"x".repeat(80), 40),
            format!(" Search: {}… (no matches) ", "x".repeat(14))
        );
    }

    #[test]
    fn an_open_search_bar_shows_no_hints() {
        let editing = |query: &str| {
            let data = search_data("error\nerror", query, 0);
            bottom(Search::Editing(data), ScrollMode::Following, 80)
        };
        assert_eq!(editing(""), " Follow: ON ");
        assert_eq!(editing("error"), " 2 matches ");
    }

    #[test]
    fn without_logs_only_help_shows() {
        let area = Rect::new(0, 0, 40, 5);
        let mut buffer = Buffer::empty(area);
        (&mut LogModel::default()).render(area, &mut buffer);
        let row: String = (0..40).map(|x| buffer[(x, 4)].symbol()).collect();
        assert!(row.ends_with("─ ? help  ╯"), "{row}");
    }

    #[test]
    fn hints_do_not_take_the_style_of_the_title() {
        let mut model = LogModel::default();
        model.update_logs(vec![crate::airflow::model::common::Log {
            try_number: 1,
            content: "line".to_string(),
        }]);
        let area = Rect::new(0, 0, 80, 12);
        let mut buffer = Buffer::empty(area);
        (&mut model).render(area, &mut buffer);

        // The row ends in "? help  ╯"
        let (key, word) = (&buffer[(71, 11)], &buffer[(73, 11)]);
        assert_eq!((key.symbol(), word.symbol()), ("?", "h"));
        assert!(key.modifier.contains(Modifier::BOLD));
        assert!(!word.modifier.contains(Modifier::BOLD));
        assert_eq!(word.fg, theme().text_muted);
    }

    #[test]
    fn escape_sequences_show_as_color_not_as_text() {
        let mut model = LogModel::default();
        model.update_logs(vec![crate::airflow::model::common::Log {
            try_number: 1,
            content: "\u{1b}[31mred\u{1b}[0m end".to_string(),
        }]);

        let area = Rect::new(0, 0, 20, 12);
        let mut buffer = Buffer::empty(area);
        (&mut model).render(area, &mut buffer);

        let row: String = (1..8).map(|x| buffer[(x, 4)].symbol()).collect();
        assert_eq!(row, "red end");
        assert_eq!(buffer[(1, 4)].fg, ratatui::style::Color::Red);
        assert_ne!(buffer[(5, 4)].fg, ratatui::style::Color::Red);
    }

    #[test]
    fn following_shows_last_line_when_lines_wrap() {
        let mut model = LogModel::default();
        let long = "x".repeat(40); // wraps to 3 rows at inner width 18
        model.update_logs(vec![crate::airflow::model::common::Log {
            try_number: 1,
            content: format!("{long}\n{long}\n{long}\n{long}\n{long}\nEND"),
        }]);

        let area = Rect::new(0, 0, 20, 12);
        let mut buffer = Buffer::empty(area);
        (&mut model).render(area, &mut buffer);

        let screen: String = (0..area.height)
            .flat_map(|y| (0..area.width).map(move |x| (x, y)))
            .map(|pos| buffer[pos].symbol())
            .collect();
        assert!(screen.contains("END"), "last line not visible: {screen:?}");
    }

    #[test]
    fn following_shows_last_line_past_u16_rows() {
        let mut model = LogModel::default();
        let mut content = "line\n".repeat(70_000);
        content.push_str("END");
        model.update_logs(vec![crate::airflow::model::common::Log {
            try_number: 1,
            content,
        }]);

        let area = Rect::new(0, 0, 20, 12);
        let mut buffer = Buffer::empty(area);
        (&mut model).render(area, &mut buffer);

        let screen: String = (0..area.height)
            .flat_map(|y| (0..area.width).map(move |x| (x, y)))
            .map(|pos| buffer[pos].symbol())
            .collect();
        assert!(screen.contains("END"), "last line not visible: {screen:?}");
    }

    #[test]
    fn scrollbar_follows_the_position_and_hides_when_all_fits() {
        let area = Rect::new(0, 0, 20, 14); // the bar spans rows 3 to 13
        let bar = |lines: usize, scroll_mode: ScrollMode| -> String {
            let mut model = LogModel::default();
            model.update_logs(vec![crate::airflow::model::common::Log {
                try_number: 1,
                content: "line\n".repeat(lines),
            }]);
            model.scroll_mode = scroll_mode;
            let mut buffer = Buffer::empty(area);
            (&mut model).render(area, &mut buffer);
            (3..14).map(|y| buffer[(19, y)].symbol()).collect()
        };

        let top = bar(18, ScrollMode::Manual { position: 0 });
        assert!(top.starts_with("↑█") && top.ends_with("║↓"), "{top}");
        let bottom = bar(18, ScrollMode::Following);
        assert!(
            bottom.starts_with("↑║") && bottom.ends_with("█↓"),
            "{bottom}"
        );
        // Nine lines fill the viewport exactly
        assert!(!bar(9, ScrollMode::Following).contains('█'));
    }

    #[test]
    fn manual_position_past_the_end_is_clamped() {
        // e.g. scrolled far down in a long try, then switched to a short one
        let mut model = LogModel::default();
        model.update_logs(vec![crate::airflow::model::common::Log {
            try_number: 1,
            content: "END".to_string(),
        }]);
        model.scroll_mode = ScrollMode::Manual { position: 500 };

        let area = Rect::new(0, 0, 20, 12);
        let mut buffer = Buffer::empty(area);
        (&mut model).render(area, &mut buffer);

        let screen: String = (0..area.height)
            .flat_map(|y| (0..area.width).map(move |x| (x, y)))
            .map(|pos| buffer[pos].symbol())
            .collect();
        assert!(screen.contains("END"), "content scrolled away: {screen:?}");
    }

    #[test]
    fn wrapping_keeps_indentation() {
        let mut model = LogModel::default();
        model.update_logs(vec![crate::airflow::model::common::Log {
            try_number: 1,
            content: format!("    {}", "x".repeat(40)),
        }]);

        let area = Rect::new(0, 0, 20, 12);
        let mut buffer = Buffer::empty(area);
        (&mut model).render(area, &mut buffer);

        // The indent must survive on the first content row
        let row: String = (0..area.width)
            .map(|x| buffer[(x, 4)].symbol())
            .collect::<String>();
        assert!(row.contains("    xxx"), "indent was trimmed: {row:?}");
    }
}
