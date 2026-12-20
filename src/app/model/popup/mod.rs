pub mod commands_help;
pub mod error;
pub mod warning;

use crossterm::event::KeyCode;
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Flex, Layout, Rect},
    style::Style,
    widgets::{Block, BorderType, Borders, Paragraph, Widget},
};

use crate::ui::theme::theme;

use self::{commands_help::CommandPopUp, error::ErrorPopup};
use super::KeyResult;

/// A unified popup type that can hold any of the common popup types.
///
/// This simplifies popup handling by providing a single field that can
/// represent error popups, command help popups, or panel-specific popups.
#[derive(Debug, Default)]
pub enum Popup<T = ()> {
    /// No popup is shown
    #[default]
    None,
    /// Error popup (common to all panels)
    Error(ErrorPopup),
    /// Commands help popup (common to all panels)
    Commands(&'static CommandPopUp<'static>),
    /// Panel-specific popup
    Custom(T),
}

impl<T> Popup<T> {
    /// Returns true if no popup is shown
    pub fn is_none(&self) -> bool {
        matches!(self, Popup::None)
    }

    /// Handle common popup dismissal keys (error and commands popups)
    pub fn handle_dismiss(&mut self, key_code: KeyCode) -> KeyResult {
        match self {
            Popup::Error(error) => {
                if matches!(key_code, KeyCode::Char('q') | KeyCode::Esc) {
                    *self = Popup::None;
                } else {
                    error.scroll(key_code);
                }
                KeyResult::Consumed
            }
            Popup::Commands(_) => {
                if matches!(
                    key_code,
                    KeyCode::Char('q' | '?') | KeyCode::Esc | KeyCode::Enter
                ) {
                    *self = Popup::None;
                }
                KeyResult::Consumed
            }
            // None and Custom popups are not handled here (Custom needs custom handling)
            Popup::None | Popup::Custom(_) => KeyResult::Ignored,
        }
    }

    /// Show error popup
    pub fn show_error(&mut self, errors: Vec<String>) {
        *self = Popup::Error(ErrorPopup::from_strings(errors));
    }

    /// Show commands popup
    pub fn show_commands(&mut self, commands: &'static CommandPopUp<'static>) {
        *self = Popup::Commands(commands);
    }

    /// Show custom popup
    pub fn show_custom(&mut self, popup: T) {
        *self = Popup::Custom(popup);
    }

    /// Show a custom popup only if no popup is open, for a popup that opens
    /// when a worker result arrives: the user may have opened another popup
    /// while waiting, and a late result must not replace it. Returns whether
    /// the popup was shown.
    pub fn show_custom_if_free(&mut self, popup: T) -> bool {
        if matches!(self, Popup::None) {
            *self = Popup::Custom(popup);
            true
        } else {
            false
        }
    }

    /// Get mutable reference to custom popup if present
    pub fn custom_mut(&mut self) -> Option<&mut T> {
        match self {
            Popup::Custom(p) => Some(p),
            _ => None,
        }
    }

    /// Close the popup
    pub fn close(&mut self) {
        *self = Popup::None;
    }
}

impl<T> Widget for &Popup<T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        match self {
            Popup::Error(e) => e.render(area, buf),
            Popup::Commands(c) => c.render(area, buf),
            // None and Custom popups don't render here (Custom is rendered separately by the model)
            Popup::None | Popup::Custom(_) => {}
        }
    }
}

/// helper function to create a centered rect using up certain percentage of the available rect `r`
pub fn popup_area(area: Rect, percent_x: u16, percent_y: u16) -> Rect {
    let vertical = Layout::vertical([Constraint::Percentage(percent_y)]).flex(Flex::Center);
    let horizontal = Layout::horizontal([Constraint::Percentage(percent_x)]).flex(Flex::Center);
    let [area] = vertical.areas(area);
    let [area] = horizontal.areas(area);
    area
}

/// Represents which button is currently selected in a confirmation popup.
///
/// Replaces a raw `bool` to make the selected state self-documenting and
/// eliminate the ambiguity of which value means "yes" vs "no".
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SelectedButton {
    /// The "Yes" / confirm button is highlighted.
    Yes,
    /// The "No" / cancel button is highlighted (default).
    #[default]
    No,
}

impl SelectedButton {
    /// Toggle between Yes and No.
    pub fn toggle(&mut self) {
        *self = match self {
            SelectedButton::Yes => SelectedButton::No,
            SelectedButton::No => SelectedButton::Yes,
        };
    }

    /// Returns `true` when the confirm button is selected.
    pub fn is_yes(self) -> bool {
        matches!(self, SelectedButton::Yes)
    }
}

/// Create a themed button with consistent styling across popups.
pub fn themed_button(text: &str, selected: bool) -> Paragraph<'_> {
    let t = theme();
    let (style, border_color) = if selected {
        (t.button_selected, t.border_selected)
    } else {
        (t.button_default, t.border_default)
    };

    Paragraph::new(text).style(style).centered().block(
        Block::default()
            .border_type(BorderType::Rounded)
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .style(style),
    )
}

/// Render the standard centered Yes / No button pair into `area`.
/// `active` dims the highlight when the buttons aren't the focused zone.
pub fn render_yes_no(area: Rect, buffer: &mut Buffer, yes_selected: bool, active: bool) {
    if area.height == 0 {
        return;
    }
    let [_, yes, _, no, _] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(8),
        Constraint::Length(2),
        Constraint::Length(8),
        Constraint::Fill(1),
    ])
    .areas(area);
    if area.height >= 3 {
        themed_button("Yes", active && yes_selected).render(yes, buffer);
        themed_button("No", active && !yes_selected).render(no, buffer);
    } else {
        // Too short for bordered buttons — the border would swallow the label
        // and leave two blank boxes. Fall back to flat highlighted labels.
        let t = theme();
        let style = |selected: bool| {
            if selected {
                t.button_selected
            } else {
                t.button_default
            }
        };
        Paragraph::new("Yes")
            .style(style(active && yes_selected))
            .centered()
            .render(Rect { height: 1, ..yes }, buffer);
        Paragraph::new("No")
            .style(style(active && !yes_selected))
            .centered()
            .render(Rect { height: 1, ..no }, buffer);
    }
}
