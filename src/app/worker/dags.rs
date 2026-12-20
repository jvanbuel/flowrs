use std::sync::{Arc, Mutex};

use log::warn;

use super::report;
use crate::airflow::client::FlowrsClient;
use crate::airflow::model::common::{DagId, DagStatsResponse};
use crate::app::state::environment_state::{FetchTicket, Fetched, Patch};
use crate::app::state::{App, Outcome};

/// Handle updating DAGs and their statistics from the Airflow server.
/// On cold start (empty cache), fetches DAGs first then stats sequentially so
/// stats use fresh IDs. On warm cache, fetches both concurrently using cached
/// DAG IDs; new DAGs pick up stats on the next refresh.
///
/// The ticket names the environment that initiated this request, so results
/// are written there even if the active environment changes meanwhile.
pub async fn handle_update_dags_and_stats(
    app: &Arc<Mutex<App>>,
    client: &Arc<FlowrsClient>,
    ticket: &FetchTicket,
) {
    // Snapshot cached DAG IDs from the originating environment for the stats request
    let cached_dag_ids: Vec<DagId> = {
        let app_lock = app.lock().unwrap();
        app_lock
            .environment_state
            .environments
            .get(ticket.environment())
            .map(|env| env.dags.iter().map(|dag| dag.dag_id.clone()).collect())
            .unwrap_or_default()
    };

    if cached_dag_ids.is_empty() {
        // Cold start: show DAGs as soon as they arrive, then fetch stats with
        // their fresh IDs
        let dag_ids: Vec<DagId> = match client.list_dags().await {
            Ok(dag_list) => {
                let ids = dag_list.dags.iter().map(|d| d.dag_id.clone()).collect();
                report(
                    app,
                    ticket.environment(),
                    Outcome::Fetched(ticket.clone(), Fetched::Dags(dag_list.dags)),
                );
                ids
            }
            Err(e) => {
                report(
                    app,
                    ticket.environment(),
                    Outcome::Failed(vec![e.to_string()]),
                );
                return;
            }
        };
        if !dag_ids.is_empty() {
            let refs: Vec<&str> = dag_ids.iter().map(AsRef::as_ref).collect();
            let dag_stats_result = client.get_dag_stats(refs).await;
            apply_dag_stats(app, ticket, dag_stats_result);
        }
    } else {
        // Warm cache: fetch DAG list and stats concurrently using cached IDs
        let (dag_list_result, dag_stats_result) = tokio::join!(client.list_dags(), async {
            let refs: Vec<&str> = cached_dag_ids.iter().map(AsRef::as_ref).collect();
            client.get_dag_stats(refs).await
        });
        let outcome = match dag_list_result {
            Ok(dag_list) => Outcome::Fetched(ticket.clone(), Fetched::Dags(dag_list.dags)),
            Err(e) => Outcome::Failed(vec![e.to_string()]),
        };
        report(app, ticket.environment(), outcome);
        apply_dag_stats(app, ticket, dag_stats_result);
    }
}

fn apply_dag_stats(
    app: &Arc<Mutex<App>>,
    ticket: &FetchTicket,
    result: anyhow::Result<DagStatsResponse>,
) {
    match result {
        Ok(dag_stats) => {
            let stats = dag_stats
                .dags
                .into_iter()
                .map(|dag| (DagId::from(dag.dag_id), dag.stats))
                .collect();
            report(
                app,
                ticket.environment(),
                Outcome::Fetched(ticket.clone(), Fetched::DagStats(stats)),
            );
        }
        Err(e) => log::error!("Failed to fetch dag stats: {e}"),
    }
}

/// Handle toggling the paused state of a DAG. The change shows at once and is
/// undone if the server rejects it.
pub async fn handle_toggle_dag(
    app: &Arc<Mutex<App>>,
    client: &Arc<FlowrsClient>,
    dag_id: &DagId,
    is_paused: bool,
    env_name: &str,
) {
    let patch = Patch::DagPaused {
        dag_id: dag_id.clone(),
        is_paused: !is_paused,
    };
    let id = app.lock().unwrap().patch(env_name, patch);
    let result = client.toggle_dag(dag_id, is_paused).await;
    report(
        app,
        env_name,
        Outcome::Settled {
            patch: id,
            accepted: result.is_ok(),
        },
    );
    if let Err(e) = result {
        report(app, env_name, Outcome::Failed(vec![e.to_string()]));
    }
}

/// Handle fetching the DAG source code.
pub async fn handle_get_dag_code(
    app: &Arc<Mutex<App>>,
    client: &Arc<FlowrsClient>,
    dag_id: &DagId,
    env_name: &str,
) {
    // Read the DAG from the environment the request came from, so its source
    // token matches the client it is sent to.
    let current_dag = {
        let app_lock = app.lock().unwrap();
        app_lock
            .environment_state
            .environments
            .get(env_name)
            .and_then(|env| env.dags.iter().find(|d| d.dag_id == *dag_id).cloned())
    };

    let outcome = match current_dag {
        Some(dag) => match client.get_dag_code(&dag).await {
            Ok(code) => Outcome::DagCode {
                dag_id: dag_id.clone(),
                code,
            },
            Err(e) => Outcome::Failed(vec![e.to_string()]),
        },
        None => Outcome::Failed(vec!["DAG not found".to_string()]),
    };
    report(app, env_name, outcome);
}

/// Fetch a fresh copy of a DAG's param schema, then open the trigger popup
/// with it on the panel that asked. The schema is re-fetched on every popup
/// open so changes on the Airflow side show up; the cached copy is only the
/// fallback when the fetch fails.
pub async fn handle_get_dag_params(
    app: &Arc<Mutex<App>>,
    client: &Arc<FlowrsClient>,
    dag_id: &DagId,
    env_name: &str,
) {
    match client.get_dag_params(dag_id).await {
        Ok(params) => report(
            app,
            env_name,
            Outcome::DagParams {
                dag_id: dag_id.clone(),
                params,
            },
        ),
        Err(e) => warn!("Failed to fetch dag params for {dag_id}: {e}"),
    }
    report(
        app,
        env_name,
        Outcome::TriggerForm {
            dag_id: dag_id.clone(),
        },
    );
}
