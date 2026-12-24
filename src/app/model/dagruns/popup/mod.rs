pub mod trigger;

use trigger::TriggerDagRunPopUp;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;

use crate::airflow::model::common::{DagId, DagRunId, DagRunKey, DagRunState};
use crate::app::events::custom::FlowrsEvent;
use crate::app::model::popup::confirm::ConfirmPopup;
use crate::app::model::table_panel::PanelPopup;
use crate::app::model::taskinstances::popup::graph::DagGraphPopup;
use crate::app::model::Model;
use crate::app::navigation::Path;
use crate::app::worker::{Action, WorkerMessage};

#[derive(Debug)]
pub enum DagRunPopUp {
    /// Clear or mark the selected DAG runs.
    Confirm(ConfirmPopup),
    Trigger(TriggerDagRunPopUp),
    Graph(DagGraphPopup),
}

impl DagRunPopUp {
    /// Ask whether to clear `dag_run_ids`.
    pub fn clear(dag_id: &DagId, dag_run_ids: &[DagRunId]) -> Self {
        let message = match dag_run_ids {
            [_] => "Clear this DAG Run?".to_string(),
            _ => format!("Clear {} DAG Runs?", dag_run_ids.len()),
        };
        let clear = dag_run_ids
            .iter()
            .map(|dag_run_id| {
                let run = DagRunKey::new(dag_id.clone(), dag_run_id.clone());
                Action::ClearDagRun { run }.into()
            })
            .collect();
        Self::Confirm(ConfirmPopup::yes_no(message, clear))
    }

    /// Ask which state to mark `dag_run_ids` as.
    pub fn mark(dag_id: &DagId, dag_run_ids: &[DagRunId]) -> Self {
        let mark_as = |status: DagRunState| {
            dag_run_ids
                .iter()
                .map(|dag_run_id| {
                    Action::MarkDagRun {
                        run: DagRunKey::new(dag_id.clone(), dag_run_id.clone()),
                        status: status.clone(),
                    }
                    .into()
                })
                .collect()
        };
        Self::Confirm(ConfirmPopup::choose(
            "Mark status as",
            vec![
                ("Success", mark_as(DagRunState::Success)),
                ("Failed", mark_as(DagRunState::Failed)),
                ("Queued", mark_as(DagRunState::Queued)),
            ],
        ))
    }
}

impl PanelPopup for DagRunPopUp {
    fn update(
        &mut self,
        event: &FlowrsEvent,
        ctx: &Path,
    ) -> (Option<FlowrsEvent>, Vec<WorkerMessage>) {
        match self {
            DagRunPopUp::Confirm(p) => p.update(event, ctx),
            DagRunPopUp::Trigger(p) => p.update(event, ctx),
            DagRunPopUp::Graph(p) => p.update(event, ctx),
        }
    }

    fn render(&mut self, area: Rect, buf: &mut Buffer) {
        match self {
            DagRunPopUp::Confirm(p) => p.render(area, buf),
            DagRunPopUp::Trigger(p) => p.render(area, buf),
            DagRunPopUp::Graph(p) => p.render(area, buf),
        }
    }

    fn acts_on_selection(&self) -> bool {
        matches!(self, DagRunPopUp::Confirm(_))
    }
}
