use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;

use crate::app::events::custom::FlowrsEvent;
use crate::app::model::dagruns::popup::trigger::TriggerDagRunPopUp;
use crate::app::model::table_panel::PanelPopup;
use crate::app::model::Model;
use crate::app::navigation::Path;
use crate::app::worker::WorkerMessage;

#[derive(Debug)]
pub enum DagPopUp {
    Trigger(TriggerDagRunPopUp),
}

impl PanelPopup for DagPopUp {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        match self {
            DagPopUp::Trigger(p) => p.update(event, ctx),
        }
    }

    fn render(&mut self, area: Rect, buf: &mut Buffer) {
        match self {
            DagPopUp::Trigger(p) => p.render(area, buf),
        }
    }
}
