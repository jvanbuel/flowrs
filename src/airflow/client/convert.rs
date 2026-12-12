//! Conversions from Airflow responses to the TUI's view models.

use flowrs_airflow::client::model;

use crate::airflow::model::common::dagrun::{DagRunState, RunType};
use crate::airflow::model::common::dagstats::{DagStatistic, DagStatistics};
use crate::airflow::model::common::taskinstance::TaskInstanceState;
use crate::airflow::model::common::{
    Dag, DagList, DagRun, DagRunList, DagStatsResponse, Log, Tag, Task, TaskInstance,
    TaskInstanceList, TaskList, TaskTryGantt,
};

impl From<model::Dag> for Dag {
    fn from(dag: model::Dag) -> Self {
        Self {
            dag_id: dag.dag_id.into(),
            dag_display_name: dag.dag_display_name,
            description: dag.description,
            fileloc: dag.fileloc,
            is_paused: dag.is_paused,
            is_active: dag.is_active,
            has_import_errors: dag.has_import_errors,
            has_task_concurrency_limits: dag.has_task_concurrency_limits,
            last_parsed_time: dag.last_parsed_time,
            last_expired: dag.last_expired,
            max_active_tasks: dag.max_active_tasks,
            max_active_runs: dag.max_active_runs,
            next_dagrun_logical_date: dag.next_dagrun_logical_date,
            next_dagrun_data_interval_start: dag.next_dagrun_data_interval_start,
            next_dagrun_data_interval_end: dag.next_dagrun_data_interval_end,
            next_dagrun_create_after: dag.next_dagrun_create_after,
            owners: dag.owners,
            tags: dag
                .tags
                .into_iter()
                .map(|tag| Tag { name: tag.name })
                .collect(),
            file_token: dag.file_token,
            timetable_description: dag.timetable_description,
        }
    }
}

impl From<model::DagList> for DagList {
    fn from(list: model::DagList) -> Self {
        Self {
            dags: list.dags.into_iter().map(Dag::from).collect(),
            total_entries: list.total_entries,
        }
    }
}

impl From<model::DagRunList> for DagRunList {
    fn from(list: model::DagRunList) -> Self {
        Self {
            // A run without an id cannot be selected or acted on.
            dag_runs: list
                .dag_runs
                .into_iter()
                .filter_map(|run| {
                    Some(DagRun {
                        dag_id: run.dag_id.into(),
                        dag_run_id: run.dag_run_id?.into(),
                        logical_date: run.logical_date,
                        data_interval_end: run.data_interval_end,
                        data_interval_start: run.data_interval_start,
                        end_date: run.end_date,
                        start_date: run.start_date,
                        last_scheduling_decision: run.last_scheduling_decision,
                        run_type: RunType::from(run.run_type.as_str()),
                        state: DagRunState::from(run.state.as_str()),
                        note: run.note,
                        external_trigger: run.external_trigger,
                    })
                })
                .collect(),
            total_entries: list.total_entries,
        }
    }
}

impl From<model::TaskInstance> for TaskInstance {
    fn from(ti: model::TaskInstance) -> Self {
        Self {
            task_id: ti.task_id.into(),
            dag_id: ti.dag_id.into(),
            dag_run_id: ti.dag_run_id.into(),
            logical_date: ti.logical_date,
            start_date: ti.start_date,
            end_date: ti.end_date,
            duration: ti.duration,
            state: ti
                .state
                .map(|state| TaskInstanceState::from(state.as_str())),
            try_number: ti.try_number,
            max_tries: ti.max_tries,
            map_index: ti.map_index,
            rendered_map_index: ti.rendered_map_index,
            hostname: ti.hostname,
            unixname: ti.unixname,
            pool: ti.pool,
            pool_slots: ti.pool_slots,
            queue: ti.queue,
            priority_weight: ti.priority_weight,
            operator: ti.operator,
            queued_when: ti.queued_when,
            scheduled_when: ti.scheduled_when,
            pid: ti.pid,
            note: ti.note,
        }
    }
}

impl From<model::TaskInstanceList> for TaskInstanceList {
    fn from(list: model::TaskInstanceList) -> Self {
        Self {
            task_instances: list
                .task_instances
                .into_iter()
                .map(TaskInstance::from)
                .collect(),
            total_entries: list.total_entries,
        }
    }
}

impl From<model::TaskInstanceTry> for TaskTryGantt {
    fn from(task_try: model::TaskInstanceTry) -> Self {
        Self {
            try_number: task_try.try_number,
            scheduled_when: task_try.scheduled_when,
            queued_when: task_try.queued_when,
            start_date: task_try.start_date,
            end_date: task_try.end_date,
            state: task_try
                .state
                .map(|state| TaskInstanceState::from(state.as_str())),
        }
    }
}

impl From<model::TaskList> for TaskList {
    fn from(list: model::TaskList) -> Self {
        Self {
            tasks: list
                .tasks
                .into_iter()
                .map(|task| Task {
                    task_id: task.task_id,
                    downstream_task_ids: task.downstream_task_ids,
                })
                .collect(),
        }
    }
}

impl From<model::Log> for Log {
    fn from(log: model::Log) -> Self {
        Self {
            continuation_token: log.continuation_token,
            content: log.content,
        }
    }
}

impl From<model::DagStats> for DagStatsResponse {
    fn from(stats: model::DagStats) -> Self {
        Self {
            dags: stats
                .dags
                .into_iter()
                .map(|dag| DagStatistics {
                    dag_id: dag.dag_id,
                    stats: dag
                        .stats
                        .into_iter()
                        .map(|stat| DagStatistic {
                            state: DagRunState::from(stat.state.as_str()),
                            count: stat.count,
                        })
                        .collect(),
                })
                .collect(),
            total_entries: stats.total_entries,
        }
    }
}
