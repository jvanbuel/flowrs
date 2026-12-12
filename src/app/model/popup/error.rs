use std::cell::Cell;

use anyhow::Error;
use crossterm::event::KeyCode;
use ratatui::{
    buffer::Buffer,
    layout::{Margin, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Clear, Paragraph, Widget, Wrap},
};

use super::popup_area;
use crate::ui::common::titled_popup_block;
use crate::ui::theme::theme;

/// The errors popup. It scrolls, so a long list of errors (one per failed
/// managed-service region, say) can be read to the end.
#[derive(Debug)]
pub struct ErrorPopup {
    pub errors: Vec<String>,
    /// First wrapped row shown
    scroll: u16,
    /// Largest useful `scroll` and the rows that fit, both set during render,
    /// since wrapping depends on the render width
    max_scroll: Cell<u16>,
    page: Cell<u16>,
}

impl ErrorPopup {
    pub fn new(errors: &[Error]) -> Self {
        Self::from_strings(
            errors
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
        )
    }

    pub const fn from_strings(errors: Vec<String>) -> Self {
        Self {
            errors,
            scroll: 0,
            max_scroll: Cell::new(0),
            page: Cell::new(1),
        }
    }

    /// Scrolls on j/k, the arrow keys, PgUp/PgDn and Home/End; other keys do nothing
    pub fn scroll(&mut self, key: KeyCode) {
        let page = self.page.get().max(1);
        // Start from what is shown: a larger terminal may have lowered the limit
        let current = self.scroll.min(self.max_scroll.get());
        let scroll = match key {
            KeyCode::Down | KeyCode::Char('j') => current.saturating_add(1),
            KeyCode::Up | KeyCode::Char('k') => current.saturating_sub(1),
            KeyCode::PageDown => current.saturating_add(page),
            KeyCode::PageUp => current.saturating_sub(page),
            KeyCode::Home => 0,
            KeyCode::End => u16::MAX,
            _ => return,
        };
        self.scroll = scroll.min(self.max_scroll.get());
    }
}

impl Widget for &ErrorPopup {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if self.errors.is_empty() {
            return;
        }

        let t = theme();
        let error_color = t.state_failed;

        let popup_area = popup_area(area, 80, 50);
        Clear.render(popup_area, buf);

        let mut text = Text::default();
        for (idx, error) in self.errors.iter().enumerate() {
            let mut lines = error.split('\n');
            if let Some(first_line) = lines.next() {
                text.push_line(Line::from(vec![
                    Span::styled(
                        format!("Error {}: ", idx + 1),
                        Style::default()
                            .fg(error_color)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(first_line.to_string(), Style::default().fg(t.text_primary)),
                ]));
            }
            for line in lines {
                text.push_line(Line::from(Span::styled(
                    line.to_string(),
                    Style::default().fg(t.text_primary),
                )));
            }
            if idx < self.errors.len() - 1 {
                text.push_line(Line::from(""));
            }
        }

        let paragraph = Paragraph::new(text).wrap(Wrap { trim: true });
        let inner = popup_area.inner(Margin::new(1, 1)); // block borders
        let rows = u16::try_from(paragraph.line_count(inner.width)).unwrap_or(u16::MAX);
        let max_scroll = rows.saturating_sub(inner.height);
        self.max_scroll.set(max_scroll);
        self.page.set(inner.height);

        let title = if max_scroll > 0 {
            "Errors - <j>/<k> to scroll, <Esc> or <q> to close"
        } else {
            "Errors - Press <Esc> or <q> to close"
        };
        paragraph
            .block(titled_popup_block(title, error_color))
            .scroll((self.scroll.min(max_scroll), 0))
            .render(popup_area, buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(popup: &ErrorPopup) -> String {
        rendered_in(popup, 20) // the popup gets 8 rows inside its borders
    }

    fn rendered_in(popup: &ErrorPopup, height: u16) -> String {
        let area = Rect::new(0, 0, 50, height);
        let mut buf = Buffer::empty(area);
        popup.render(area, &mut buf);
        buf.content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect()
    }

    #[test]
    fn a_long_error_list_scrolls_to_its_last_error() {
        let errors = (1..=12).map(|i| format!("region {i} failed")).collect();
        let mut popup = ErrorPopup::from_strings(errors);

        let first = rendered(&popup);
        assert!(first.contains("region 1 failed"));
        assert!(!first.contains("region 12 failed"));

        popup.scroll(KeyCode::End);
        let last = rendered(&popup);
        assert!(last.contains("region 12 failed"));
        assert!(!last.contains("region 1 failed"));

        // Scrolling past the end stops at it, so one step back moves at once
        popup.scroll(KeyCode::Char('j'));
        popup.scroll(KeyCode::Char('k'));
        assert!(!rendered(&popup).contains("region 12 failed"));
    }

    #[test]
    fn the_first_step_up_after_the_terminal_grows_moves_the_view() {
        let errors = (1..=12).map(|i| format!("region {i} failed")).collect();
        let mut popup = ErrorPopup::from_strings(errors);
        rendered(&popup);
        popup.scroll(KeyCode::End);

        // Twice the height: the popup gets 18 rows, so the end comes nearer the top
        assert!(rendered_in(&popup, 40).contains("region 12 failed"));
        popup.scroll(KeyCode::Char('k'));
        assert!(!rendered_in(&popup, 40).contains("region 12 failed"));
    }
}
