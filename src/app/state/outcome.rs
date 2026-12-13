//! What a worker request produced, and the one place it reaches the screen.

use crate::airflow::model::common::{DagId, DagRun, DagRunId, GanttData, Health};
use crate::app::model::dagruns::popup::trigger::TriggerDagRunPopUp;
use crate::app::model::dagruns::popup::DagRunPopUp;
use crate::app::model::dagruns::DagCodeView;
use crate::app::model::dags::popup::DagPopUp;
use crate::app::model::taskinstances::popup::graph::DagGraphPopup;
use crate::app::navigation::Level;

use super::environment_state::{FetchTicket, Fetched, PatchId};
use super::App;

/// A result of a worker request, for the environment it was sent from.
/// Worker handlers report these to [`App::receive`] and never touch panels.
#[derive(Debug)]
pub enum Outcome {
    /// Rows for the environment cache.
    Fetched(FetchTicket, Fetched),
    /// The Gantt chart of a DAG run's task instances.
    Gantt {
        dag_id: DagId,
        dag_run_id: DagRunId,
        gantt: GanttData,
    },
    /// The server's answer to a patched change.
    Settled { patch: PatchId, accepted: bool },
    /// A DAG's source code, to show on the panel that asked for it.
    DagCode(String),
    /// A DAG's param schema; `None` when the DAG has no params.
    DagParams {
        dag_id: DagId,
        params: Option<serde_json::Value>,
    },
    /// Open the trigger form of a DAG, with its cached param schema.
    TriggerForm { dag_id: DagId },
    /// The task graph of a DAG run, shown over the DAG runs panel.
    DagGraph(DagGraphPopup),
    /// The result of a health check, for the environments panel, with the
    /// failed DAG runs it found.
    Health(Health, Vec<DagRun>),
    /// A request failed; the user sees the messages.
    Failed(Vec<String>),
}

impl App {
    /// Apply what a worker request for `environment` produced. Cached data is
    /// stored whatever the user is looking at; everything else is shown only
    /// while `environment` is on screen, on the panel the user is on.
    pub fn receive(&mut self, environment: &str, outcome: Outcome) {
        match outcome {
            Outcome::Fetched(ticket, fetched) => self.apply_fetched(&ticket, fetched),
            Outcome::Settled { patch, accepted } => self.settle(environment, patch, accepted),
            Outcome::DagParams { dag_id, params } => {
                if let Some(env) = self.environment_state.environments.get_mut(environment) {
                    match params {
                        Some(params) => env.update_dag_params(&dag_id, params),
                        // The DAG no longer has params: drop any stale schema.
                        None => {
                            env.dag_params.remove(&dag_id);
                        }
                    }
                }
            }
            Outcome::Health(health, failed_runs) => {
                if let Some(env) = self.environment_state.environments.get_mut(environment) {
                    env.health = health;
                    env.failed_runs = failed_runs;
                }
                self.sync_panel(Level::Environments);
            }
            outcome if !self.is_showing(environment) => {
                log::debug!(
                    "Not showing a result for {environment}, which is not on screen: {outcome:?}"
                );
            }
            Outcome::Gantt {
                dag_id,
                dag_run_id,
                gantt,
            } => {
                let path = self.navigation.path();
                if path.dag_id() == Some(&dag_id) && path.dag_run_id() == Some(&dag_run_id) {
                    self.task_instances.gantt_data = gantt;
                }
            }
            Outcome::DagCode(code) => {
                let view = Some(DagCodeView::new(&code));
                match self.navigation.level() {
                    Level::Dags => self.dags.dag_code = view,
                    Level::DagRuns => self.dagruns.dag_code = view,
                    _ => {}
                }
            }
            Outcome::TriggerForm { dag_id } => {
                let params = self
                    .environment_state
                    .environments
                    .get(environment)
                    .and_then(|env| env.dag_params.get(&dag_id).cloned());
                let form = TriggerDagRunPopUp::new(dag_id, params.as_deref());
                match self.navigation.level() {
                    Level::Dags => self.dags.popup.show_custom(DagPopUp::Trigger(form)),
                    Level::DagRuns => self.dagruns.popup.show_custom(DagRunPopUp::Trigger(form)),
                    _ => {}
                }
            }
            Outcome::DagGraph(graph) => {
                if self.navigation.level() == Level::DagRuns {
                    self.dagruns.popup.show_custom(DagRunPopUp::Graph(graph));
                }
            }
            Outcome::Failed(errors) => self.show_error(errors),
        }
    }
}
