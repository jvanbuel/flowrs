//! Airflow 2 (`/api/v1`).

use serde_json::{json, Value};

use super::Airflow;
use crate::airflow::model::common::{DagRunState, RunType, TaskInstanceState};

fn dag(dag_id: &str, is_paused: bool) -> Value {
    json!({
        "dag_id": dag_id,
        "is_paused": is_paused,
        "is_subdag": false,
        "last_parsed_time": null,
        "last_pickled": null,
        "last_expired": null,
        "fileloc": format!("/dags/{dag_id}.py"),
        "file_token": format!("token-{dag_id}"),
        "owners": [],
        "next_dagrun": null,
        "next_dagrun_data_interval_start": null,
        "next_dagrun_data_interval_end": null,
        "next_dagrun_create_after": null,
    })
}

fn dags(dags: &[Value], total_entries: usize) -> Value {
    json!({ "dags": dags, "total_entries": total_entries })
}

fn dag_run(dag_id: &str, dag_run_id: &str, state: &str) -> Value {
    json!({
        "dag_run_id": dag_run_id,
        "dag_id": dag_id,
        "logical_date": null,
        "execution_date": null,
        "start_date": null,
        "end_date": null,
        "data_interval_start": null,
        "data_interval_end": null,
        "last_scheduling_decision": null,
        "run_type": "scheduled",
        "state": state,
        "external_trigger": false,
        "conf": null,
        "note": null,
    })
}

fn task_instance(task_id: &str, map_index: i64, state: &str) -> Value {
    json!({
        "task_id": task_id,
        "dag_id": "etl",
        "dag_run_id": "run_1",
        "execution_date": "2026-01-01T00:00:00Z",
        "start_date": null,
        "end_date": null,
        "duration": null,
        "state": state,
        "try_number": 1,
        "map_index": map_index,
        "max_tries": 0,
        "hostname": "",
        "unixname": "airflow",
        "pool": "default_pool",
        "pool_slots": 1,
        "queued_when": null,
        "rendered_fields": {},
    })
}

fn task_instances(task_instances: &[Value], total_entries: usize) -> Value {
    json!({ "task_instances": task_instances, "total_entries": total_entries })
}

const RUN: &str = "/api/v1/dags/etl/dagRuns/run_1";
const TASK: &str = "/api/v1/dags/etl/dagRuns/run_1/taskInstances/load";

#[tokio::test]
async fn list_dags_reads_every_page() {
    let airflow = Airflow::v1().await;
    let first: Vec<Value> = (0..50)
        .map(|i| dag(&format!("dag_{i:02}"), false))
        .collect();
    airflow
        .get_with_query(
            "/api/v1/dags",
            &[("limit", "50"), ("offset", "0")],
            dags(&first, 51),
        )
        .await;
    airflow
        .get_with_query(
            "/api/v1/dags",
            &[("limit", "50"), ("offset", "50")],
            dags(&[dag("dag_50", true)], 51),
        )
        .await;

    let list = airflow.client.list_dags().await.unwrap();

    assert_eq!(list.dags.len(), 51);
    let from_second_page = list.dags.last().unwrap();
    assert_eq!(from_second_page.dag_id.as_ref(), "dag_50");
    assert!(from_second_page.is_paused);
}

#[tokio::test]
async fn toggle_dag_masks_the_update_to_is_paused() {
    let airflow = Airflow::v1().await;
    airflow
        .expect_json("PATCH", "/api/v1/dags/etl", json!({ "is_paused": false }))
        .await;

    airflow.client.toggle_dag("etl", true).await.unwrap();

    let request = airflow.only_request().await;
    assert_eq!(request.url.query(), Some("update_mask=is_paused"));
}

#[tokio::test]
async fn get_dag_code_reads_the_source_by_file_token() {
    let airflow = Airflow::v1().await;
    airflow
        .get("/api/v1/dags", dags(&[dag("etl", false)], 1))
        .await;
    airflow
        .get("/api/v1/dagSources/token-etl", json!("print('hi')"))
        .await;
    let dag = airflow.client.list_dags().await.unwrap().dags.remove(0);

    let code = airflow.client.get_dag_code(&dag).await.unwrap();

    assert!(code.contains("print('hi')"), "{code}");
}

#[tokio::test]
async fn get_dag_params_reads_params_from_the_details() {
    let airflow = Airflow::v1().await;
    airflow
        .get(
            "/api/v1/dags/etl/details",
            json!({ "dag_id": "etl", "params": { "day": { "value": "monday" } } }),
        )
        .await;

    let params = airflow.client.get_dag_params("etl").await.unwrap();

    assert_eq!(params, Some(json!({ "day": { "value": "monday" } })));
}

#[tokio::test]
async fn list_dagruns_asks_for_the_newest_fifty_by_execution_date() {
    let airflow = Airflow::v1().await;
    airflow
        .get_with_query(
            "/api/v1/dags/etl/dagRuns",
            &[("order_by", "-execution_date"), ("limit", "50")],
            json!({ "dag_runs": [dag_run("etl", "run_1", "success")], "total_entries": 1 }),
        )
        .await;

    let list = airflow.client.list_dagruns("etl", None, 50).await.unwrap();

    let run = &list.dag_runs[0];
    assert_eq!(run.dag_run_id.as_ref(), "run_1");
    assert_eq!(run.state, DagRunState::Success);
    assert_eq!(run.run_type, RunType::Scheduled);
}

#[tokio::test]
async fn list_dagruns_reads_pages_up_to_the_limit() {
    // The server caps a page at 60, and a run that started after the first
    // page moved `run_059` onto the second one.
    let airflow = Airflow::v1().await;
    for (limit, offset, runs) in [
        ("100", "0", 0..60),
        ("60", "60", 59..119),
        ("1", "120", 119..120),
    ] {
        let runs: Vec<Value> = runs
            .map(|i| dag_run("etl", &format!("run_{i:03}"), "success"))
            .collect();
        airflow
            .get_with_query(
                "/api/v1/dags/etl/dagRuns",
                &[
                    ("order_by", "-execution_date"),
                    ("limit", limit),
                    ("offset", offset),
                ],
                json!({ "dag_runs": runs, "total_entries": 312 }),
            )
            .await;
    }

    let list = airflow.client.list_dagruns("etl", None, 120).await.unwrap();

    let ids: Vec<&str> = list
        .dag_runs
        .iter()
        .map(|run| run.dag_run_id.as_ref())
        .collect();
    let expected: Vec<String> = (0..120).map(|i| format!("run_{i:03}")).collect();
    assert_eq!(ids, expected);
    assert_eq!(list.total, 312);
}

#[tokio::test]
async fn list_dagruns_in_a_state_has_the_server_filter_and_count() {
    let airflow = Airflow::v1().await;
    airflow
        .get_with_query(
            "/api/v1/dags/etl/dagRuns",
            &[
                ("order_by", "-execution_date"),
                ("limit", "1"),
                ("state", "failed"),
            ],
            json!({ "dag_runs": [dag_run("etl", "run_1", "failed")], "total_entries": 312 }),
        )
        .await;

    let failed = Some(&DagRunState::Failed);
    let list = airflow.client.list_dagruns("etl", failed, 1).await.unwrap();

    assert_eq!(list.dag_runs.len(), 1);
    assert_eq!(list.total, 312);
}

#[tokio::test]
async fn list_failed_runs_reads_the_latest_of_the_last_day() {
    let airflow = Airflow::v1().await;
    airflow
        .get_with_query(
            "/api/v1/dags/~/dagRuns",
            &[
                ("state", "failed"),
                ("order_by", "-end_date"),
                ("limit", "10"),
            ],
            json!({ "dag_runs": [dag_run("etl", "run_1", "failed")], "total_entries": 312 }),
        )
        .await;

    let runs = airflow.client.list_failed_runs().await.unwrap();
    assert_eq!(runs.total, 312);
    assert_eq!(&*runs.dag_runs[0].dag_run_id, "run_1");

    let request = airflow.only_request().await;
    let mut query = request.url.query_pairs();
    let (_, ended_after) = query.find(|(name, _)| name == "end_date_gte").unwrap();
    let ended_after = chrono::DateTime::parse_from_rfc3339(&ended_after).unwrap();
    let age = chrono::Utc::now().signed_duration_since(ended_after);
    assert_eq!(age.num_minutes(), 24 * 60);
}

#[tokio::test]
async fn mark_dag_run_patches_its_state() {
    let airflow = Airflow::v1().await;
    airflow
        .expect_json("PATCH", RUN, json!({ "state": "failed" }))
        .await;

    airflow
        .client
        .mark_dag_run("etl", "run_1", "failed")
        .await
        .unwrap();
}

#[tokio::test]
async fn clear_dagrun_posts_a_real_clear() {
    let airflow = Airflow::v1().await;
    airflow
        .expect_json("POST", &format!("{RUN}/clear"), json!({ "dry_run": false }))
        .await;

    airflow.client.clear_dagrun("etl", "run_1").await.unwrap();
}

#[tokio::test]
async fn trigger_dag_run_without_a_date_leaves_it_out() {
    let airflow = Airflow::v1().await;
    airflow
        .expect_json("POST", "/api/v1/dags/etl/dagRuns", json!({}))
        .await;

    airflow
        .client
        .trigger_dag_run("etl", None, None)
        .await
        .unwrap();
}

#[tokio::test]
async fn trigger_dag_run_sends_the_date_and_conf() {
    let airflow = Airflow::v1().await;
    airflow
        .expect_json(
            "POST",
            "/api/v1/dags/etl/dagRuns",
            json!({ "logical_date": "2026-01-01T00:00:00Z", "conf": { "day": "monday" } }),
        )
        .await;

    airflow
        .client
        .trigger_dag_run(
            "etl",
            Some("2026-01-01T00:00:00Z"),
            Some(json!({ "day": "monday" })),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn get_dag_stats_joins_dag_ids_with_commas() {
    let airflow = Airflow::v1().await;
    airflow
        .get_with_query(
            "/api/v1/dagStats",
            &[("dag_ids", "etl,report")],
            json!({
                "dags": [{ "dag_id": "etl", "stats": [{ "state": "queued", "count": 1 }] }],
                "total_entries": 1,
            }),
        )
        .await;

    let stats = airflow
        .client
        .get_dag_stats(vec!["etl", "report"])
        .await
        .unwrap();

    assert_eq!(stats.dags[0].stats[0].state, DagRunState::Queued);
}

#[tokio::test]
async fn list_tasks_reads_the_task_graph() {
    let airflow = Airflow::v1().await;
    airflow
        .get(
            "/api/v1/dags/etl/tasks",
            json!({
                "tasks": [{ "task_id": "extract", "downstream_task_ids": ["load"] }, { "task_id": "load" }],
                "total_entries": 2,
            }),
        )
        .await;

    let list = airflow.client.list_tasks("etl").await.unwrap();

    assert_eq!(list.tasks[0].downstream_task_ids, vec!["load".to_string()]);
    assert_eq!(list.tasks[1].downstream_task_ids, Vec::<String>::new());
}

#[tokio::test]
async fn list_task_instances_reads_every_page() {
    let airflow = Airflow::v1().await;
    let first: Vec<Value> = (0..100)
        .map(|i| task_instance(&format!("task_{i:03}"), -1, "success"))
        .collect();
    airflow
        .get_with_query(
            &format!("{RUN}/taskInstances"),
            &[("limit", "100"), ("offset", "0")],
            task_instances(&first, 101),
        )
        .await;
    airflow
        .get_with_query(
            &format!("{RUN}/taskInstances"),
            &[("limit", "100"), ("offset", "100")],
            task_instances(&[task_instance("load", 3, "running")], 101),
        )
        .await;

    let list = airflow
        .client
        .list_task_instances("etl", "run_1")
        .await
        .unwrap();

    assert_eq!(list.task_instances.len(), 101);
    let from_second_page = list.task_instances.last().unwrap();
    assert_eq!(from_second_page.map_index, 3);
    assert_eq!(from_second_page.state, Some(TaskInstanceState::Running));
}

#[tokio::test]
async fn list_task_instance_tries_of_a_mapped_task_uses_its_map_index() {
    let airflow = Airflow::v1().await;
    airflow
        .get(
            &format!("{TASK}/3/tries"),
            json!({
                "task_instances": [{
                    "task_id": "load",
                    "dag_id": "etl",
                    "dag_run_id": "run_1",
                    "start_date": "2026-01-01T00:00:00Z",
                    "end_date": "2026-01-01T00:01:00Z",
                    "duration": 60.0,
                    "state": "failed",
                    "try_number": 1,
                    "map_index": 3,
                }],
                "total_entries": 1,
            }),
        )
        .await;

    let tries = airflow
        .client
        .list_task_instance_tries("etl", "run_1", "load", 3)
        .await
        .unwrap();

    assert_eq!(tries.len(), 1);
    assert_eq!(tries[0].try_number, 1);
}

#[tokio::test]
async fn mark_task_instance_of_a_mapped_task_patches_its_map_index() {
    let airflow = Airflow::v1().await;
    airflow
        .expect_json(
            "PATCH",
            &format!("{TASK}/3"),
            json!({ "new_state": "success", "dry_run": false }),
        )
        .await;

    airflow
        .client
        .mark_task_instance("etl", "run_1", "load", 3, "success")
        .await
        .unwrap();
}

#[tokio::test]
async fn clear_task_instance_of_a_mapped_task_clears_every_map_index() {
    let airflow = Airflow::v1().await;
    airflow
        .expect_json(
            "POST",
            "/api/v1/dags/etl/clearTaskInstances",
            json!({
                "dry_run": false,
                "task_ids": ["load"],
                "dag_run_id": "run_1",
                "include_downstream": true,
                "only_failed": false,
                "reset_dag_runs": true,
            }),
        )
        .await;

    airflow
        .client
        .clear_task_instance("etl", "run_1", "load", 3)
        .await
        .unwrap();
}

#[tokio::test]
async fn get_task_logs_unpacks_the_host_and_line_tuples() {
    let airflow = Airflow::v1().await;
    airflow
        .get_with_query(
            &format!("{TASK}/logs/1"),
            &[("full_content", "true")],
            json!({ "content": "[('worker-1', 'hello\\nworld')]", "continuation_token": null }),
        )
        .await;

    let log = airflow
        .client
        .get_task_logs("etl", "run_1", "load", -1, 1)
        .await
        .unwrap();

    let request = airflow.only_request().await;
    assert_eq!(request.url.query(), Some("full_content=true"));
    assert!(log.content.contains("hello\nworld"), "{}", log.content);
}

#[tokio::test]
async fn list_task_instances_reads_past_a_server_page_limit() {
    // Airflow caps a page at its `maximum_page_limit`, here 30: every page
    // is short of the 100 asked for, yet more follow.
    let airflow = Airflow::v1().await;
    let first: Vec<Value> = (0..30)
        .map(|i| task_instance(&format!("task_{i:03}"), -1, "success"))
        .collect();
    let second: Vec<Value> = (30..45)
        .map(|i| task_instance(&format!("task_{i:03}"), -1, "success"))
        .collect();
    airflow
        .get_with_query(
            &format!("{RUN}/taskInstances"),
            &[("limit", "100"), ("offset", "0")],
            task_instances(&first, 45),
        )
        .await;
    airflow
        .get_with_query(
            &format!("{RUN}/taskInstances"),
            &[("limit", "100"), ("offset", "30")],
            task_instances(&second, 45),
        )
        .await;

    let list = airflow
        .client
        .list_task_instances("etl", "run_1")
        .await
        .unwrap();

    assert_eq!(list.task_instances.len(), 45);
}
