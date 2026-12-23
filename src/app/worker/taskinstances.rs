use std::collections::HashSet;

use futures::stream::{self, StreamExt};
use log::debug;

use super::Context;
use crate::airflow::model::common::{DagRunKey, GanttData, TaskId, TaskInstanceKey};
use crate::app::model::taskinstances::popup::mark::MarkState;
use crate::app::state::environment_state::PatchId;
use crate::app::state::Outcome;

/// Cap on concurrent try-history requests, so a wide mapped task with many
/// retries does not send hundreds of requests at once on every refresh.
const MAX_CONCURRENT_TRIES_REQUESTS: usize = 8;

/// Handle updating the list of task instances for a specific DAG run.
///
/// Fetches task instances, then fetches detailed try history for any retried
/// tasks, builds the Gantt chart from complete data, and reports the rows and
/// the chart as one result, so they show together.
pub async fn handle_update_task_instances(context: Context, run: DagRunKey) {
    // 1. Fetch task instances
    let task_instances = match context
        .client
        .list_task_instances(&run.dag_id, &run.dag_run_id)
        .await
    {
        Ok(list) => list.task_instances,
        Err(e) => {
            log::error!("Error getting task instances: {e:?}");
            context.report(Outcome::Failed(vec![e.to_string()]));
            return;
        }
    };

    // 2. Identify retried tasks and fetch their tries concurrently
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
            context.client.list_task_instance_tries(
                &run.dag_id,
                &run.dag_run_id,
                task_id,
                *map_index,
            )
        })
        .collect();
    let tries_results: Vec<_> = stream::iter(requests)
        .buffered(MAX_CONCURRENT_TRIES_REQUESTS)
        .collect()
        .await;

    // 3. Build gantt from task instances, then overlay detailed tries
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

    context.report(Outcome::TaskInstances {
        ticket: context.ticket.clone(),
        run,
        task_instances,
        gantt,
    });
}

/// Handle clearing a task instance (resets it to be re-run).
pub async fn handle_clear_task_instance(context: Context, task_instance: TaskInstanceKey) {
    debug!("Clearing task_instance: {task_instance}");
    let result = context
        .client
        .clear_task_instance(
            &task_instance.run.dag_id,
            &task_instance.run.dag_run_id,
            &task_instance.task_id,
            task_instance.map_index,
        )
        .await;
    if let Err(e) = result {
        debug!("Error clearing task_instance: {e}");
        context.report(Outcome::Failed(vec![e.to_string()]));
    }
}

/// Handle marking a task instance with a new state (success/failed). `patch` is
/// the change as it already shows, undone if the server rejects it.
pub async fn handle_mark_task_instance(
    context: Context,
    task_instance: TaskInstanceKey,
    status: MarkState,
    patch: PatchId,
) {
    debug!("Marking task_instance: {task_instance}");
    let result = context
        .client
        .mark_task_instance(
            &task_instance.run.dag_id,
            &task_instance.run.dag_run_id,
            &task_instance.task_id,
            task_instance.map_index,
            &status.to_string(),
        )
        .await;
    context.report(Outcome::Settled {
        patch,
        accepted: result.is_ok(),
    });
    if let Err(e) = result {
        debug!("Error marking task_instance: {e}");
        context.report(Outcome::Failed(vec![e.to_string()]));
    }
}
