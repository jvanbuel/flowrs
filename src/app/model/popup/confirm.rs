use crossterm::event::KeyCode;
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Clear, Paragraph, Widget, Wrap},
};

use super::{button_row_width, centered_rect, popup_area, render_buttons, shorten_middle};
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
        let wrapped = |lines: Vec<Line<'static>>| {
            Paragraph::new(lines)
                .style(t.default_style)
                .centered()
                .wrap(Wrap { trim: true })
        };
        let warning = self
            .warning
            .iter()
            .map(|warning| Line::styled(warning.clone(), Style::default().fg(t.state_failed)));
        let labels: Vec<&str> = self.answers.iter().map(|(label, _)| *label).collect();

        // 40% by 30% of the screen, grown to fit the buttons and the text, with
        // an id on one row if the screen is wide enough.
        let base = popup_area(area, 40, 30);
        // Borders (2) + a column of padding on each side (2)
        let longest_word = self
            .message
            .split_whitespace()
            .map(|word| Span::raw(word).width())
            .max()
            .and_then(|width| u16::try_from(width).ok())
            .unwrap_or(0);
        let width = base
            .width
            .max(
                button_row_width(&labels)
                    .max(longest_word)
                    .saturating_add(4),
            )
            .min(area.width);
        let text_width = width.saturating_sub(2);
        // Borders (2) + buttons (3)
        let free = area.height.saturating_sub(5).max(1);
        // A warning that does not fit loses its end, but keeps up to half the rows.
        let warning_height = wrapped(warning.clone().collect()).line_count(text_width);
        let warning_height = u16::try_from(warning_height).unwrap_or(u16::MAX);
        let message = shorten_middle(
            &self.message,
            text_width,
            free - warning_height.min(free / 2),
        );
        let text = wrapped(std::iter::once(message.into()).chain(warning).collect());
        let text_height = u16::try_from(text.line_count(text_width))
            .unwrap_or(u16::MAX)
            .max(2)
            .min(free);
        // Borders (2) + top padding (1) + text + buttons (3) + bottom padding (1)
        let height = base.height.max(text_height.saturating_add(7));
        let popup = centered_rect(area, width, height);

        let block = popup_block();
        let inner = block.inner(popup);
        // The padding goes first when the screen is too short.
        let padding = inner.height.saturating_sub(text_height + 3).min(1);
        let [_, text_area, buttons, _] = Layout::vertical([
            Constraint::Length(padding),
            Constraint::Length(text_height),
            Constraint::Length(3),
            Constraint::Fill(1),
        ])
        .areas(inner);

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

    fn screen(buffer: &Buffer) -> String {
        let rows: Vec<String> = buffer
            .content()
            .chunks(buffer.area.width.into())
            .map(|row| row.iter().map(ratatui::buffer::Cell::symbol).collect())
            .collect();
        rows.join("\n")
    }

    #[test]
    fn a_long_id_leaves_the_environment_and_the_buttons_in_view() {
        let run = "scheduled__2026-12-30T05:00:00+00:00_backfill_for_the_orders_of_december";
        let question = format!("Mark {run} of etl_orders in production as");
        let warning = "Airflow 2 clears all map indices of: extract, load ".repeat(9);
        for (width, height) in [(160, 34), (80, 18), (40, 12), (40, 8), (40, 6)] {
            for warning in [None, Some(warning.clone())] {
                let answers = ["Success", "Failed", "Skipped"].map(|label| (label, vec![]));
                let popup =
                    ConfirmPopup::choose(question.as_str(), answers.into()).with_warning(warning);
                let area = Rect::new(0, 0, width, height);
                let mut buffer = Buffer::empty(area);
                popup.render(area, &mut buffer);

                let screen = screen(&buffer);
                let buttons = "│ Success │  │ Failed │  │ Skipped │";
                for text in ["Mark ", "production as", buttons] {
                    assert!(screen.contains(text), "{text}\n{screen}");
                }
                assert_eq!(screen.contains(run), width >= 80, "{screen}");
            }
        }
    }

    #[test]
    fn the_buttons_are_right_below_the_question_on_a_tall_screen() {
        let area = Rect::new(0, 0, 160, 60);
        let mut buffer = Buffer::empty(area);
        ConfirmPopup::yes_no("Clear a?", vec![]).render(area, &mut buffer);

        let screen = screen(&buffer);
        let row = |text| screen.lines().position(|row| row.contains(text)).unwrap();
        // A question of one row gets two, then comes the border of the button.
        assert_eq!(row("Yes"), row("Clear a?") + 3, "{screen}");
    }

    #[test]
    fn the_popup_grows_to_fit_its_buttons_and_warning_at_80_columns() {
        let answers = ["Success", "Failed", "Skipped"].map(|label| (label, vec![]));
        let popup = ConfirmPopup::choose("Mark a of b in dev as", answers.into()).with_warning(
            Some("a warning that takes more than one line to show".into()),
        );
        let area = Rect::new(0, 0, 80, 24);
        let mut buffer = Buffer::empty(area);
        popup.render(area, &mut buffer);

        let screen = screen(&buffer);
        for text in [
            "Mark a of b in dev as",
            "a warning that takes",
            "to show",
            "│ Success │  │ Failed │  │ Skipped │",
        ] {
            assert!(screen.contains(text), "{text}\n{screen}");
        }
    }
}
