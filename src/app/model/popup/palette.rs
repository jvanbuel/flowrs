//! The command palette: a one-line input over a list of places to go.
//!
//! The palette only picks a [`Target`]; the app moves there through
//! `Navigation`.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, List, ListItem, ListState, Paragraph, StatefulWidget, Widget},
};
use unicode_width::UnicodeWidthStr;

use super::popup_area;
use crate::airflow::model::common::DagId;
use crate::app::model::filter::FilterCondition;
use crate::app::navigation::Level;
use crate::ui::common::titled_popup_block;
use crate::ui::theme::theme;

/// Somewhere the palette can take the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Show a level the path already reaches.
    Level(Level),
    /// Switch to an environment and show its DAGs.
    Environment(String),
    /// Show the runs of a DAG in the active environment.
    Dag(DagId),
}

impl Target {
    /// What kind of target this is, shown beside its label.
    const fn kind(&self) -> &'static str {
        match self {
            Target::Level(_) => "level",
            Target::Environment(_) => "environment",
            Target::Dag(_) => "dag",
        }
    }

    /// The name the user types to find this target.
    fn label(&self) -> &str {
        match self {
            Target::Level(Level::Environments) => "environments",
            Target::Level(Level::Dags) => "dags",
            Target::Level(Level::DagRuns) => "dagruns",
            Target::Level(Level::TaskInstances) => "taskinstances",
            Target::Level(Level::Logs) => "logs",
            Target::Environment(name) => name,
            Target::Dag(dag_id) => dag_id,
        }
    }
}

/// What a key did to the palette.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// The palette stays open.
    Stay,
    /// The user closed the palette without picking anything.
    Close,
    /// The user picked a target; the palette closes.
    Run(Target),
}

#[derive(Debug)]
pub struct Palette {
    query: String,
    /// Everything on offer.
    targets: Vec<Target>,
    /// Position of the cursor among the targets that match the query.
    selected: usize,
}

impl Palette {
    pub const fn new(targets: Vec<Target>) -> Self {
        Self {
            query: String::new(),
            targets,
            selected: 0,
        }
    }

    /// Replace what is on offer. The query is kept, and the cursor stays on
    /// its target if that still matches, else on its position.
    pub fn set_targets(&mut self, targets: Vec<Target>) {
        let current = self.matches().get(self.selected).copied().cloned();
        self.targets = targets;
        let matches = self.matches();
        self.selected = current
            .and_then(|current| matches.iter().position(|target| **target == current))
            .unwrap_or_else(|| self.selected.min(matches.len().saturating_sub(1)));
    }

    /// The targets whose label contains the query, ignoring case.
    pub fn matches(&self) -> Vec<&Target> {
        let condition = FilterCondition::primary(self.query.trim());
        self.targets
            .iter()
            .filter(|target| condition.matches(target.label()))
            .collect()
    }

    pub fn update(&mut self, key: &KeyEvent) -> Action {
        match key.code {
            KeyCode::Esc => return Action::Close,
            KeyCode::Enter => {
                return self
                    .matches()
                    .get(self.selected)
                    .map_or(Action::Stay, |target| Action::Run((*target).clone()));
            }
            KeyCode::Down => self.move_cursor(true),
            KeyCode::Up => self.move_cursor(false),
            KeyCode::Backspace => {
                self.query.pop();
                self.selected = 0;
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.query.push(c);
                self.selected = 0;
            }
            _ => {}
        }
        Action::Stay
    }

    /// Move the cursor one match down or up, wrapping at the ends.
    fn move_cursor(&mut self, down: bool) {
        let count = self.matches().len();
        if count == 0 {
            return;
        }
        let step = if down { 1 } else { count - 1 };
        self.selected = (self.selected + step) % count;
    }

    /// Draw the palette over `area` and return where the text cursor goes.
    pub fn render(&self, area: Rect, buf: &mut Buffer) -> Position {
        let t = theme();
        let area = popup_area(area, 60, 60);
        let block = titled_popup_block("Go to - <Enter> to open, <Esc> to close", t.purple);
        let inner = block.inner(area);
        Clear.render(area, buf);
        block.render(area, buf);

        let [input, list] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
        Paragraph::new(Line::from(vec![
            Span::styled(
                ":",
                Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled(self.query.as_str(), Style::default().fg(t.text_primary)),
        ]))
        .render(input, buf);

        let matches = self.matches();
        let rows = matches.iter().map(|target| {
            ListItem::new(Line::from(vec![
                // Padded to the longest kind, "environment", plus a gap.
                Span::styled(
                    format!("{:<13}", target.kind()),
                    Style::default().fg(t.text_muted),
                ),
                Span::styled(target.label(), Style::default().fg(t.text_primary)),
            ]))
        });
        let mut state =
            ListState::default().with_selected((!matches.is_empty()).then_some(self.selected));
        StatefulWidget::render(
            List::new(rows).highlight_style(t.selected_row_style),
            list,
            buf,
            &mut state,
        );

        // One column for the `:` prompt, then the query; kept inside the input line.
        let typed = u16::try_from(self.query.width()).unwrap_or(u16::MAX);
        let x = input
            .x
            .saturating_add(1)
            .saturating_add(typed)
            .min(input.right().saturating_sub(1));
        Position::new(x, input.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(palette: &mut Palette, code: KeyCode) -> Action {
        palette.update(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn type_text(palette: &mut Palette, text: &str) {
        for c in text.chars() {
            assert_eq!(press(palette, KeyCode::Char(c)), Action::Stay);
        }
    }

    fn palette() -> Palette {
        Palette::new(vec![
            Target::Level(Level::Environments),
            Target::Level(Level::Dags),
            Target::Environment("prod".into()),
            Target::Dag("load_orders".into()),
            Target::Dag("Load_Products".into()),
        ])
    }

    fn labels(palette: &Palette) -> Vec<&str> {
        palette.matches().into_iter().map(Target::label).collect()
    }

    #[test]
    fn typing_narrows_the_targets_ignoring_case() {
        let mut palette = palette();
        assert_eq!(labels(&palette).len(), 5);

        type_text(&mut palette, "LOAD");
        assert_eq!(labels(&palette), ["load_orders", "Load_Products"]);

        type_text(&mut palette, "_p");
        assert_eq!(labels(&palette), ["Load_Products"]);

        press(&mut palette, KeyCode::Backspace);
        press(&mut palette, KeyCode::Backspace);
        assert_eq!(labels(&palette), ["load_orders", "Load_Products"]);
    }

    #[test]
    fn enter_runs_the_target_under_the_cursor() {
        let mut palette = palette();
        type_text(&mut palette, "load");
        press(&mut palette, KeyCode::Down);

        assert_eq!(
            press(&mut palette, KeyCode::Enter),
            Action::Run(Target::Dag("Load_Products".into()))
        );
    }

    #[test]
    fn the_cursor_wraps_and_returns_to_the_top_when_the_query_changes() {
        let mut palette = palette();
        press(&mut palette, KeyCode::Up);
        assert_eq!(palette.selected, 4);
        press(&mut palette, KeyCode::Down);
        assert_eq!(palette.selected, 0);

        press(&mut palette, KeyCode::Down);
        type_text(&mut palette, "d");
        assert_eq!(palette.selected, 0);
    }

    #[test]
    fn new_targets_keep_the_query_and_the_cursor_on_its_target() {
        let mut palette = palette();
        type_text(&mut palette, "load");
        press(&mut palette, KeyCode::Down);

        palette.set_targets(vec![
            Target::Dag("load_customers".into()),
            Target::Dag("load_orders".into()),
            Target::Dag("Load_Products".into()),
            Target::Dag("unrelated".into()),
        ]);

        assert_eq!(
            labels(&palette),
            ["load_customers", "load_orders", "Load_Products"]
        );
        assert_eq!(palette.selected, 2);

        // Its target is gone: the cursor stays inside the list.
        palette.set_targets(vec![Target::Dag("load_orders".into())]);
        assert_eq!(palette.selected, 0);
    }

    #[test]
    fn enter_without_a_match_keeps_the_palette_open_and_esc_closes_it() {
        let mut palette = palette();
        type_text(&mut palette, "pools");

        assert_eq!(press(&mut palette, KeyCode::Enter), Action::Stay);
        assert_eq!(press(&mut palette, KeyCode::Esc), Action::Close);
    }

    #[test]
    fn a_control_chord_is_not_typed() {
        let mut palette = palette();
        palette.update(&KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(palette.query, "");
    }

    #[test]
    fn rendering_fits_any_area() {
        let mut palette = palette();
        type_text(&mut palette, "a long query that does not fit");
        for (width, height) in [(0, 0), (1, 1), (4, 3), (80, 24)] {
            let area = Rect::new(0, 0, width, height);
            let mut buf = Buffer::empty(area);
            let cursor = palette.render(area, &mut buf);
            assert!(cursor.x <= width && cursor.y <= height);
        }
    }
}
