pub mod clear;
pub mod graph;
pub mod mark;
mod render;

use clear::ClearTaskInstancePopup;
use graph::DagGraphPopup;
use mark::MarkTaskInstancePopup;

use crate::app::events::custom::FlowrsEvent;
use crate::app::model::table_panel::PanelPopup;
use crate::app::model::Model;
use crate::app::navigation::Path;
use crate::app::worker::WorkerMessage;

#[derive(Debug)]
pub enum TaskInstancePopUp {
    Clear(ClearTaskInstancePopup),
    Mark(MarkTaskInstancePopup),
    Graph(DagGraphPopup),
}

impl PanelPopup for TaskInstancePopUp {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        match self {
            TaskInstancePopUp::Clear(p) => p.update(event, ctx),
            TaskInstancePopUp::Mark(p) => p.update(event, ctx),
            TaskInstancePopUp::Graph(p) => p.update(event, ctx),
        }
    }

    fn acts_on_selection(&self) -> bool {
        matches!(
            self,
            TaskInstancePopUp::Clear(_) | TaskInstancePopUp::Mark(_)
        )
    }
}
