use std::sync::Arc;

use super::App;
use crate::airflow::model::common::Log;
use crate::app::navigation::Level;

impl App {
    /// Sync a specific panel's data from `environment_state`.
    pub fn sync_panel(&mut self, level: Level) {
        let path = self.navigation.path();
        match level {
            Level::Dags => {
                let Some(environment) = path.environment() else {
                    self.dags.table.clear();
                    return;
                };
                let dags = self.environment_state.dags(environment);
                self.dags.table.set_fetched_items(dags);
                self.dags.dag_stats = self.environment_state.dag_stats(environment);
            }
            Level::DagRuns => {
                if let (Some(environment), Some(dag_id)) = (path.environment(), path.dag_id()) {
                    let runs = self.environment_state.dag_runs(environment, dag_id);
                    let query = self.environment_state.run_query(environment, dag_id);
                    self.dagruns.show_runs(runs.zip(query.cloned()));
                } else {
                    self.dagruns.show_runs(None);
                }
            }
            Level::TaskInstances => {
                if let (Some(environment), Some(run)) = (path.environment(), path.dag_run_key()) {
                    self.task_instances.clears_single_map_index = self
                        .environment_state
                        .environments
                        .get(environment.as_str())
                        .is_some_and(|env| env.client.clears_single_map_index());
                    let instances = self.environment_state.task_instances(environment, run);
                    self.task_instances.table.set_fetched_items(instances);
                    self.task_instances.task_graph =
                        self.environment_state.task_graph(environment, &run.dag_id);
                } else {
                    self.task_instances.table.clear();
                }
            }
            Level::Logs => {
                if let (Some(environment), Some(task_instance)) =
                    (path.environment(), path.task_instance_key())
                {
                    let mut logs = self.environment_state.task_logs(environment, task_instance);
                    // Until the log of the latest try is there, show that try
                    // empty: an earlier one would be replaced as it arrives.
                    if let (Some(last), Some(latest)) = (logs.last(), path.try_number()) {
                        if last.try_number < latest {
                            let loading = Log {
                                try_number: latest,
                                content: String::new(),
                            };
                            logs = logs.iter().cloned().chain([loading]).collect();
                        }
                    }
                    self.logs.update_logs(logs);
                } else {
                    // Go through update_logs so the selected try is clamped and
                    // the search matches are refreshed, like any other update.
                    self.logs.update_logs(Arc::default());
                }
            }
            // The servers are fixed at startup.
            Level::Environments => {}
        }
    }
}
