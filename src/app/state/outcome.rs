//! What a worker request produced, and the one place it reaches the screen.

use crate::airflow::model::common::{DagId, DagRunKey, DagRunList, GanttData, TaskInstance};
use crate::app::model::dagruns::popup::trigger::TriggerDagRunPopUp;
use crate::app::model::dagruns::popup::DagRunPopUp;
use crate::app::model::dagruns::DagCodeView;
use crate::app::model::dags::popup::DagPopUp;
use crate::app::model::taskinstances::popup::graph::DagGraphPopup;
use crate::app::model::Panel;
use crate::app::navigation::{Level, Selection};
use crate::app::worker::Refresh;

use super::environment_state::{FetchTicket, Fetched};
use super::pending::PatchId;
use super::App;

/// A result of a worker request, for the environment it was sent from.
/// Worker handlers report these to [`App::receive`] and never touch panels.
#[derive(Debug)]
pub enum Outcome {
    /// Rows for the environment cache.
    Fetched(FetchTicket, Fetched),
    /// The task instances of a DAG run and their Gantt chart: one result, so
    /// both change in the same frame.
    TaskInstances {
        ticket: FetchTicket,
        run: DagRunKey,
        task_instances: Vec<TaskInstance>,
        gantt: GanttData,
    },
    /// The runs that failed lately, for the environments panel; `None` if the
    /// request failed.
    FailedRuns(FetchTicket, Option<DagRunList>),
    /// The server's answer to a patched change: an error if it was rejected.
    Settled {
        patch: PatchId,
        error: Option<String>,
    },
    /// The server accepted a new run of a DAG.
    Triggered { dag_id: DagId },
    /// A DAG's source code, to show on the panel that asked for it.
    DagCode { dag_id: DagId, code: String },
    /// A DAG's param schema; `None` when the DAG has no params.
    DagParams {
        dag_id: DagId,
        params: Option<serde_json::Value>,
    },
    /// Open the trigger form of a DAG, with its cached param schema.
    TriggerForm { dag_id: DagId },
    /// The task graph of a DAG run, shown over the DAG runs panel.
    DagGraph {
        run: DagRunKey,
        graph: DagGraphPopup,
    },
    /// A request failed; the user sees the messages.
    Failed(Vec<String>),
    /// The browser did not open the environment, which need not be the active
    /// one; shown only while the user is still on the environments panel.
    EnvironmentNotOpened(String),
}

impl App {
    /// Apply what a worker request for `environment` produced. Cached data is
    /// stored whatever the user is looking at; everything else is shown only
    /// while `environment` is on screen, on the panel the user is on. A failure
    /// to open an environment belongs to the environments panel instead. Returns
    /// the refresh the result calls for, if any.
    pub fn receive(&mut self, environment: &str, outcome: Outcome) -> Option<Refresh> {
        match outcome {
            Outcome::Fetched(ticket, fetched) => self.apply_fetched(&ticket, fetched),
            Outcome::TaskInstances {
                ticket,
                run,
                task_instances,
                gantt,
            } => {
                if self.is_showing(environment)
                    && self.navigation.path().dag_run_key() == Some(&run)
                {
                    self.task_instances.gantt_data = gantt;
                }
                let fetched = Fetched::TaskInstances {
                    run,
                    task_instances,
                };
                self.apply_fetched(&ticket, fetched);
            }
            Outcome::FailedRuns(ticket, mut runs) => {
                if self
                    .environment_state
                    .take_failed_runs(&ticket, runs.as_mut())
                {
                    let failed_runs = &mut self.configs.failed_runs;
                    failed_runs.insert(environment.to_string(), runs);
                }
            }
            // The run was triggered whatever is on screen, so its list is
            // refreshed for the environment it was triggered in.
            Outcome::Triggered { dag_id } => return Some(Refresh::DagRuns { dag_id }),
            Outcome::Settled { patch, error } => {
                self.settle(environment, patch, error.is_none());
                let on_environments = self.navigation.level() == Level::Environments;
                if let Some(error) = error {
                    if on_environments {
                        self.show_error(vec![format!("{environment}: {error}")]);
                    } else if self.is_showing(environment) {
                        self.show_error(vec![error]);
                    } else {
                        log::error!("{environment} rejected a change: {error}");
                    }
                }
                // Bring back a run whose mark was rejected, and list the next
                // ones: once, after the last of the marks.
                if on_environments && !self.environment_state.has_unsettled(environment) {
                    return Some(Refresh::FailedRuns);
                }
            }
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
            Outcome::EnvironmentNotOpened(error) => {
                if self.navigation.level() == Level::Environments {
                    self.show_error(vec![error]);
                } else {
                    log::error!("Could not open {environment}: {error}");
                }
            }
            outcome if !self.is_showing(environment) => {
                log::debug!(
                    "Not showing a result for {environment}, which is not on screen: {outcome:?}"
                );
            }
            Outcome::DagCode { dag_id, code } => {
                if !self.is_for_dag_on_screen(&dag_id) {
                    return None;
                }
                let view = Some(DagCodeView::new(&code));
                match self.navigation.level() {
                    Level::Dags => self.dags.dag_code = view,
                    Level::DagRuns => self.dagruns.dag_code = view,
                    _ => {}
                }
            }
            Outcome::TriggerForm { dag_id } => {
                if !self.is_for_dag_on_screen(&dag_id) {
                    return None;
                }
                let params = self
                    .environment_state
                    .environments
                    .get(environment)
                    .and_then(|env| env.dag_params.get(&dag_id).cloned());
                let form = TriggerDagRunPopUp::new(dag_id, params.as_deref());
                let shown = match self.navigation.level() {
                    Level::Dags => self.dags.popup.show_custom_if_free(DagPopUp::Trigger(form)),
                    Level::DagRuns => self
                        .dagruns
                        .popup
                        .show_custom_if_free(DagRunPopUp::Trigger(form)),
                    _ => true,
                };
                if !shown {
                    log::debug!("Not opening the trigger form over a popup the user opened");
                }
            }
            Outcome::DagGraph { run, graph } => {
                // The graph opens over the run under the cursor, so it is
                // shown only while that is still the run it was requested for.
                if self.navigation.level() == Level::DagRuns
                    && self.is_for_dag_on_screen(&run.dag_id)
                    && self.dagruns.selection() == Some(Selection::DagRun(run.dag_run_id))
                    && !self
                        .dagruns
                        .popup
                        .show_custom_if_free(DagRunPopUp::Graph(graph))
                {
                    log::debug!("Not opening the graph over a popup the user opened");
                }
            }
            Outcome::Failed(errors) => self.show_error(errors),
        }
        None
    }

    /// Whether a result requested for `dag_id` belongs on the panel on
    /// screen. The DAG list shows results for the row the user asked from;
    /// the levels below it belong to the selected DAG, so a result for any
    /// other DAG, requested before the user moved on, is not shown.
    fn is_for_dag_on_screen(&self, dag_id: &DagId) -> bool {
        let belongs = self.navigation.level() == Level::Dags
            || self.navigation.path().dag_id() == Some(dag_id);
        if !belongs {
            log::debug!("Not showing a result for {dag_id}, which is not the DAG on screen");
        }
        belongs
    }
}
