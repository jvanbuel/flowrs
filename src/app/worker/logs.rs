use std::sync::{Arc, Mutex};

use futures::future::join_all;
use log::debug;

use super::report;
use crate::airflow::client::FlowrsClient;
use crate::airflow::model::common::{DagId, DagRunId, TaskId};
use crate::app::state::environment_state::{FetchTicket, Fetched};
use crate::app::state::{App, Outcome};

/// Handle fetching the logs of a task instance, for every try whose log may
/// still change.
///
/// The ticket names the environment that initiated this request, so results
/// are written there even if the active environment changes meanwhile.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is one part of the task instance key; a struct would only wrap them"
)]
pub async fn handle_update_task_logs(
    app: &Arc<Mutex<App>>,
    client: &Arc<FlowrsClient>,
    dag_id: &DagId,
    dag_run_id: &DagRunId,
    task_id: &TaskId,
    map_index: i64,
    task_try: u32,
    ticket: &FetchTicket,
) {
    let tries = app.lock().unwrap().environment_state.log_tries_to_fetch(
        ticket.environment(),
        dag_id,
        dag_run_id,
        task_id,
        map_index,
        task_try,
    );
    if tries.is_empty() {
        debug!("Logs of {task_id}[{map_index}] are complete up to try {task_try}");
        return;
    }
    debug!("Getting logs for task: {task_id}[{map_index}], tries {tries:?}");
    let logs = join_all(tries.iter().map(|log_try| {
        client.get_task_logs(dag_id, dag_run_id, task_id, map_index, log_try.try_number)
    }))
    .await;

    // Collect logs and errors outside the lock
    let mut collected_logs = Vec::new();
    let mut errors = Vec::new();
    for (log_try, log) in tries.into_iter().zip(logs) {
        match log {
            Ok(log) => {
                debug!("Got log: {log:?}");
                collected_logs.push((log_try, log));
            }
            Err(e) => {
                debug!("Error getting logs: {e}");
                errors.push(e.to_string());
            }
        }
    }

    if !errors.is_empty() {
        report(app, ticket.environment(), Outcome::Failed(errors));
    }

    if !collected_logs.is_empty() {
        report(
            app,
            ticket.environment(),
            Outcome::Fetched(
                ticket.clone(),
                Fetched::TaskLogs {
                    dag_id: dag_id.clone(),
                    dag_run_id: dag_run_id.clone(),
                    task_id: task_id.clone(),
                    map_index,
                    logs: collected_logs,
                },
            ),
        );
    }
}
