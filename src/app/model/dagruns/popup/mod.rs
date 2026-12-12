pub mod clear;
pub mod mark;
pub mod trigger;

use clear::ClearDagRunPopup;
use mark::MarkDagRunPopup;
use trigger::TriggerDagRunPopUp;

use crate::app::events::custom::FlowrsEvent;
use crate::app::model::table_panel::PanelPopup;
use crate::app::model::taskinstances::popup::graph::DagGraphPopup;
use crate::app::model::Model;
use crate::app::navigation::Path;
use crate::app::worker::WorkerMessage;

#[derive(Debug)]
pub enum DagRunPopUp {
    Clear(ClearDagRunPopup),
    Mark(MarkDagRunPopup),
    Trigger(TriggerDagRunPopUp),
    Graph(DagGraphPopup),
}

impl PanelPopup for DagRunPopUp {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        match self {
            DagRunPopUp::Clear(p) => p.update(event, ctx),
            DagRunPopUp::Mark(p) => p.update(event, ctx),
            DagRunPopUp::Trigger(p) => p.update(event, ctx),
            DagRunPopUp::Graph(p) => p.update(event, ctx),
        }
    }

    fn acts_on_selection(&self) -> bool {
        matches!(self, DagRunPopUp::Clear(_) | DagRunPopUp::Mark(_))
    }
}
