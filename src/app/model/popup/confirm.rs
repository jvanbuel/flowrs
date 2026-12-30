use crossterm::event::KeyCode;
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::Line,
    widgets::{Clear, Paragraph, Widget, Wrap},
};

use super::{button_row_width, centered_rect, popup_area, render_buttons};
use crate::app::{
    events::custom::FlowrsEvent, model::table_panel::PanelPopup, navigation::Path,
    worker::WorkerMessage,
};
use crate::ui::common::popup_block;
use crate::ui::theme::theme;

/// A question with a row of answers, each sending its own messages.
#[derive(Debug)]
pub struct ConfirmPopup {
    message: String,
    warning: Option<String>,
    /// The label of each answer and what choosing it sends.
    answers: Vec<(&'static str, Vec<WorkerMessage>)>,
    selected: usize,
}

impl ConfirmPopup {
    /// Ask to confirm sending `on_yes`. "No" is selected at first.
    pub fn yes_no(message: impl Into<String>, on_yes: Vec<WorkerMessage>) -> Self {
        Self {
            selected: 1,
            ..Self::choose(message, vec![("Yes", on_yes), ("No", vec![])])
        }
    }

    /// Ask to choose one of `answers`. The first is selected at first.
    pub fn choose(
        message: impl Into<String>,
        answers: Vec<(&'static str, Vec<WorkerMessage>)>,
    ) -> Self {
        Self {
            message: message.into(),
            warning: None,
            answers,
            selected: 0,
        }
    }

    /// Whether the first answer is selected: "Yes" for [`Self::yes_no`].
    pub const fn is_first_selected(&self) -> bool {
        self.selected == 0
    }

    /// Show `warning` below the message.
    #[must_use]
    pub fn with_warning(mut self, warning: Option<String>) -> Self {
        self.warning = warning;
        self
    }
}

impl PanelPopup for ConfirmPopup {
    /// Enter, Esc and `q` are handed back, so the panel closes the popup.
    fn update(
        &mut self,
        event: &FlowrsEvent,
        _ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        let FlowrsEvent::Key(key) = event else {
            return (Some(event.clone()), vec![]);
        };
        let count = self.answers.len();
        match key.code {
            KeyCode::Enter => {
                let messages = std::mem::take(&mut self.answers[self.selected].1);
                return (Some(event.clone()), messages);
            }
            KeyCode::Char('j' | 'h') | KeyCode::Down | KeyCode::Left => {
                self.selected = (self.selected + count - 1) % count;
            }
            KeyCode::Char('k' | 'l') | KeyCode::Up | KeyCode::Right => {
                self.selected = (self.selected + 1) % count;
            }
            _ => return (Some(event.clone()), vec![]),
        }
        (None, vec![])
    }

    fn render(&mut self, area: Rect, buf: &mut Buffer) {
        Widget::render(&*self, area, buf);
    }

    fn acts_on_selection(&self) -> bool {
        true
    }
}

impl Widget for &ConfirmPopup {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        let t = theme();
        let mut lines = vec![Line::from(self.message.as_str())];
        if let Some(warning) = &self.warning {
            lines.push(Line::styled(
                warning.as_str(),
                Style::default().fg(t.state_failed),
            ));
        }
        let text = Paragraph::new(lines)
            .style(t.default_style)
            .centered()
            .wrap(Wrap { trim: true });
        let labels: Vec<&str> = self.answers.iter().map(|(label, _)| *label).collect();

        // 40% by 30% of the screen, grown to fit the buttons and the text.
        let base = popup_area(area, 40, 30);
        // Borders (2) + a column of padding on each side (2)
        let width = base
            .width
            .max(button_row_width(&labels) + 4)
            .min(area.width);
        let text_height = u16::try_from(text.line_count(width.saturating_sub(2)))
            .unwrap_or(u16::MAX)
            .max(2);
        // Borders (2) + top padding (1) + text + buttons (3) + bottom padding (1)
        let height = base.height.max(text_height.saturating_add(7));
        let popup = centered_rect(area, width, height);

        let block = popup_block();
        let [_, text_area, buttons, _] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(text_height),
            Constraint::Length(3),
            Constraint::Min(1),
        ])
        .areas(block.inner(popup));

        Clear.render(popup, buffer);
        block.render(popup, buffer);
        text.render(text_area, buffer);
        render_buttons(buttons, buffer, &labels, Some(self.selected));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::worker::Refresh;

    fn sends(dag_id: &str) -> Vec<WorkerMessage> {
        vec![Refresh::DagRuns {
            dag_id: dag_id.into(),
        }
        .into()]
    }

    fn yes_no() -> ConfirmPopup {
        ConfirmPopup::yes_no("Sure?", sends("yes"))
    }

    fn choose() -> ConfirmPopup {
        let answers = ["first", "second", "third"].map(|label| (label, sends(label)));
        ConfirmPopup::choose("Which?", answers.into())
    }

    /// What `popup` sends for `keys`, of which only the last may close it.
    fn press(mut popup: ConfirmPopup, keys: &[KeyCode]) -> Option<String> {
        let (last, before) = keys.split_last().unwrap();
        for &key in before {
            let (event, messages) = popup.update(&FlowrsEvent::Key(key.into()), &Path::None);
            assert!(event.is_none() && messages.is_empty(), "{key} is consumed");
        }
        let (event, messages) = popup.update(&FlowrsEvent::Key((*last).into()), &Path::None);
        assert!(event.is_some(), "{last} is handed back");
        match messages.as_slice() {
            [] => None,
            [WorkerMessage::Refresh(Refresh::DagRuns { dag_id })] => Some(dag_id.to_string()),
            other => panic!("{other:?}"),
        }
    }

    const PREVIOUS: [KeyCode; 4] = [
        KeyCode::Char('j'),
        KeyCode::Char('h'),
        KeyCode::Down,
        KeyCode::Left,
    ];
    const NEXT: [KeyCode; 4] = [
        KeyCode::Char('k'),
        KeyCode::Char('l'),
        KeyCode::Up,
        KeyCode::Right,
    ];

    #[test]
    fn yes_has_to_be_selected_before_it_is_sent() {
        assert_eq!(press(yes_no(), &[KeyCode::Enter]), None);
        for key in PREVIOUS.into_iter().chain(NEXT) {
            let sent = press(yes_no(), &[key, KeyCode::Enter]);
            assert_eq!(sent.as_deref(), Some("yes"), "{key}");
            assert_eq!(press(yes_no(), &[key, key, KeyCode::Enter]), None, "{key}");
        }
    }

    #[test]
    fn the_answers_wrap_around_in_both_directions() {
        let sent = press(choose(), &[KeyCode::Enter]);
        assert_eq!(sent.as_deref(), Some("first"));
        for key in PREVIOUS {
            let sent = press(choose(), &[key, KeyCode::Enter]);
            assert_eq!(sent.as_deref(), Some("third"), "{key}");
        }
        for key in NEXT {
            let sent = press(choose(), &[key, KeyCode::Enter]);
            assert_eq!(sent.as_deref(), Some("second"), "{key}");
            let sent = press(choose(), &[key, key, key, KeyCode::Enter]);
            assert_eq!(sent.as_deref(), Some("first"), "{key}");
        }
    }

    #[test]
    fn esc_and_q_send_nothing() {
        for key in [KeyCode::Esc, KeyCode::Char('q')] {
            assert_eq!(press(yes_no(), &[KeyCode::Left, key]), None);
            assert_eq!(press(choose(), &[key]), None);
        }
    }

    #[test]
    fn the_popup_grows_to_fit_its_buttons_and_warning_at_80_columns() {
        let answers = ["Success", "Failed", "Skipped"].map(|label| (label, vec![]));
        let popup = ConfirmPopup::choose("Mark status as", answers.into()).with_warning(Some(
            "a warning that takes more than one line to show".into(),
        ));
        let area = Rect::new(0, 0, 80, 24);
        let mut buffer = Buffer::empty(area);
        popup.render(area, &mut buffer);

        let screen = (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        for text in [
            "Mark status as",
            "a warning that takes",
            "to show",
            "│ Success │  │ Failed │  │ Skipped │",
        ] {
            assert!(screen.contains(text), "{text}\n{screen}");
        }
    }
}
