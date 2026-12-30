# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.21.1](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.21.0...flowrs-tui-v0.21.1) - 2026-12-30

### Added

- open the logs on the latest try

### Fixed

- give the selected row a color that does not mean success
- show the schedule on the DAGs panel in the muted color

## [0.21.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.20.0...flowrs-tui-v0.21.0) - 2026-12-30

### Added

- select several failed runs with V
- mark a failed run from the environments panel
- list the failed runs of all environments in one list
- give the failed runs the lower half of the panel
- list the failed runs below the environments
- open a failed run from the environments panel
- draw the failed runs as a tree below the environment
- list the latest failed runs under the selected environment

### Fixed

- keep the failed runs right when requests overlap
- keep the cursor on its run while the opened one is not loaded
- keep the cursor within one list on the environments panel
- keep the cursor on the right run around a refresh
- keep the age of a failed run visible next to long ids

### Other

- show the failed runs in a FilterableTable

## [0.20.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.19.0...flowrs-tui-v0.20.0) - 2026-12-29

### Added

- color the failed run count and space out the columns
- show failed runs of the last 24 hours per environment

### Other

- find the failed run counts on Windows too
- check the failed run count in its own column

## [0.19.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.11...flowrs-tui-v0.19.0) - 2026-12-29

### Added

- sort task instances by duration

## [0.18.11](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.10...flowrs-tui-v0.18.11) - 2026-12-29

### Fixed

- handle keys once and run helper commands on Windows ([#890](https://github.com/jvanbuel/flowrs/pull/890))

## [0.18.10](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.9...flowrs-tui-v0.18.10) - 2026-12-28

### Other

- build the arm64 macOS release on an Intel runner ([#888](https://github.com/jvanbuel/flowrs/pull/888))

## [0.18.9](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.8...flowrs-tui-v0.18.9) - 2026-12-28

### Fixed

- do not quit on a held Ctrl-c while changes are unfinished ([#887](https://github.com/jvanbuel/flowrs/pull/887))
- send marks and clears two at a time ([#884](https://github.com/jvanbuel/flowrs/pull/884))

### Other

- *(deps)* update dependency macos to v26 ([#885](https://github.com/jvanbuel/flowrs/pull/885))
- build both macOS wheels on the Intel runner ([#883](https://github.com/jvanbuel/flowrs/pull/883))

## [0.18.8](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.7...flowrs-tui-v0.18.8) - 2026-12-27

### Added

- show the keys of the logs panel with ?

### Fixed

- *(deps)* update rust crate mimalloc to v3 ([#878](https://github.com/jvanbuel/flowrs/pull/878))

### Other

- Merge pull request #805 from jvanbuel/claude/discovery-metadata-17976710831399
- Keep the help hint on the logs visible
- Fix the quickstart and key descriptions in the README
- Keep the quickstart on Airflow 2
- Merge main into claude/discovery-metadata-17976710831399
- Explain in the README why to use flowrs and how to try it
- Merge remote-tracking branch 'origin/main' into claude/discovery-metadata-17976710831399
- Add discovery metadata to the crates.io and PyPI packages

## [0.18.7](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.6...flowrs-tui-v0.18.7) - 2026-12-25

### Added

- load older DAG runs while scrolling
- find failed DAG runs older than the newest 50

### Fixed

- fail when the file given with --file does not exist
- stop loading runs when a page holds nothing new
- keep the run count and refreshes right when the state changes

### Other

- check an older run after scrolling and always remove the config
- run flowrs in a terminal against a real Airflow

## [0.18.6](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.5...flowrs-tui-v0.18.6) - 2026-12-24

### Added

- clearer states, key hints and empty tables ([#870](https://github.com/jvanbuel/flowrs/pull/870))
- make the tables easier to scan

### Fixed

- log in to Airflow 3 with a username and password
- show the whole value while editing a trigger parameter
- select a row when filtering
- list a queued run without a logical date as the newest
- keep DAG names visible on narrow terminals

### Other

- re-record the demo GIF ([#871](https://github.com/jvanbuel/flowrs/pull/871))
- Fix the new Clippy lint in Rust 1.101
- Do not follow redirects when logging in
- Keep the cursor and visual selection on their rows while filtering

## [0.18.5](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.4...flowrs-tui-v0.18.5) - 2026-12-24

### Other

- Look up the active panel in one place
- Draw every table panel with the same code
- Fill filter suggestions in FilterableTable
- Keep discovered servers out of FlowrsConfig
- Keep the current environment only in the navigation path
- Remove duplication in config commands and managed services
- Share one popup for the clear, mark and trigger confirmations
- Split pending changes and task logs out of environment_state.rs ([#849](https://github.com/jvanbuel/flowrs/pull/849))

## [0.18.4](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.3...flowrs-tui-v0.18.4) - 2026-12-23

### Fixed

- stop fetching a finished log again before it is stored ([#844](https://github.com/jvanbuel/flowrs/pull/844))
- stop overwriting the config file on quit

### Other

- Pass DAG runs and task instances around as typed keys ([#846](https://github.com/jvanbuel/flowrs/pull/846))
- Remove view model fields that the TUI never reads ([#845](https://github.com/jvanbuel/flowrs/pull/845))
- Let the event loop own App instead of sharing it behind a lock ([#842](https://github.com/jvanbuel/flowrs/pull/842))
- Clean up finished worker tasks while flowrs runs ([#840](https://github.com/jvanbuel/flowrs/pull/840))
- Update Rust crate aws-smithy-mocks to 0.3 ([#843](https://github.com/jvanbuel/flowrs/pull/843))
- Give discovered environments a name of their own
- Show a failed environment launch only on the environments panel
- Load the first level at startup without waiting for a poll interval
- Fix opening the browser and the loading indicator
- List MWAA environments beyond the first page
- Shorten Airflow 3 log lines and color their level
- Update postgres Docker tag to v19 ([#823](https://github.com/jvanbuel/flowrs/pull/823))
- Keep highlighting fast and row counts right on long and emoji lines
- Draw only the visible part of a log, with its colors

## [0.18.3](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.2...flowrs-tui-v0.18.3) - 2026-12-22

### Other

- Update Terraform google to v8 ([#819](https://github.com/jvanbuel/flowrs/pull/819))
- Update redis Docker tag to v8 ([#818](https://github.com/jvanbuel/flowrs/pull/818))
- Update postgres Docker tag to v14 ([#817](https://github.com/jvanbuel/flowrs/pull/817))
- Update GitHub Artifact Actions ([#816](https://github.com/jvanbuel/flowrs/pull/816))
- Update dependency ubuntu to v26 ([#815](https://github.com/jvanbuel/flowrs/pull/815))
- Update astral-sh/setup-uv action to v10 ([#814](https://github.com/jvanbuel/flowrs/pull/814))
- Update apache/airflow Docker tag to v3 ([#813](https://github.com/jvanbuel/flowrs/pull/813))
- Update apache/airflow Docker tag to v2.11.2 ([#811](https://github.com/jvanbuel/flowrs/pull/811))
- Update actions/checkout action to v7 ([#812](https://github.com/jvanbuel/flowrs/pull/812))
- Let Renovate open PRs at any time instead of Monday mornings only
- Move to reqwest 0.13
- Replace Dependabot with Renovate and automerge green PRs

## [0.18.2](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.1...flowrs-tui-v0.18.2) - 2026-12-20

### Other

- Do not let a late trigger form or graph replace an open popup ([#802](https://github.com/jvanbuel/flowrs/pull/802))
- Keep the environment and the request key apart in the dedup key
- Dedup in-flight GetDagParams requests per DAG
- Show a DAG graph only over the run it was requested for
- Show DAG code, trigger form and graph only for the DAG on screen
- Open the environment list when the active server's client cannot be built ([#804](https://github.com/jvanbuel/flowrs/pull/804))
- Replace the README logo with an SVG

## [0.18.1](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.18.0...flowrs-tui-v0.18.1) - 2026-12-14

### Other

- *(deps)* bump aws-config from 1.13.4 to 1.14.0
- *(deps)* bump serde from 1.0.229 to 1.0.230
- *(deps)* bump serde_json from 1.0.154 to 1.0.157
- *(deps)* bump chrono from 0.4.45 to 0.4.46

## [0.17.1](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.17.0...flowrs-tui-v0.17.1) - 2026-11-30

### Other

- *(deps)* bump aws-config from 1.13.3 to 1.13.4
- *(deps)* bump aws-sdk-mwaa from 1.132.0 to 1.133.0
- *(deps)* bump ansi-to-tui from 8.0.1 to 9.0.0

## [0.17.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.16.7...flowrs-tui-v0.17.0) - 2026-11-25

### Fixed

- *(taskinstances)* wrap the clear popup warning and fit its height
- *(taskinstances)* address review on mapped task instance clears
- *(taskinstances)* [**breaking**] distinguish mapped task instances by map_index

### Other

- drop homepage, it duplicates repository

## [0.16.7](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.16.6...flowrs-tui-v0.16.7) - 2026-11-23

### Other

- *(deps)* bump regex from 1.13.1 to 1.13.2
- *(deps)* bump clap from 4.6.8 to 4.6.9
- *(deps)* bump aws-sdk-mwaa from 1.131.0 to 1.132.0

## [0.16.6](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.16.5...flowrs-tui-v0.16.6) - 2026-11-17

### Other

- *(ci)* upgrade cargo-dist to 0.34.0

## [0.16.5](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.16.4...flowrs-tui-v0.16.5) - 2026-11-16

### Other

- *(deps)* bump webbrowser from 1.2.6 to 1.2.7 ([#757](https://github.com/jvanbuel/flowrs/pull/757))
- *(deps)* bump google-cloud-auth from 1.18.0 to 1.19.0 ([#758](https://github.com/jvanbuel/flowrs/pull/758))
- *(deps)* bump aws-config from 1.13.0 to 1.13.1 ([#759](https://github.com/jvanbuel/flowrs/pull/759))

## [0.16.4](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.16.3...flowrs-tui-v0.16.4) - 2026-11-09

### Other

- *(deps)* bump toml from 1.1.8+spec-1.1.0 to 1.2.0+spec-1.1.0 ([#755](https://github.com/jvanbuel/flowrs/pull/755))

## [0.16.3](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.16.2...flowrs-tui-v0.16.3) - 2026-11-02

### Other

- *(deps)* bump unicode-width from 0.2.2 to 0.2.3 ([#753](https://github.com/jvanbuel/flowrs/pull/753))
- *(deps)* bump aws-sdk-mwaa from 1.126.0 to 1.127.0 ([#752](https://github.com/jvanbuel/flowrs/pull/752))

## [0.16.2](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.16.1...flowrs-tui-v0.16.2) - 2026-10-26

### Other

- *(deps)* bump webbrowser from 1.2.4 to 1.2.5 ([#747](https://github.com/jvanbuel/flowrs/pull/747))
- *(deps)* bump tokio from 1.54.0 to 1.54.1 ([#748](https://github.com/jvanbuel/flowrs/pull/748))
- *(deps)* bump aws-config from 1.12.0 to 1.13.0 ([#749](https://github.com/jvanbuel/flowrs/pull/749))
- *(deps)* bump google-cloud-auth from 1.17.0 to 1.18.0 ([#750](https://github.com/jvanbuel/flowrs/pull/750))

## [0.16.1](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.16.0...flowrs-tui-v0.16.1) - 2026-10-20

### Fixed

- *(logs)* measure scroll bottom in wrapped rows ([#746](https://github.com/jvanbuel/flowrs/pull/746))

### Other

- *(deps)* bump serde_json from 1.0.151 to 1.0.154 ([#744](https://github.com/jvanbuel/flowrs/pull/744))
- *(deps)* bump tokio from 1.53.2 to 1.53.3 ([#743](https://github.com/jvanbuel/flowrs/pull/743))
- *(deps)* bump toml from 1.1.7+spec-1.1.0 to 1.1.8+spec-1.1.0

## [0.16.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.15.2...flowrs-tui-v0.16.0) - 2026-10-08

### Fixed

- fix fmt, clippy 1.99 assert_is_empty, address review

### Other

- Add command-based cookie auth
- Support cookie auth
- *(deps)* bump google-cloud-auth from 1.16.0 to 1.17.0
- *(deps)* bump thiserror from 2.0.20 to 2.0.21
- *(deps)* bump aws-sdk-mwaa from 1.120.0 to 1.121.0
- *(deps)* bump toml from 1.1.5+spec-1.1.0 to 1.1.6+spec-1.1.0
- *(deps)* bump clap from 4.6.6 to 4.6.7 ([#729](https://github.com/jvanbuel/flowrs/pull/729))
- Merge pull request #728 from jvanbuel/dependabot/cargo/aws-sdk-mwaa-1.120.0
- *(deps)* bump aws-sdk-mwaa from 1.118.0 to 1.120.0
- *(deps)* bump dirs from 6.0.0 to 7.0.0

## [0.15.2](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.15.1...flowrs-tui-v0.15.2) - 2026-09-07

### Other

- *(readme)* serve LFS images from media.githubusercontent.com

## [0.15.1](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.15.0...flowrs-tui-v0.15.1) - 2026-09-07

### Other

- update Cargo.lock dependencies

## [0.15.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.14.1...flowrs-tui-v0.15.0) - 2026-09-02

### Added

- Autocomplete for the free-text `owners`, `tags`, `operator` and `endpoint` filter fields
- The error popup shows Airflow's own reason when a trigger, clear or mark request is rejected

### Fixed

- DAG list cursor and filter no longer carry over when switching environments
- Log try selection and scroll position no longer carry over when switching environments
- Optimistic mark updates on DAG runs and task instances are no longer reverted by the next refresh
- Reverse-proxy path prefixes are preserved in API requests and "open in browser" URLs
- Truncated text is measured in terminal columns, so wide characters no longer overflow their cell; breadcrumbs clip with `…`

### Other

- Encapsulate `FilterableTable` behind an item-oriented API and stop cloning matched rows on every keystroke and refresh
- Unify the two truncate helpers

- Bound the body read on non-success responses
- Tidy imports and docs after the trait-layer removal
- Remove re-export-only shim modules
- Collapse single-implementation Airflow trait layer
- Remove unreachable API operations and dead helpers
- *(airflow)* give the library a canonical error type

## [0.14.1](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.14.0...flowrs-tui-v0.14.1) - 2026-08-30

### Added

- publish flowrs to PyPI ([#717](https://github.com/jvanbuel/flowrs/pull/717))

## [0.14.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.13.5...flowrs-tui-v0.14.0) - 2026-08-24

### Added

- add vim-style search to log viewer panel ([#600](https://github.com/jvanbuel/flowrs/pull/600))

### Other

- *(deps)* bump aws-sdk-mwaa from 1.113.0 to 1.114.0 ([#715](https://github.com/jvanbuel/flowrs/pull/715))
- *(deps)* bump aws-config from 1.10.1 to 1.11.0 ([#714](https://github.com/jvanbuel/flowrs/pull/714))

## [0.13.5](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.13.4...flowrs-tui-v0.13.5) - 2026-08-17

### Other

- update Cargo.lock dependencies

## [0.13.4](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.13.3...flowrs-tui-v0.13.4) - 2026-08-03

### Other

- update Cargo.lock dependencies

## [0.13.3](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.13.2...flowrs-tui-v0.13.3) - 2026-07-28

### Fixed

- *(app)* do not error-exit when the on-quit config save fails
- *(events)* stop the event loop when the receiver is gone ([#681](https://github.com/jvanbuel/flowrs/pull/681))

### Other

- *(deps)* bump tokio from 1.53.0 to 1.53.1
- *(deps)* bump time from 0.3.53 to 0.3.54
- *(deps)* bump clap from 4.6.2 to 4.6.3
- *(deps)* bump serde_json from 1.0.150 to 1.0.151
- use mimalloc as the global allocator
- *(filter)* borrow candidate maps instead of cloning them on every keypress
- *(app)* dispatch panel updates via App method, borrowing the nav context instead of cloning it
- *(dagruns)* parse the row time format once instead of per row per frame
- *(logs)* cache syntect sets and avoid per-frame line clones in DAG code view
- *(events)* read terminal events via async EventStream
- implement Debug for public types; enable missing_debug_implementations
- use Arc::clone over .clone(); enable clone_on_ref_ptr lint
- convert #[allow] to #[expect] with reasons; enable allow_attributes_without_reason ([#677](https://github.com/jvanbuel/flowrs/pull/677))

## [0.13.2](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.13.1...flowrs-tui-v0.13.2) - 2026-07-19

### Fixed

- *(worker)* surface 'open in browser' failures to the user ([#673](https://github.com/jvanbuel/flowrs/pull/673))
- *(config)* return a clean error when 'config update' gets an unknown server name ([#670](https://github.com/jvanbuel/flowrs/pull/670))

### Other

- centralize lints in [workspace.lints] and lint the airflow crate ([#674](https://github.com/jvanbuel/flowrs/pull/674))

## [0.13.1](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.13.0...flowrs-tui-v0.13.1) - 2026-07-18

### Fixed

- prevent panic when opening Airflow UI with empty log list ([#667](https://github.com/jvanbuel/flowrs/pull/667))

### Other

- *(tui)* unify popup chrome, round the logs pane, theme filter greys ([#666](https://github.com/jvanbuel/flowrs/pull/666))

## [0.13.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.10...flowrs-tui-v0.13.0) - 2026-07-10

### Added

- wrap enum values in the trigger popup and edit them on Enter
- editable params table for the DAG trigger popup
- trigger DAG runs with custom configuration params

### Fixed

- show invalid-JSON in red and re-fetch dag params on popup open
- flag invalid JSON in examples params too
- don't open the text editor for enum params
- keep trigger popup Yes/No visible and size value column to content
- truncate long keys by display width and wrap ghost text
- address CodeRabbit review on trigger popup
- address CodeRabbit review on trigger popup ([#624](https://github.com/jvanbuel/flowrs/pull/624))

### Other

- simplify trigger table row building
- split the dag-run popup rendering into logical units
- keep only the blank-buttons regression test
- fix cargo fmt on trigger popup render
- Update src/app/model/dagruns/popup/render.rs

## [0.12.10](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.9...flowrs-tui-v0.12.10) - 2026-07-09

### Other

- updated the following local packages: flowrs-airflow, flowrs-config

## [0.12.9](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.8...flowrs-tui-v0.12.9) - 2026-07-01

### Added

- show scheduled and queued phases in the Gantt chart

### Other

- rustfmt
- drop redundant width-only Gantt bar tests
- move Gantt color legend into the task-instance view

## [0.12.8](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.7...flowrs-tui-v0.12.8) - 2026-06-22

### Other

- update Cargo.lock dependencies

## [0.12.7](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.6...flowrs-tui-v0.12.7) - 2026-06-18

### Other

- *(deps)* bump aws-sdk-mwaa from 1.108.0 to 1.109.0
- Merge pull request #651 from jvanbuel/dependabot/cargo/aws-config-1.8.18
- Merge pull request #652 from jvanbuel/dependabot/cargo/log-0.4.32

## [0.12.6](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.5...flowrs-tui-v0.12.6) - 2026-05-25

### Other

- *(deps)* bump openssl from 0.10.79 to 0.10.80
- *(deps)* bump aws-config from 1.8.16 to 1.8.17
- Merge pull request #642 from jvanbuel/dependabot/cargo/log-0.4.30
- Merge pull request #643 from jvanbuel/dependabot/cargo/aws-sdk-mwaa-1.106.0
- *(deps)* bump serde_json from 1.0.149 to 1.0.150

## [0.12.5](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.4...flowrs-tui-v0.12.5) - 2026-05-15

### Fixed

- enable rustls-tls-native-roots for managed Airflow TLS

## [0.12.4](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.3...flowrs-tui-v0.12.4) - 2026-05-10

### Fixed

- Handle missing display_name fields and improve JSON parse error reporting for Airflow v2.8.1 ([#628](https://github.com/jvanbuel/flowrs/pull/628))

### Other

- *(deps)* bump openssl from 0.10.78 to 0.10.79 ([#637](https://github.com/jvanbuel/flowrs/pull/637))
- *(deps)* bump catppuccin from 2.7.0 to 2.8.0 ([#635](https://github.com/jvanbuel/flowrs/pull/635))

## [0.12.3](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.2...flowrs-tui-v0.12.3) - 2026-04-23

### Added

- Add insecure SSL connection option ([#632](https://github.com/jvanbuel/flowrs/pull/632))
- add DAG dependency graph visualization popup ([#621](https://github.com/jvanbuel/flowrs/pull/621))

### Other

- *(deps)* bump openssl from 0.10.76 to 0.10.78 ([#634](https://github.com/jvanbuel/flowrs/pull/634))
- *(deps)* bump tokio from 1.51.0 to 1.51.1 ([#633](https://github.com/jvanbuel/flowrs/pull/633))
- *(deps)* bump toml from 1.0.7+spec-1.1.0 to 1.1.2+spec-1.1.0 ([#629](https://github.com/jvanbuel/flowrs/pull/629))
- *(deps)* bump google-cloud-auth from 1.7.0 to 1.8.0 ([#625](https://github.com/jvanbuel/flowrs/pull/625))
- *(deps)* bump tokio from 1.50.0 to 1.51.0 ([#630](https://github.com/jvanbuel/flowrs/pull/630))

## [0.12.2](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.1...flowrs-tui-v0.12.2) - 2026-03-22

### Other

- update Cargo.lock dependencies

## [0.12.1](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.12.0...flowrs-tui-v0.12.1) - 2026-03-15

### Other

- reduce mutex lock hold times in worker handlers ([#618](https://github.com/jvanbuel/flowrs/pull/618))

## [0.12.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.11.0...flowrs-tui-v0.12.0) - 2026-03-14

### Added

- add dark/light theme support with auto-detection

## [0.11.0](https://github.com/jvanbuel/flowrs/compare/flowrs-tui-v0.10.1...flowrs-tui-v0.11.0) - 2026-03-13

### Other

- split into multiple crates ([#613](https://github.com/jvanbuel/flowrs/pull/613))

## [0.10.1](https://github.com/jvanbuel/flowrs/compare/v0.10.0...v0.10.1) - 2026-03-13

### Fixed

- asset-triggered DAGs appear with type 'unknown'

### Other

- Update the install instructions for Homebrew along with a few small proofreading edits.

## [0.10.0](https://github.com/jvanbuel/flowrs/compare/v0.9.6...v0.10.0) - 2026-03-09

### Added

- add configurable API poll interval with CLI support

### Other

- *(deps)* bump webbrowser from 1.1.0 to 1.2.0
- *(deps)* bump toml from 1.0.4+spec-1.1.0 to 1.0.6+spec-1.1.0

## [0.9.6](https://github.com/jvanbuel/flowrs/compare/v0.9.5...v0.9.6) - 2026-03-05

### Fixed

- give task instance names more room in TaskInstance panel

## [0.9.5](https://github.com/jvanbuel/flowrs/compare/v0.9.4...v0.9.5) - 2026-02-25

### Fixed

- key Gantt cache on (DagId, DagRunId) to prevent cross-DAG leaks
- reset Gantt retry cache when navigating to a different DAG run
- preserve cached retry data in Gantt chart during refresh

## [0.9.4](https://github.com/jvanbuel/flowrs/compare/v0.9.3...v0.9.4) - 2026-02-23

### Other

- *(deps)* bump strum from 0.27.2 to 0.28.0
- *(deps)* bump throbber-widgets-tui from 0.10.0 to 0.11.0

## [0.9.3](https://github.com/jvanbuel/flowrs/compare/v0.9.2...v0.9.3) - 2026-02-21

### Added

- add DAG code viewer to DAG panel via 'v' key

### Other

- extract duplicated DAG not found error into variable
- format code with cargo fmt

## [0.9.2](https://github.com/jvanbuel/flowrs/compare/v0.9.1...v0.9.2) - 2026-02-21

### Added

- add Gantt chart to task instances panel

## [0.9.1](https://github.com/jvanbuel/flowrs/compare/v0.9.0...v0.9.1) - 2026-02-21

### Fixed

- use RangeInclusive::contains to satisfy clippy
- don't use current time as end_date for non-running entities
- run token command off async runtime and fix quote stripping
- redact credentials in Debug impls for auth providers
- redact api_token in AstronomerAuthProvider Debug impl

### Other

- split core auth providers into separate files
- remove unnecessary Clone from client types
- apply cargo fmt
- extract authentication into AuthProvider trait

## [0.8.11](https://github.com/jvanbuel/flowrs/compare/v0.8.10...v0.8.11) - 2026-02-16

### Other

- *(deps)* bump toml from 0.9.12+spec-1.1.0 to 1.0.1+spec-1.1.0
- *(deps)* bump futures from 0.3.31 to 0.3.32
- replace boolean flags with enums in popups and log viewer

## [0.8.10](https://github.com/jvanbuel/flowrs/compare/v0.8.9...v0.8.10) - 2026-02-14

### Fixed

- use BTreeMap for consistent Airflow log field ordering

### Other

- replace stringly-typed state fields with typed enums
- Change try_number from i64 to u32 and task_try from u16 to u32 ([#570](https://github.com/jvanbuel/flowrs/pull/570))
- replace visual_mode bool + visual_anchor Option with single Option ([#566](https://github.com/jvanbuel/flowrs/pull/566))
- Remove dead `confirm` field from MarkDagRunPopup and MarkTaskInstancePopup ([#565](https://github.com/jvanbuel/flowrs/pull/565))
- replace TokenCmd struct with TokenSource enum ([#572](https://github.com/jvanbuel/flowrs/pull/572))
- replace DagCodeWidget with Option<DagCodeView> ([#571](https://github.com/jvanbuel/flowrs/pull/571))
- Refactor NavigationContext from flat struct to hierarchical enum ([#569](https://github.com/jvanbuel/flowrs/pull/569))
- remove vestigial `startup` boolean from App ([#568](https://github.com/jvanbuel/flowrs/pull/568))
- simplify FlowrsConfig servers/managed_services from Option<Vec<>> to Vec<> ([#567](https://github.com/jvanbuel/flowrs/pull/567))
- replace type aliases with newtypes and flatten nested HashMaps ([#563](https://github.com/jvanbuel/flowrs/pull/563))

## [0.8.9](https://github.com/jvanbuel/flowrs/compare/v0.8.8...v0.8.9) - 2026-02-14

### Other

- Fix async handler data corruption when active environment changes ([#562](https://github.com/jvanbuel/flowrs/pull/562))
- centralize navigation context, flatten cache, add request d… ([#560](https://github.com/jvanbuel/flowrs/pull/560))

## [0.8.8](https://github.com/jvanbuel/flowrs/compare/v0.8.7...v0.8.8) - 2026-02-13

### Fixed

- task sorting in Airflow v3 ([#557](https://github.com/jvanbuel/flowrs/pull/557))

## [0.8.7](https://github.com/jvanbuel/flowrs/compare/v0.8.6...v0.8.7) - 2026-02-09

### Other

- *(deps)* bump anyhow from 1.0.100 to 1.0.101 ([#552](https://github.com/jvanbuel/flowrs/pull/552))
- *(deps)* bump webbrowser from 1.0.6 to 1.1.0 ([#553](https://github.com/jvanbuel/flowrs/pull/553))
- *(deps)* bump aws-sdk-mwaa from 1.98.0 to 1.99.0 ([#554](https://github.com/jvanbuel/flowrs/pull/554))
- *(deps)* bump inquire from 0.9.2 to 0.9.3 ([#555](https://github.com/jvanbuel/flowrs/pull/555))
- *(deps)* bump regex from 1.12.2 to 1.12.3 ([#556](https://github.com/jvanbuel/flowrs/pull/556))
- *(deps)* bump time from 0.3.46 to 0.3.47 ([#550](https://github.com/jvanbuel/flowrs/pull/550))

## [0.8.6](https://github.com/jvanbuel/flowrs/compare/v0.8.5...v0.8.6) - 2026-01-31

### Added

- *(tests)* add JWT authentication support for Airflow 3.x tests

### Fixed

- *(tests)* relax dag_stats assertion for empty run history
- *(ci)* improve password file retrieval for Airflow 3.x
- *(ci)* pass FAB env vars via docker exec after FAB is installed
- *(ci)* remove --user flag for virtualenv pip install
- *(ci)* use python -m pip to avoid PATH issues
- *(ci)* use pip install --user instead of root
- *(ci)* run pip install as root in Airflow container
- *(ci)* update integration tests for Airflow 2.x and 3.x
- *(ci)* replace service container with manual docker run

### Other

- allow dead_code in test common module
- fix clippy uninlined_format_args lint

## [0.8.5](https://github.com/jvanbuel/flowrs/compare/v0.8.4...v0.8.5) - 2026-01-31

### Other

- use run_after ordering for v2 dagrun listing

## [0.8.4](https://github.com/jvanbuel/flowrs/compare/v0.8.3...v0.8.4) - 2026-01-29

### Fixed

- list paginated DAGs

## [0.8.3](https://github.com/jvanbuel/flowrs/compare/v0.8.2...v0.8.3) - 2026-01-26

### Other

- *(deps)* bump time from 0.3.45 to 0.3.46

## [0.8.2](https://github.com/jvanbuel/flowrs/compare/v0.8.1...v0.8.2) - 2026-01-23

### Fixed

- *(duration)* prevent negative durations from propagating to UI
- *(taskinstances)* show updating duration for running tasks

### Other

- *(readme)* add project badges
- *(deps)* bump chrono from 0.4.42 to 0.4.43
- *(deps)* bump time from 0.3.44 to 0.3.45
- *(deps)* bump inquire from 0.9.1 to 0.9.2
- *(deps)* bump aws-sdk-mwaa from 1.97.0 to 1.98.0
- *(deps)* bump toml from 0.9.10+spec-1.1.0 to 0.9.11+spec-1.1.0
- *(deps)* bump ansi-to-tui from 8.0.0 to 8.0.1

## [0.8.1](https://github.com/jvanbuel/flowrs/compare/v0.8.0...v0.8.1) - 2026-01-08

### Added

- add gg and G keybindings to logs panel

### Fixed

- clear event buffer on non-g keys for gg keybinding

### Other

- move V1 log parsing to client conversion layer
- improve logs panel code structure
- simplify gg keybinding logic
- *(deps)* bump lru from 0.16.2 to 0.16.3
- *(deps)* bump tokio from 1.48.0 to 1.49.0
- *(deps)* bump clap from 4.5.53 to 4.5.54 ([#514](https://github.com/jvanbuel/flowrs/pull/514))
- update gifs

## [0.7.8](https://github.com/jvanbuel/flowrs/compare/v0.7.7...v0.7.8) - 2025-12-31

### Fixed

- add conveyor auth timeout ([#506](https://github.com/jvanbuel/flowrs/pull/506))

### Other

- dependency reduction ([#508](https://github.com/jvanbuel/flowrs/pull/508))

## [0.7.7](https://github.com/jvanbuel/flowrs/compare/v0.7.6...v0.7.7) - 2025-12-29

### Other

- update dependencies
- *(deps)* bump serde_json from 1.0.145 to 1.0.148 ([#501](https://github.com/jvanbuel/flowrs/pull/501))
- *(deps)* bump reqwest from 0.12.26 to 0.12.28 ([#502](https://github.com/jvanbuel/flowrs/pull/502))

## [0.7.6](https://github.com/jvanbuel/flowrs/compare/v0.7.5...v0.7.6) - 2025-12-21

### Other

- [WIP] Update help commands popup text color for better visibility ([#494](https://github.com/jvanbuel/flowrs/pull/494))

## [0.7.5](https://github.com/jvanbuel/flowrs/compare/v0.7.4...v0.7.5) - 2025-12-21

### Added

- add DAG trigger to DAG  panel ([#493](https://github.com/jvanbuel/flowrs/pull/493))
- topological sort for tasks ([#489](https://github.com/jvanbuel/flowrs/pull/489))
- improve dagstats handling ([#486](https://github.com/jvanbuel/flowrs/pull/486))

### Fixed

- missing indentation in DAG code popup ([#492](https://github.com/jvanbuel/flowrs/pull/492))

### Other

- small refactorings ([#488](https://github.com/jvanbuel/flowrs/pull/488))

## [0.7.4](https://github.com/jvanbuel/flowrs/compare/v0.7.3...v0.7.4) - 2025-12-20

### Added

- disable API calls when TUI is unfocused

### Other

- Refactor verbose Option patterns to idiomatic combinators ([#484](https://github.com/jvanbuel/flowrs/pull/484))
- Simplify Default implementations for model structs
- Fix unnecessary saturating_sub in previous() method
- Improve test comments for clarity
- Fix StatefulTable panic on empty items with comprehensive tests
- Replace unwrap() with expect() in production code
- add testing in ci

## [0.7.3](https://github.com/jvanbuel/flowrs/compare/v0.7.2...v0.7.3) - 2025-12-18

### Other

- Address code review comments: optimize test code
- Fix DAG run sorting to use logical_date instead of start_date
- Update STATE_RUNNING color to bright lime green for better distinction from success state

## [0.7.2](https://github.com/jvanbuel/flowrs/compare/v0.7.1...v0.7.2) - 2025-12-14

### Added

- add breadcrumb navigation and styled filter indicators

## [0.7.1](https://github.com/jvanbuel/flowrs/compare/v0.7.0...v0.7.1) - 2025-12-14

### Added

- add tabs

### Other

- update gifs

## [0.6.0](https://github.com/jvanbuel/flowrs/compare/v0.5.1...v0.6.0) - 2025-12-14

### Added

- replace M marking with V visual selection mode

## [0.5.1](https://github.com/jvanbuel/flowrs/compare/v0.5.0...v0.5.1) - 2025-12-14

### Fixed

- readd dist profile

## [0.4.5](https://github.com/jvanbuel/flowrs/compare/v0.4.4...v0.4.5) - 2025-12-12

### Fixed

- new cargo-dist version

## [0.4.4](https://github.com/jvanbuel/flowrs/compare/v0.4.3...v0.4.4) - 2025-12-12

### Fixed

- update github actions runners

## [0.4.3](https://github.com/jvanbuel/flowrs/compare/v0.4.2...v0.4.3) - 2025-12-08

### Other

- *(deps)* bump log from 0.4.28 to 0.4.29
- refactor worker
- *(deps)* bump mockito from 1.7.0 to 1.7.1
- *(deps)* bump aws-sdk-mwaa from 1.94.0 to 1.96.0 ([#454](https://github.com/jvanbuel/flowrs/pull/454))
- *(deps)* bump aws-config from 1.8.10 to 1.8.11 ([#456](https://github.com/jvanbuel/flowrs/pull/456))
- *(deps)* bump clap from 4.5.51 to 4.5.53 ([#455](https://github.com/jvanbuel/flowrs/pull/455))
- *(deps)* bump aws-config from 1.8.8 to 1.8.10 ([#451](https://github.com/jvanbuel/flowrs/pull/451))
- Merge pull request #452 from jvanbuel/dependabot/cargo/clap-4.5.51

## [0.4.2](https://github.com/jvanbuel/flowrs/compare/v0.4.1...v0.4.2) - 2025-10-23

### Fixed

- list all task instances of a DagRun

## [0.4.1](https://github.com/jvanbuel/flowrs/compare/v0.4.0...v0.4.1) - 2025-10-22

### Added

- use HashMap for environments api resources and clients instead of swapping them at the App top-level

## [0.3.2](https://github.com/jvanbuel/flowrs/compare/v0.3.1...v0.3.2) - 2025-10-22

### Fixed

- return default conveyor api endpoint if default selected

## [0.3.1](https://github.com/jvanbuel/flowrs/compare/v0.3.0...v0.3.1) - 2025-10-22

### Fixed

- use built-in panic hooks of ratatui to restore terminal after panic

### Other

- *(deps)* bump regex from 1.12.1 to 1.12.2
- Merge pull request #434 from jvanbuel/dependabot/cargo/webbrowser-1.0.6
- Merge pull request #433 from jvanbuel/dependabot/cargo/clap-4.5.49
- Merge pull request #436 from jvanbuel/dependabot/cargo/reqwest-0.12.24
- *(deps)* bump reqwest from 0.12.23 to 0.12.24
- Update support status for MWAA in README

## [0.1.17](https://github.com/jvanbuel/flowrs/compare/v0.1.16...v0.1.17) - 2025-10-08

### Fixed

- only show rotating flowrs logo once

## [0.1.16](https://github.com/jvanbuel/flowrs/compare/v0.1.15...v0.1.16) - 2025-10-08

### Added

- show error popup

## [0.1.15](https://github.com/jvanbuel/flowrs/compare/v0.1.14...v0.1.15) - 2025-10-08

### Added

- refactor to use conveyor client, enable switching between tenants

## [0.1.14](https://github.com/jvanbuel/flowrs/compare/v0.1.13...v0.1.14) - 2025-04-30

### Fixed

- automatic conveyor login

### Other

- *(deps)* bump toml from 0.8.20 to 0.8.21

## [0.1.13](https://github.com/jvanbuel/flowrs/compare/v0.1.12...v0.1.13) - 2025-04-21

### Other

- Merge pull request #355 from jvanbuel/release-plz-2025-04-21T15-11-08Z

## [0.1.12](https://github.com/jvanbuel/flowrs/compare/v0.1.11...v0.1.12) - 2025-04-21

### Fixed

- use own username in homebrew publishing step

## [0.1.11](https://github.com/jvanbuel/flowrs/compare/v0.1.10...v0.1.11) - 2025-04-21

### Fixed

- release with newer ubuntu version

## [0.1.9](https://github.com/jvanbuel/flowrs/compare/v0.1.8...v0.1.9) - 2025-04-21

### Added

- remove dependency on jq for getting conveyor tokens

### Fixed

- remove leading slash so conveyor URLs for DagRuns and Task Instances are correctly formed

### Other

- *(deps)* bump clap from 4.5.36 to 4.5.37
- Merge pull request #349 from jvanbuel/dependabot/cargo/clap-4.5.36
- *(deps)* bump anyhow from 1.0.97 to 1.0.98
- Merge pull request #346 from jvanbuel/dependabot/cargo/crossterm-0.29.0
- Merge pull request #345 from jvanbuel/dependabot/cargo/env_logger-0.11.8
- Merge pull request #344 from jvanbuel/dependabot/cargo/openssl-0.10.72
- Merge pull request #347 from jvanbuel/dependabot/cargo/tokio-1.44.2
- *(deps)* bump log from 0.4.26 to 0.4.27
- Merge pull request #337 from jvanbuel/dependabot/cargo/env_logger-0.11.7
- Merge pull request #339 from jvanbuel/dependabot/cargo/webbrowser-1.0.4
- Merge pull request #341 from jvanbuel/dependabot/cargo/tokio-1.44.1
- Merge pull request #342 from jvanbuel/dependabot/cargo/time-0.3.41
- *(deps)* bump reqwest from 0.12.12 to 0.12.15
- *(deps)* bump serde from 1.0.218 to 1.0.219
- Merge pull request #332 from jvanbuel/dependabot/cargo/ring-0.17.13
- Merge pull request #334 from jvanbuel/dependabot/cargo/indoc-2.0.6
- Merge pull request #335 from jvanbuel/dependabot/cargo/serde_json-1.0.140
- *(deps)* bump mockito from 1.6.1 to 1.7.0
- Merge pull request #328 from jvanbuel/dependabot/cargo/clap-4.5.31
- Merge pull request #329 from jvanbuel/dependabot/cargo/chrono-0.4.40
- Merge pull request #330 from jvanbuel/dependabot/cargo/rstest-0.25.0
- *(deps)* bump anyhow from 1.0.96 to 1.0.97
- Merge pull request #322 from jvanbuel/dependabot/cargo/log-0.4.26
- *(deps)* bump log from 0.4.25 to 0.4.26
- Merge pull request #324 from jvanbuel/dependabot/cargo/anyhow-1.0.96
- Merge pull request #325 from jvanbuel/dependabot/cargo/serde_json-1.0.139
- *(deps)* bump clap from 4.5.29 to 4.5.30
- update dependencies
- Merge pull request #320 from jvanbuel/dependabot/cargo/clap-4.5.29
- *(deps)* bump clap from 4.5.28 to 4.5.29
- Merge pull request #318 from jvanbuel/dependabot/cargo/openssl-0.10.70
- *(deps)* bump openssl from 0.10.69 to 0.10.70
- Merge pull request #315 from jvanbuel/dependabot/cargo/toml-0.8.20
- *(deps)* bump toml from 0.8.19 to 0.8.20

## [0.1.8](https://github.com/jvanbuel/flowrs/compare/v0.1.7...v0.1.8) - 2025-01-31

### Fixed

- allow using Left/Right keys for switching between TaskInstance logs

### Other

- Make state field optional so running DagRuns can be deserialized correctly

## [0.1.7](https://github.com/jvanbuel/flowrs/compare/v0.1.6...v0.1.7) - 2025-01-20

### Fixed

- persist last selected config state when switching between configurations

### Other

- default to empty config if no config file exists
- Merge pull request [#304](https://github.com/jvanbuel/flowrs/pull/304) from jvanbuel/dependabot/cargo/log-0.4.25
- *(deps)* bump serde_json from 1.0.135 to 1.0.137
- Merge pull request [#299](https://github.com/jvanbuel/flowrs/pull/299) from jvanbuel/dependabot/cargo/dirs-6.0.0
- Merge pull request [#300](https://github.com/jvanbuel/flowrs/pull/300) from jvanbuel/dependabot/cargo/tokio-1.43.0
- Merge pull request [#301](https://github.com/jvanbuel/flowrs/pull/301) from jvanbuel/dependabot/cargo/serde_json-1.0.135
- *(deps)* bump clap from 4.5.23 to 4.5.26
- *(deps)* bump reqwest from 0.12.11 to 0.12.12
- *(deps)* bump rstest from 0.23.0 to 0.24.0
- update README with managed service configuration

## [0.1.6](https://github.com/jvanbuel/flowrs/compare/v0.1.5...v0.1.6) - 2024-12-28

### Fixed

- do not handle non-tick events when loading
- reduce gif sizes

### Added
- Show cursor position
- Create CODE_OF_CONDUCT.md
- Create LICENSE

### Changed
- Update vhs gif
- Refactor filter into widget
- Refactor command help with lazy static
- Update issue templates

### Dependencies
- Bump chrono from 0.4.38 to 0.4.39
- Merge pull request [#290](https://github.com/jvanbuel/flowrs/pull/290) from jvanbuel/dependabot/cargo/serde_json-1.0.134
- Merge pull request [#291](https://github.com/jvanbuel/flowrs/pull/291) from jvanbuel/dependabot/cargo/anyhow-1.0.95
- *(deps)* bump env_logger from 0.11.5 to 0.11.6
- update vhs gif
- Merge pull request [#286](https://github.com/jvanbuel/flowrs/pull/286) from jvanbuel/dependabot/cargo/chrono-0.4.39
- *(deps)* bump chrono from 0.4.38 to 0.4.39
- show cursor position
- refactor filter into widget
- Create CODE_OF_CONDUCT.md
- Update issue templates
- Create LICENSE
- refactor command help with lazy static

## [0.1.5](https://github.com/jvanbuel/flowrs/compare/v0.1.4...v0.1.5) - 2024-12-08

### Added

- open browser to endpoint when pressing 'o'
- use rounded corners for Blocks
- use anyhow instead of custom errors
- add cli command to enable/disable managed services
- implement gg key binding for jumping to top

### Fixed

- UI issues and filter not consuming events
- spinner UI hangs when pressing escape
- remove trigger command from taskinstances

### Other

- replace lazy_static with stdlib LazyLock
- persist active config

## [0.1.4](https://github.com/jvanbuel/flowrs/compare/v0.1.3...v0.1.4) - 2024-11-29

### Fixed

- consume key when commands are exited

### Other

- *(deps)* bump rustls from 0.23.17 to 0.23.18
- *(deps)* bump url from 2.5.3 to 2.5.4
- update installation instructions in README.md

## [0.1.3](https://github.com/jvanbuel/flowrs/compare/v0.1.2...v0.1.3) - 2024-11-17

### Other

- use flowrs as homebrew formula name

## [0.1.2](https://github.com/jvanbuel/flowrs/compare/v0.1.1...v0.1.2) - 2024-11-17

### Other

- use git-lfs for gifs

## [0.1.1](https://github.com/jvanbuel/flowrs/compare/v0.1.0...v0.1.1) - 2024-11-16

### Other

- first release
