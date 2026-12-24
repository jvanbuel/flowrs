use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::{Clear, Paragraph, Scrollbar, ScrollbarOrientation, StatefulWidget, Widget};

use crate::app::model::popup::popup_area;
use crate::ui::common::popup_block;
use crate::ui::theme::theme;

use super::DagCodeView;

impl DagCodeView {
    pub fn render(&mut self, area: Rect, buf: &mut Buffer) {
        let area = popup_area(area, 60, 90);
        let t = theme();

        let popup = popup_block().title(" DAG Code ").title_style(t.title_style);

        #[expect(
            clippy::cast_possible_truncation,
            reason = "value is bounded by terminal/layout dimensions and stays well within the target integer range"
        )]
        let code_text = Paragraph::new(self.lines.clone())
            .block(popup)
            .style(t.default_style)
            .scroll((self.vertical_scroll as u16, 0));

        Clear.render(area, buf);
        code_text.render(area, buf);

        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(Some("↑"))
            .end_symbol(Some("↓"));

        scrollbar.render(area, buf, &mut self.vertical_scroll_state);
    }
}
