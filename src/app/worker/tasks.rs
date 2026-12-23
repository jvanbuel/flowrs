use log::debug;

use super::Context;
use crate::airflow::graph::TaskGraph;
use crate::airflow::model::common::{DagId, DagRunId};
use crate::app::model::taskinstances::popup::graph::DagGraphPopup;
use crate::app::state::environment_state::Fetched;
use crate::app::state::Outcome;

/// Handle fetching task definitions and building the task graph
pub async fn handle_update_tasks(context: Context, dag_id: DagId) {
    debug!("Fetching tasks for DAG: {dag_id}");

    match context.client.list_tasks(&dag_id).await {
        Ok(task_list) => {
            let graph = TaskGraph::from_tasks(&task_list.tasks);
            debug!("Built task graph with {} tasks", task_list.tasks.len());
            context.report(Outcome::Fetched(
                context.ticket.clone(),
                Fetched::TaskGraph { dag_id, graph },
            ));
        }
        Err(e) => {
            // Graceful degradation: log warning but don't show error popup
            log::warn!("Failed to fetch tasks for {dag_id}: {e}");
            // Task instances will remain unsorted
        }
    }
}

/// Handle showing the DAG graph popup from the dagrun panel.
///
/// Fetches tasks and task instances (same data as entering a dagrun),
/// then builds the graph popup and displays it on the dagrun panel.
pub async fn handle_show_dag_graph(context: Context, dag_id: DagId, dag_run_id: DagRunId) {
    debug!("Fetching tasks and instances for DAG graph: {dag_id}/{dag_run_id}");

    let (tasks_result, instances_result) = tokio::join!(
        context.client.list_tasks(&dag_id),
        context.client.list_task_instances(&dag_id, &dag_run_id),
    );

    match (tasks_result, instances_result) {
        (Ok(task_list), Ok(instance_list)) => {
            let graph = TaskGraph::from_tasks(&task_list.tasks);
            if graph.is_empty() {
                return;
            }
            let popup = DagGraphPopup::new(&graph, &instance_list.task_instances);
            context.report(Outcome::DagGraph {
                dag_id,
                dag_run_id,
                graph: popup,
            });
        }
        (Err(e), _) | (_, Err(e)) => {
            log::warn!("Failed to fetch data for DAG graph: {e}");
            context.report(Outcome::Failed(vec![format!(
                "Failed to load DAG graph: {e}"
            )]));
        }
    }
}
