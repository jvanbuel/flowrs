pub mod commands_help;
pub mod confirm;
pub mod error;
pub mod warning;

use crossterm::event::KeyCode;
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Flex, Layout, Rect},
    style::Style,
    widgets::{Block, BorderType, Borders, Paragraph, Widget, Wrap},
};

use crate::ui::theme::theme;

use self::{commands_help::PanelCommands, error::ErrorPopup};
use super::table_panel::PanelPopup;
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
    Commands(&'static PanelCommands),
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
    pub fn show_commands(&mut self, commands: &'static PanelCommands) {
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

impl<T: PanelPopup> Widget for &mut Popup<T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        match self {
            Popup::Error(e) => e.render(area, buf),
            Popup::Commands(c) => c.render(area, buf),
            Popup::Custom(p) => p.render(area, buf),
            Popup::None => {}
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

/// Center a `width` × `height` rect within `area` (clamped to fit).
pub fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    let x = area.x + (area.width - width) / 2;
    let y = area.y + (area.height - height) / 2;
    Rect::new(x, y, width, height)
}

/// `message`, without its middle if it wraps to more than `rows` rows of
/// `width` columns. The end stays because it names the environment.
pub fn shorten_middle(message: &str, width: u16, rows: u16) -> String {
    let fits = |text: &str| {
        let text = Paragraph::new(text).wrap(Wrap { trim: true });
        text.line_count(width) <= usize::from(rows)
    };
    if fits(message) {
        return message.to_string();
    }
    let chars: Vec<char> = message.chars().collect();
    // Fewer fit when a row ends before a long word.
    let most = chars.len().min(usize::from(width) * usize::from(rows));
    (1..most)
        .rev()
        .map(|kept| {
            // Two thirds for the end, so the environment fits on a single row.
            let start = kept / 3;
            let end = chars.len() - (kept - start);
            let (start, end) = (&chars[..start], &chars[end..]);
            start.iter().chain(&['…']).chain(end).collect()
        })
        .find(|text: &String| fits(text))
        .unwrap_or_default()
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

/// Columns between two buttons.
const BUTTON_SPACING: u16 = 2;

/// The width of a button: its label, a space on each side, and the borders.
fn button_width(label: &str) -> u16 {
    u16::try_from(label.len() + 4).unwrap_or(u16::MAX).max(8)
}

/// The width of a row of buttons as drawn by [`render_buttons`].
fn button_row_width(labels: &[&str]) -> u16 {
    labels
        .iter()
        .map(|label| button_width(label) + BUTTON_SPACING)
        .sum::<u16>()
        .saturating_sub(BUTTON_SPACING)
}

/// Render a centered row of buttons into `area`, with `selected` highlighted.
pub fn render_buttons(area: Rect, buffer: &mut Buffer, labels: &[&str], selected: Option<usize>) {
    if area.height == 0 {
        return;
    }
    let buttons = Layout::horizontal(labels.iter().map(|label| button_width(label)))
        .flex(Flex::Center)
        .spacing(BUTTON_SPACING)
        .split(area);
    for (i, (label, &button)) in labels.iter().zip(buttons.iter()).enumerate() {
        let selected = selected == Some(i);
        if area.height >= 3 {
            themed_button(label, selected).render(button, buffer);
        } else {
            // Too short for bordered buttons: the border would swallow the
            // label and leave blank boxes. Fall back to flat labels.
            let t = theme();
            let style = if selected {
                t.button_selected
            } else {
                t.button_default
            };
            let row = Rect {
                height: 1,
                ..button
            };
            Paragraph::new(*label)
                .style(style)
                .centered()
                .render(row, buffer);
        }
    }
}
