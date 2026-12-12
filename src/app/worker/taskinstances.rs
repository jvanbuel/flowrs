use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use futures::stream::{self, StreamExt};
use log::debug;

use super::report;
use crate::airflow::client::FlowrsClient;
use crate::airflow::model::common::{DagId, DagRunId, GanttData, TaskId, TaskInstanceState};
use crate::app::model::taskinstances::popup::mark::MarkState;
use crate::app::state::environment_state::{FetchTicket, Fetched, Patch};
use crate::app::state::{App, Outcome};

/// Cap on concurrent try-history requests, so a wide mapped task with many
/// retries does not send hundreds of requests at once on every refresh.
const MAX_CONCURRENT_TRIES_REQUESTS: usize = 8;

/// Handle updating the list of task instances for a specific DAG run.
///
/// The ticket names the environment that initiated this request, so results
/// are written there even if the active environment changes meanwhile.
///
/// Fetches task instances, then fetches detailed try history for any retried
/// tasks, builds the Gantt chart from complete data, and stores everything
/// atomically under a single lock.
pub async fn handle_update_task_instances(
    app: &Arc<Mutex<App>>,
    client: &Arc<FlowrsClient>,
    dag_id: &DagId,
    dag_run_id: &DagRunId,
    ticket: &FetchTicket,
) {
    // 1. Fetch task instances (no lock)
    let task_instances = match client.list_task_instances(dag_id, dag_run_id).await {
        Ok(list) => list.task_instances,
        Err(e) => {
            log::error!("Error getting task instances: {e:?}");
            report(
                app,
                ticket.environment(),
                Outcome::Failed(vec![e.to_string()]),
            );
            return;
        }
    };

    // 2. Identify retried tasks and fetch their tries concurrently (no lock)
    let mut seen = HashSet::new();
    let retried: Vec<(&TaskId, i64)> = task_instances
        .iter()
        .filter(|ti| ti.try_number > 1 && seen.insert((&ti.task_id, ti.map_index)))
        .map(|ti| (&ti.task_id, ti.map_index))
        .collect();

    // `buffered` keeps results in input order, so they still zip with `retried`.
    // Collected first: a lazy `map` closure held across the `.await` makes the
    // worker future fail the `Send` check in `JoinSet::spawn`.
    let requests: Vec<_> = retried
        .iter()
        .map(|(task_id, map_index)| {
            client.list_task_instance_tries(dag_id, dag_run_id, task_id, *map_index)
        })
        .collect();
    let tries_results: Vec<_> = stream::iter(requests)
        .buffered(MAX_CONCURRENT_TRIES_REQUESTS)
        .collect()
        .await;

    // 3. Build gantt from task instances, then overlay detailed tries (no lock)
    let mut gantt = GanttData::from_task_instances(&task_instances);
    for ((task_id, map_index), result) in retried.iter().zip(tries_results) {
        match result {
            Ok(tries) => {
                gantt.update_tries(task_id, *map_index, tries);
            }
            Err(e) => {
                log::warn!("Failed to fetch tries for task {task_id}[{map_index}]: {e}");
            }
        }
    }

    // 4. Store everything atomically under a single lock
    let mut app = app.lock().unwrap();
    app.receive(
        ticket.environment(),
        Outcome::Fetched(
            ticket.clone(),
            Fetched::TaskInstances {
                dag_id: dag_id.clone(),
                dag_run_id: dag_run_id.clone(),
                task_instances,
            },
        ),
    );
    app.receive(
        ticket.environment(),
        Outcome::Gantt {
            dag_id: dag_id.clone(),
            dag_run_id: dag_run_id.clone(),
            gantt,
        },
    );
}

/// Handle clearing a task instance (resets it to be re-run).
pub async fn handle_clear_task_instance(
    app: &Arc<Mutex<App>>,
    client: &Arc<FlowrsClient>,
    dag_id: &DagId,
    dag_run_id: &DagRunId,
    task_id: &TaskId,
    map_index: i64,
    env_name: &str,
) {
    debug!("Clearing task_instance: {task_id}[{map_index}]");
    let result = client
        .clear_task_instance(dag_id, dag_run_id, task_id, map_index)
        .await;
    if let Err(e) = result {
        debug!("Error clearing task_instance: {e}");
        report(app, env_name, Outcome::Failed(vec![e.to_string()]));
    }
}

/// Handle marking a task instance with a new state (success/failed). The new
/// state shows at once and is undone if the server rejects it.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is one part of the task instance key; a struct would only wrap them"
)]
pub async fn handle_mark_task_instance(
    app: &Arc<Mutex<App>>,
    client: &Arc<FlowrsClient>,
    dag_id: &DagId,
    dag_run_id: &DagRunId,
    task_id: &TaskId,
    map_index: i64,
    status: MarkState,
    env_name: &str,
) {
    debug!("Marking task_instance: {task_id}[{map_index}]");
    let patch = Patch::TaskInstanceState {
        dag_id: dag_id.clone(),
        dag_run_id: dag_run_id.clone(),
        task_id: task_id.clone(),
        map_index,
        state: TaskInstanceState::from(&status),
    };
    let id = app.lock().unwrap().patch(env_name, patch);
    let result = client
        .mark_task_instance(dag_id, dag_run_id, task_id, map_index, &status.to_string())
        .await;
    report(
        app,
        env_name,
        Outcome::Settled {
            patch: id,
            accepted: result.is_ok(),
        },
    );
    if let Err(e) = result {
        debug!("Error marking task_instance: {e}");
        report(app, env_name, Outcome::Failed(vec![e.to_string()]));
    }
}
