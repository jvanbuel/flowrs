mod commands;
mod render;
mod search;
mod text;

use std::sync::Arc;

use crossterm::event::KeyCode;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::widgets::{ScrollbarState, Widget};

use crate::airflow::model::common::{Log, OpenItem};
use crate::app::events::custom::FlowrsEvent;
use crate::app::navigation::Selection;
use crate::app::worker::{Action, WorkerMessage};

use commands::COMMANDS;
use search::{Search, SearchData};
use text::LogText;

use super::{Model, Panel, Popup};

/// Represents the log viewer's scroll behavior.
///
/// Eliminates the invalid state where `follow_mode = true` but `vertical_scroll`
/// points somewhere other than the bottom.
#[derive(Debug, Default)]
pub enum ScrollMode {
    /// Automatically scroll to bottom when new content arrives (tail mode).
    /// The scroll position is computed from the content length at render time.
    #[default]
    Following,
    /// User is manually scrolling at a fixed position.
    Manual { position: usize },
    /// Scroll so the given source line is at the top of the viewport (used by
    /// search jumps). Since the wrapped position depends on the render width,
    /// this is resolved to a `Manual` position at render time.
    SourceLine { line: usize },
}

impl ScrollMode {
    /// Returns the concrete scroll position, in wrapped rows, given the
    /// largest offset that still fills the viewport.
    fn position(&self, max_scroll: usize) -> usize {
        match self {
            ScrollMode::Following => max_scroll,
            ScrollMode::Manual { position } => (*position).min(max_scroll),
            ScrollMode::SourceLine { line } => *line,
        }
    }

    fn is_following(&self) -> bool {
        matches!(self, ScrollMode::Following)
    }
}

#[derive(Debug, Default)]
pub struct LogModel {
    /// Logs per try, shared with the environment cache.
    all: Arc<[Log]>,
    /// Index in `all` of the try on screen.
    current: usize,
    /// The number of the try the user moved to; `None` shows the latest.
    picked: Option<u32>,
    /// The selected try's log, prepared for display. Kept in step with `all`
    /// and `current` by `refresh_text`.
    text: LogText,
    /// The error or help popup, if one is open.
    pub popup: Popup,
    /// Terminal cursor position for the search bar; set during render while
    /// the search bar is open so `draw_ui` can place the cursor.
    pub search_cursor_position: Option<Position>,
    pub(crate) scroll_mode: ScrollMode,
    pub(crate) vertical_scroll_state: ScrollbarState,
    /// Largest scroll offset (in wrapped rows) that still fills the viewport.
    /// Set during render, since wrapping depends on the render width.
    pub(crate) max_scroll: usize,
    pending_g: bool,
    pub(crate) search: Search,
}

impl LogModel {
    /// Forget view state tied to the previous task instance: show the latest
    /// try and follow the end of the log.
    pub fn reset_view(&mut self) {
        self.picked = None;
        self.update_logs(Arc::clone(&self.all));
        self.scroll_mode = ScrollMode::Following;
    }

    /// Update the logs content, showing the try the user picked, or the latest.
    ///
    /// Finding it here rather than on every read means `current` is a valid
    /// index whenever there are logs, so readers can use it directly. When in
    /// follow mode, the scroll position tracks the bottom at render time.
    pub fn update_logs(&mut self, logs: impl Into<Arc<[Log]>>) {
        let shown = std::mem::replace(&mut self.all, logs.into());
        let previous = self.current;
        // By number: a try that failed to load may arrive later and move the
        // index of the ones after it.
        self.current = self
            .picked
            .and_then(|number| self.all.iter().position(|log| log.try_number == number))
            .unwrap_or(self.all.len().saturating_sub(1));
        // A poll usually brings back the log already on screen.
        let before = shown.get(previous).map(|log| &log.content);
        if before != self.current_log().map(|log| &log.content) {
            self.refresh_text();
        }
    }

    /// Show the try the user picked, and stay on it when others arrive.
    fn select_try(&mut self, index: usize) {
        self.current = index;
        self.picked = self.current_log().map(|log| log.try_number);
        self.refresh_text();
    }

    /// Prepare the selected try's log for display and search it again.
    fn refresh_text(&mut self) {
        self.text = self
            .current_log()
            .map_or_else(LogText::default, |log| LogText::new(&log.content));
        self.refresh_search();
    }

    /// Returns the currently selected log (the task try being viewed), if any.
    /// `None` when no logs are loaded.
    fn current_log(&self) -> Option<&Log> {
        self.all.get(self.current)
    }

    /// Recompute search matches against the current log tab's content.
    fn refresh_search(&mut self) {
        self.search.refresh(self.text.plain());
    }

    /// Apply an edit to the query while the search bar is open, then jump to
    /// the first match (vim `incsearch` behavior).
    fn edit_search(&mut self, edit: impl FnOnce(&mut String)) {
        if let Search::Editing(data) = &mut self.search {
            edit(&mut data.query);
            data.current = 0;
        }
        self.refresh_search();
        self.scroll_to_current_match();
    }

    /// Confirm the typed query: keep highlights and hand navigation to `n`/`N`.
    fn confirm_search(&mut self) {
        self.search = match std::mem::take(&mut self.search) {
            Search::Editing(data) if !data.query.is_empty() => Search::Applied(data),
            _ => Search::Inactive,
        };
    }

    /// Move to the next/previous match, wrapping around.
    fn cycle_match(&mut self, forward: bool) {
        if let Search::Applied(data) = &mut self.search {
            data.cycle(forward);
        }
        self.scroll_to_current_match();
    }

    fn scroll_to_current_match(&mut self) {
        if let Some(m) = self.search.data().and_then(SearchData::current_match) {
            self.scroll_mode = ScrollMode::SourceLine { line: m.line };
        }
    }
}

impl Model for LogModel {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &crate::app::navigation::Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        match event {
            FlowrsEvent::Tick => return (Some(FlowrsEvent::Tick), vec![]),
            FlowrsEvent::Key(key) => {
                // An open popup takes every key
                if !self.popup.is_none() {
                    self.popup.handle_dismiss(key.code);
                    return (None, vec![]);
                }
                // While the search bar is open it captures all key input
                if self.search.is_editing() {
                    match key.code {
                        KeyCode::Enter => self.confirm_search(),
                        KeyCode::Esc => self.search = Search::Inactive,
                        KeyCode::Backspace => self.edit_search(|query| {
                            query.pop();
                        }),
                        KeyCode::Char(c) => self.edit_search(|query| query.push(c)),
                        _ => {}
                    }
                    return (None, vec![]);
                }
                // Clear pending 'g' on any key that is not 'g' to ensure gg requires consecutive presses
                if key.code != KeyCode::Char('g') {
                    self.pending_g = false;
                }
                match key.code {
                    KeyCode::Char('/') => {
                        self.search = Search::Editing(SearchData::default());
                    }
                    KeyCode::Char('?') => self.popup.show_commands(&COMMANDS),
                    KeyCode::Char('n') if matches!(self.search, Search::Applied(_)) => {
                        self.cycle_match(true);
                    }
                    KeyCode::Char('N') if matches!(self.search, Search::Applied(_)) => {
                        self.cycle_match(false);
                    }
                    KeyCode::Esc if matches!(self.search, Search::Applied(_)) => {
                        // Clear search highlights (vim `:noh`)
                        self.search = Search::Inactive;
                    }
                    KeyCode::Char('l') | KeyCode::Right => {
                        if !self.all.is_empty() && self.current < self.all.len() - 1 {
                            self.select_try(self.current + 1);
                        }
                    }
                    KeyCode::Char('h') | KeyCode::Left => {
                        if self.all.is_empty() || self.current == 0 {
                            // Navigate back to previous panel
                            return (Some(FlowrsEvent::Key(*key)), vec![]);
                        }
                        self.select_try(self.current - 1);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        let new_pos = self.scroll_mode.position(self.max_scroll) + 1;
                        if new_pos >= self.max_scroll {
                            self.scroll_mode = ScrollMode::Following;
                        } else {
                            self.scroll_mode = ScrollMode::Manual { position: new_pos };
                        }
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        let current_pos = self.scroll_mode.position(self.max_scroll);
                        self.scroll_mode = ScrollMode::Manual {
                            position: current_pos.saturating_sub(1),
                        };
                    }
                    KeyCode::Char('o') => {
                        if let Some(log) = self.current_log() {
                            if let Some(task_instance) = ctx.task_instance_key() {
                                return (
                                    Some(FlowrsEvent::Key(*key)),
                                    vec![Action::OpenItem(OpenItem::Log {
                                        dag_id: task_instance.run.dag_id.clone(),
                                        dag_run_id: task_instance.run.dag_run_id.clone(),
                                        task_id: task_instance.task_id.clone(),
                                        task_try: log.try_number,
                                    })
                                    .into()],
                                );
                            }
                        }
                    }
                    KeyCode::Char('G') => {
                        self.scroll_mode = ScrollMode::Following;
                    }
                    KeyCode::Char('F') => {
                        // Toggle follow mode
                        if self.scroll_mode.is_following() {
                            self.scroll_mode = ScrollMode::Manual {
                                position: self.max_scroll,
                            };
                        } else {
                            self.scroll_mode = ScrollMode::Following;
                        }
                    }
                    KeyCode::Char('g') => {
                        // gg: go to top of log
                        if self.pending_g {
                            self.scroll_mode = ScrollMode::Manual { position: 0 };
                            self.pending_g = false;
                        } else {
                            self.pending_g = true;
                        }
                    }

                    _ => return (Some(FlowrsEvent::Key(*key)), vec![]), // if no match, return the event
                }
            }
            FlowrsEvent::Mouse | FlowrsEvent::FocusGained | FlowrsEvent::FocusLost => (),
        }

        (None, vec![])
    }
}

impl Panel for LogModel {
    /// There is no level below the logs.
    fn selection(&self) -> Option<Selection> {
        None
    }

    fn show_error(&mut self, errors: Vec<String>) {
        self.popup.show_error(errors);
    }

    fn render(&mut self, area: Rect, buf: &mut Buffer) -> Option<Position> {
        Widget::render(&mut *self, area, buf);
        self.popup.render(area, buf);
        self.search_cursor_position
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyEvent, KeyModifiers};

    use crate::airflow::model::common::{DagRunKey, TaskInstanceKey};
    use crate::app::navigation::Path;

    use super::search::SearchMatch;
    use super::*;

    fn model_with_logs(contents: &[&str]) -> LogModel {
        let mut model = LogModel::default();
        model.update_logs(
            contents
                .iter()
                .zip(1..)
                .map(|(content, try_number)| Log {
                    try_number,
                    content: (*content).to_string(),
                })
                .collect::<Vec<_>>(),
        );
        model
    }

    fn press(model: &mut LogModel, code: KeyCode) -> Option<FlowrsEvent> {
        let event = FlowrsEvent::Key(KeyEvent::new(code, KeyModifiers::NONE));
        model.update(&event, &Path::None).0
    }

    fn type_query(model: &mut LogModel, query: &str) {
        press(model, KeyCode::Char('/'));
        for c in query.chars() {
            press(model, KeyCode::Char(c));
        }
    }

    fn current_match(model: &LogModel) -> Option<SearchMatch> {
        model.search.data().and_then(SearchData::current_match)
    }

    #[test]
    fn typing_highlights_and_jumps_to_first_match() {
        let mut model = model_with_logs(&["one\ntwo error\nthree error"]);
        type_query(&mut model, "error");

        assert!(model.search.is_editing());
        assert_eq!(model.search.data().unwrap().matches.len(), 2);
        // Incremental search jumps to the first match's source line
        assert!(matches!(
            model.scroll_mode,
            ScrollMode::SourceLine { line: 1 }
        ));
    }

    #[test]
    fn enter_applies_search_and_n_cycles_matches() {
        let mut model = model_with_logs(&["error\nok\nerror\nerror"]);
        type_query(&mut model, "error");
        press(&mut model, KeyCode::Enter);
        assert!(matches!(model.search, Search::Applied(_)));

        press(&mut model, KeyCode::Char('n'));
        assert_eq!(current_match(&model).unwrap().line, 2);
        press(&mut model, KeyCode::Char('n'));
        assert_eq!(current_match(&model).unwrap().line, 3);
        // Wraps around to the first match
        press(&mut model, KeyCode::Char('n'));
        assert_eq!(current_match(&model).unwrap().line, 0);
        // N goes backwards, wrapping to the last match
        press(&mut model, KeyCode::Char('N'));
        assert_eq!(current_match(&model).unwrap().line, 3);
    }

    #[test]
    fn esc_cancels_input_and_clears_applied_search() {
        let mut model = model_with_logs(&["error"]);
        type_query(&mut model, "error");
        press(&mut model, KeyCode::Esc);
        assert!(matches!(model.search, Search::Inactive));

        type_query(&mut model, "error");
        press(&mut model, KeyCode::Enter);
        press(&mut model, KeyCode::Esc);
        assert!(matches!(model.search, Search::Inactive));
    }

    #[test]
    fn confirming_an_empty_query_deactivates_search() {
        let mut model = model_with_logs(&["error"]);
        press(&mut model, KeyCode::Char('/'));
        press(&mut model, KeyCode::Enter);
        assert!(matches!(model.search, Search::Inactive));
    }

    #[test]
    fn search_input_consumes_panel_and_global_keys() {
        let mut model = model_with_logs(&["quick brown fox"]);
        press(&mut model, KeyCode::Char('/'));
        // 'q' (global quit) and 'j'/'G' (scroll keys) must go into the query
        for code in ['q', 'u', 'i', 'G', 'j'] {
            assert!(press(&mut model, KeyCode::Char(code)).is_none());
        }
        assert_eq!(model.search.data().unwrap().query, "quiGj");
        // The only scroll movement was the incsearch jump while "q"/"qu"/"qui"
        // still matched; 'G' and 'j' did not act as scroll keys
        assert!(matches!(
            model.scroll_mode,
            ScrollMode::SourceLine { line: 0 }
        ));
    }

    #[test]
    fn backspace_edits_query_and_rematches() {
        let mut model = model_with_logs(&["foo\nfoobar"]);
        type_query(&mut model, "foob");
        assert_eq!(model.search.data().unwrap().matches.len(), 1);
        press(&mut model, KeyCode::Backspace);
        assert_eq!(model.search.data().unwrap().query, "foo");
        assert_eq!(model.search.data().unwrap().matches.len(), 2);
    }

    #[test]
    fn log_refresh_keeps_search_and_recomputes_matches() {
        let mut model = model_with_logs(&["error"]);
        type_query(&mut model, "error");
        press(&mut model, KeyCode::Enter);

        model.update_logs(vec![Log {
            try_number: 1,
            content: "error\nnew line with error".to_string(),
        }]);
        assert_eq!(model.search.data().unwrap().matches.len(), 2);
    }

    #[test]
    fn switching_tabs_recomputes_matches() {
        let mut model = model_with_logs(&["error error", "error"]);
        type_query(&mut model, "error");
        press(&mut model, KeyCode::Enter);
        assert_eq!(model.search.data().unwrap().matches.len(), 1);

        press(&mut model, KeyCode::Char('h'));
        assert_eq!(model.current, 0);
        assert_eq!(model.search.data().unwrap().matches.len(), 2);

        press(&mut model, KeyCode::Char('l'));
        assert_eq!(model.search.data().unwrap().matches.len(), 1);
    }

    #[test]
    fn n_falls_through_when_no_search_is_active() {
        let mut model = model_with_logs(&["error"]);
        assert!(press(&mut model, KeyCode::Char('n')).is_some());
    }

    fn log(try_number: u32, content: &str) -> Log {
        Log {
            try_number,
            content: content.to_string(),
        }
    }

    #[test]
    fn the_latest_try_shows_until_the_user_picks_one() {
        let mut model = LogModel::default();
        model.update_logs(vec![log(2, "second")]);
        model.update_logs(vec![log(1, "first"), log(2, "second")]);
        assert_eq!(model.text.plain(), "second\n");
        model.update_logs(vec![log(1, "first"), log(2, "second"), log(3, "third")]);
        assert_eq!(model.text.plain(), "third\n");

        press(&mut model, KeyCode::Char('h'));
        assert_eq!(model.text.plain(), "second\n");
        model.update_logs(vec![
            log(1, "first"),
            log(2, "second"),
            log(3, "third"),
            log(4, "fourth"),
        ]);
        assert_eq!(model.text.plain(), "second\n");

        model.reset_view();
        assert_eq!(model.text.plain(), "fourth\n");
    }

    #[test]
    fn a_picked_try_stays_when_an_earlier_one_arrives_late() {
        let mut model = LogModel::default();
        model.update_logs(vec![log(2, "second"), log(3, "third")]);
        press(&mut model, KeyCode::Char('h'));
        model.scroll_mode = ScrollMode::Manual { position: 4 };

        model.update_logs(vec![log(1, "first"), log(2, "second"), log(3, "third")]);

        assert_eq!(model.text.plain(), "second\n");
        assert_eq!(model.current, 1);
        assert!(matches!(
            model.scroll_mode,
            ScrollMode::Manual { position: 4 }
        ));
    }

    #[test]
    fn a_picked_latest_try_stays_when_a_newer_one_arrives() {
        let mut model = model_with_logs(&["first", "second"]);
        press(&mut model, KeyCode::Char('h'));
        press(&mut model, KeyCode::Char('l'));

        model.update_logs(vec![log(1, "first"), log(2, "second"), log(3, "third")]);

        assert_eq!(model.text.plain(), "second\n");
    }

    #[test]
    fn a_try_keeps_its_number_when_an_earlier_one_is_missing() {
        let mut model = LogModel::default();
        model.update_logs(vec![log(2, "second")]);
        let area = ratatui::layout::Rect::new(0, 0, 40, 12);
        let mut buf = ratatui::buffer::Buffer::empty(area);
        ratatui::widgets::Widget::render(&mut model, area, &mut buf);
        let shown: String = buf
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        assert!(shown.contains("Try 2"), "{shown}");

        let ctx = Path::TaskInstance {
            environment: "env".to_string(),
            task_instance: TaskInstanceKey::new(DagRunKey::new("dag", "run"), "task", -1),
            try_number: 2,
        };
        let open = FlowrsEvent::Key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::empty()));
        let (_, messages) = model.update(&open, &ctx);
        assert!(matches!(
            messages.as_slice(),
            [WorkerMessage::Action(Action::OpenItem(OpenItem::Log {
                task_try: 2,
                ..
            }))]
        ));
    }

    /// Regression test: pressing `o` to open the Airflow UI while the log list
    /// is empty must not panic. Previously `self.current % self.all.len()`
    /// computed a remainder with a zero divisor when `all` was empty.
    #[test]
    fn open_ui_with_empty_logs_does_not_panic() {
        let mut model = LogModel::default();
        assert!(model.all.is_empty());

        let ctx = Path::TaskInstance {
            environment: "env".to_string(),
            task_instance: TaskInstanceKey::new(DagRunKey::new("dag", "run"), "task", -1),
            try_number: 1,
        };

        let event = FlowrsEvent::Key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::empty()));

        // Must not panic and must not emit an OpenItem message for empty logs.
        let (_, messages) = model.update(&event, &ctx);
        assert!(messages.is_empty());
    }

    #[test]
    fn update_logs_clamps_selection_to_the_last_try() {
        // A stale `current` is pulled back to the last try, not wrapped: after a
        // shrink you want the newest try, not an arbitrary one modular arithmetic
        // happens to land on.
        let mut model = LogModel {
            current: 4,
            ..Default::default()
        };
        model.update_logs(vec![log(1, "a"), log(2, "b"), log(3, "c")]);

        assert_eq!(model.current, 2); // clamped to last; wrapping would give 1
        assert!(model.current_log().is_some());
    }

    #[test]
    fn text_follows_the_selected_try() {
        let mut model = model_with_logs(&["first", "second"]);
        assert_eq!(model.text.plain(), "second\n");

        // Same content for this try: nothing to do, and still in step
        model.update_logs(vec![log(1, "first"), log(2, "second")]);
        assert_eq!(model.text.plain(), "second\n");
        model.update_logs(vec![log(1, "first"), log(2, "second, longer")]);
        assert_eq!(model.text.plain(), "second, longer\n");

        press(&mut model, KeyCode::Char('h'));
        assert_eq!(model.text.plain(), "first\n");
        model.update_logs(vec![]);
        assert_eq!(model.text.plain(), "");
    }

    /// The panel as the user sees it, popups included.
    fn screen(model: &mut LogModel) -> String {
        screen_of_width(model, 80)
    }

    fn screen_of_width(model: &mut LogModel, width: u16) -> String {
        let area = Rect::new(0, 0, width, 24);
        let mut buf = Buffer::empty(area);
        Panel::render(model, area, &mut buf);
        buf.content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect()
    }

    #[test]
    fn an_error_shows_when_there_are_no_logs() {
        let mut model = LogModel::default();
        model.show_error(vec!["fetching logs failed".to_string()]);

        let shown = screen(&mut model);
        assert!(shown.contains("fetching logs failed"), "{shown}");
    }

    #[test]
    fn question_mark_opens_and_closes_the_help() {
        let mut model = model_with_logs(&["first", "second"]);
        assert!(press(&mut model, KeyCode::Char('?')).is_none());
        let shown = screen(&mut model);
        assert!(shown.contains("Previous or next try"), "{shown}");
        // The keys of the tables do not apply here
        assert!(!shown.contains("Filter the rows"), "{shown}");

        // An open popup takes the keys, so the try stays the same
        press(&mut model, KeyCode::Char('h'));
        assert_eq!(model.current, 1);
        press(&mut model, KeyCode::Char('?'));
        assert!(model.popup.is_none());
    }

    #[test]
    fn the_help_hint_shows_in_a_narrow_window_and_without_logs() {
        let mut empty = LogModel::default();
        let mut following = model_with_logs(&["log"]);
        let mut scrolled = model_with_logs(&["log"]);
        scrolled.scroll_mode = ScrollMode::Manual { position: 0 };

        for model in [&mut empty, &mut following, &mut scrolled] {
            let shown = screen_of_width(model, 40);
            assert!(shown.contains("?: help"), "{shown}");
        }
    }

    #[test]
    fn question_mark_can_be_searched_for() {
        let mut model = model_with_logs(&["why?"]);
        type_query(&mut model, "?");

        assert!(model.popup.is_none());
        assert_eq!(model.search.data().unwrap().matches.len(), 1);
    }

    #[test]
    fn update_logs_with_empty_list_resets_selection() {
        let mut model = LogModel {
            current: 3,
            ..Default::default()
        };
        model.update_logs(vec![]);

        assert_eq!(model.current, 0);
        assert!(model.current_log().is_none());
    }
}
