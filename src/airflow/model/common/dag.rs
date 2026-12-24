use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::DagId;

/// Common DAG model used by the application
#[allow(
    clippy::struct_field_names,
    reason = "field names mirror the Airflow API response schema"
)]
#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dag {
    pub dag_id: DagId,
    pub is_paused: bool,
    pub next_dagrun_create_after: Option<OffsetDateTime>,
    pub owners: Vec<String>,
    pub tags: Vec<Tag>,
    pub file_token: String,
    pub timetable_description: Option<String>,
    pub timetable_summary: Option<String>,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DagList {
    pub dags: Vec<Dag>,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
}
