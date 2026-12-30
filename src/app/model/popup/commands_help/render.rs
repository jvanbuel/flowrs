use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Widget, Wrap},
};
use unicode_width::UnicodeWidthStr;

use crate::app::model::popup::centered_rect;
use crate::ui::common::titled_popup_block;
use crate::ui::theme::theme;

use super::{Command, PanelCommands};

impl PanelCommands {
    /// The main keys in one line of at most `width` columns.
    ///
    /// In a narrow line the panel's own keys give way first, the last one
    /// before the others.
    pub fn hints(&self, width: usize) -> Line<'static> {
        let shared: Vec<_> = self.shared.iter().filter_map(hint).collect();
        let own: Vec<_> = self.commands.iter().filter_map(hint).collect();
        if shared.is_empty() && own.is_empty() {
            return Line::default();
        }
        let (open, rest) = shared.split_at(shared.len().min(1));

        (0..=own.len())
            .rev()
            .map(|shown| {
                let hints = open.iter().chain(&own[..shown]).chain(rest);
                let mut spans = vec![Span::raw(" ")];
                spans.extend(hints.flatten().cloned());
                Line::from(spans)
            })
            .find(|line| line.width() <= width)
            .unwrap_or_default()
    }

    /// Put `status` at the bottom left of `block`, which is `width` columns
    /// wide, and the hints that fit beside it at the bottom right.
    pub fn bottom_titles<'a>(&self, block: Block<'a>, status: Line<'a>, width: u16) -> Block<'a> {
        // The corners and one column between the two titles
        let left = usize::from(width).saturating_sub(status.width() + 3);
        let hints = self.hints(left).right_aligned();
        [status, hints]
            .into_iter()
            .filter(|title| title.width() > 0)
            .fold(block, Block::title_bottom)
    }
}

/// The key and its word, with the space up to the next hint.
fn hint(command: &Command) -> Option<[Span<'static>; 2]> {
    let t = theme();
    let key = Style::default()
        .fg(t.text_primary)
        .add_modifier(Modifier::BOLD);
    command.hint.map(|hint| {
        [
            Span::styled(command.key, key),
            Span::styled(format!(" {hint}  "), Style::default().fg(t.text_muted)),
        ]
    })
}

impl Widget for &PanelCommands {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let t = theme();
        let all = || self.commands.iter().chain(self.shared);
        let key_width = all().map(|c| c.key.width()).max().unwrap_or(0);
        let line = |command: &Command| {
            Line::from(vec![
                Span::styled(
                    format!(" {:<key_width$}  ", command.key),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("{} ", command.description)),
            ])
        };
        let mut lines: Vec<Line> = self.commands.iter().map(line).collect();
        if !lines.is_empty() && !self.shared.is_empty() {
            lines.push(Line::default());
        }
        lines.extend(self.shared.iter().map(line));

        // The borders take two rows and two columns.
        let width = lines.iter().map(Line::width).max().unwrap_or(0) + 2;
        let width = u16::try_from(width).unwrap_or(u16::MAX).min(area.width);
        let text = Paragraph::new(lines).wrap(Wrap { trim: false });
        let height = text.line_count(width.saturating_sub(2)) + 2;
        let height = u16::try_from(height).unwrap_or(u16::MAX);
        let popup_area = centered_rect(area, width, height);

        Clear.render(popup_area, buf);
        text.block(titled_popup_block(self.title, t.purple))
            .render(popup_area, buf);
    }
}

#[cfg(test)]
mod tests {
    use super::super::TABLE_COMMANDS;
    use super::*;

    const COMMANDS: PanelCommands = PanelCommands {
        title: "Test",
        commands: &[
            Command::main("t", "trigger", "Trigger a DAG run"),
            Command::main("p", "pause", "Pause or unpause the DAG"),
            Command::new("x", "Something rare"),
        ],
        shared: TABLE_COMMANDS,
    };

    #[test]
    fn hints_drop_the_panels_last_keys_to_fit() {
        let hints = |width| COMMANDS.hints(width).to_string();

        assert_eq!(
            hints(80),
            " Enter open  t trigger  p pause  / filter  ? help  "
        );
        assert_eq!(hints(45), " Enter open  t trigger  / filter  ? help  ");
        assert_eq!(hints(35), " Enter open  / filter  ? help  ");
        assert_eq!(hints(10), "");
    }

    #[test]
    fn long_help_wraps_in_a_narrow_window() {
        let area = Rect::new(0, 0, 40, 24);
        let mut buf = Buffer::empty(area);

        (&COMMANDS).render(area, &mut buf);

        let text: String = buf
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        assert!(text.contains("Right)"), "{text}");
        assert!(text.contains("Ctrl-c)"), "{text}");
    }

    #[test]
    fn the_help_popup_fits_its_text() {
        let area = Rect::new(0, 0, 80, 24);
        let mut buf = Buffer::empty(area);

        (&COMMANDS).render(area, &mut buf);

        let row = |y| -> String { (0..80).map(|x| buf[(x, y)].symbol()).collect() };
        let text: Vec<String> = (0..24).map(row).collect();
        assert!(text
            .iter()
            .any(|row| row.contains("│ t       Trigger a DAG run ")));
        assert!(text.iter().any(|row| row.contains("Quit (also Ctrl-c)")));
    }
}
