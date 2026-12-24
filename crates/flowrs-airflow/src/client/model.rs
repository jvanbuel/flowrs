//! The responses flowrs reads from Airflow, for both API versions.
//!
//! The types serve any user of this crate, so they also hold fields the flowrs
//! TUI does not read. A field Airflow adds is ignored until it is added here.
//! Where Airflow 2 (`/api/v1`) and Airflow 3 (`/api/v2`) name a field
//! differently, the wire type reads both names and its `From` conversion keeps
//! whichever was sent.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DagList {
    pub dags: Vec<Dag>,
    pub total_entries: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "wire::Dag")]
pub struct Dag {
    pub dag_id: String,
    pub dag_display_name: Option<String>,
    pub description: Option<String>,
    pub fileloc: String,
    /// Airflow 2 identifies a DAG's source file by this token; Airflow 3 by
    /// the DAG id.
    pub file_token: String,
    pub is_paused: bool,
    /// Airflow 2 only.
    pub is_active: Option<bool>,
    pub has_import_errors: bool,
    pub has_task_concurrency_limits: bool,
    pub last_parsed_time: Option<OffsetDateTime>,
    pub last_expired: Option<OffsetDateTime>,
    pub max_active_tasks: i64,
    pub max_active_runs: Option<i64>,
    pub next_dagrun_logical_date: Option<OffsetDateTime>,
    pub next_dagrun_data_interval_start: Option<OffsetDateTime>,
    pub next_dagrun_data_interval_end: Option<OffsetDateTime>,
    pub next_dagrun_create_after: Option<OffsetDateTime>,
    pub owners: Vec<String>,
    pub tags: Vec<Tag>,
    pub timetable_description: Option<String>,
    /// The schedule as written in the DAG, such as `0 0 * * *` or `@daily`,
    /// or an interval such as `1 day, 0:00:00`.
    pub timetable_summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Tag {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DagRunList {
    pub dag_runs: Vec<DagRun>,
    pub total_entries: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DagRun {
    /// Airflow 2 can send a run without an id.
    pub dag_run_id: Option<String>,
    pub dag_id: String,
    #[serde(default, with = "time::serde::iso8601::option")]
    pub logical_date: Option<OffsetDateTime>,
    /// When the run may start. Airflow 3 only.
    #[serde(default, with = "time::serde::iso8601::option")]
    pub run_after: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::iso8601::option")]
    pub start_date: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::iso8601::option")]
    pub end_date: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::iso8601::option")]
    pub data_interval_start: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::iso8601::option")]
    pub data_interval_end: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::iso8601::option")]
    pub last_scheduling_decision: Option<OffsetDateTime>,
    pub run_type: String,
    pub state: String,
    pub note: Option<String>,
    /// Airflow 2 only; Airflow 3 reports `triggered_by` instead.
    pub external_trigger: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DagStats {
    pub dags: Vec<DagStatistics>,
    pub total_entries: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DagStatistics {
    pub dag_id: String,
    pub stats: Vec<DagStatistic>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DagStatistic {
    pub state: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaskList {
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Task {
    pub task_id: String,
    #[serde(default)]
    pub downstream_task_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskInstanceList {
    pub task_instances: Vec<TaskInstance>,
    pub total_entries: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "wire::TaskInstance")]
pub struct TaskInstance {
    pub task_id: String,
    pub dag_id: String,
    pub dag_run_id: String,
    pub map_index: i64,
    pub rendered_map_index: Option<String>,
    pub logical_date: Option<OffsetDateTime>,
    pub start_date: Option<OffsetDateTime>,
    pub end_date: Option<OffsetDateTime>,
    pub duration: Option<f64>,
    pub state: Option<String>,
    pub try_number: u32,
    pub max_tries: i64,
    pub hostname: Option<String>,
    pub unixname: Option<String>,
    pub pool: String,
    pub pool_slots: i64,
    pub queue: Option<String>,
    pub priority_weight: Option<i64>,
    pub operator: Option<String>,
    pub queued_when: Option<OffsetDateTime>,
    /// Airflow 3 only.
    pub scheduled_when: Option<OffsetDateTime>,
    pub pid: Option<i64>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskInstanceTries {
    pub task_instances: Vec<TaskInstanceTry>,
}

/// One try of a task instance, from the tries endpoint.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskInstanceTry {
    pub try_number: u32,
    pub state: Option<String>,
    #[serde(default, with = "time::serde::iso8601::option")]
    pub start_date: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::iso8601::option")]
    pub end_date: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::iso8601::option")]
    pub queued_when: Option<OffsetDateTime>,
    /// Airflow 3 only.
    #[serde(default, with = "time::serde::iso8601::option")]
    pub scheduled_when: Option<OffsetDateTime>,
}

/// One try's log, as plain text.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "wire::Log")]
pub struct Log {
    pub continuation_token: Option<String>,
    pub content: String,
}

/// The `{"content": ...}` body Airflow 3 answers a DAG source request with.
#[derive(Debug, Deserialize)]
pub(crate) struct DagSource {
    pub content: String,
}

/// Field names and shapes as each Airflow version sends them.
mod wire {
    use std::fmt::{self, Write as _};

    use super::{BTreeMap, Deserialize, OffsetDateTime, Tag};

    #[derive(Debug, Deserialize)]
    #[expect(
        clippy::struct_field_names,
        reason = "field names are the ones Airflow sends"
    )]
    pub struct Dag {
        dag_id: String,
        dag_display_name: Option<String>,
        description: Option<String>,
        fileloc: String,
        #[serde(default)]
        file_token: String,
        is_paused: Option<bool>,
        is_active: Option<bool>,
        has_import_errors: Option<bool>,
        has_task_concurrency_limits: Option<bool>,
        #[serde(default, with = "time::serde::iso8601::option")]
        last_parsed_time: Option<OffsetDateTime>,
        #[serde(default, with = "time::serde::iso8601::option")]
        last_expired: Option<OffsetDateTime>,
        max_active_tasks: Option<i64>,
        max_active_runs: Option<i64>,
        /// Airflow 2's name for `next_dagrun_logical_date`.
        #[serde(default, with = "time::serde::iso8601::option")]
        next_dagrun: Option<OffsetDateTime>,
        #[serde(default, with = "time::serde::iso8601::option")]
        next_dagrun_logical_date: Option<OffsetDateTime>,
        #[serde(default, with = "time::serde::iso8601::option")]
        next_dagrun_data_interval_start: Option<OffsetDateTime>,
        #[serde(default, with = "time::serde::iso8601::option")]
        next_dagrun_data_interval_end: Option<OffsetDateTime>,
        /// Airflow 3's name for `next_dagrun_create_after`.
        #[serde(default, with = "time::serde::iso8601::option")]
        next_dagrun_run_after: Option<OffsetDateTime>,
        #[serde(default, with = "time::serde::iso8601::option")]
        next_dagrun_create_after: Option<OffsetDateTime>,
        #[serde(default)]
        owners: Vec<String>,
        tags: Option<Vec<Tag>>,
        timetable_description: Option<String>,
        timetable_summary: Option<String>,
        /// Airflow 2's `timetable_summary`, as an object that differs per
        /// kind of schedule.
        schedule_interval: Option<serde_json::Value>,
    }

    /// Write Airflow 2's `schedule_interval` the way Airflow 3 writes its
    /// `timetable_summary`. `None` for a kind without a short form.
    fn schedule_summary(interval: &serde_json::Value) -> Option<String> {
        if let Some(cron) = interval["value"].as_str() {
            return Some(cron.to_string());
        }
        let days = interval["days"].as_i64()?;
        let seconds = interval["seconds"].as_i64()?;
        let time = format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds % 3600 / 60,
            seconds % 60
        );
        Some(match days {
            0 => time,
            1 => format!("1 day, {time}"),
            _ => format!("{days} days, {time}"),
        })
    }

    impl From<Dag> for super::Dag {
        fn from(dag: Dag) -> Self {
            Self {
                dag_display_name: dag.dag_display_name.or_else(|| Some(dag.dag_id.clone())),
                dag_id: dag.dag_id,
                description: dag.description,
                fileloc: dag.fileloc,
                file_token: dag.file_token,
                is_paused: dag.is_paused.unwrap_or(false),
                is_active: dag.is_active,
                has_import_errors: dag.has_import_errors.unwrap_or(false),
                has_task_concurrency_limits: dag.has_task_concurrency_limits.unwrap_or(false),
                last_parsed_time: dag.last_parsed_time,
                last_expired: dag.last_expired,
                max_active_tasks: dag.max_active_tasks.unwrap_or(0),
                max_active_runs: dag.max_active_runs,
                next_dagrun_logical_date: dag.next_dagrun_logical_date.or(dag.next_dagrun),
                next_dagrun_data_interval_start: dag.next_dagrun_data_interval_start,
                next_dagrun_data_interval_end: dag.next_dagrun_data_interval_end,
                next_dagrun_create_after: dag
                    .next_dagrun_create_after
                    .or(dag.next_dagrun_run_after),
                owners: dag.owners,
                tags: dag.tags.unwrap_or_default(),
                timetable_description: dag.timetable_description,
                timetable_summary: dag
                    .timetable_summary
                    .or_else(|| schedule_summary(dag.schedule_interval.as_ref()?)),
            }
        }
    }

    #[derive(Debug, Deserialize)]
    pub struct TaskInstance {
        task_id: String,
        dag_id: String,
        dag_run_id: String,
        map_index: i64,
        rendered_map_index: Option<String>,
        #[serde(default, with = "time::serde::iso8601::option")]
        logical_date: Option<OffsetDateTime>,
        /// Airflow 2's name for `logical_date`.
        #[serde(default, with = "time::serde::iso8601::option")]
        execution_date: Option<OffsetDateTime>,
        #[serde(default, with = "time::serde::iso8601::option")]
        start_date: Option<OffsetDateTime>,
        #[serde(default, with = "time::serde::iso8601::option")]
        end_date: Option<OffsetDateTime>,
        duration: Option<f64>,
        state: Option<String>,
        try_number: u32,
        max_tries: i64,
        hostname: Option<String>,
        unixname: Option<String>,
        pool: String,
        pool_slots: i64,
        queue: Option<String>,
        priority_weight: Option<i64>,
        operator: Option<String>,
        #[serde(default, with = "time::serde::iso8601::option")]
        queued_when: Option<OffsetDateTime>,
        #[serde(default, with = "time::serde::iso8601::option")]
        scheduled_when: Option<OffsetDateTime>,
        pid: Option<i64>,
        note: Option<String>,
    }

    impl From<TaskInstance> for super::TaskInstance {
        fn from(ti: TaskInstance) -> Self {
            Self {
                task_id: ti.task_id,
                dag_id: ti.dag_id,
                dag_run_id: ti.dag_run_id,
                map_index: ti.map_index,
                rendered_map_index: ti.rendered_map_index,
                logical_date: ti.logical_date.or(ti.execution_date),
                start_date: ti.start_date,
                end_date: ti.end_date,
                duration: ti.duration,
                state: ti.state,
                try_number: ti.try_number,
                max_tries: ti.max_tries,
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

    #[derive(Debug, Deserialize)]
    pub struct Log {
        continuation_token: Option<String>,
        content: LogContent,
    }

    /// Airflow 2 sends a log as one string holding a serialized Python list
    /// of `(host, text)` tuples; Airflow 3 as a list of structured messages,
    /// or of plain lines.
    #[derive(Debug, Deserialize)]
    #[serde(untagged)]
    enum LogContent {
        Text(String),
        Structured(Vec<StructuredLogMessage>),
        Plain(Vec<String>),
    }

    #[derive(Debug, Deserialize)]
    struct StructuredLogMessage {
        timestamp: Option<String>,
        level: Option<String>,
        event: String,
        #[serde(flatten)]
        fields: BTreeMap<String, serde_json::Value>,
    }

    #[derive(Debug, Deserialize)]
    struct ErrorDetail {
        exc_type: String,
        exc_value: String,
        frames: Vec<Frame>,
    }

    #[derive(Debug, Deserialize)]
    struct Frame {
        filename: String,
        lineno: i64,
        name: String,
    }

    /// Fields Airflow adds to nearly every message, left out so the message
    /// itself stands out. Airflow's web UI leaves most of them out too.
    const REPEATED_FIELDS: [&str; 11] = [
        "chan",
        "dag_id",
        "filename",
        "lineno",
        "loc",
        "logger",
        "map_index",
        "run_id",
        "task_id",
        "ti_id",
        "try_number",
    ];

    /// The time, the level in color, the message, any other fields, and the
    /// traceback if there is one.
    impl fmt::Display for StructuredLogMessage {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            if let Some(timestamp) = &self.timestamp {
                write!(f, "{timestamp} ")?;
            }
            if let Some(level) = &self.level {
                // ANSI colors: gray, green, yellow, red, bold red
                let color = match level.as_str() {
                    "debug" => "90",
                    "info" => "32",
                    "warning" => "33",
                    "error" => "31",
                    "critical" => "1;31",
                    _ => "0",
                };
                write!(f, "\x1b[{color}m{}\x1b[0m ", level.to_uppercase())?;
            }
            f.write_str(&self.event)?;

            let errors = self
                .fields
                .get("error_detail")
                .and_then(|detail| Vec::<ErrorDetail>::deserialize(detail).ok());
            for (key, value) in &self.fields {
                let shown_below = key == "error_detail" && errors.is_some();
                if !shown_below && !value.is_null() && !REPEATED_FIELDS.contains(&key.as_str()) {
                    write!(f, " {key}={value}")?;
                }
            }
            for error in errors.iter().flatten() {
                write!(f, "\nTraceback (most recent call last):")?;
                for Frame {
                    filename,
                    lineno,
                    name,
                } in &error.frames
                {
                    write!(f, "\n  File \"{filename}\", line {lineno}, in {name}")?;
                }
                write!(f, "\n{}: {}", error.exc_type, error.exc_value)?;
            }
            Ok(())
        }
    }

    impl From<Log> for super::Log {
        fn from(log: Log) -> Self {
            let content = match log.content {
                LogContent::Text(text) => super::parse_python_log_tuples(&text),
                LogContent::Structured(messages) => {
                    messages.iter().fold(String::new(), |mut text, message| {
                        let _ = writeln!(text, "{message}");
                        text
                    })
                }
                LogContent::Plain(lines) => {
                    lines.into_iter().fold(String::new(), |mut text, line| {
                        text.push_str(&line);
                        text.push('\n');
                        text
                    })
                }
            };
            Self {
                continuation_token: log.continuation_token,
                content,
            }
        }
    }
}

/// Matches tuples like `('hostname', 'log content')` or
/// `('hostname', "log content")`, where the second element can use either
/// quote style.
static PYTHON_LOG_TUPLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\(\s*'((?:\\.|[^'])*)'\s*,\s*(?:"((?:\\.|[^"])*)"|'((?:\\.|[^'])*)')\s*\)"#)
        .expect("log tuple regex pattern should be valid")
});

/// An escape in a Python string literal, as `repr` writes them.
static PYTHON_ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\\(x[0-9a-f]{2}|u[0-9a-f]{4}|U[0-9a-f]{8}|[nrt'"\\])"#)
        .expect("escape regex pattern should be valid")
});

/// Undoes the escapes of a Python string literal, such as `\n` and `\x1b`.
fn unescape_python(text: &str) -> std::borrow::Cow<'_, str> {
    PYTHON_ESCAPE.replace_all(text, |cap: &regex::Captures| match &cap[1] {
        "n" => "\n".to_string(),
        "r" => "\r".to_string(),
        "t" => "\t".to_string(),
        quoted @ ("\\" | "'" | "\"") => quoted.to_string(),
        code => u32::from_str_radix(&code[1..], 16)
            .ok()
            .and_then(char::from_u32)
            .map_or_else(|| cap[0].to_string(), String::from),
    })
}

/// Airflow 2 logs come as serialized Python tuples: `[('host', 'log line\nmore')]`.
/// This extracts the log text, joins multiple tuples, and undoes the
/// escapes. Text that holds no tuple is returned as it is.
fn parse_python_log_tuples(content: &str) -> String {
    let fragments: Vec<String> = PYTHON_LOG_TUPLE
        .captures_iter(content)
        .map(|cap| {
            cap.get(2)
                .or_else(|| cap.get(3))
                .map(|m| m.as_str().to_string())
                .unwrap_or_default()
        })
        .collect();

    if fragments.is_empty() {
        content.to_string()
    } else {
        fragments
            .into_iter()
            .flat_map(|fragment| {
                unescape_python(&fragment)
                    .lines()
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn airflow_2_schedules_are_written_as_airflow_3_does() {
        let summary = |interval: serde_json::Value| {
            let dag = serde_json::json!({
                "dag_id": "etl", "fileloc": "etl.py", "schedule_interval": interval,
            });
            serde_json::from_value::<Dag>(dag)
                .unwrap()
                .timetable_summary
        };

        for (interval, expected) in [
            (
                serde_json::json!({ "__type": "CronExpression", "value": "@daily" }),
                Some("@daily"),
            ),
            (
                serde_json::json!({
                    "__type": "TimeDelta", "days": 1, "seconds": 5400, "microseconds": 0
                }),
                Some("1 day, 1:30:00"),
            ),
            (serde_json::json!(null), None),
        ] {
            assert_eq!(summary(interval).as_deref(), expected);
        }
    }

    #[test]
    fn test_parse_v1_single_quotes() {
        let content = "[('host1', 'log content here')]";
        assert_eq!(parse_python_log_tuples(content), "log content here");
    }

    #[test]
    fn test_parse_v1_double_quotes() {
        let content = r#"[('cec849a302e3', "*** Found local files")]"#;
        assert_eq!(parse_python_log_tuples(content), "*** Found local files");
    }

    #[test]
    fn test_parse_v1_escaped_newlines_expanded() {
        let content = r#"[('host', "line1\nline2\nline3")]"#;
        assert_eq!(parse_python_log_tuples(content), "line1\nline2\nline3");
    }

    #[test]
    fn test_parse_v1_multiple_tuples_joined() {
        let content = r#"[('host1', 'log1'), ('host2', "log2")]"#;
        assert_eq!(parse_python_log_tuples(content), "log1\nlog2");
    }

    #[test]
    fn test_parse_v1_real_airflow_log() {
        let content = r#"[('cec849a302e3', "*** Found local files:\n***   * /opt/airflow/logs/dag.log\n[2025-10-12T01:24:16.754+0000] INFO - Pre task")]"#;
        let result = parse_python_log_tuples(content);
        let lines: Vec<&str> = result.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "*** Found local files:");
        assert_eq!(lines[1], "***   * /opt/airflow/logs/dag.log");
        assert!(lines[2].contains("INFO - Pre task"));
    }

    #[test]
    fn test_parse_v1_plain_text_passthrough() {
        let content = "Just some plain log text\nwith multiple lines";
        assert_eq!(parse_python_log_tuples(content), content);
    }

    #[test]
    fn test_parse_v1_with_escaped_quotes_in_content() {
        let content = r"[('host', 'line with \' escaped quote')]";
        assert_eq!(
            parse_python_log_tuples(content),
            "line with ' escaped quote"
        );
    }

    #[test]
    fn test_parse_v1_escapes_are_undone() {
        for (escaped, expected) in [
            (r"\x1b[31mred\x1b[0m", "\x1b[31mred\x1b[0m"),
            // An escaped backslash does not start another escape
            (r"C:\\new \\x1b", r"C:\new \x1b"),
            // Not an escape Python writes, so left as it is
            (r"\q \é", r"\q \é"),
        ] {
            let content = format!("[('host', '{escaped}')]");
            assert_eq!(parse_python_log_tuples(&content), expected);
        }
    }
}
