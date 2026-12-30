//! Changes the user made that are shown before a fetch carries them: when each
//! one settles, gives way to a fetch, or is superseded by a newer one.

use super::environment_state::Fetched;
use crate::airflow::model::common::{
    DagId, DagRunKey, DagRunState, TaskInstanceKey, TaskInstanceState,
};

/// The pending changes of one environment, oldest first.
///
/// Fetches and confirmations are ordered by ticket number: `started` is the
/// ticket of a fetch, `now` the last ticket handed out.
#[derive(Clone, Debug, Default)]
pub struct PendingPatches(Vec<PendingPatch>);

impl PendingPatches {
    /// Add a change whose request is about to be sent.
    pub fn push(&mut self, id: PatchId, patch: Patch) {
        self.0.push(PendingPatch {
            id,
            patch,
            settled_at: None,
            superseded: false,
        });
    }

    /// The changes to show on top of the fetched rows, in the order to apply
    /// them.
    pub fn showing(&self) -> impl Iterator<Item = &Patch> {
        self.0
            .iter()
            .filter(|pending| !pending.superseded)
            .map(|pending| &pending.patch)
    }

    /// Record the server's answer to a change. Once it succeeded, fetches
    /// started after `now` carry the change themselves. If it failed, the
    /// change is dropped. Returns whether what is shown may have changed.
    pub fn settle(&mut self, id: PatchId, succeeded: bool, now: u64) -> bool {
        if !succeeded {
            self.0.retain(|pending| pending.id != id);
            return true;
        }
        let Some(pending) = self.0.iter_mut().find(|pending| pending.id == id) else {
            return false;
        };
        pending.settled_at = Some(now);
        // Confirmed after a newer change to its row: the server may hold this
        // one, until a later fetch says otherwise.
        std::mem::take(&mut pending.superseded)
    }

    /// Whether the server has yet to answer a change.
    pub fn has_unsettled(&self) -> bool {
        self.0.iter().any(|pending| pending.settled_at.is_none())
    }

    /// Whether the user has marked `run` with another state than failed, which
    /// a fetch started at `started` does not carry yet.
    pub fn hides_failure(&self, run: &DagRunKey, started: u64) -> bool {
        let mut showing = self.0.iter().rev().filter(|pending| !pending.superseded);
        let last = showing.find_map(|pending| match &pending.patch {
            Patch::DagRunState { run: marked, state } if marked == run => Some((pending, state)),
            _ => None,
        });
        last.is_some_and(|(pending, state)| {
            *state != DagRunState::Failed
                && pending.settled_at.is_none_or(|settled| started <= settled)
        })
    }

    /// Drop the changes that `fetched`, from a fetch started at `started`,
    /// already carries.
    pub fn give_way(&mut self, fetched: &Fetched, started: u64) {
        // A settled patch gives way to a fetch started after the server
        // confirmed it, but only one that returns the rows it changes.
        let (retired, kept): (Vec<_>, Vec<_>) = self.0.drain(..).partition(|pending| {
            pending.patch.is_covered_by(fetched)
                && pending.settled_at.is_some_and(|settled| started > settled)
        });
        self.0 = kept;
        // An older change to the same row that is still in flight stops
        // showing: the newer one was most likely applied after it. It is
        // kept, as the server may yet confirm it after this fetch started.
        for pending in &mut self.0 {
            if pending.settled_at.is_none()
                && retired.iter().any(|newer| {
                    pending.id.0 < newer.id.0 && pending.patch.changes_same_row(&newer.patch)
                })
            {
                pending.superseded = true;
            }
        }
    }
}

/// Identifies one patched change, so the server's answer to its request
/// settles exactly that change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatchId(pub(super) u64);

#[derive(Clone, Debug)]
struct PendingPatch {
    id: PatchId,
    patch: Patch,
    /// The last fetch started when the server confirmed the change; fetches
    /// started later already include it.
    settled_at: Option<u64>,
    /// A newer change to the same row was confirmed and fetched while this
    /// one was in flight; it shows again only if the server confirms it.
    superseded: bool,
}

/// A change the user made that is shown before the server confirms it.
#[derive(Clone, Debug, PartialEq)]
pub enum Patch {
    DagPaused {
        dag_id: DagId,
        is_paused: bool,
    },
    DagRunState {
        run: DagRunKey,
        state: DagRunState,
    },
    TaskInstanceState {
        task_instance: TaskInstanceKey,
        state: TaskInstanceState,
    },
}

impl Patch {
    /// Whether `fetched` returns the rows this patch changes, so a newer
    /// fetch of it can replace the patch.
    fn is_covered_by(&self, fetched: &Fetched) -> bool {
        match (self, fetched) {
            (Patch::DagPaused { .. }, Fetched::Dags(_)) => true,
            (Patch::DagRunState { run, .. }, Fetched::DagRuns { dag_id, .. }) => {
                run.dag_id == *dag_id
            }
            (
                Patch::TaskInstanceState { task_instance, .. },
                Fetched::TaskInstances { run, .. },
            ) => task_instance.run == *run,
            _ => false,
        }
    }

    /// Whether both patches change the same field of the same row.
    fn changes_same_row(&self, other: &Patch) -> bool {
        match (self, other) {
            (Patch::DagPaused { dag_id: a, .. }, Patch::DagPaused { dag_id: b, .. }) => a == b,
            (Patch::DagRunState { run: a, .. }, Patch::DagRunState { run: b, .. }) => a == b,
            (
                Patch::TaskInstanceState {
                    task_instance: a, ..
                },
                Patch::TaskInstanceState {
                    task_instance: b, ..
                },
            ) => a == b,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::*;
    use crate::airflow::model::common::Dag;
    use crate::app::state::environment_state::EnvironmentStateContainer;
    use crate::app::state::fixtures::{cache, extract, fetch_runs, monday, run, task_instance};

    fn mark_monday_failed() -> Patch {
        Patch::DagRunState {
            run: monday(),
            state: DagRunState::Failed,
        }
    }

    fn monday_state(cache: &EnvironmentStateContainer, environment: &str) -> DagRunState {
        cache.dag_runs(environment, &"a".into()).unwrap()[0]
            .state
            .clone()
    }

    #[test]
    fn a_superseded_mark_does_not_hide_a_failed_run() {
        let mut cache = cache();
        let success = Patch::DagRunState {
            run: monday(),
            state: DagRunState::Success,
        };
        cache.patch("prod", success);
        let is_hidden = |cache: &EnvironmentStateContainer| {
            let pending = &cache.environments["prod"].pending;
            pending.hides_failure(&monday(), u64::MAX)
        };
        assert!(is_hidden(&cache));

        // A newer mark is confirmed and fetched before the first is answered.
        let failed = cache.patch("prod", mark_monday_failed());
        cache.settle("prod", failed, true);
        let ticket = cache.begin_fetch("prod");
        let monday = run("monday", datetime!(2026-10-05 00:00 UTC));
        fetch_runs(&mut cache, &ticket, vec![monday]);

        assert!(!is_hidden(&cache));
    }

    #[test]
    fn a_marked_dag_run_shows_its_new_state_at_once() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &ticket,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );

        cache.patch("prod", mark_monday_failed());

        assert_eq!(monday_state(&cache, "prod"), DagRunState::Failed);
    }

    #[test]
    fn a_refresh_already_in_flight_keeps_the_mark() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let in_flight = cache.begin_fetch("prod");

        cache.patch("prod", mark_monday_failed());
        fetch_runs(
            &mut cache,
            &in_flight,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );

        assert_eq!(monday_state(&cache, "prod"), DagRunState::Failed);
    }

    #[test]
    fn a_refresh_started_after_the_mark_succeeded_shows_the_server_state() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let marked = cache.patch("prod", mark_monday_failed());
        let before_settling = cache.begin_fetch("prod");

        cache.settle("prod", marked, true);
        let after_settling = cache.begin_fetch("prod");
        let mut succeeded = run("monday", datetime!(2026-10-05 00:00 UTC));
        succeeded.state = DagRunState::Success;
        fetch_runs(
            &mut cache,
            &before_settling,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        assert_eq!(monday_state(&cache, "prod"), DagRunState::Failed);
        fetch_runs(&mut cache, &after_settling, vec![succeeded]);

        assert_eq!(monday_state(&cache, "prod"), DagRunState::Success);
    }

    #[test]
    fn a_mark_the_server_rejected_is_undone() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        let mut running = run("monday", datetime!(2026-10-05 00:00 UTC));
        running.state = DagRunState::Running;
        fetch_runs(&mut cache, &first, vec![running]);
        let marked = cache.patch("prod", mark_monday_failed());

        cache.settle("prod", marked, false);

        assert_eq!(monday_state(&cache, "prod"), DagRunState::Running);
    }

    #[test]
    fn a_paused_dag_shows_as_paused_at_once_and_after_a_stale_refresh() {
        let mut cache = cache();
        let dag = Dag {
            dag_id: "a".into(),
            ..Default::default()
        };
        let first = cache.begin_fetch("prod");
        cache.apply(&first, Fetched::Dags(vec![dag.clone()]));
        let in_flight = cache.begin_fetch("prod");

        cache.patch(
            "prod",
            Patch::DagPaused {
                dag_id: "a".into(),
                is_paused: true,
            },
        );
        assert!(cache.dags("prod").unwrap()[0].is_paused);
        cache.apply(&in_flight, Fetched::Dags(vec![dag]));

        assert!(cache.dags("prod").unwrap()[0].is_paused);
    }

    #[test]
    fn a_marked_task_instance_shows_its_new_state_at_once() {
        let mut cache = cache();
        let ticket = cache.begin_fetch("prod");
        cache.apply(
            &ticket,
            Fetched::TaskInstances {
                run: monday(),
                task_instances: vec![task_instance("extract")],
            },
        );

        cache.patch(
            "prod",
            Patch::TaskInstanceState {
                task_instance: extract(),
                state: TaskInstanceState::Failed,
            },
        );

        let instances = cache.task_instances("prod", &monday()).unwrap();
        assert_eq!(instances[0].state, Some(TaskInstanceState::Failed));
    }

    #[test]
    fn a_patch_lands_in_the_environment_it_was_made_for() {
        let mut cache = cache();
        for environment in ["prod", "dev"] {
            let ticket = cache.begin_fetch(environment);
            fetch_runs(
                &mut cache,
                &ticket,
                vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
            );
        }

        cache.patch("dev", mark_monday_failed());

        assert_eq!(monday_state(&cache, "prod"), DagRunState::Unknown);
        assert_eq!(monday_state(&cache, "dev"), DagRunState::Failed);
    }

    #[test]
    fn a_settled_mark_survives_a_fetch_that_does_not_return_its_rows() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let marked = cache.patch("prod", mark_monday_failed());
        cache.settle("prod", marked, true);

        let later = cache.begin_fetch("prod");
        cache.apply(
            &later,
            Fetched::TaskInstances {
                run: monday(),
                task_instances: vec![],
            },
        );

        assert_eq!(monday_state(&cache, "prod"), DagRunState::Failed);
    }

    #[test]
    fn settling_a_change_leaves_the_same_change_in_another_environment_alone() {
        let mut cache = cache();
        let mut marked = None;
        for environment in ["prod", "dev"] {
            let ticket = cache.begin_fetch(environment);
            fetch_runs(
                &mut cache,
                &ticket,
                vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
            );
            let id = cache.patch(environment, mark_monday_failed());
            if environment == "prod" {
                marked = Some(id);
            }
        }

        cache.settle("prod", marked.unwrap(), false);

        assert_eq!(monday_state(&cache, "dev"), DagRunState::Failed);
    }

    #[test]
    fn each_mark_is_settled_by_its_own_request() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let mark_success = Patch::DagRunState {
            run: monday(),
            state: DagRunState::Success,
        };

        let first_failed = cache.patch("prod", mark_monday_failed());
        let success = cache.patch("prod", mark_success);
        let second_failed = cache.patch("prod", mark_monday_failed());
        cache.settle("prod", second_failed, true);
        cache.settle("prod", success, true);
        cache.settle("prod", first_failed, false);

        // The last mark the server accepted was Failed.
        assert_eq!(monday_state(&cache, "prod"), DagRunState::Failed);
    }

    #[test]
    fn an_older_mark_gives_way_once_a_newer_one_is_confirmed() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let mark_success = Patch::DagRunState {
            run: monday(),
            state: DagRunState::Success,
        };
        let _failed = cache.patch("prod", mark_monday_failed());
        let success = cache.patch("prod", mark_success);

        cache.settle("prod", success, true);
        let after_settling = cache.begin_fetch("prod");
        let mut succeeded = run("monday", datetime!(2026-10-05 00:00 UTC));
        succeeded.state = DagRunState::Success;
        fetch_runs(&mut cache, &after_settling, vec![succeeded]);

        assert_eq!(monday_state(&cache, "prod"), DagRunState::Success);
    }

    #[test]
    fn an_older_mark_confirmed_after_a_fetch_started_still_shows() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let mark_success = Patch::DagRunState {
            run: monday(),
            state: DagRunState::Success,
        };
        let failed = cache.patch("prod", mark_monday_failed());
        let success = cache.patch("prod", mark_success);
        cache.settle("prod", success, true);
        let snapshot = cache.begin_fetch("prod");

        // The server applied Failed last, after the snapshot was read.
        cache.settle("prod", failed, true);
        let mut succeeded = run("monday", datetime!(2026-10-05 00:00 UTC));
        succeeded.state = DagRunState::Success;
        fetch_runs(&mut cache, &snapshot, vec![succeeded]);

        assert_eq!(monday_state(&cache, "prod"), DagRunState::Failed);
    }

    #[test]
    fn an_older_mark_confirmed_after_it_gave_way_shows_again() {
        let mut cache = cache();
        let first = cache.begin_fetch("prod");
        fetch_runs(
            &mut cache,
            &first,
            vec![run("monday", datetime!(2026-10-05 00:00 UTC))],
        );
        let mark_success = Patch::DagRunState {
            run: monday(),
            state: DagRunState::Success,
        };
        let failed = cache.patch("prod", mark_monday_failed());
        let success = cache.patch("prod", mark_success);
        cache.settle("prod", success, true);
        let snapshot = cache.begin_fetch("prod");
        let mut succeeded = run("monday", datetime!(2026-10-05 00:00 UTC));
        succeeded.state = DagRunState::Success;
        fetch_runs(&mut cache, &snapshot, vec![succeeded]);
        assert_eq!(monday_state(&cache, "prod"), DagRunState::Success);

        // Its confirmation arrives late: the server may have applied it last.
        cache.settle("prod", failed, true);

        assert_eq!(monday_state(&cache, "prod"), DagRunState::Failed);
    }
}
