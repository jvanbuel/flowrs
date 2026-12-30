//! Airflow 3 (`/api/v2`).

use serde_json::{json, Value};

use wiremock::matchers::{header, method, path};
use wiremock::{Mock, ResponseTemplate};

use super::{login, Airflow};
use crate::airflow::model::common::{DagRunState, RunType, TaskInstanceState};

fn dag(dag_id: &str, is_paused: bool) -> Value {
    json!({
        "dag_id": dag_id,
        "dag_display_name": dag_id,
        "is_paused": is_paused,
        "is_stale": false,
        "last_parsed_time": null,
        "last_parse_duration": null,
        "last_expired": null,
        "bundle_name": null,
        "bundle_version": null,
        "relative_fileloc": null,
        "fileloc": format!("/dags/{dag_id}.py"),
        "description": null,
        "timetable_summary": null,
        "timetable_description": null,
        "tags": [],
        "max_active_tasks": 16,
        "max_active_runs": null,
        "max_consecutive_failed_dag_runs": 0,
        "has_task_concurrency_limits": false,
        "has_import_errors": false,
        "next_dagrun_logical_date": null,
        "next_dagrun_data_interval_start": null,
        "next_dagrun_data_interval_end": null,
        "next_dagrun_run_after": null,
        "owners": [],
        "file_token": "token",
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
        "queued_at": null,
        "start_date": null,
        "end_date": null,
        "duration": null,
        "data_interval_start": null,
        "data_interval_end": null,
        "run_after": "2026-01-01T00:00:00Z",
        "last_scheduling_decision": null,
        "run_type": "manual",
        "state": state,
        "triggered_by": null,
        "triggering_user_name": null,
        "conf": null,
        "note": null,
        "bundle_version": null,
    })
}

fn task_instance(task_id: &str, map_index: i64, state: &str) -> Value {
    json!({
        "id": format!("{task_id}-{map_index}"),
        "task_id": task_id,
        "dag_id": "etl",
        "dag_run_id": "run_1",
        "map_index": map_index,
        "logical_date": null,
        "run_after": "2026-01-01T00:00:00Z",
        "start_date": null,
        "end_date": null,
        "duration": null,
        "state": state,
        "try_number": 1,
        "max_tries": 0,
        "task_display_name": null,
        "hostname": null,
        "unixname": null,
        "pool": "default_pool",
        "pool_slots": 1,
        "queue": null,
        "priority_weight": null,
        "operator": null,
        "operator_name": null,
        "queued_when": null,
        "scheduled_when": null,
        "pid": null,
        "executor": null,
        "executor_config": "{}",
        "note": null,
        "rendered_map_index": null,
        "rendered_fields": {},
        "trigger": null,
        "triggerer_job": null,
        "dag_version": null,
    })
}

fn task_instances(task_instances: &[Value], total_entries: usize) -> Value {
    json!({ "task_instances": task_instances, "total_entries": total_entries })
}

const RUN: &str = "/api/v2/dags/etl/dagRuns/run_1";
const TASK: &str = "/api/v2/dags/etl/dagRuns/run_1/taskInstances/load";

#[tokio::test]
async fn list_dags_reads_every_page() {
    let airflow = Airflow::v2().await;
    let first: Vec<Value> = (0..50)
        .map(|i| dag(&format!("dag_{i:02}"), false))
        .collect();
    airflow
        .get_with_query(
            "/api/v2/dags",
            &[("limit", "50"), ("offset", "0")],
            dags(&first, 51),
        )
        .await;
    airflow
        .get_with_query(
            "/api/v2/dags",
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
async fn toggle_dag_sends_the_opposite_of_the_current_state() {
    let airflow = Airflow::v2().await;
    airflow
        .expect_json("PATCH", "/api/v2/dags/etl", json!({ "is_paused": true }))
        .await;

    airflow.client.toggle_dag("etl", false).await.unwrap();
}

#[tokio::test]
async fn get_dag_code_reads_the_source_by_dag_id() {
    let airflow = Airflow::v2().await;
    airflow
        .get(
            "/api/v2/dagSources/etl",
            json!({ "content": "print('hi')", "dag_id": "etl", "version_number": 1 }),
        )
        .await;
    let list = dags(&[dag("etl", false)], 1);
    airflow.get("/api/v2/dags", list).await;
    let dag = airflow.client.list_dags().await.unwrap().dags.remove(0);

    let code = airflow.client.get_dag_code(&dag).await.unwrap();

    assert_eq!(code, "print('hi')");
}

#[tokio::test]
async fn get_dag_params_reads_params_from_the_details() {
    let airflow = Airflow::v2().await;
    airflow
        .get(
            "/api/v2/dags/etl/details",
            json!({ "dag_id": "etl", "params": { "day": { "value": "monday" } } }),
        )
        .await;

    let params = airflow.client.get_dag_params("etl").await.unwrap();

    assert_eq!(params, Some(json!({ "day": { "value": "monday" } })));
}

#[tokio::test]
async fn get_dag_params_is_none_without_params() {
    let airflow = Airflow::v2().await;
    airflow
        .get("/api/v2/dags/etl/details", json!({ "dag_id": "etl" }))
        .await;

    let params = airflow.client.get_dag_params("etl").await.unwrap();

    assert_eq!(params, None);
}

#[tokio::test]
async fn list_dagruns_asks_for_the_newest_fifty() {
    let airflow = Airflow::v2().await;
    airflow
        .get_with_query(
            "/api/v2/dags/etl/dagRuns",
            &[("order_by", "-run_after"), ("limit", "50")],
            json!({ "dag_runs": [dag_run("etl", "run_1", "failed")], "total_entries": 1 }),
        )
        .await;

    let list = airflow.client.list_dagruns("etl", None, 50).await.unwrap();

    let run = &list.dag_runs[0];
    assert_eq!(run.dag_run_id.as_ref(), "run_1");
    assert_eq!(run.state, DagRunState::Failed);
    assert_eq!(run.run_type, RunType::Manual);
}

#[tokio::test]
async fn an_unknown_dag_run_state_still_loads() {
    let airflow = Airflow::v2().await;
    airflow
        .get(
            "/api/v2/dags/etl/dagRuns",
            json!({ "dag_runs": [dag_run("etl", "run_1", "paused_by_a_new_airflow")], "total_entries": 1 }),
        )
        .await;

    let list = airflow.client.list_dagruns("etl", None, 50).await.unwrap();

    assert_eq!(list.dag_runs[0].state, DagRunState::Unknown);
}

#[tokio::test]
async fn list_dagruns_reads_pages_up_to_the_limit() {
    // The server caps a page at 60, and a run that started after the first
    // page moved `run_059` onto the second one.
    let airflow = Airflow::v2().await;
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
                "/api/v2/dags/etl/dagRuns",
                &[
                    ("order_by", "-run_after"),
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
async fn list_dagruns_stops_at_a_page_with_nothing_new() {
    // Runs that keep starting move `run_1` onto every next page.
    let airflow = Airflow::v2().await;
    for (limit, offset, runs) in [
        ("3", "0", vec!["run_0", "run_1"]),
        ("1", "2", vec!["run_1"]),
    ] {
        let runs: Vec<Value> = runs
            .iter()
            .map(|id| dag_run("etl", id, "success"))
            .collect();
        airflow
            .get_with_query(
                "/api/v2/dags/etl/dagRuns",
                &[("limit", limit), ("offset", offset)],
                json!({ "dag_runs": runs, "total_entries": 312 }),
            )
            .await;
    }

    let list = airflow.client.list_dagruns("etl", None, 3).await.unwrap();

    assert_eq!(list.dag_runs.len(), 2);
}

#[tokio::test]
async fn list_dagruns_in_a_state_has_the_server_filter_and_count() {
    let airflow = Airflow::v2().await;
    airflow
        .get_with_query(
            "/api/v2/dags/etl/dagRuns",
            &[
                ("order_by", "-run_after"),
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
    let airflow = Airflow::v2().await;
    airflow
        .get_with_query(
            "/api/v2/dags/~/dagRuns",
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
    let airflow = Airflow::v2().await;
    airflow
        .expect_json("PATCH", RUN, json!({ "state": "success" }))
        .await;

    airflow
        .client
        .mark_dag_run("etl", "run_1", "success")
        .await
        .unwrap();
}

#[tokio::test]
async fn clear_dagrun_posts_a_real_clear() {
    let airflow = Airflow::v2().await;
    airflow
        .expect_json("POST", &format!("{RUN}/clear"), json!({ "dry_run": false }))
        .await;

    airflow.client.clear_dagrun("etl", "run_1").await.unwrap();
}

#[tokio::test]
async fn trigger_dag_run_sends_the_date_and_conf() {
    let airflow = Airflow::v2().await;
    airflow
        .expect_json(
            "POST",
            "/api/v2/dags/etl/dagRuns",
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
async fn trigger_dag_run_without_a_date_sends_null() {
    let airflow = Airflow::v2().await;
    airflow
        .expect_json(
            "POST",
            "/api/v2/dags/etl/dagRuns",
            json!({ "logical_date": null }),
        )
        .await;

    airflow
        .client
        .trigger_dag_run("etl", None, None)
        .await
        .unwrap();
}

#[tokio::test]
async fn get_dag_stats_repeats_dag_ids() {
    let airflow = Airflow::v2().await;
    airflow
        .get(
            "/api/v2/dagStats",
            json!({
                "dags": [{ "dag_id": "etl", "stats": [{ "state": "running", "count": 2 }] }],
                "total_entries": 1,
            }),
        )
        .await;

    let stats = airflow
        .client
        .get_dag_stats(vec!["etl", "report"])
        .await
        .unwrap();

    let request = airflow.only_request().await;
    assert_eq!(request.url.query(), Some("dag_ids=etl&dag_ids=report"));
    assert_eq!(stats.dags[0].stats[0].state, DagRunState::Running);
    assert_eq!(stats.dags[0].stats[0].count, 2);
}

#[tokio::test]
async fn list_tasks_reads_the_task_graph() {
    let airflow = Airflow::v2().await;
    airflow
        .get(
            "/api/v2/dags/etl/tasks",
            json!({
                "tasks": [
                    { "task_id": "extract", "downstream_task_ids": ["load"] },
                    { "task_id": "load", "downstream_task_ids": [] },
                ],
                "total_entries": 2,
            }),
        )
        .await;

    let list = airflow.client.list_tasks("etl").await.unwrap();

    assert_eq!(list.tasks[0].task_id, "extract");
    assert_eq!(list.tasks[0].downstream_task_ids, vec!["load".to_string()]);
}

#[tokio::test]
async fn list_task_instances_reads_every_page() {
    let airflow = Airflow::v2().await;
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
            task_instances(&[task_instance("load", 3, "up_for_retry")], 101),
        )
        .await;

    let list = airflow
        .client
        .list_task_instances("etl", "run_1")
        .await
        .unwrap();

    assert_eq!(list.task_instances.len(), 101);
    let from_second_page = list.task_instances.last().unwrap();
    assert_eq!(from_second_page.task_id.as_ref(), "load");
    assert_eq!(from_second_page.map_index, 3);
    assert_eq!(from_second_page.state, Some(TaskInstanceState::UpForRetry));
}

#[tokio::test]
async fn list_task_instance_tries_of_a_mapped_task_uses_its_map_index() {
    let airflow = Airflow::v2().await;
    let mut try_one = task_instance("load", 3, "failed");
    try_one["start_date"] = json!("2026-01-01T00:00:00Z");
    try_one["end_date"] = json!("2026-01-01T00:01:00Z");
    airflow
        .get(
            &format!("{TASK}/3/tries"),
            json!({ "task_instances": [try_one], "total_entries": 1 }),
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
    let airflow = Airflow::v2().await;
    airflow
        .expect_json(
            "PATCH",
            &format!("{TASK}/3"),
            json!({ "new_state": "failed" }),
        )
        .await;

    airflow
        .client
        .mark_task_instance("etl", "run_1", "load", 3, "failed")
        .await
        .unwrap();
}

#[tokio::test]
async fn mark_task_instance_of_an_unmapped_task_leaves_out_the_map_index() {
    let airflow = Airflow::v2().await;
    airflow
        .expect_json("PATCH", TASK, json!({ "new_state": "success" }))
        .await;

    airflow
        .client
        .mark_task_instance("etl", "run_1", "load", -1, "success")
        .await
        .unwrap();
}

#[tokio::test]
async fn clear_task_instance_of_a_mapped_task_clears_only_its_map_index() {
    let airflow = Airflow::v2().await;
    airflow
        .expect_json(
            "POST",
            "/api/v2/dags/etl/clearTaskInstances",
            json!({
                "dry_run": false,
                "task_ids": [["load", 3]],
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
async fn get_task_logs_of_a_mapped_task_passes_the_map_index_as_a_query() {
    let airflow = Airflow::v2().await;
    airflow
        .get_with_query(
            &format!("{TASK}/logs/2"),
            &[("full_content", "true"), ("map_index", "3")],
            json!({ "content": [{ "event": "hello" }, { "event": "world" }], "continuation_token": null }),
        )
        .await;

    let log = airflow
        .client
        .get_task_logs("etl", "run_1", "load", 3, 2)
        .await
        .unwrap();

    assert!(log.content.contains("hello"), "{}", log.content);
    assert!(log.content.contains("world"), "{}", log.content);
}

#[tokio::test]
async fn get_task_logs_shows_time_level_and_message_and_keeps_the_traceback() {
    let airflow = Airflow::v2().await;
    airflow
        .get_with_query(
            &format!("{TASK}/logs/1"),
            &[("full_content", "true")],
            json!({ "content": [
                {
                    "timestamp": "2026-12-17T00:02:07Z", "level": "info", "event": "loaded",
                    "logger": "root", "filename": "load.py", "lineno": 54, "dag_id": "etl",
                    "task_id": "load", "run_id": "run_1", "ti_id": "x", "try_number": 1,
                    "map_index": -1, "rows": 5
                },
                {
                    "timestamp": "2026-12-17T00:02:08Z", "level": "error", "event": "Task failed",
                    "error_detail": [{
                        "exc_type": "ValueError", "exc_value": "bad row", "is_cause": false,
                        "frames": [{ "filename": "/dags/load.py", "lineno": 7, "name": "load" }]
                    }]
                }
            ], "continuation_token": null }),
        )
        .await;

    let log = airflow
        .client
        .get_task_logs("etl", "run_1", "load", -1, 1)
        .await
        .unwrap();

    assert_eq!(
        log.content,
        "2026-12-17T00:02:07Z \x1b[32mINFO\x1b[0m loaded rows=5\n\
         2026-12-17T00:02:08Z \x1b[31mERROR\x1b[0m Task failed\n\
         Traceback (most recent call last):\n  \
         File \"/dags/load.py\", line 7, in load\n\
         ValueError: bad row\n"
    );
}

#[tokio::test]
async fn an_error_status_carries_airflows_detail() {
    let airflow = Airflow::v2().await;
    wiremock::Mock::given(wiremock::matchers::method("PATCH"))
        .respond_with(
            wiremock::ResponseTemplate::new(409)
                .set_body_json(json!({ "detail": "DAG run is already running" })),
        )
        .mount(&airflow.server)
        .await;

    let error = airflow
        .client
        .mark_dag_run("etl", "run_1", "running")
        .await
        .unwrap_err();

    assert!(
        format!("{error:#}").contains("DAG run is already running"),
        "{error:#}"
    );
}

#[tokio::test]
async fn ids_with_url_characters_stay_in_their_path_segment() {
    let airflow = Airflow::v2().await;
    wiremock::Mock::given(wiremock::matchers::method("PATCH"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&airflow.server)
        .await;

    airflow
        .client
        .mark_dag_run("etl", "manual__2026-01-01T00:00:00+00:00 #1?%", "success")
        .await
        .unwrap();

    let request = airflow.only_request().await;
    assert_eq!(
        request.url.path(),
        "/api/v2/dags/etl/dagRuns/manual__2026-01-01T00:00:00+00:00%20%231%3F%25"
    );
    assert_eq!(request.url.query(), None);
}

#[tokio::test]
async fn an_endpoint_with_a_path_keeps_it() {
    let airflow = Airflow::start_at(flowrs_airflow::AirflowVersion::V3, "/team-a").await;
    airflow
        .get(
            "/team-a/api/v2/dags/etl/details",
            json!({ "dag_id": "etl", "params": {} }),
        )
        .await;

    let params = airflow.client.get_dag_params("etl").await.unwrap();

    assert_eq!(params, Some(json!({})));
}

#[tokio::test]
async fn an_endpoint_query_is_not_sent_with_requests() {
    let airflow =
        Airflow::start_at(flowrs_airflow::AirflowVersion::V3, "/?dag_ids=other#top").await;
    airflow
        .get(
            "/api/v2/dagStats",
            json!({ "dags": [], "total_entries": 0 }),
        )
        .await;

    airflow.client.get_dag_stats(vec!["etl"]).await.unwrap();

    let request = airflow.only_request().await;
    assert_eq!(request.url.query(), Some("dag_ids=etl"));
}

#[tokio::test]
async fn list_task_instances_reads_past_a_server_page_limit() {
    // Airflow caps a page at its `maximum_page_limit`, here 30: every page
    // is short of the 100 asked for, yet more follow.
    let airflow = Airflow::v2().await;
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

const DAG_STATS: &str = "/api/v2/dagStats";

/// The `Authorization` header of every request but the logins, in order.
async fn authorizations(airflow: &Airflow) -> Vec<String> {
    let requests = airflow.server.received_requests().await.unwrap();
    requests
        .iter()
        .filter(|request| request.url.path() != "/auth/token")
        .map(|request| request.headers["authorization"].to_str().unwrap().into())
        .collect()
}

#[tokio::test]
async fn a_username_and_password_log_in_once_for_all_requests() {
    let airflow = Airflow::v2().await;
    airflow
        .get(DAG_STATS, json!({ "dags": [], "total_entries": 0 }))
        .await;

    let (one, two) = tokio::join!(
        airflow.client.get_dag_stats(vec!["etl"]),
        airflow.client.get_dag_stats(vec!["etl"]),
    );
    one.unwrap();
    two.unwrap();

    assert_eq!(authorizations(&airflow).await, ["Bearer first"; 2]);
    let requests = airflow.server.received_requests().await.unwrap();
    let logins: Vec<Value> = requests
        .iter()
        .filter(|request| request.url.path() == "/auth/token")
        .map(|request| request.body_json().unwrap())
        .collect();
    assert_eq!(
        logins,
        [json!({ "username": "airflow", "password": "airflow" })]
    );
}

#[tokio::test]
async fn an_expired_login_is_renewed_and_the_request_sent_again() {
    let airflow = Airflow::v2().await;
    airflow
        .get(DAG_STATS, json!({ "dags": [], "total_entries": 0 }))
        .await;
    airflow.client.get_dag_stats(vec!["etl"]).await.unwrap();

    Mock::given(method("GET"))
        .and(path(DAG_STATS))
        .and(header("authorization", "Bearer first"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(1)
        .mount(&airflow.server)
        .await;
    Mock::given(path("/auth/token"))
        .respond_with(login("second"))
        .with_priority(1)
        .mount(&airflow.server)
        .await;
    airflow.client.get_dag_stats(vec!["etl"]).await.unwrap();

    assert_eq!(
        authorizations(&airflow).await,
        ["Bearer first", "Bearer first", "Bearer second"]
    );
}

#[tokio::test]
async fn a_wrong_password_is_reported_by_the_login() {
    let airflow = Airflow::v2().await;
    Mock::given(path("/auth/token"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "Invalid credentials" })),
        )
        .with_priority(1)
        .mount(&airflow.server)
        .await;

    let error = airflow
        .client
        .get_dag_stats(vec!["etl"])
        .await
        .unwrap_err()
        .to_string();

    assert!(
        error.contains("POST /auth/token") && error.contains("Invalid credentials"),
        "got: {error}"
    );
}

#[tokio::test]
async fn a_redirected_login_does_not_pass_on_the_password() {
    let airflow = Airflow::v2().await;
    let elsewhere = wiremock::MockServer::start().await;
    Mock::given(path("/auth/token"))
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", format!("{}/auth/token", elsewhere.uri())),
        )
        .with_priority(1)
        .mount(&airflow.server)
        .await;

    let error = airflow
        .client
        .get_dag_stats(vec!["etl"])
        .await
        .unwrap_err()
        .to_string();

    assert!(error.contains("redirects the login"), "got: {error}");
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}
