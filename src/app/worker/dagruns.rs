use log::debug;

use super::Context;
use crate::airflow::model::common::{DagId, DagRunKey, DagRunState};
use crate::app::state::environment_state::{Fetched, RunQuery, RunWindow};
use crate::app::state::pending::PatchId;
use crate::app::state::{App, Outcome};

/// Handle updating the list of DAG runs for a specific DAG.
pub async fn handle_update_dag_runs(context: Context, dag_id: DagId, window: RunWindow) {
    let RunWindow { state, limit } = window;
    let result = context
        .client
        .list_dagruns(&dag_id, state.as_ref(), limit)
        .await;
    let outcome = match result {
        Ok(dag_runs) => Outcome::Fetched(
            context.ticket.clone(),
            Fetched::DagRuns {
                dag_id,
                query: RunQuery {
                    state,
                    total: dag_runs.total,
                },
                dag_runs: dag_runs.dag_runs,
            },
        ),
        Err(e) => Outcome::Failed(vec![e.to_string()]),
    };
    context.report(outcome);
}

/// Handle listing the runs that failed lately. A failure shows in the row of
/// its environment, not as a popup: there can be several at once.
pub async fn handle_list_failed_runs(context: Context) {
    let runs = context.client.list_failed_runs().await;
    if let Err(e) = &runs {
        let environment = context.ticket.environment();
        log::error!("Could not list the failed runs of {environment}: {e:#}");
    }
    let runs = runs.map_err(|e| App::short_reason(&e));
    context.report(Outcome::FailedRuns(context.ticket.clone(), runs));
}

/// Handle clearing a DAG run (resets all task instances).
pub async fn handle_clear_dag_run(context: Context, run: DagRunKey) {
    debug!("Clearing dag_run: {run}");
    let result = context
        .client
        .clear_dagrun(&run.dag_id, &run.dag_run_id)
        .await;
    if let Err(e) = result {
        debug!("Error clearing dag_run: {e}");
        context.report(Outcome::Failed(vec![e.to_string()]));
    }
}

/// Handle marking a DAG run with a new state (success/failed). `patch` is the
/// change as it already shows, undone if the server rejects it.
pub async fn handle_mark_dag_run(
    context: Context,
    run: DagRunKey,
    status: DagRunState,
    patch: PatchId,
) {
    debug!("Marking dag_run: {run}");
    let result = context
        .client
        .mark_dag_run(&run.dag_id, &run.dag_run_id, &status.to_string())
        .await;
    context.settle(patch, result);
}

/// Handle triggering a new DAG run.
pub async fn handle_trigger_dag_run(
    context: Context,
    dag_id: DagId,
    conf: Option<serde_json::Value>,
) {
    debug!("Triggering dag_run: {dag_id}");
    match context.client.trigger_dag_run(&dag_id, None, conf).await {
        Ok(()) => context.report(Outcome::Triggered { dag_id }),
        Err(e) => {
            debug!("Error triggering dag_run: {e}");
            context.report(Outcome::Failed(vec![e.to_string()]));
        }
    }
}
