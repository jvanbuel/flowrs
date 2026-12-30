use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Paragraph, Row, StatefulWidget, Table, Widget, Wrap,
};

use crate::app::model::filter::Filterable;
use crate::app::model::popup::commands_help::PanelCommands;
use crate::ui::common::create_headers;
use crate::ui::theme::theme;

use super::FilterableTable;

impl<T: Filterable> FilterableTable<T> {
    /// Renders the filter widget if active and returns the content area.
    ///
    /// This handles the common pattern of splitting the area for filter input.
    pub fn render_with_filter(&mut self, area: Rect, buf: &mut Buffer) -> Rect {
        if self.filter.is_active() {
            let rects = Layout::default()
                .constraints([Constraint::Fill(90), Constraint::Max(3)])
                .split(area);
            self.filter.render_widget(rects[1], buf);
            rects[0]
        } else {
            area
        }
    }

    /// Draw the rows in view, with the panel's border, status line and the
    /// hints for its main keys.
    ///
    /// `columns` holds the header and width of each column, and `cells` gives
    /// the cells of one row.
    pub fn render_rows<const N: usize>(
        &mut self,
        area: Rect,
        buf: &mut Buffer,
        commands: &PanelCommands,
        columns: [(&str, Constraint); N],
        cells: impl Fn(&T) -> [Line<'static>; N],
    ) {
        let t = theme();
        let mut block = Block::default()
            .border_type(BorderType::Rounded)
            .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
            .border_style(t.border_style)
            .title_style(t.default_style);
        let status = self.status_title().unwrap_or_default();
        // The corners and one column between the two titles
        let width = usize::from(area.width).saturating_sub(status.width() + 3);
        let hints = commands.hints(width);
        for title in [status, hints.right_aligned()] {
            if title.width() > 0 {
                block = block.title_bottom(title);
            }
        }

        let inner = block.inner(area);
        block.render(area, buf);
        let table_area = Rect {
            height: inner.height.saturating_sub(self.space_below),
            ..inner
        };
        self.render_table(table_area, buf, columns, cells);

        if self.is_empty() {
            // Below the header and a blank line, inside the borders
            let message_area = Rect {
                x: area.x + 1,
                y: area.y + 2,
                width: area.width.saturating_sub(2),
                height: area.height.saturating_sub(3),
            };
            Paragraph::new(self.empty_message())
                .style(Style::default().fg(t.text_muted))
                .centered()
                .wrap(Wrap { trim: true })
                .render(message_area, buf);
        }
    }

    /// Draw only the header and the rows, for a table inside another panel's
    /// border. See [`Self::render_rows`] for `columns` and `cells`.
    pub fn render_table<const N: usize>(
        &mut self,
        area: Rect,
        buf: &mut Buffer,
        columns: [(&str, Constraint); N],
        cells: impl Fn(&T) -> [Line<'static>; N],
    ) {
        let t = theme();
        let header =
            Row::new(create_headers(columns.map(|(name, _)| name))).style(t.table_header_style);
        let rows: Vec<Row> = self
            .items()
            .enumerate()
            .map(|(idx, item)| Row::new(cells(item)).style(self.row_style(idx)))
            .collect();
        let table = Table::new(rows, columns.map(|(_, width)| width))
            .header(header)
            .column_spacing(self.column_spacing)
            .row_highlight_style(if self.focused {
                t.selected_row_style
            } else {
                Style::default().add_modifier(Modifier::BOLD)
            });
        StatefulWidget::render(table, area, buf, self.state_mut());
    }

    /// Why the table shows no rows.
    fn empty_message(&self) -> String {
        if !self.loaded {
            return "Loading...".to_string();
        }
        if let Some(note) = &self.empty_note {
            return note.clone();
        }
        match self.filter.filter_display() {
            Some(filter) if !self.all.is_empty() => format!("No {} match {filter}", T::PLURAL),
            _ => T::NONE_EXIST.to_string(),
        }
    }

    /// Returns the style for a row based on its index and visual selection state.
    ///
    /// Uses `MARKED_STYLE` for visually selected rows, alternating `DEFAULT_STYLE`/`ALT_ROW_STYLE` otherwise.
    fn row_style(&self, idx: usize) -> Style {
        let t = theme();
        if self
            .visual_selection()
            .as_ref()
            .is_some_and(|r| r.contains(&idx))
        {
            t.marked_style
        } else if idx.is_multiple_of(2) {
            t.default_style
        } else {
            t.alt_row_style
        }
    }

    /// Returns the bottom title line for table blocks: visual mode, the filter
    /// and the note on the rows, whichever there are.
    pub fn status_title(&self) -> Option<Line<'static>> {
        let accent = Style::default()
            .fg(theme().accent)
            .add_modifier(Modifier::BOLD);
        let mut spans = Vec::new();
        if self.visual_anchor.is_some() {
            spans.extend([
                Span::raw(" -- VISUAL ("),
                Span::styled(self.visual_selection_count().to_string(), accent),
                Span::raw(" selected) -- "),
            ]);
        }
        let filter = self
            .filter
            .filter_display()
            .map(|filter| Span::styled(format!("Filter: {filter} "), accent));
        let note = self.note.as_ref().map(|note| Span::raw(format!("{note} ")));
        for part in [filter, note].into_iter().flatten() {
            spans.push(Span::raw(if spans.is_empty() { " " } else { "| " }));
            spans.push(part);
        }
        (!spans.is_empty()).then(|| Line::from(spans))
    }
}
