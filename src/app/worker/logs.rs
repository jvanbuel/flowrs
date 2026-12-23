use futures::future::join_all;
use log::debug;

use super::Context;
use crate::airflow::model::common::{DagId, DagRunId, TaskId};
use crate::app::state::environment_state::{Fetched, LogTry};
use crate::app::state::Outcome;

/// Handle fetching the logs of a task instance, for the given tries.
pub async fn handle_update_task_logs(
    context: Context,
    dag_id: DagId,
    dag_run_id: DagRunId,
    task_id: TaskId,
    map_index: i64,
    tries: Vec<LogTry>,
) {
    debug!("Getting logs for task: {task_id}[{map_index}], tries {tries:?}");
    let logs = join_all(tries.iter().map(|log_try| {
        context.client.get_task_logs(
            &dag_id,
            &dag_run_id,
            &task_id,
            map_index,
            log_try.try_number,
        )
    }))
    .await;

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
        context.report(Outcome::Failed(errors));
    }

    if !collected_logs.is_empty() {
        context.report(Outcome::Fetched(
            context.ticket.clone(),
            Fetched::TaskLogs {
                dag_id,
                dag_run_id,
                task_id,
                map_index,
                logs: collected_logs,
            },
        ));
    }
}
