/// What the environments panel shows about one environment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Health {
    /// No health check has finished yet.
    #[default]
    Loading,
    /// The last health check got no answer in time, or only errors.
    Unreachable,
    /// The last health check got an answer. A count is `None` when its own
    /// request failed, for example for lack of permission.
    Reachable {
        /// DAG runs that failed in the last 24 hours.
        failed_runs: Option<u64>,
        /// DAG runs running now.
        running_runs: Option<u64>,
        /// DAG files that failed to import.
        import_errors: Option<u64>,
    },
}
