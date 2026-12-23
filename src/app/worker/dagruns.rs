use log::debug;

use super::Context;
use crate::airflow::model::common::{DagId, DagRunKey};
use crate::app::model::dagruns::popup::mark::MarkState;
use crate::app::state::environment_state::{Fetched, PatchId};
use crate::app::state::Outcome;

/// Handle updating the list of DAG runs for a specific DAG.
pub async fn handle_update_dag_runs(context: Context, dag_id: DagId) {
    let outcome = match context.client.list_dagruns(&dag_id).await {
        Ok(dag_runs) => Outcome::Fetched(
            context.ticket.clone(),
            Fetched::DagRuns {
                dag_id,
                dag_runs: dag_runs.dag_runs,
            },
        ),
        Err(e) => Outcome::Failed(vec![e.to_string()]),
    };
    context.report(outcome);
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
    status: MarkState,
    patch: PatchId,
) {
    debug!("Marking dag_run: {run}");
    let result = context
        .client
        .mark_dag_run(&run.dag_id, &run.dag_run_id, &status.to_string())
        .await;
    context.report(Outcome::Settled {
        patch,
        accepted: result.is_ok(),
    });
    if let Err(e) = result {
        debug!("Error marking dag_run: {e}");
        context.report(Outcome::Failed(vec![e.to_string()]));
    }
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
