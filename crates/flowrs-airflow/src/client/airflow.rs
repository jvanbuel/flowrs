//! The Airflow REST operations flowrs uses, for Airflow 2 (`/api/v1`) and
//! Airflow 3 (`/api/v2`).
//!
//! Both versions share paths, paging and most request bodies. Where they
//! differ, the operation matches on [`AirflowVersion`] at that spot, so each
//! version difference is stated once, next to the request it changes.

use std::collections::HashSet;

use log::{debug, info};
use reqwest::{Method, RequestBuilder, Response, Url};
use serde::de::DeserializeOwned;

use super::base::BaseClient;
use super::model::{
    DagList, DagRunList, DagSource, DagStats, Log, TaskInstanceList, TaskInstanceTries, TaskList,
};
use super::{read_json, task_instance_path};
use crate::config::{AirflowConfig, AirflowVersion};
use crate::error::Result;

/// The most items to ask for at once: Airflow's default `maximum_page_limit`.
const MAX_PAGE_SIZE: usize = 100;

/// A client for one Airflow deployment.
#[derive(Debug)]
pub struct AirflowClient {
    base: BaseClient,
    version: AirflowVersion,
}

/// A list response that Airflow returns page by page.
trait Page: DeserializeOwned {
    type Item;
    fn into_parts(self) -> (Vec<Self::Item>, i64);
    fn from_parts(items: Vec<Self::Item>, total_entries: i64) -> Self;
}

impl Page for DagList {
    type Item = super::model::Dag;
    fn into_parts(self) -> (Vec<Self::Item>, i64) {
        (self.dags, self.total_entries)
    }
    fn from_parts(dags: Vec<Self::Item>, total_entries: i64) -> Self {
        Self {
            dags,
            total_entries,
        }
    }
}

impl Page for TaskInstanceList {
    type Item = super::model::TaskInstance;
    fn into_parts(self) -> (Vec<Self::Item>, i64) {
        (self.task_instances, self.total_entries)
    }
    fn from_parts(task_instances: Vec<Self::Item>, total_entries: i64) -> Self {
        Self {
            task_instances,
            total_entries,
        }
    }
}

impl AirflowClient {
    pub fn new(config: AirflowConfig) -> Result<Self> {
        let version = config.version.clone();
        Ok(Self {
            base: BaseClient::new(config)?,
            version,
        })
    }

    /// The Airflow major version this client speaks to.
    pub const fn version(&self) -> &AirflowVersion {
        &self.version
    }

    /// The base URL of the Airflow deployment this client talks to.
    pub const fn endpoint(&self) -> &Url {
        self.base.endpoint()
    }

    /// Start a request to the API path made of `segments`, each of which is
    /// percent-encoded on its own.
    async fn request(
        &self,
        method: Method,
        segments: &[impl AsRef<str>],
    ) -> Result<RequestBuilder> {
        self.base
            .base_api(method, self.version.api_path(), segments)
            .await
    }

    async fn execute(&self, request: RequestBuilder) -> Result<Response> {
        self.base.execute(request).await
    }

    /// Fetch every page of a list, `page_size` items at a time.
    async fn fetch_all<P: Page>(
        &self,
        segments: &[&str],
        page_size: usize,
        context: &str,
    ) -> Result<P> {
        let mut items = Vec::new();
        let mut total_entries;
        loop {
            let request = self.request(Method::GET, segments).await?.query(&[
                ("limit", page_size.to_string()),
                ("offset", items.len().to_string()),
            ]);
            let response = self.execute(request).await?;
            let page: P = read_json(response, context).await?;
            let (page_items, total) = page.into_parts();
            total_entries = total;
            let fetched = page_items.len();
            items.extend(page_items);
            debug!(
                "Fetched {fetched} for {context}, {} of {total}",
                items.len()
            );

            // A short page is not the end: a server whose page size limit is
            // below `page_size` sends short pages throughout. Stop once the
            // total is reached, or at an empty page in case the total was wrong.
            let total = usize::try_from(total).unwrap_or(usize::MAX);
            if fetched == 0 || items.len() >= total {
                break;
            }
        }
        info!("Fetched {} for {context}", items.len());
        Ok(P::from_parts(items, total_entries))
    }

    pub async fn fetch_dags(&self) -> Result<DagList> {
        self.fetch_all(&["dags"], 50, "DAGs response").await
    }

    pub async fn patch_dag_pause(&self, dag_id: &str, is_paused: bool) -> Result<()> {
        let mut request = self.request(Method::PATCH, &["dags", dag_id]).await?;
        if self.version == AirflowVersion::V2 {
            request = request.query(&[("update_mask", "is_paused")]);
        }
        let request = request.json(&serde_json::json!({"is_paused": !is_paused}));
        self.execute(request).await?;
        Ok(())
    }

    /// The source code of a DAG. Airflow 2 identifies the source file by the
    /// DAG's `file_token`, Airflow 3 by its id.
    pub async fn fetch_dag_code(&self, dag_id: &str, file_token: &str) -> Result<String> {
        match self.version {
            AirflowVersion::V2 => {
                let request = self
                    .request(Method::GET, &["dagSources", file_token])
                    .await?;
                Ok(self.execute(request).await?.text().await?)
            }
            AirflowVersion::V3 => {
                let request = self.request(Method::GET, &["dagSources", dag_id]).await?;
                let response = self.execute(request).await?;
                let source: DagSource = read_json(response, "DAG source response").await?;
                Ok(source.content)
            }
        }
    }

    pub async fn fetch_dag_params(&self, dag_id: &str) -> Result<Option<serde_json::Value>> {
        // `params` lives on the details endpoint; the plain `dags/{dag_id}`
        // response does not include it.
        let request = self
            .request(Method::GET, &["dags", dag_id, "details"])
            .await?;
        let response = self.execute(request).await?;
        let body: serde_json::Value = read_json(response, "DAG details response").await?;
        Ok(body.get("params").cloned())
    }

    /// The `limit` most recent runs of a DAG, or of its runs in `state`.
    ///
    /// `total_entries` counts every run that matches, not only those returned.
    /// Airflow 3 rejects a `state` it does not know.
    pub async fn fetch_dagruns(
        &self,
        dag_id: &str,
        state: Option<&str>,
        limit: usize,
    ) -> Result<DagRunList> {
        let newest_first = match self.version {
            AirflowVersion::V2 => "-execution_date",
            AirflowVersion::V3 => "-run_after",
        };
        let mut dag_runs = Vec::new();
        let mut seen = HashSet::new();
        let mut received = 0;
        loop {
            let page_size = (limit - dag_runs.len()).min(MAX_PAGE_SIZE);
            let request = self
                .request(Method::GET, &["dags", dag_id, "dagRuns"])
                .await?
                .query(&[("order_by", newest_first)])
                .query(&[("limit", page_size), ("offset", received)]);
            let request = match state {
                Some(state) => request.query(&[("state", state)]),
                None => request,
            };
            let response = self.execute(request).await?;
            let page: DagRunList = read_json(response, "DAG runs response").await?;
            received += page.dag_runs.len();
            let had = dag_runs.len();
            // A run that starts between two pages moves the others down, so
            // the next page can repeat some.
            dag_runs.extend(page.dag_runs.into_iter().filter(|run| {
                run.dag_run_id
                    .as_ref()
                    .is_none_or(|id| seen.insert(id.clone()))
            }));

            // As in `fetch_all`, a short page is not the end. One without a new
            // run is: while runs keep starting, the next could repeat it forever.
            let total = usize::try_from(page.total_entries).unwrap_or(usize::MAX);
            if dag_runs.len() == had || dag_runs.len() >= limit || received >= total {
                dag_runs.truncate(limit);
                return Ok(DagRunList {
                    dag_runs,
                    total_entries: page.total_entries,
                });
            }
        }
    }

    /// The `limit` runs, of all DAGs, that failed last, latest first.
    ///
    /// Only runs that ended at or after `ended_after`, an RFC 3339 timestamp.
    /// `total_entries` counts all of those, not only the ones returned.
    pub async fn fetch_failed_dagruns(
        &self,
        ended_after: &str,
        limit: usize,
    ) -> Result<DagRunList> {
        // `~` stands for every DAG.
        let request = self
            .request(Method::GET, &["dags", "~", "dagRuns"])
            .await?
            .query(&[
                ("state", "failed"),
                ("end_date_gte", ended_after),
                ("order_by", "-end_date"),
                ("limit", &limit.to_string()),
            ]);
        let response = self.execute(request).await?;
        read_json(response, "failed DAG runs response").await
    }

    pub async fn patch_dag_run(&self, dag_id: &str, dag_run_id: &str, status: &str) -> Result<()> {
        let request = self
            .request(Method::PATCH, &["dags", dag_id, "dagRuns", dag_run_id])
            .await?
            .json(&serde_json::json!({"state": status}));
        self.execute(request).await?;
        Ok(())
    }

    pub async fn post_clear_dagrun(&self, dag_id: &str, dag_run_id: &str) -> Result<()> {
        let request = self
            .request(
                Method::POST,
                &["dags", dag_id, "dagRuns", dag_run_id, "clear"],
            )
            .await?
            .json(&serde_json::json!({"dry_run": false}));
        self.execute(request).await?;
        Ok(())
    }

    pub async fn post_trigger_dag_run(
        &self,
        dag_id: &str,
        logical_date: Option<&str>,
        conf: Option<serde_json::Value>,
    ) -> Result<()> {
        let mut body = match (&self.version, logical_date) {
            // Airflow 2 rejects a null `logical_date`; leave it out instead.
            (AirflowVersion::V2, None) => serde_json::json!({}),
            // Airflow 3 requires the field, null meaning "now".
            (_, date) => serde_json::json!({ "logical_date": date }),
        };
        if let Some(conf) = conf {
            body["conf"] = conf;
        }
        let request = self
            .request(Method::POST, &["dags", dag_id, "dagRuns"])
            .await?
            .json(&body);
        let response = self.execute(request).await?;
        debug!("{response:?}");
        Ok(())
    }

    pub async fn fetch_dag_stats(&self, dag_ids: &[&str]) -> Result<DagStats> {
        let request = self.request(Method::GET, &["dagStats"]).await?;
        let request = match self.version {
            AirflowVersion::V2 => request.query(&[("dag_ids", dag_ids.join(","))]),
            AirflowVersion::V3 => request.query(
                &dag_ids
                    .iter()
                    .map(|id| ("dag_ids", *id))
                    .collect::<Vec<_>>(),
            ),
        };
        let response = self.execute(request).await?;
        read_json(response, "DAG stats response").await
    }

    pub async fn fetch_tasks(&self, dag_id: &str) -> Result<TaskList> {
        let request = self
            .request(Method::GET, &["dags", dag_id, "tasks"])
            .await?;
        let response = self.execute(request).await?;
        read_json(response, "tasks response").await
    }

    pub async fn fetch_task_instances(
        &self,
        dag_id: &str,
        dag_run_id: &str,
    ) -> Result<TaskInstanceList> {
        self.fetch_all(
            &["dags", dag_id, "dagRuns", dag_run_id, "taskInstances"],
            100,
            "task instances response",
        )
        .await
    }

    pub async fn fetch_task_instance_tries(
        &self,
        dag_id: &str,
        dag_run_id: &str,
        task_id: &str,
        map_index: i64,
    ) -> Result<TaskInstanceTries> {
        let mut path = task_instance_path(dag_id, dag_run_id, task_id, map_index);
        path.push("tries".to_string());
        let request = self.request(Method::GET, &path).await?;
        let response = self.execute(request).await?;
        let tries: TaskInstanceTries = read_json(response, "task instance tries response").await?;
        debug!(
            "Fetched {} tries for task {task_id}",
            tries.task_instances.len()
        );
        Ok(tries)
    }

    pub async fn patch_task_instance(
        &self,
        dag_id: &str,
        dag_run_id: &str,
        task_id: &str,
        map_index: i64,
        status: &str,
    ) -> Result<()> {
        let body = match self.version {
            AirflowVersion::V2 => serde_json::json!({"new_state": status, "dry_run": false}),
            // Airflow 3's body schema forbids unknown fields and has no
            // `dry_run` (a dry run is a separate endpoint): sending it is a 422.
            AirflowVersion::V3 => serde_json::json!({"new_state": status}),
        };
        let request = self
            .request(
                Method::PATCH,
                &task_instance_path(dag_id, dag_run_id, task_id, map_index),
            )
            .await?
            .json(&body);
        let response = self.execute(request).await?;
        debug!("{response:?}");
        Ok(())
    }

    /// Whether clearing a mapped task instance targets only its own map index.
    ///
    /// The Airflow 2 clear body only takes plain task ids, so it clears every
    /// map index of the task.
    pub fn clears_single_map_index(&self) -> bool {
        self.version == AirflowVersion::V3
    }

    pub async fn post_clear_task_instance(
        &self,
        dag_id: &str,
        dag_run_id: &str,
        task_id: &str,
        map_index: i64,
    ) -> Result<()> {
        // Airflow 3 accepts `[task_id, map_index]` to target one mapped
        // instance; a bare `task_id` clears every map index of a mapped task.
        // Airflow 3.0.0 to 3.0.6 and 3.1.0 re-add the bare `task_id` when
        // `include_downstream` pulls in other tasks, so on those servers all
        // map indices are cleared. Fixed server-side in 3.1.1.
        let task = if map_index >= 0 && self.clears_single_map_index() {
            serde_json::json!([task_id, map_index])
        } else {
            serde_json::json!(task_id)
        };
        let request = self
            .request(Method::POST, &["dags", dag_id, "clearTaskInstances"])
            .await?
            .json(&serde_json::json!({
                "dry_run": false,
                "task_ids": [task],
                "dag_run_id": dag_run_id,
                "include_downstream": true,
                "only_failed": false,
                "reset_dag_runs": true,
            }));
        let response = self.execute(request).await?;
        debug!("{response:?}");
        Ok(())
    }

    pub async fn fetch_task_logs(
        &self,
        dag_id: &str,
        dag_run_id: &str,
        task_id: &str,
        map_index: i64,
        task_try: u32,
    ) -> Result<Log> {
        // Logs take `map_index` as a query parameter, not a path segment.
        let mut path = task_instance_path(dag_id, dag_run_id, task_id, -1);
        path.extend(["logs".to_string(), task_try.to_string()]);
        let mut request = self
            .request(Method::GET, &path)
            .await?
            .query(&[("full_content", "true")]);
        if map_index >= 0 {
            request = request.query(&[("map_index", map_index)]);
        }
        let request = request.header("Accept", "application/json");
        let response = self.execute(request).await?;
        read_json(response, "task logs response").await
    }
}
