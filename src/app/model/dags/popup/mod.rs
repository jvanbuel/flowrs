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
}
