# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.18.0](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.17.3...flowrs-airflow-v0.18.0) - 2026-12-30

### Added

- list the latest failed runs under the selected environment

## [0.17.3](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.17.2...flowrs-airflow-v0.17.3) - 2026-12-29

### Added

- show failed runs of the last 24 hours per environment

## [0.17.2](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.17.1...flowrs-airflow-v0.17.2) - 2026-12-29

### Fixed

- handle keys once and run helper commands on Windows ([#890](https://github.com/jvanbuel/flowrs/pull/890))

## [0.17.1](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.17.0...flowrs-airflow-v0.17.1) - 2026-12-27

### Other

- Merge pull request #805 from jvanbuel/claude/discovery-metadata-17976710831399
- Merge main into claude/discovery-metadata-17976710831399
- Add discovery metadata to the crates.io and PyPI packages

## [0.17.0](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.16.0...flowrs-airflow-v0.17.0) - 2026-12-25

### Added

- load older DAG runs while scrolling
- find failed DAG runs older than the newest 50

### Fixed

- stop loading runs when a page holds nothing new

## [0.16.0](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.15.3...flowrs-airflow-v0.16.0) - 2026-12-24

### Added

- make the tables easier to scan

### Fixed

- log in to Airflow 3 with a username and password
- list a queued run without a logical date as the newest

### Other

- Do not follow redirects when logging in

## [0.15.3](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.15.2...flowrs-airflow-v0.15.3) - 2026-12-24

### Other

- Remove duplication in config commands and managed services

## [0.15.2](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.15.1...flowrs-airflow-v0.15.2) - 2026-12-23

### Other

- Remove view model fields that the TUI never reads ([#845](https://github.com/jvanbuel/flowrs/pull/845))
- Update Rust crate aws-smithy-mocks to 0.3 ([#843](https://github.com/jvanbuel/flowrs/pull/843))
- Keep the MWAA environments listed before a page fails
- List MWAA environments beyond the first page
- Shorten Airflow 3 log lines and color their level
- Show log colors from Airflow 2

## [0.15.1](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.15.0...flowrs-airflow-v0.15.1) - 2026-12-22

### Other

- Move to reqwest 0.13

## [0.14.0](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.13.0...flowrs-airflow-v0.14.0) - 2026-11-25

### Fixed

- *(taskinstances)* address review on mapped task instance clears
- *(taskinstances)* [**breaking**] distinguish mapped task instances by map_index

## [0.13.0](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.12.0...flowrs-airflow-v0.13.0) - 2026-10-08

### Fixed

- fix fmt, clippy 1.99 assert_is_empty, address review

### Other

- Add command-based cookie auth
- Reject cookie auth over plaintext HTTP to remote hosts
- Support cookie auth

## [0.12.0](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.11.3...flowrs-airflow-v0.12.0) - 2026-09-02

### Changed

- **Breaking:** every fallible operation returns `AirflowError` instead of `anyhow::Error`; non-success responses carry Airflow's response body and parse failures include a body snippet
- **Breaking:** `endpoint()` returns the parsed `&Url`; `BaseClient` fields, `V1Client::base` / `V2Client::base` and `base_api` are no longer public
- **Breaking:** removed the unused `AirflowApiClient`, `create_api_client`, `fetch_all_dagruns` and `fetch_all_task_instances`

### Fixed

- *(airflow)* preserve proxy prefix and query string in the client

### Other

- Bound the body read on non-success responses
- Remove re-export-only shim modules
- Remove unreachable API operations and dead helpers
- *(airflow)* give the library a canonical error type

## [0.11.3](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.11.2...flowrs-airflow-v0.11.3) - 2026-08-30

### Other

- update Cargo.toml dependencies

## [0.11.2](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.11.1...flowrs-airflow-v0.11.2) - 2026-07-28

### Fixed

- *(airflow)* lint-clean expand_managed_services across feature combos; add cargo-hack CI

### Other

- *(conveyor)* cache the auth token instead of running the CLI on every request
- *(auth)* cache command-token auth instead of running the helper on every request
- implement Debug for public types; enable missing_debug_implementations
- convert #[allow] to #[expect] with reasons; enable allow_attributes_without_reason ([#677](https://github.com/jvanbuel/flowrs/pull/677))

## [0.11.1](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.11.0...flowrs-airflow-v0.11.1) - 2026-07-19

### Other

- centralize lints in [workspace.lints] and lint the airflow crate ([#674](https://github.com/jvanbuel/flowrs/pull/674))

## [0.11.0](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.10.8...flowrs-airflow-v0.11.0) - 2026-07-10

### Added

- editable params table for the DAG trigger popup
- trigger DAG runs with custom configuration params

## [0.10.8](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.10.7...flowrs-airflow-v0.10.8) - 2026-07-09

### Fixed

- *(airflow)* drop dry_run from v2 task instance PATCH

## [0.10.7](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.10.6...flowrs-airflow-v0.10.7) - 2026-07-01

### Added

- show scheduled and queued phases in the Gantt chart

## [0.10.6](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.10.5...flowrs-airflow-v0.10.6) - 2026-06-18

### Other

- Merge pull request #651 from jvanbuel/dependabot/cargo/aws-config-1.8.18
- *(deps)* bump google-cloud-auth from 1.10.0 to 1.12.0
- *(deps)* bump aws-sdk-mwaa from 1.106.0 to 1.108.0

## [0.10.5](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.10.4...flowrs-airflow-v0.10.5) - 2026-05-25

### Other

- *(deps)* bump aws-config from 1.8.16 to 1.8.17
- *(deps)* bump aws-sdk-mwaa from 1.105.0 to 1.106.0

## [0.10.4](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.10.3...flowrs-airflow-v0.10.4) - 2026-05-15

### Other

- update Cargo.toml dependencies

## [0.10.3](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.10.2...flowrs-airflow-v0.10.3) - 2026-05-10

### Fixed

- Handle missing display_name fields and improve JSON parse error reporting for Airflow v2.8.1 ([#628](https://github.com/jvanbuel/flowrs/pull/628))

## [0.10.2](https://github.com/jvanbuel/flowrs/compare/flowrs-airflow-v0.10.1...flowrs-airflow-v0.10.2) - 2026-04-23

### Added

- Add insecure SSL connection option ([#632](https://github.com/jvanbuel/flowrs/pull/632))

### Other

- *(deps)* bump google-cloud-auth from 1.7.0 to 1.8.0 ([#625](https://github.com/jvanbuel/flowrs/pull/625))
