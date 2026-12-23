use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::model::dagruns::popup::mark::MarkState;
use super::model::taskinstances::popup::mark::MarkState as TaskMarkState;
use super::state::{App, Outcome};
use crate::airflow::model::common::{DagId, DagRunId, OpenItem, TaskId};
use anyhow::Result;
use tokio::sync::mpsc::Receiver;
use tokio::task::{Id, JoinSet};

mod browser;
mod dagruns;
mod dags;
mod logs;
mod taskinstances;
mod tasks;

#[derive(Debug)]
pub struct Dispatcher {
    app: Arc<Mutex<App>>,
}

#[derive(Debug)]
pub enum WorkerMessage {
    UpdateDagsAndStats,
    ToggleDag {
        dag_id: DagId,
        is_paused: bool,
    },
    UpdateDagRuns {
        dag_id: DagId,
    },
    UpdateTaskInstances {
        dag_id: DagId,
        dag_run_id: DagRunId,
    },
    GetDagCode {
        dag_id: DagId,
    },
    GetDagParams {
        dag_id: DagId,
    },
    ClearDagRun {
        dag_run_id: DagRunId,
        dag_id: DagId,
    },
    UpdateTaskLogs {
        dag_id: DagId,
        dag_run_id: DagRunId,
        task_id: TaskId,
        /// `-1` for unmapped tasks, as in the Airflow API.
        map_index: i64,
        task_try: u32,
    },
    MarkDagRun {
        dag_run_id: DagRunId,
        dag_id: DagId,
        status: MarkState,
    },
    ClearTaskInstance {
        task_id: TaskId,
        map_index: i64,
        dag_id: DagId,
        dag_run_id: DagRunId,
    },
    MarkTaskInstance {
        task_id: TaskId,
        map_index: i64,
        dag_id: DagId,
        dag_run_id: DagRunId,
        status: TaskMarkState,
    },
    TriggerDagRun {
        dag_id: DagId,
        conf: Option<serde_json::Value>,
    },
    UpdateTasks {
        dag_id: DagId,
    },
    ShowDagGraph {
        dag_id: DagId,
        dag_run_id: DagRunId,
    },
    OpenItem(OpenItem),
    /// Open the web UI of the environment at `endpoint`, active or not.
    OpenEnvironment {
        name: String,
        endpoint: String,
    },
}

/// A message bound to the environment that was active when it was sent, so a
/// later environment switch cannot redirect it.
#[derive(Debug)]
pub struct Request {
    pub environment: Option<String>,
    pub message: WorkerMessage,
}

impl Request {
    /// Refreshes for the same data in the same environment are duplicates;
    /// the same refresh for another environment is not.
    ///
    /// The environment and the message's key stay separate fields, so no
    /// environment name can make one request look like another.
    fn dedup_key(&self) -> Option<(String, String)> {
        let key = self.message.dedup_key()?;
        Some((self.environment.clone().unwrap_or_default(), key))
    }
}

impl WorkerMessage {
    /// Returns a dedup key for periodic refresh messages.
    /// One-off user actions (mark, clear, trigger, toggle, etc.) return `None`
    /// so they are never deduplicated.
    pub(crate) fn dedup_key(&self) -> Option<String> {
        match self {
            Self::UpdateDagsAndStats => Some("UpdateDagsAndStats".to_string()),
            Self::UpdateDagRuns { dag_id } => Some(format!("UpdateDagRuns:{dag_id}")),
            Self::UpdateTaskInstances { dag_id, dag_run_id } => {
                Some(format!("UpdateTaskInstances:{dag_id}:{dag_run_id}"))
            }
            Self::UpdateTaskLogs {
                dag_id,
                dag_run_id,
                task_id,
                map_index,
                ..
            } => Some(format!(
                "UpdateTaskLogs:{dag_id}:{dag_run_id}:{task_id}:{map_index}"
            )),
            Self::UpdateTasks { dag_id } => Some(format!("UpdateTasks:{dag_id}")),
            // Params are stored without a `FetchTicket`, so two requests for
            // one DAG must not overlap: the older answer could arrive last
            // and replace the newer schema.
            Self::GetDagParams { dag_id } => Some(format!("GetDagParams:{dag_id}")),
            // One-off operations should never be deduplicated
            _ => None,
        }
    }
}

impl Dispatcher {
    pub const fn new(app: Arc<Mutex<App>>) -> Self {
        Self { app }
    }

    pub async fn run(self, mut rx: Receiver<Request>) -> Result<()> {
        let mut tasks = JoinSet::new();
        // The dedup keys of the running tasks that have one
        let mut in_flight: HashMap<Id, (String, String)> = HashMap::new();

        // Process messages until the channel is closed (recv returns None)
        loop {
            let request = tokio::select! {
                // Finished tasks go first, so their keys never block a new request
                biased;
                // With no tasks this is `None`, and only the channel is awaited
                Some(result) = tasks.join_next_with_id() => {
                    let id = match result {
                        Ok((id, ())) => id,
                        Err(e) => {
                            log::error!("Task panicked: {e}");
                            e.id()
                        }
                    };
                    in_flight.remove(&id);
                    continue;
                }
                request = rx.recv() => request,
            };
            let Some(request) = request else { break };
            let dedup_key = request.dedup_key();

            // Skip if an identical periodic request is already in flight
            if let Some(ref key) = dedup_key {
                if in_flight.values().any(|running| running == key) {
                    log::debug!("Skipping duplicate in-flight message: {key:?}");
                    continue;
                }
            }

            // Spawn each message processing as a concurrent task
            let app = Arc::clone(&self.app);
            let task = tasks.spawn(async move {
                if let Err(e) = process_message(app, request).await {
                    log::error!("Error processing message: {e}");
                }
            });
            if let Some(key) = dedup_key {
                in_flight.insert(task.id(), key);
            }
        }

        // Channel closed, await all spawned tasks to finish for graceful shutdown
        while let Some(result) = tasks.join_next().await {
            if let Err(e) = result {
                log::error!("Task panicked during shutdown: {e}");
            }
        }

        Ok(())
    }
}

/// Hand a result to the app, which decides what reaches the screen; see
/// [`App::receive`]. Handlers report through this and never touch panels.
fn report(app: &Arc<Mutex<App>>, environment: &str, outcome: Outcome) {
    app.lock().unwrap().receive(environment, outcome);
}

/// Counts a request as in flight, so the UI shows it is loading, until dropped.
struct InFlight(Arc<Mutex<App>>);

impl InFlight {
    fn start(app: &Arc<Mutex<App>>) -> Self {
        app.lock().unwrap().requests_in_flight += 1;
        Self(Arc::clone(app))
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        // A poisoned lock means the app is going down; do not panic in a drop.
        if let Ok(mut app) = self.0.lock() {
            app.requests_in_flight -= 1;
        }
    }
}

/// Processes a single worker message. This function is spawned as an ephemeral task
/// by the Dispatcher, allowing multiple API requests to run in parallel.
async fn process_message(app: Arc<Mutex<App>>, request: Request) -> Result<()> {
    let Request {
        environment,
        message,
    } = request;
    if let WorkerMessage::OpenEnvironment { name, endpoint } = &message {
        browser::handle_open_environment(&app, name, endpoint);
        return Ok(());
    }
    let _in_flight = InFlight::start(&app);

    // Use the client of the environment the message was sent from, so results
    // and actions go there even if the user has switched environments since.
    let client = {
        let app = app.lock().unwrap();
        environment
            .as_deref()
            .and_then(|env| app.environment_state.environments.get(env))
            .map(|env| Arc::clone(&env.client))
    };

    let (Some(client), Some(env_name)) = (client, environment) else {
        app.lock()
            .unwrap()
            .show_error(vec!["No active environment selected".into()]);
        return Ok(());
    };

    // The ticket orders this request's result against the user's pending
    // changes, so it is taken before the request starts.
    let ticket = app.lock().unwrap().environment_state.begin_fetch(&env_name);

    match message {
        // DAG operations
        WorkerMessage::UpdateDagsAndStats => {
            dags::handle_update_dags_and_stats(&app, &client, &ticket).await;
        }
        WorkerMessage::ToggleDag { dag_id, is_paused } => {
            dags::handle_toggle_dag(&app, &client, &dag_id, is_paused, &env_name).await;
        }
        WorkerMessage::GetDagCode { dag_id } => {
            dags::handle_get_dag_code(&app, &client, &dag_id, &env_name).await;
        }
        WorkerMessage::GetDagParams { dag_id } => {
            dags::handle_get_dag_params(&app, &client, &dag_id, &env_name).await;
        }
        // DAG run operations
        WorkerMessage::UpdateDagRuns { dag_id, .. } => {
            dagruns::handle_update_dag_runs(&app, &client, &dag_id, &ticket).await;
        }
        WorkerMessage::ClearDagRun { dag_run_id, dag_id } => {
            dagruns::handle_clear_dag_run(&app, &client, &dag_id, &dag_run_id, &env_name).await;
        }
        WorkerMessage::MarkDagRun {
            dag_run_id,
            dag_id,
            status,
        } => {
            dagruns::handle_mark_dag_run(&app, &client, &dag_id, &dag_run_id, status, &env_name)
                .await;
        }
        WorkerMessage::TriggerDagRun { dag_id, conf } => {
            dagruns::handle_trigger_dag_run(&app, &client, &dag_id, &env_name, conf).await;
        }
        // Task instance operations
        WorkerMessage::UpdateTaskInstances {
            dag_id, dag_run_id, ..
        } => {
            taskinstances::handle_update_task_instances(
                &app,
                &client,
                &dag_id,
                &dag_run_id,
                &ticket,
            )
            .await;
        }
        WorkerMessage::ClearTaskInstance {
            task_id,
            map_index,
            dag_id,
            dag_run_id,
        } => {
            taskinstances::handle_clear_task_instance(
                &app,
                &client,
                &dag_id,
                &dag_run_id,
                &task_id,
                map_index,
                &env_name,
            )
            .await;
        }
        WorkerMessage::MarkTaskInstance {
            task_id,
            map_index,
            dag_id,
            dag_run_id,
            status,
        } => {
            taskinstances::handle_mark_task_instance(
                &app,
                &client,
                &dag_id,
                &dag_run_id,
                &task_id,
                map_index,
                status,
                &env_name,
            )
            .await;
        }
        // Log operations
        WorkerMessage::UpdateTaskLogs {
            dag_id,
            dag_run_id,
            task_id,
            map_index,
            task_try,
        } => {
            logs::handle_update_task_logs(
                &app,
                &client,
                &dag_id,
                &dag_run_id,
                &task_id,
                map_index,
                task_try,
                &ticket,
            )
            .await;
        }
        // Task operations
        WorkerMessage::UpdateTasks { dag_id } => {
            tasks::handle_update_tasks(&app, &client, &dag_id, &ticket).await;
        }
        WorkerMessage::ShowDagGraph { dag_id, dag_run_id } => {
            tasks::handle_show_dag_graph(&app, &client, &dag_id, &dag_run_id, &env_name).await;
        }
        // Browser operations
        WorkerMessage::OpenItem(item) => {
            browser::handle_open_item(&app, &client, &item, &env_name);
        }
        WorkerMessage::OpenEnvironment { .. } => unreachable!("handled before the client lookup"),
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use flowrs_config::FlowrsConfig;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::mpsc::channel;
    use tokio::time::{sleep, timeout};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[test]
    fn the_app_is_loading_until_the_last_request_finishes() {
        let app = App::new(FlowrsConfig::parse_toml("").unwrap());
        let app = Arc::new(Mutex::new(app));
        let is_loading = || app.lock().unwrap().is_loading();
        assert!(!is_loading(), "nothing requested yet");

        let slow = InFlight::start(&app);
        let quick = InFlight::start(&app);
        drop(quick);
        assert!(is_loading(), "a request is still running");

        drop(slow);
        assert!(!is_loading());
    }

    fn refresh_for(environment: &str) -> Request {
        Request {
            environment: Some(environment.to_string()),
            message: WorkerMessage::UpdateDagsAndStats,
        }
    }

    #[test]
    fn refreshes_for_different_environments_are_not_duplicates() {
        assert_ne!(
            refresh_for("prod").dedup_key(),
            refresh_for("dev").dedup_key()
        );
        assert_eq!(
            refresh_for("prod").dedup_key(),
            refresh_for("prod").dedup_key()
        );
    }

    #[test]
    fn param_requests_for_one_dag_do_not_overlap() {
        let params_for = |environment: &str, dag_id: &str| Request {
            environment: Some(environment.to_string()),
            message: WorkerMessage::GetDagParams {
                dag_id: dag_id.into(),
            },
        };

        assert_eq!(
            params_for("prod", "a").dedup_key(),
            params_for("prod", "a").dedup_key()
        );
        assert_ne!(
            params_for("prod", "a").dedup_key(),
            params_for("prod", "b").dedup_key()
        );
        assert_ne!(
            params_for("prod", "a").dedup_key(),
            params_for("dev", "a").dedup_key()
        );
    }

    #[test]
    fn an_environment_name_cannot_make_two_requests_look_alike() {
        let params = Request {
            environment: Some("e".to_string()),
            message: WorkerMessage::GetDagParams { dag_id: "d".into() },
        };
        let tasks = Request {
            environment: Some("e:GetDagParams".to_string()),
            message: WorkerMessage::UpdateTasks { dag_id: "d".into() },
        };
        let colliding = Request {
            environment: Some("e".to_string()),
            message: WorkerMessage::UpdateTasks { dag_id: "x".into() },
        };

        assert_ne!(params.dedup_key(), tasks.dedup_key());
        assert_ne!(params.dedup_key(), colliding.dedup_key());
    }

    /// The answer to `GET /api/v1/dags/{dag_id}/tasks`: one task.
    const TASKS: &str =
        r#"{"tasks": [{"task_id": "load", "downstream_task_ids": []}], "total_entries": 1}"#;

    /// Accept the next request, leaving it unanswered.
    async fn accept(listener: &TcpListener) -> TcpStream {
        let (mut connection, _) = listener.accept().await.unwrap();
        let read = connection.read(&mut [0; 4096]).await.unwrap();
        assert!(read > 0, "the client closed the connection");
        connection
    }

    /// Answer an accepted request with `TASKS`.
    async fn answer(connection: &mut TcpStream) {
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{TASKS}",
            TASKS.len()
        );
        connection.write_all(response.as_bytes()).await.unwrap();
    }

    /// An app whose active environment, `prod`, is the server at `endpoint`.
    fn app_for(endpoint: &str) -> Arc<Mutex<App>> {
        let config = FlowrsConfig::parse_toml(&format!(
            r#"
            [[servers]]
            name = "prod"
            endpoint = "{endpoint}"
            [servers.auth.Basic]
            username = "airflow"
            password = "airflow"
            "#
        ))
        .unwrap();
        let prod = config.servers[0].clone();
        let mut app = App::new(config);
        app.environment_state.activate(&prod).unwrap();
        Arc::new(Mutex::new(app))
    }

    fn tasks_of(dag_id: &str) -> Request {
        Request {
            environment: Some("prod".to_string()),
            message: WorkerMessage::UpdateTasks {
                dag_id: dag_id.into(),
            },
        }
    }

    fn has_tasks(app: &Arc<Mutex<App>>, dag_id: &str) -> bool {
        let app = app.lock().unwrap();
        app.environment_state.task_graph(&dag_id.into()).is_some()
    }

    #[tokio::test]
    async fn closing_the_channel_waits_for_running_requests() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let app = app_for(&format!("http://{}", server.local_addr().unwrap()));
        let (tx, rx) = channel(10);
        let mut worker = tokio::spawn(Dispatcher::new(Arc::clone(&app)).run(rx));

        let scenario = async {
            tx.send(tasks_of("slow")).await.unwrap();
            let mut slow = accept(&server).await;
            tx.send(tasks_of("fast")).await.unwrap();
            let mut fast = accept(&server).await;
            answer(&mut fast).await;
            while !has_tasks(&app, "fast") {
                sleep(Duration::from_millis(5)).await;
            }

            drop(tx);
            let stopped = timeout(Duration::from_millis(50), &mut worker).await;
            assert!(stopped.is_err(), "stopped with a request still running");

            answer(&mut slow).await;
            worker.await.unwrap().unwrap();
            assert!(has_tasks(&app, "slow"));
        };
        timeout(Duration::from_secs(10), scenario).await.unwrap();
    }

    #[tokio::test]
    async fn a_refresh_runs_again_once_the_last_one_finished() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/dags/etl/tasks"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(TASKS, "application/json"))
            .mount(&server)
            .await;
        let (tx, rx) = channel(10);
        tokio::spawn(Dispatcher::new(app_for(&server.uri())).run(rx));

        let sent_twice = async {
            while server.received_requests().await.unwrap().len() < 2 {
                tx.send(tasks_of("etl")).await.unwrap();
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(Duration::from_secs(10), sent_twice).await.unwrap();
    }
}
