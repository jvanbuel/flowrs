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

use crate::ui::theme::theme;

use super::search::Search;
use super::text::WRAP;
use super::{LogModel, ScrollMode};

impl Widget for &mut LogModel {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let t = theme();
        self.search_cursor_position = None;

        if self.all.is_empty() {
            Paragraph::new("No logs available")
                .style(t.default_style)
                .block(
                    Block::default()
                        .border_type(BorderType::Rounded)
                        .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
                        .border_style(t.border_style),
                )
                .render(area, buffer);
            return;
        }

        let tab_titles = (0..self.all.len())
            .map(|i| format!("Task {}", i + 1))
            .collect::<Vec<String>>();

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

        let paragraph = Paragraph::new(content)
            .wrap(WRAP)
            .style(t.default_style)
            .block(
                Block::default()
                    .border_type(BorderType::Rounded)
                    .borders(Borders::ALL)
                    .title(" Content ")
                    .title_bottom(self.bottom_title())
                    .border_style(t.border_style)
                    .title_style(t.title_style),
            )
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

        if let Some(error_popup) = &self.error_popup {
            error_popup.render(area, buffer);
        }
    }
}

impl LogModel {
    fn bottom_title(&self) -> String {
        match &self.search {
            Search::Applied(data) if data.matches.is_empty() => {
                format!(" search: {} - no matches | Esc: clear ", data.query)
            }
            Search::Applied(data) => format!(
                " search: {} [{}/{}] | n/N: next/prev | Esc: clear ",
                data.query,
                data.current + 1,
                data.matches.len()
            ),
            Search::Editing(data) if !data.query.is_empty() => {
                format!(" {} matches ", data.matches.len())
            }
            _ if self.scroll_mode.is_following() => {
                " [F]ollow: ON - auto-scrolling | /: search ".to_string()
            }
            _ => " [F]ollow: OFF - press G to resume | /: search ".to_string(),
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
            continuation_token: None,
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

    #[test]
    fn escape_sequences_show_as_color_not_as_text() {
        let mut model = LogModel::default();
        model.update_logs(vec![crate::airflow::model::common::Log {
            continuation_token: None,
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
            continuation_token: None,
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
            continuation_token: None,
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
                continuation_token: None,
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
            continuation_token: None,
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
            continuation_token: None,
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
