//! Generic filterable table widget for use across Dags, `DagRuns`, and `TaskInstances`.
//!
//! This module provides a reusable `FilterableTable<T>` that encapsulates:
//! - All items from the API
//! - Filtered items with table state for UI rendering
//! - Filter state machine with autocomplete support
//! - Visual mode selection
//! - Common navigation operations

mod render;

use std::cmp::Reverse;
use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::widgets::TableState;

use super::filter::{filter_items, FilterKind, FilterStateMachine, Filterable};
use super::{KeyResult, StatefulTable};

/// A generic filterable, selectable table shared by the Dags, `DagRuns`, and
/// `TaskInstances` panels.
///
/// It shares the canonical `all` items with the environment cache, which
/// keeps them sorted, and derives a filtered *view* of indices into them, so
/// items are never cloned. Callers interact through the item-oriented API
/// (`items`, `current`, ...) and never see the index representation.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate fact about the table"
)]
pub struct FilterableTable<T> {
    /// Canonical items, in display order unless `longest_first` is set; shared
    /// with the environment cache.
    all: Arc<[T]>,
    /// Indices into `all` that pass the filter, with the table selection state.
    view: StatefulTable<usize>,
    /// Set while the view shows the longest items first: how long an item took.
    longest_first: Option<fn(&T) -> Option<Duration>>,
    /// Filter state machine with autocomplete.
    filter: FilterStateMachine,
    /// Anchor position for visual selection; `Some` means visual mode is active.
    visual_anchor: Option<usize>,
    /// Put the cursor on the first row once the view has rows; set when the
    /// table's content is about to belong to a different selection.
    select_first_row: bool,
    /// The key of the row to put the cursor on instead of the first, as soon as
    /// it is in view, unless the user moves the cursor before that.
    start_on: Option<String>,
    /// Whether the items are known; until then, an empty table is loading.
    loaded: bool,
    /// Blank cells between two columns.
    column_spacing: u16,
    /// Whether the cursor is in this table, and not in another list on the panel.
    focused: bool,
    /// Lines between the rows and the bottom border that the panel draws in.
    space_below: u16,
    /// Shown in the status line, such as how many rows are not loaded.
    note: Option<String>,
    /// Shown when no row is in view, instead of the usual reason.
    empty_note: Option<String>,
    /// Whether the server has rows after the last one.
    more: MoreRows,
    /// The last key was a lone `g`, so another `g` jumps to the top.
    pending_g: bool,
}

/// The rows after the last one in the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoreRows {
    /// There are none.
    None,
    /// The server has more.
    OnServer,
    /// The server has more, and the last key moved the cursor near them.
    Wanted,
}

/// How close to the last row the cursor gets before more rows are loaded.
const NEAR_END: usize = 10;

impl<T: Filterable> Default for FilterableTable<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Filterable> FilterableTable<T> {
    /// Creates a new empty filterable table
    pub fn new() -> Self {
        Self {
            all: Arc::default(),
            view: StatefulTable::new(Vec::new()),
            longest_first: None,
            filter: FilterStateMachine::new(T::primary_field()),
            visual_anchor: None,
            select_first_row: false,
            start_on: None,
            loaded: false,
            column_spacing: 1,
            focused: true,
            space_below: 0,
            note: None,
            empty_note: None,
            more: MoreRows::None,
            pending_g: false,
        }
    }

    // ── Data ────────────────────────────────────────────────

    /// Replace all items and recompute the filtered view. The cursor stays
    /// on the row it was on, wherever that row now is; if that row is gone,
    /// it keeps its position, clamped to the last row. A visual selection
    /// follows its rows the same way, and ends if it would cover other rows
    /// than before.
    pub fn set_items(&mut self, items: impl Into<Arc<[T]>>) {
        self.refresh_view(|table| {
            table.all = items.into();
            table.loaded = true;
            table.update_suggestions();
        });
    }

    /// Show the items a fetch returned, or none while there is no result yet.
    pub fn set_fetched_items(&mut self, items: Option<Arc<[T]>>) {
        match items {
            Some(items) => self.set_items(items),
            None => self.clear(),
        }
    }

    /// Apply a change to the items or the filter and recompute the view,
    /// keeping the cursor and a visual selection on their rows as described
    /// at [`Self::set_items`].
    fn refresh_view(&mut self, change: impl FnOnce(&mut Self)) {
        let current_key = self.current().map(Filterable::row_key);
        let had_to_go = self.start_on.is_some();
        let selected_before = self.visual_row_keys();
        let anchor_key = self
            .visual_anchor
            .and_then(|anchor| self.item_at(anchor))
            .map(Filterable::row_key);
        change(self);
        self.apply_filter();
        // Unless the cursor has just gone to the row it had to go to.
        let arrived = had_to_go && self.start_on.is_none();
        let current_key = current_key.filter(|_| !arrived);
        let followed =
            current_key.and_then(|key| self.items().position(|item| item.row_key() == key));
        if self.visual_anchor.is_some() {
            let anchor =
                anchor_key.and_then(|key| self.items().position(|item| item.row_key() == key));
            self.visual_anchor = anchor.filter(|_| followed.is_some());
        }
        let clamped = self
            .view
            .state
            .selected()
            .map(|position| position.min(self.len().saturating_sub(1)));
        if let Some(position) = followed.or(clamped) {
            self.view
                .state
                .select((!self.is_empty()).then_some(position));
        }
        // Rows can move in or out between the two ends, for example when a
        // running task overtakes another while sorted by duration. A clear or
        // mark would then hit rows the user did not pick, so the selection ends.
        if self.visual_row_keys() != selected_before {
            self.visual_anchor = None;
        }
    }

    /// The keys of the rows in the visual selection, in no particular order.
    fn visual_row_keys(&self) -> HashSet<String> {
        self.visual_selection()
            .into_iter()
            .flatten()
            .filter_map(|position| self.item_at(position))
            .map(Filterable::row_key)
            .collect()
    }

    /// Show the items that took longest first, by `duration`, or go back to
    /// the order of the items. Items without a duration go last.
    pub fn toggle_longest_first(&mut self, duration: fn(&T) -> Option<Duration>) {
        self.refresh_view(|table| {
            table.longest_first = match table.longest_first {
                Some(_) => None,
                None => Some(duration),
            };
        });
    }

    /// Whether the longest items are shown first.
    pub fn is_longest_first(&self) -> bool {
        self.longest_first.is_some()
    }

    /// Suggest the values present in the items when the user types a filter.
    fn update_suggestions(&mut self) {
        for field in T::filterable_fields() {
            let values = self
                .all
                .iter()
                .flat_map(|item| item.get_field_values(field.name));
            if field.is_primary {
                // In row order, so the first suggestion is the topmost match.
                self.filter.set_primary_values(field.name, values.collect());
            } else if field.kind == FilterKind::FreeText {
                self.filter.set_field_values(field.name, distinct(values));
            }
        }
    }

    /// Remove all items, along with the selection and any visual-mode anchor
    /// that pointed into them, until the items to show are known. The filter
    /// text is kept.
    pub fn clear(&mut self) {
        self.all = Arc::default();
        self.update_suggestions();
        self.loaded = false;
        self.view = StatefulTable::new(Vec::new());
        self.visual_anchor = None;
    }

    /// Set what the status line says about the rows, and what an empty table
    /// says instead of the usual reason.
    pub fn set_notes(&mut self, note: Option<String>, empty: Option<String>) {
        self.note = note;
        self.empty_note = empty;
    }

    /// Set how many blank cells there are between two columns.
    pub fn set_column_spacing(&mut self, spacing: u16) {
        self.column_spacing = spacing;
    }

    /// Set whether the cursor is in this table, which highlights its row.
    /// Otherwise that row is only bold.
    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    /// Set how many lines to leave free between the rows and the bottom border,
    /// for something else the panel draws there.
    pub fn set_space_below(&mut self, lines: u16) {
        self.space_below = lines;
    }

    /// Set whether the server has more rows after the last one.
    pub fn set_has_more(&mut self, has_more: bool) {
        self.more = if has_more {
            MoreRows::OnServer
        } else {
            MoreRows::None
        };
    }

    /// Whether the last key moved the cursor near the end of the rows while
    /// the server has more, forgetting it.
    pub fn take_wants_more(&mut self) -> bool {
        let wanted = self.more == MoreRows::Wanted;
        if wanted {
            self.more = MoreRows::OnServer;
        }
        wanted
    }

    /// Ask for more rows if the server has them and the cursor is near the end.
    fn want_more_near_end(&mut self) {
        let below = self
            .view
            .state
            .selected()
            .map_or(0, |row| self.len().saturating_sub(row));
        if self.more == MoreRows::OnServer && below <= NEAR_END {
            self.more = MoreRows::Wanted;
        }
    }

    /// Read-only access to the canonical items.
    pub fn all(&self) -> &[T] {
        &self.all
    }

    /// Recompute the filtered view from the current filter conditions and sort.
    pub fn apply_filter(&mut self) {
        let conditions = self.filter.active_conditions();
        self.view.items = filter_items(&self.all, &conditions);
        if let Some(duration) = self.longest_first {
            let all = &self.all;
            // Cached, since the duration of a running item changes while sorting.
            self.view
                .items
                .sort_by_cached_key(|&i| Reverse(all.get(i).and_then(duration)));
        }
        if self.select_first_row && !self.view.items.is_empty() {
            self.view.state.select(Some(0));
            self.select_first_row = false;
        }
        let start = self.start_on.as_ref();
        let row = start.and_then(|key| self.items().position(|item| item.row_key() == *key));
        if row.is_some() {
            self.view.state.select(row);
            self.start_on = None;
        }
    }

    /// Forget the cursor and visual selection; the cursor goes to the first
    /// row as soon as the table has rows.
    pub fn reset_cursor(&mut self) {
        self.view.state.select(None);
        self.visual_anchor = None;
        self.select_first_row = true;
        self.start_on = None;
    }

    /// Put the cursor on the first row, or on the one given to
    /// [`Self::reset_cursor_to`], as soon as the table has rows.
    pub fn select_first_when_loaded(&mut self) {
        self.select_first_row = true;
    }

    /// Like [`Self::reset_cursor`], but the cursor goes to the row with `key`
    /// if the table has it.
    pub fn reset_cursor_to(&mut self, key: String) {
        self.reset_cursor();
        self.start_on = Some(key);
    }

    // ── The filtered view ───────────────────────────────────

    /// Iterate the filtered items in display order.
    pub fn items(&self) -> impl Iterator<Item = &T> {
        self.view.items.iter().filter_map(|&i| self.all.get(i))
    }

    /// Number of items in the filtered view.
    pub fn len(&self) -> usize {
        self.view.items.len()
    }

    /// Whether the filtered view is empty.
    pub fn is_empty(&self) -> bool {
        self.view.items.is_empty()
    }

    /// Resolve a position in the filtered view to its item.
    pub fn item_at(&self, pos: usize) -> Option<&T> {
        self.all.get(*self.view.items.get(pos)?)
    }

    /// The currently selected item, if any.
    pub fn current(&self) -> Option<&T> {
        self.item_at(self.view.state.selected()?)
    }

    /// The selected position within the filtered view.
    #[cfg(test)]
    pub fn selected_position(&self) -> Option<usize> {
        self.view.state.selected()
    }

    /// The table state ratatui needs to draw the table; it holds the cursor.
    pub fn state_mut(&mut self) -> &mut TableState {
        &mut self.view.state
    }

    // ── Filter ──────────────────────────────────────────────

    /// Read-only access to the filter state (active flag, cursor, display).
    pub fn filter(&self) -> &FilterStateMachine {
        &self.filter
    }

    /// Handles a key event for the filter.
    /// This handles both:
    /// - `/` key when filter is inactive (activates filter)
    /// - All filter input keys when filter is active
    pub fn handle_filter_key(&mut self, key_event: &KeyEvent) -> KeyResult {
        if self.filter.update(key_event, &T::filterable_fields()) {
            self.refresh_view(|_| {});
            // Keep a row selected, so the next key has something to act on. If
            // nothing matches, this happens as soon as something does.
            if self.view.state.selected().is_none() {
                self.select_first_row = true;
                self.apply_filter();
            }
            KeyResult::Consumed
        } else {
            KeyResult::Ignored
        }
    }

    // ── Selection / visual mode ─────────────────────────────

    /// Returns the inclusive range of selected positions, if in visual mode
    pub fn visual_selection(&self) -> Option<RangeInclusive<usize>> {
        let anchor = self.visual_anchor?;
        let cursor = self.view.state.selected()?;
        Some(anchor.min(cursor)..=anchor.max(cursor))
    }

    /// Exit visual selection mode.
    pub fn clear_visual_mode(&mut self) {
        self.visual_anchor = None;
    }

    /// Returns count of selected items (for bottom border display)
    pub fn visual_selection_count(&self) -> usize {
        self.visual_selection()
            .map_or(0, |r| r.end() - r.start() + 1)
    }

    /// Returns selected item IDs based on a provided key extractor
    /// In visual mode, returns all selected items; otherwise just the current item
    pub fn selected_ids<F, R>(&self, key_fn: F) -> Vec<R>
    where
        F: Fn(&T) -> R,
    {
        match self.visual_selection() {
            Some(range) => range
                .filter_map(|pos| self.item_at(pos))
                .map(&key_fn)
                .collect(),
            None => self
                .current()
                .map(|item| vec![key_fn(item)])
                .unwrap_or_default(),
        }
    }

    /// Whether the previous key was a lone `g`, forgetting it. Every key
    /// takes this first, so only consecutive presses make `gg`.
    pub fn take_pending_g(&mut self) -> bool {
        std::mem::take(&mut self.pending_g)
    }

    /// Handle cursor keys: `j`/`k`, `G`, and `gg` when `after_g` (from
    /// [`Self::take_pending_g`]) says the previous key was `g`.
    pub fn handle_navigation(&mut self, key_code: KeyCode, after_g: bool) -> KeyResult {
        self.start_on = None;
        match key_code {
            KeyCode::Down | KeyCode::Char('j') => {
                let on_last_row = self.view.state.selected() == self.len().checked_sub(1);
                // Wrap to the top only from the very last row, not while the
                // rows below it are still to be loaded.
                if !(self.more != MoreRows::None && on_last_row) {
                    self.view.next();
                }
                self.want_more_near_end();
                KeyResult::Consumed
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.view.previous();
                KeyResult::Consumed
            }
            KeyCode::Char('G') => {
                if !self.view.items.is_empty() {
                    self.view.state.select(Some(self.view.items.len() - 1));
                }
                self.want_more_near_end();
                KeyResult::Consumed
            }
            KeyCode::Char('g') => {
                if after_g {
                    self.view.state.select_first();
                } else {
                    self.pending_g = true;
                }
                KeyResult::Consumed
            }
            _ => KeyResult::Ignored,
        }
    }

    /// Handle visual mode keys (V to enter, Esc to exit)
    pub fn handle_visual_mode_key(&mut self, key_code: KeyCode) -> KeyResult {
        match key_code {
            KeyCode::Char('V') => {
                if let Some(cursor) = self.view.state.selected() {
                    self.visual_anchor = Some(cursor);
                }
                KeyResult::Consumed
            }
            KeyCode::Esc => {
                if self.visual_anchor.is_some() {
                    self.visual_anchor = None;
                    KeyResult::Consumed
                } else {
                    KeyResult::PassThrough
                }
            }
            _ => KeyResult::Ignored,
        }
    }
}

/// Collect autocomplete candidates: sorted, de-duplicated, blanks dropped.
fn distinct(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut values: Vec<String> = values.filter(|v| !v.is_empty()).collect();
    values.sort_unstable();
    values.dedup();
    values
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;
    use ratatui::layout::{Constraint, Rect};

    use super::*;
    use crate::app::model::filter::FilterableField;

    #[derive(Clone, Default, Debug)]
    struct TestItem {
        id: String,
        status: String,
    }

    impl Filterable for TestItem {
        const PLURAL: &'static str = "items";
        const NONE_EXIST: &'static str = "No items yet";

        fn filterable_fields() -> Vec<FilterableField> {
            vec![
                FilterableField::primary("id"),
                FilterableField::enumerated("status", vec!["running", "success", "failed"]),
            ]
        }

        fn get_field_value(&self, field_name: &str) -> Option<String> {
            match field_name {
                "id" => Some(self.id.clone()),
                "status" => Some(self.status.clone()),
                _ => None,
            }
        }
    }

    #[test]
    fn test_new_table_is_empty() {
        let table: FilterableTable<TestItem> = FilterableTable::new();
        assert_eq!(table.view.items.len(), 0);
        assert_eq!(table.view.items.len(), 0);
        assert!(table.current().is_none());
    }

    #[test]
    fn clear_drops_the_selection_and_visual_anchor() {
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(vec![
            TestItem {
                id: "1".to_string(),
                status: "running".to_string(),
            },
            TestItem {
                id: "2".to_string(),
                status: "success".to_string(),
            },
        ]);
        table.view.next();
        table.view.next();
        table.visual_anchor = Some(0);
        assert_eq!(table.selected_position(), Some(1));

        table.clear();

        assert_eq!(table.len(), 0);
        assert!(table.current().is_none());
        assert_eq!(table.selected_position(), None);
        assert!(table.visual_anchor.is_none());
    }

    #[test]
    fn test_set_items() {
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        let items = vec![
            TestItem {
                id: "item_1".to_string(),
                status: "running".to_string(),
            },
            TestItem {
                id: "item_2".to_string(),
                status: "success".to_string(),
            },
        ];
        table.set_items(items);
        assert_eq!(table.view.items.len(), 2);
        assert_ne!(table.view.items.len(), 0);
    }

    #[test]
    fn test_navigation() {
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(vec![
            TestItem {
                id: "1".to_string(),
                status: "running".to_string(),
            },
            TestItem {
                id: "2".to_string(),
                status: "success".to_string(),
            },
            TestItem {
                id: "3".to_string(),
                status: "failed".to_string(),
            },
        ]);

        // Start with no selection
        assert!(table.current().is_none());

        // Move next, should select first
        table.view.next();
        assert_eq!(table.current().map(|i| i.id.as_str()), Some("1"));

        // Move next
        table.view.next();
        assert_eq!(table.current().map(|i| i.id.as_str()), Some("2"));

        // Select last
        table.view.state.select(Some(table.view.items.len() - 1));
        assert_eq!(table.current().map(|i| i.id.as_str()), Some("3"));

        // Select first
        table.view.state.select_first();
        assert_eq!(table.current().map(|i| i.id.as_str()), Some("1"));
    }

    #[test]
    fn test_visual_mode() {
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(vec![
            TestItem {
                id: "1".to_string(),
                status: "running".to_string(),
            },
            TestItem {
                id: "2".to_string(),
                status: "success".to_string(),
            },
            TestItem {
                id: "3".to_string(),
                status: "failed".to_string(),
            },
        ]);

        // Select first item
        table.view.next();
        assert!(table.visual_selection().is_none());

        // Enter visual mode
        table.visual_anchor = table.view.state.selected();
        assert!(table.visual_anchor.is_some());
        assert_eq!(table.visual_anchor, Some(0));
        assert_eq!(table.visual_selection_count(), 1);

        // Move down to expand selection
        table.view.next();
        table.view.next();
        assert_eq!(table.visual_selection_count(), 3);

        // Get selected IDs
        let ids = table.selected_ids(|item| item.id.clone());
        assert_eq!(ids, vec!["1", "2", "3"]);

        // Exit visual mode
        table.visual_anchor = None;
        assert!(table.visual_anchor.is_none());
        assert!(table.visual_selection().is_none());
    }

    #[test]
    fn test_selected_ids_normal_mode() {
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(vec![
            TestItem {
                id: "1".to_string(),
                status: "running".to_string(),
            },
            TestItem {
                id: "2".to_string(),
                status: "success".to_string(),
            },
        ]);

        // No selection
        assert_eq!(table.selected_ids(|item| item.id.clone()).len(), 0);

        // Select first item
        table.view.next();
        let ids = table.selected_ids(|item| item.id.clone());
        assert_eq!(ids, vec!["1"]);
    }

    #[test]
    fn test_handle_navigation() {
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(vec![
            TestItem {
                id: "1".to_string(),
                status: "running".to_string(),
            },
            TestItem {
                id: "2".to_string(),
                status: "success".to_string(),
            },
        ]);

        // j key
        assert!(matches!(
            table.handle_navigation(KeyCode::Char('j'), false),
            KeyResult::Consumed
        ));
        assert_eq!(table.current().map(|i| i.id.as_str()), Some("1"));

        // k key
        table.handle_navigation(KeyCode::Char('j'), false);
        assert!(matches!(
            table.handle_navigation(KeyCode::Char('k'), false),
            KeyResult::Consumed
        ));
        assert_eq!(table.current().map(|i| i.id.as_str()), Some("1"));

        // G key (go to last)
        assert!(matches!(
            table.handle_navigation(KeyCode::Char('G'), false),
            KeyResult::Consumed
        ));
        assert_eq!(table.current().map(|i| i.id.as_str()), Some("2"));

        // gg (go to first) - first g
        table.handle_navigation(KeyCode::Char('g'), false);
        assert_eq!(table.current().map(|i| i.id.as_str()), Some("2"));

        // gg - second g
        let after_g = table.take_pending_g();
        assert!(after_g);
        table.handle_navigation(KeyCode::Char('g'), after_g);
        assert!(!table.take_pending_g());
        assert_eq!(table.current().map(|i| i.id.as_str()), Some("1"));

        // Unknown key
        assert!(matches!(
            table.handle_navigation(KeyCode::Char('x'), false),
            KeyResult::Ignored
        ));
    }

    #[test]
    fn test_handle_visual_mode_key() {
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(vec![
            TestItem {
                id: "1".to_string(),
                status: "running".to_string(),
            },
            TestItem {
                id: "2".to_string(),
                status: "success".to_string(),
            },
        ]);

        // Select first item
        table.view.next();
        assert!(table.visual_anchor.is_none());

        // V key enters visual mode
        assert!(matches!(
            table.handle_visual_mode_key(KeyCode::Char('V')),
            KeyResult::Consumed
        ));
        assert!(table.visual_anchor.is_some());

        // Esc key exits visual mode when in visual mode
        assert!(matches!(
            table.handle_visual_mode_key(KeyCode::Esc),
            KeyResult::Consumed
        ));
        assert!(table.visual_anchor.is_none());

        // Esc key returns PassThrough when not in visual mode
        assert!(matches!(
            table.handle_visual_mode_key(KeyCode::Esc),
            KeyResult::PassThrough
        ));
        assert!(table.visual_anchor.is_none());

        // Unknown key returns Ignored
        assert!(matches!(
            table.handle_visual_mode_key(KeyCode::Char('x')),
            KeyResult::Ignored
        ));
    }

    #[test]
    fn a_cleared_table_suggests_nothing_from_its_old_rows() {
        let mut table = FilterableTable::new();
        table.set_items(vec![item("alpha")]);
        table.set_fetched_items(None);

        for code in [KeyCode::Char('/'), KeyCode::Tab, KeyCode::Enter] {
            table.handle_filter_key(&KeyEvent::new(code, KeyModifiers::NONE));
        }

        assert_eq!(table.filter().filter_display(), None);
    }

    #[test]
    fn an_empty_table_says_why() {
        let shown = |table: &mut FilterableTable<TestItem>| {
            let area = Rect::new(0, 0, 40, 6);
            let mut buf = ratatui::buffer::Buffer::empty(area);
            let columns = [("Id", Constraint::Fill(1))];
            let commands = &crate::app::model::dags::commands::COMMANDS;
            table.render_rows(area, &mut buf, commands, columns, |item| {
                [item.id.clone().into()]
            });
            let row: String = (1..39).map(|x| buf[(x, 2)].symbol()).collect();
            row.trim().to_string()
        };
        let mut table = FilterableTable::new();
        assert_eq!(shown(&mut table), "Loading...");

        table.set_fetched_items(Some(Arc::default()));
        assert_eq!(shown(&mut table), "No items yet");

        table.set_items(vec![item("a")]);
        for code in [KeyCode::Char('/'), KeyCode::Char('z'), KeyCode::Enter] {
            table.handle_filter_key(&KeyEvent::new(code, KeyModifiers::NONE));
        }
        assert_eq!(shown(&mut table), "No items match id:z");

        table.set_fetched_items(None);
        assert_eq!(shown(&mut table), "Loading...");
    }

    fn item(id: &str) -> TestItem {
        TestItem {
            id: id.to_string(),
            status: "running".to_string(),
        }
    }

    fn current_id(table: &FilterableTable<TestItem>) -> Option<String> {
        table.current().map(|item| item.id.clone())
    }

    #[test]
    fn the_cursor_stays_on_its_row_when_a_row_is_added_above() {
        let mut table = FilterableTable::new();
        table.set_items(vec![item("b"), item("c")]);
        table.state_mut().select(Some(1));

        table.set_items(vec![item("a"), item("b"), item("c")]);

        assert_eq!(current_id(&table).as_deref(), Some("c"));
    }

    #[test]
    fn the_cursor_moves_to_the_last_row_when_its_row_at_the_end_disappears() {
        let mut table = FilterableTable::new();
        table.set_items(vec![item("a"), item("b"), item("c")]);
        table.state_mut().select(Some(2));

        table.set_items(vec![item("a"), item("b")]);

        assert_eq!(current_id(&table).as_deref(), Some("b"));
    }

    #[test]
    fn the_cursor_tells_mapped_task_instances_apart() {
        use crate::airflow::model::common::TaskInstance;
        let mapped = |map_index| TaskInstance {
            task_id: "process".into(),
            map_index,
            ..Default::default()
        };
        let mut table = FilterableTable::new();
        table.set_items(vec![mapped(0), mapped(1)]);
        table.state_mut().select(Some(1));

        table.set_items(vec![mapped(2), mapped(0), mapped(1)]);

        assert_eq!(table.current().map(|ti| ti.map_index), Some(1));
    }

    fn rows(ids: &[&str]) -> Vec<TestItem> {
        ids.iter()
            .map(|id| TestItem {
                id: (*id).to_string(),
                status: "running".to_string(),
            })
            .collect()
    }

    fn selected(table: &FilterableTable<TestItem>) -> Vec<String> {
        let mut ids = table.selected_ids(|item| item.id.clone());
        ids.sort();
        ids
    }

    #[test]
    fn a_visual_selection_keeps_its_rows_when_they_reorder() {
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(rows(&["c", "b", "a"]));
        table.view.state.select(Some(0));
        table.handle_visual_mode_key(KeyCode::Char('V'));
        table.view.state.select(Some(2));

        table.set_items(rows(&["a", "b", "c"]));

        assert_eq!(selected(&table), ["a", "b", "c"]);
    }

    /// Reads the duration in seconds from the status.
    fn seconds(item: &TestItem) -> Option<Duration> {
        item.status.parse().ok().map(Duration::from_secs)
    }

    fn timed(items: &[(&str, &str)]) -> Vec<TestItem> {
        items
            .iter()
            .map(|(id, status)| TestItem {
                id: (*id).to_string(),
                status: (*status).to_string(),
            })
            .collect()
    }

    fn ids(table: &FilterableTable<TestItem>) -> Vec<&str> {
        table.items().map(|item| item.id.as_str()).collect()
    }

    #[test]
    fn longest_first_puts_items_without_a_duration_last_and_keeps_ties_in_order() {
        let mut table = FilterableTable::new();
        table.set_items(timed(&[("a", ""), ("b", "5"), ("c", "90"), ("d", "5")]));
        table.state_mut().select(Some(1));

        table.toggle_longest_first(seconds);
        assert_eq!(ids(&table), ["c", "b", "d", "a"]);
        assert_eq!(current_id(&table).as_deref(), Some("b"));

        table.set_items(timed(&[("a", "7"), ("b", "5"), ("c", "90"), ("d", "6")]));
        assert_eq!(ids(&table), ["c", "a", "d", "b"], "after a refresh");
        assert_eq!(current_id(&table).as_deref(), Some("b"));

        table.toggle_longest_first(seconds);
        assert_eq!(ids(&table), ["a", "b", "c", "d"]);
    }

    #[test]
    fn a_visual_selection_ends_when_another_row_moves_into_it() {
        let mut table = FilterableTable::new();
        table.set_items(timed(&[("a", "30"), ("b", "20"), ("c", "10")]));
        table.toggle_longest_first(seconds);
        table.state_mut().select(Some(0));
        table.handle_visual_mode_key(KeyCode::Char('V'));
        table.state_mut().select(Some(1));
        assert_eq!(selected(&table), ["a", "b"]);

        table.set_items(timed(&[("a", "30"), ("b", "20"), ("c", "25")]));

        assert_eq!(table.visual_selection(), None);
        assert_eq!(selected(&table), ["b"]);
    }

    #[test]
    fn a_visual_selection_whose_anchor_row_is_gone_is_dropped() {
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(rows(&["c", "b", "a"]));
        table.view.state.select(Some(0));
        table.handle_visual_mode_key(KeyCode::Char('V'));
        table.view.state.select(Some(2));

        table.set_items(rows(&["b", "a"]));

        assert_eq!(table.visual_selection(), None);
        assert_eq!(selected(&table), ["a"]);
    }

    #[test]
    fn typing_a_filter_suggests_the_values_present_in_the_items() {
        use crate::airflow::model::common::Dag;
        use crossterm::event::KeyModifiers;

        let dag = |id: &str, owners: &[&str]| Dag {
            dag_id: id.into(),
            owners: owners.iter().map(|owner| (*owner).to_string()).collect(),
            ..Dag::default()
        };
        let suggested = |typed: &str| {
            let mut table = FilterableTable::new();
            table.set_items(vec![dag("b", &["zoe, jr", "amy"]), dag("a", &["amy", ""])]);
            for c in typed.chars() {
                table.handle_filter_key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
            }
            table
                .filter()
                .state
                .autocomplete()
                .unwrap()
                .candidates
                .clone()
        };

        assert_eq!(suggested("/"), ["b", "a"], "names, in row order");
        assert_eq!(
            suggested("/:owners "),
            ["amy", "zoe, jr"],
            "each owner once"
        );
    }

    #[test]
    fn filtering_out_a_visual_selection_ends_it() {
        use crossterm::event::KeyModifiers;

        let item = |id: &str| TestItem {
            id: id.to_string(),
            status: String::new(),
        };
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(["a", "b", "c"].map(item).to_vec());
        table.handle_navigation(KeyCode::Char('G'), false);
        table.handle_visual_mode_key(KeyCode::Char('V'));
        for code in [KeyCode::Char('/'), KeyCode::Char('x'), KeyCode::Backspace] {
            table.handle_filter_key(&KeyEvent::new(code, KeyModifiers::NONE));
        }

        assert_eq!(table.visual_selection(), None);
        assert_eq!(table.selected_ids(|item| item.id.clone()).len(), 1);
    }

    #[test]
    fn a_row_that_starts_matching_after_a_refresh_is_selected() {
        use crossterm::event::KeyModifiers;

        let item = |id: &str| TestItem {
            id: id.to_string(),
            status: String::new(),
        };
        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(vec![item("a")]);
        for code in [KeyCode::Char('/'), KeyCode::Char('b'), KeyCode::Enter] {
            table.handle_filter_key(&KeyEvent::new(code, KeyModifiers::NONE));
        }
        assert!(table.current().is_none());

        table.set_items(vec![item("a"), item("b")]);

        assert_eq!(table.current().map(|item| item.id.as_str()), Some("b"));
    }

    #[test]
    fn filtering_keeps_a_row_selected() {
        use crossterm::event::KeyModifiers;

        let mut table: FilterableTable<TestItem> = FilterableTable::new();
        table.set_items(
            ["a", "b", "bb"]
                .map(|id| TestItem {
                    id: id.to_string(),
                    status: String::new(),
                })
                .to_vec(),
        );
        let mut press = |code| {
            table.handle_filter_key(&KeyEvent::new(code, KeyModifiers::NONE));
            table.current().map(|item| item.id.clone())
        };

        press(KeyCode::Char('/'));
        assert_eq!(press(KeyCode::Char('b')).as_deref(), Some("b"));
        assert_eq!(press(KeyCode::Char('x')), None, "nothing matches");
        assert_eq!(press(KeyCode::Backspace).as_deref(), Some("b"));
    }

    #[test]
    fn distinct_sorts_dedups_and_drops_blanks() {
        let got = distinct(
            ["bob", "alice", "bob", "", "alice"]
                .into_iter()
                .map(str::to_string),
        );
        assert_eq!(got, vec!["alice", "bob"]);
    }
}
