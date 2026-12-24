//! The fetched logs of a task instance, and which of its tries to fetch again.

use std::sync::Arc;

use crate::airflow::model::common::Log;

/// One try of a task instance whose log is fetched, and whether its log was
/// complete when the fetch started: a complete log is not fetched again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogTry {
    pub try_number: u32,
    pub complete: bool,
}

/// The fetched logs of one task instance, in try order.
#[derive(Clone, Debug, Default)]
pub struct TaskLogs {
    tries: Vec<LogTry>,
    /// The log of each entry in `tries`; what the logs panel shows.
    logs: Arc<[Log]>,
    /// When the user last opened these logs: a fetch started before then
    /// cannot mark a try complete, so the opening still fetches every try.
    opened: u64,
}

impl TaskLogs {
    /// The fetched logs, one per try.
    pub fn logs(&self) -> Arc<[Log]> {
        Arc::clone(&self.logs)
    }

    /// The user opened these logs at `opened`, the last ticket handed out:
    /// fetch every try again, even those whose log was complete. Airflow can
    /// answer a log request with a diagnostic (say, its log server was down)
    /// that would otherwise be kept as the complete log. The cached logs stay
    /// on screen until the new ones arrive. A fetch already in flight does not
    /// count: it may have started before the log server recovered.
    pub fn open(&mut self, opened: u64) {
        self.opened = opened;
        for log_try in &mut self.tries {
            log_try.complete = false;
        }
    }

    /// The tries, up to `latest_try`, whose logs still need fetching: every
    /// try but those whose log was complete when it was fetched. A try's log
    /// is complete once a later try exists, or once the task instance has
    /// `finished`.
    pub fn tries_to_fetch(&self, latest_try: u32, finished: bool) -> Vec<LogTry> {
        (1..=latest_try)
            .filter(|&try_number| !self.has_complete(try_number))
            .map(|try_number| LogTry {
                try_number,
                complete: try_number < latest_try || finished,
            })
            .collect()
    }

    fn has_complete(&self, try_number: u32) -> bool {
        self.tries
            .iter()
            .any(|stored| stored.try_number == try_number && stored.complete)
    }

    /// Replace the logs of the fetched tries, keeping the others. A fetch
    /// started before the logs were last opened leaves its tries incomplete.
    #[must_use]
    pub fn merge(&self, started: u64, mut fetched: Vec<(LogTry, Log)>) -> Self {
        if started <= self.opened {
            for (log_try, _) in &mut fetched {
                log_try.complete = false;
            }
        }
        let mut merged: Vec<(LogTry, Log)> = self
            .tries
            .iter()
            .copied()
            .zip(self.logs.iter().cloned())
            .filter(|(stored, _)| {
                !fetched
                    .iter()
                    .any(|(log_try, _)| log_try.try_number == stored.try_number)
            })
            .collect();
        merged.extend(fetched);
        merged.sort_by_key(|(log_try, _)| log_try.try_number);
        let (tries, logs): (Vec<LogTry>, Vec<Log>) = merged.into_iter().unzip();
        Self {
            tries,
            logs: logs.into(),
            opened: self.opened,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::airflow::model::common::{TaskInstance, TaskInstanceState};
    use crate::app::state::environment_state::{EnvironmentStateContainer, Fetched};
    use crate::app::state::fixtures::{cache, extract, monday, task_instance};

    fn extract_logs(cache: &EnvironmentStateContainer) -> Vec<String> {
        cache
            .task_logs("prod", &extract())
            .iter()
            .map(|log| log.content.clone())
            .collect()
    }

    fn tries_to_fetch(cache: &EnvironmentStateContainer, latest_try: u32) -> Vec<LogTry> {
        cache.log_tries_to_fetch("prod", &extract(), latest_try)
    }

    fn fetch_logs(cache: &mut EnvironmentStateContainer, logs: Vec<(LogTry, &str)>) {
        let ticket = cache.begin_fetch("prod");
        cache.apply(
            &ticket,
            Fetched::TaskLogs {
                task_instance: extract(),
                logs: logs
                    .into_iter()
                    .map(|(log_try, content)| {
                        (
                            log_try,
                            Log {
                                try_number: 1,
                                content: content.to_string(),
                            },
                        )
                    })
                    .collect(),
            },
        );
    }

    fn extract_is(cache: &mut EnvironmentStateContainer, state: TaskInstanceState) {
        let ticket = cache.begin_fetch("prod");
        cache.apply(
            &ticket,
            Fetched::TaskInstances {
                run: monday(),
                task_instances: vec![TaskInstance {
                    state: Some(state),
                    ..task_instance("extract")
                }],
            },
        );
    }

    const fn complete(try_number: u32) -> LogTry {
        LogTry {
            try_number,
            complete: true,
        }
    }

    const fn growing(try_number: u32) -> LogTry {
        LogTry {
            try_number,
            complete: false,
        }
    }

    #[test]
    fn a_try_with_a_newer_try_after_it_is_fetched_once() {
        let mut cache = cache();
        assert_eq!(tries_to_fetch(&cache, 2), [complete(1), growing(2)]);

        fetch_logs(
            &mut cache,
            vec![(complete(1), "first"), (growing(2), "second")],
        );

        assert_eq!(tries_to_fetch(&cache, 2), [growing(2)]);
    }

    #[test]
    fn the_last_try_of_a_finished_task_is_fetched_once() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::Success);
        assert_eq!(tries_to_fetch(&cache, 1), [complete(1)]);

        fetch_logs(&mut cache, vec![(complete(1), "done")]);

        assert_eq!(tries_to_fetch(&cache, 1), []);
    }

    #[test]
    fn the_last_try_of_a_running_task_is_fetched_every_time() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::Running);

        fetch_logs(&mut cache, vec![(growing(1), "started")]);

        assert_eq!(tries_to_fetch(&cache, 1), [growing(1)]);
    }

    #[test]
    fn a_task_waiting_to_retry_has_not_finished_its_tries() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::UpForRetry);

        assert_eq!(tries_to_fetch(&cache, 1), [growing(1)]);
    }

    #[test]
    fn refetched_tries_replace_their_log_and_keep_the_others() {
        let mut cache = cache();
        fetch_logs(
            &mut cache,
            vec![(complete(1), "first"), (growing(2), "sec")],
        );

        fetch_logs(&mut cache, vec![(growing(2), "second")]);

        assert_eq!(extract_logs(&cache), ["first", "second"]);
    }

    #[test]
    fn opening_the_logs_again_fetches_complete_tries_again() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::Success);
        fetch_logs(
            &mut cache,
            vec![(complete(1), "*** Could not read served logs")],
        );

        cache.open_logs("prod", &extract());

        assert_eq!(tries_to_fetch(&cache, 1), [complete(1)]);
        assert_eq!(extract_logs(&cache), ["*** Could not read served logs"]);
    }

    #[test]
    fn a_fetch_started_before_the_logs_were_opened_does_not_complete_a_try() {
        let mut cache = cache();
        extract_is(&mut cache, TaskInstanceState::Success);
        let in_flight = cache.begin_fetch("prod");

        cache.open_logs("prod", &extract());
        cache.apply(
            &in_flight,
            Fetched::TaskLogs {
                task_instance: extract(),
                logs: vec![(
                    complete(1),
                    Log {
                        try_number: 1,
                        content: "*** Could not read served logs".to_string(),
                    },
                )],
            },
        );

        assert_eq!(tries_to_fetch(&cache, 1), [complete(1)]);
        assert_eq!(extract_logs(&cache), ["*** Could not read served logs"]);
    }
}
