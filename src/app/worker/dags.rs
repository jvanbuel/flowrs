use log::warn;

use super::Context;
use crate::airflow::model::common::{Dag, DagId, DagStatsResponse};
use crate::app::state::environment_state::{Fetched, PatchId};
use crate::app::state::Outcome;

/// Handle updating DAGs and their statistics from the Airflow server.
/// On cold start (empty cache), fetches DAGs first then stats sequentially so
/// stats use fresh IDs. On warm cache, fetches both concurrently using cached
/// DAG IDs; new DAGs pick up stats on the next refresh.
pub async fn handle_update_dags_and_stats(context: Context, cached_dag_ids: Vec<DagId>) {
    if cached_dag_ids.is_empty() {
        // Cold start: show DAGs as soon as they arrive, then fetch stats with
        // their fresh IDs
        let dag_ids: Vec<DagId> = match context.client.list_dags().await {
            Ok(dag_list) => {
                let ids = dag_list.dags.iter().map(|d| d.dag_id.clone()).collect();
                context.report(Outcome::Fetched(
                    context.ticket.clone(),
                    Fetched::Dags(dag_list.dags),
                ));
                ids
            }
            Err(e) => {
                context.report(Outcome::Failed(vec![e.to_string()]));
                return;
            }
        };
        if !dag_ids.is_empty() {
            let refs: Vec<&str> = dag_ids.iter().map(AsRef::as_ref).collect();
            let dag_stats_result = context.client.get_dag_stats(refs).await;
            report_dag_stats(&context, dag_stats_result);
        }
    } else {
        // Warm cache: fetch DAG list and stats concurrently using cached IDs
        let (dag_list_result, dag_stats_result) = tokio::join!(context.client.list_dags(), async {
            let refs: Vec<&str> = cached_dag_ids.iter().map(AsRef::as_ref).collect();
            context.client.get_dag_stats(refs).await
        });
        let outcome = match dag_list_result {
            Ok(dag_list) => Outcome::Fetched(context.ticket.clone(), Fetched::Dags(dag_list.dags)),
            Err(e) => Outcome::Failed(vec![e.to_string()]),
        };
        context.report(outcome);
        report_dag_stats(&context, dag_stats_result);
    }
}

fn report_dag_stats(context: &Context, result: anyhow::Result<DagStatsResponse>) {
    match result {
        Ok(dag_stats) => {
            let stats = dag_stats
                .dags
                .into_iter()
                .map(|dag| (DagId::from(dag.dag_id), dag.stats))
                .collect();
            context.report(Outcome::Fetched(
                context.ticket.clone(),
                Fetched::DagStats(stats),
            ));
        }
        Err(e) => log::error!("Failed to fetch dag stats: {e}"),
    }
}

/// Handle toggling the paused state of a DAG. `patch` is the change as it
/// already shows, undone if the server rejects it.
pub async fn handle_toggle_dag(context: Context, dag_id: DagId, is_paused: bool, patch: PatchId) {
    let result = context.client.toggle_dag(&dag_id, is_paused).await;
    context.report(Outcome::Settled {
        patch,
        accepted: result.is_ok(),
    });
    if let Err(e) = result {
        context.report(Outcome::Failed(vec![e.to_string()]));
    }
}

/// Handle fetching the DAG source code.
pub async fn handle_get_dag_code(context: Context, dag: Dag) {
    let outcome = match context.client.get_dag_code(&dag).await {
        Ok(code) => Outcome::DagCode {
            dag_id: dag.dag_id,
            code,
        },
        Err(e) => Outcome::Failed(vec![e.to_string()]),
    };
    context.report(outcome);
}

/// Fetch a fresh copy of a DAG's param schema, then open the trigger popup
/// with it on the panel that asked. The schema is re-fetched on every popup
/// open so changes on the Airflow side show up; the cached copy is only the
/// fallback when the fetch fails.
pub async fn handle_get_dag_params(context: Context, dag_id: DagId) {
    match context.client.get_dag_params(&dag_id).await {
        Ok(params) => context.report(Outcome::DagParams {
            dag_id: dag_id.clone(),
            params,
        }),
        Err(e) => warn!("Failed to fetch dag params for {dag_id}: {e}"),
    }
    context.report(Outcome::TriggerForm { dag_id });
}
