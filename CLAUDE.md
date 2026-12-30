# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

Flowrs is a Terminal User Interface (TUI) application for Apache Airflow built with Rust and the ratatui library. It allows users to monitor, inspect, and manage Airflow DAGs from the terminal.

## Build and Development Commands

### Requirements
- **Minimum Supported Rust Version (MSRV):** 1.94.1

### Building
- `cargo build`: Build the project in debug mode
- `cargo build --release`: Build optimized release binary
- `make build`: Build release version and copy to `/usr/local/bin/flowrs`

### Running
- `cargo run`: Run the TUI application (equivalent to `flowrs run`)
- `FLOWRS_LOG=debug cargo run`: Run with debug logging enabled
- `make run`: Run with debug logging

### Testing
- `cargo test --workspace`: Run all workspace tests
- `cargo test --workspace --lib --bins`: Run unit tests only (matches CI)
- `cargo test --test tui_fake_test`: Run the flowrs binary in a pseudo-terminal against a fake Airflow (wiremock). CI runs it on Linux and Windows for every PR; `tests/common/tui.rs` holds the terminal it shares with `tests/tui_test.rs`
- `cargo test <test_name>`: Run specific test by name
- `cargo test -- --nocapture`: Run tests with output visible
- `FlowrsClient` is tested against a fake Airflow server (wiremock) in `src/airflow/client/tests/`, one file per API version; these run with the unit tests. The other tests in `tests/` need a real Airflow (`TEST_AIRFLOW_URL`) and run in the Integration workflow on `main`. `tests/tui_test.rs` runs the flowrs binary in a pseudo-terminal there: it presses keys and reads the screen, for what needs the whole program. It adds DAG runs to that Airflow

### Linting
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: Run Clippy (matches CI)
- `cargo fmt --all --check`: Check formatting (matches CI)

## Workspace Structure

The project is a Cargo workspace with three crates:

```
flowrs-airflow  (self-contained Airflow HTTP client library, zero workspace deps)
      ↑
flowrs-config   (TUI configuration: FlowrsConfig, ConfigPaths, TOML parsing)
      ↑
flowrs-tui      (binary: TUI app, view models, UI, commands)
```

### flowrs-airflow (`crates/flowrs-airflow/`)
Self-contained Airflow API client library. Has no dependencies on other workspace crates.
- `src/auth.rs`: Auth types (`AirflowAuth`, `BasicAuth`, `TokenSource`, `MwaaAuth`, `AstronomerAuth`, `ComposerAuth`)
- `src/config.rs`: Server config types (`AirflowConfig`, `AirflowVersion`, `ManagedService`, `GccConfig`)
- `src/client/`: HTTP client layer
  - `base.rs`: `BaseClient` wrapping reqwest with auth
  - `auth/`: `AuthProvider` trait and implementations (basic, token, managed service providers). `check_helper_command()` runs a token or cookie helper command by the same rules every request applies; `config add`/`update` call it instead of running the command themselves
  - `airflow.rs`: `AirflowClient`, one client for Airflow 2 (`/api/v1`) and Airflow 3 (`/api/v2`); an operation that differs between versions matches on `AirflowVersion` at that spot
  - `model.rs`: the responses flowrs reads, one type per resource for both versions; the crate is also meant as a standalone client, so these keep fields the TUI does not read; fields renamed between versions are read under both names in private `wire` types
- `src/managed_services/`: Managed service discovery (Conveyor, MWAA, Astronomer, Cloud Composer), feature-gated
  - `expand.rs`: `expand_managed_services()` takes `ManagedServiceConfig` and returns a `Discovery`: the discovered `AirflowConfig`s plus one error line per service, account or environment that failed. Discovery never fails as a whole, so one unreachable service does not stop flowrs from starting; the errors show in a popup on the panel flowrs opens on

### flowrs-config (`crates/flowrs-config/`)
TUI-specific configuration management. Depends on `flowrs-airflow` for auth/server types (re-exports them).
- `src/lib.rs`: `FlowrsConfig` struct (servers, managed_services, poll_interval, etc.), TOML parsing/writing
- `src/paths.rs`: `ConfigPaths` for XDG-compliant config file resolution
- Auth and server config types are owned by `flowrs-airflow` and re-exported from `src/lib.rs`

### flowrs-tui (root crate, `src/`)
The TUI binary. Depends on both `flowrs-airflow` and `flowrs-config`.
- `src/airflow/`: Airflow integration layer (view models, client wrapper)
  - `client/`: `FlowrsClient` wrapping `AirflowClient`, exposes the TUI-facing operations as inherent methods (`mod.rs`), contains From conversions to view models (`convert.rs`) and URL building (`open_url.rs`)
  - `model/`: Domain/view model types (`Dag`, `DagRun`, `TaskInstance`, `Log`, `Task`, `DagStatistic`, `GanttData`, `OpenItem`, newtype IDs, `DagRunKey` and `TaskInstanceKey`, duration utils)
  - `graph.rs`: `TaskGraph` for topological sorting of task instances
- `src/app.rs`: Main event loop
- `src/app/worker/`: Runs each `WorkerMessage` as a request in its own task and sends the results back over a channel
- `src/app/model/`: Panel models implementing the `Model` trait
- `src/app/model/popup/`: Modal popup interactions
- `src/ui/`: UI rendering (ratatui widgets, gantt charts, theming)
- `src/commands/`: CLI subcommands (run, config add/list/remove/update/enable)

## Configuration

Flowrs stores configuration in TOML format, following the XDG Base Directory Specification:
- **Primary (XDG):** `$XDG_CONFIG_HOME/flowrs/config.toml` (defaults to `~/.config/flowrs/config.toml`)
- **Legacy fallback:** `~/.flowrs` (read if XDG path doesn't exist)

Config paths are managed via `CONFIG_PATHS` static in `src/main.rs`, which uses `ConfigPaths` from `crates/flowrs-config/src/paths.rs`. Writes always go to the XDG path; reads check XDG first, then legacy. A warning popup is shown if both files exist.

The TUI never writes its in-memory config. Discovered servers are not in it: `App` lists them on the environments panel after the configured ones. When the user enters another environment, `run_app` calls `FlowrsConfig::save_active_server()`, which reads the file again and changes only `active_server`.

Configuration structure:
- `servers`: Array of Airflow server configurations
- `managed_services`: Array of managed service integrations (Conveyor, MWAA, Astronomer, GCC)
- `active_server`: Name of currently active server
- `poll_interval_ms`: API poll interval in milliseconds (default 2000, minimum 500)

## Architecture

### Event Loop (src/app.rs)
`run_app()` owns `App` and the `Dispatcher`; nothing else changes `App`, so there is no lock. Each iteration:
1. Draw UI via `draw_ui()`
2. Wait for a terminal event (keyboard input or tick) or a request result, whichever comes first
3. A result goes to `App::receive()`, together with every other result that has arrived, and the loop draws again. This also happens while the terminal is unfocused, when ticks are skipped
4. Route events to active panel's `update()` method; every `poll_tick_multiplier`th tick, `App::update_active_panel()` also polls the level on screen with `Navigation::poll_refreshes()` (panels never poll)
5. Hand the returned `WorkerMessage`s to `Dispatcher::send()`
6. Handle global events (quit, panel navigation)

### Worker System (src/app/worker/)
`Dispatcher` (`mod.rs`) runs each request in a tokio task of its own:
- `send()` drops a refresh that is already running for the same environment (`Refresh::overlaps()`), then `start()` reads from `App` all the handler needs: a `Context` (client, `FetchTicket` naming the environment, results channel) plus inputs such as the cached DAG ids or the log tries to fetch. Optimistic changes are applied here, so they show at once. A request with nothing to do is not started
- Handlers never see `App`. They report every result as an `Outcome` (`src/app/state/outcome.rs`) with `Context::report()`, over an unbounded channel so they never wait for the event loop. Results that must appear in the same frame go in one `Outcome`
- `App::receive` stores cached data whatever is on screen; anything else (errors, DAG code, the trigger form, the graph, the Gantt chart) shows only while the request's environment is on screen, on the panel the user is on. A browser that fails to open an environment is the exception: it shows only on the environments panel. `receive` may return a refresh the result calls for (after triggering a run), which `Dispatcher::deliver()` starts with a new ticket, without deduplication
- The loading indicator shows while any task runs, so there is no count to keep
- Marks and clears are sent two at a time per environment (`MAX_CONCURRENT_CHANGES` in `src/airflow/client/mod.rs`), since many at once overload the API server; the others wait in their task. `Dispatcher::unfinished_changes()` counts them, and quitting asks first while there are any
- `Refresh::FailedRuns` is the one refresh sent to every environment. `run_app` sends it each time the environments panel opens, for its "Failed 24h" column and the list below the environments with the latest failed runs of all of them; it is not polled or deduplicated, and a result older than the one shown is dropped
- Opening a browser may block, so it runs with `spawn_blocking`
- `WorkerMessage` (`message.rs`) is either a `Refresh`, which fetches data flowrs keeps and is what `Navigation` returns, or an `Action`, which the user asked for with a key press and is never dropped

### Panel Architecture
Five main panels implement the `Model` and `Panel` traits (src/app/model.rs). `App::active_panel()` gives the one on screen as a `Panel`, for whatever needs it without caring which it is:
- `Config` (`Level::Environments`): Server configuration selection
- `Dag` (`Level::Dags`): DAG listing and filtering
- `DAGRun` (`Level::DagRuns`): DAG run instances
- `TaskInstance` (`Level::TaskInstances`): Task instance details
- `Logs` (`Level::Logs`): Task logs viewer

Each panel has:
- A model that handles state and logic
- A `StatefulTable<T>` for rendering
- An `update()` method that returns `(Option<FlowrsEvent>, Vec<WorkerMessage>)`. The four table panels implement `TablePanel` (`src/app/model/table_panel.rs`), whose shared `update()` fixes the order keys go in, topmost first: the panel's popup, the error/commands popup, a full-screen view (DAG code), the filter, visual selection, table navigation, the help popup (`?`), then the panel's own keys. A panel lists its keys in `COMMANDS`, which fills both the help popup and the hints below the table. Logs has its own `update()` and its own full key list for the help popup. Implementing `TablePanel` also gives a panel its `Model` and `Panel` impls, which draw the filter, the table, a full-screen view and the popup in one order; the panel supplies `draw_table()`, usually one call to `FilterableTable::render_rows()` with its columns and cells
- A `selection()` method reporting the row under the cursor, and a `reset_view()` method that forgets view state (cursor, task graph, log try) tied to a previous selection; rows always come from the environment cache via `sync_panel`
- Popup submodules in `src/app/model/popup/` for modal interactions. A popup that only asks a question (clear, mark, trigger without params) is a `ConfirmPopup` (`confirm.rs`), built with the messages each answer sends

### Navigation (src/app/navigation.rs)
`Navigation` owns where the user is (see `GLOSSARY.md`): the `Path` (selected environment > DAG > DAG run > task instance) and the `Level` being shown. The environment in the path is the only record of which one the user is in: the cache takes the environment as an argument, and `active_server` in the config is only read at startup. Panels never build navigation messages:
- Enter / Right / `l` not consumed by a panel → `App::go_forward()` takes the panel's `selection()` and calls `Navigation::select()`
- Esc / Left / `h` not consumed by a panel → `App::go_back()`
- Each step returns a `Move`: the shallowest level whose content changed (every panel at or below it gets `reset_view()`) plus the `Refresh`es for the new level
- Selecting the item the user came back from keeps the deeper path; selecting a different item drops it
- `Space` on the environments panel moves the cursor to the list of failed runs below the environments and back (`ConfigModel::listed_runs`, a second `FilterableTable`); Enter there gives `Selection::FailedRun`, which opens the run's task instances directly. Going back passes through its DAG's runs and the DAG list as usual, which the next tick loads. `m` there sends `Action::MarkFailedRun`, which names the environment, since the one in the path is the last one opened; the run leaves the list at once, and `Outcome::Settled` lists the failed runs again
- Environment switches happen here too: `App::go_forward()` creates the environment's client if it has none, before navigating; if that fails the user stays where they are

### Client Architecture
- `flowrs-airflow` provides `AirflowClient`, which speaks both API versions and returns the response types in `client/model.rs`; paged lists are read to `total_entries`, since a server may cap pages below the size asked for
- `BaseClient::base_api()` takes the request path as segments and percent-encodes each one, so ids holding `#`, `?`, `%` or spaces stay in their segment; never build a path with `format!`
- `flowrs-airflow` returns `flowrs_airflow::AirflowError` (`error.rs`) from every fallible operation; the TUI converts it into `anyhow::Error` at the `FlowrsClient` boundary
- `FlowrsClient` (in `src/airflow/client/`) wraps it and exposes the TUI-facing operations as inherent async methods
- From impls in `src/airflow/client/convert.rs` convert API response types to TUI view models
- Auth providers handle Basic, Token, Conveyor, MWAA, Astronomer, and Composer authentication. Airflow 3 does not accept Basic: there `LoginProvider` trades the username and password for a token, and `BaseClient::execute()` logs in again and resends a request once when the server answers 401

### Data Flow
1. User presses key → `EventGenerator` produces `FlowrsEvent`
2. Event routed to active panel's `update()` method
3. Panel returns optional fall-through event + `WorkerMessage` vector; a fall-through navigation key moves via `Navigation`
4. `Dispatcher` starts a task per message, which calls methods on `FlowrsClient` and sends `Outcome`s back to the event loop
5. The event loop passes them to `App::receive()`, which stores fetched rows in the environment cache and refreshes the visible panel
6. UI re-renders with updated state

### State Management
`App` holds all state and is owned by the event loop:
- UI reads state during `draw_ui()`
- The environment cache (`src/app/state/environment_state.rs`) holds every fetched list per environment as shared `Arc<[T]>` rows, sorted on write (DAGs by id, runs newest first, task instances in task graph order). Panels share those rows; `sync_panel` never copies them
- The server filters DAG runs on their state: once the runs panel's filter holds a complete run state, `Dispatcher` sends it along (`App::run_window()`), and `App::update_active_panel()` asks for a refresh when it changes. The cache keeps one run list per DAG with the `RunQuery` it was fetched for; `DagRunModel::show_runs()` does not show a list fetched for another state. Other filters only see the loaded runs
- The runs panel starts with the newest 50 runs. Once `j` or `G` brings the cursor near the last one while the server has more, `DagRunModel::update_limit()` raises the limit by 50. Every refresh, polls included, fetches the whole `RunWindow` (state and limit) again, in pages of at most 100, so states of older runs stay current too. Another state or DAG goes back to 50
- Task logs are cached per try (`task_logs.rs`): a try's log is fetched until it is complete (a later try exists, or the task instance had finished when the fetch started), then not again while the user stays on its logs; opening a task instance's logs fetches every try once more (`open_logs`), since Airflow can return a diagnostic such as "Could not read served logs" as a log
- The logs panel shows the latest try until the user moves to another (`LogModel::picked`, a try number), which then stays on screen whatever tries arrive. While the log of the latest try is missing and earlier ones are cached, `sync_panel` adds that try with an empty log, so an earlier try does not show first
- A fetch result older than the one already stored for the same request is dropped (`FetchTicket` order), so a slow refresh cannot bring back stale rows
- `FilterableTable` keeps the cursor, and both ends of a visual selection, on the same rows across refreshes, using `Filterable::row_key()`; a visual selection that would cover other rows than before is ended
- `s` on the task instances panel sorts by duration. `FilterableTable` sorts its view, never the shared rows, so the cache stays in task graph order
- Optimistic updates (mark run, mark task instance, pause DAG; ordering rules in `pending.rs`) go through `App::patch()` when the request is sent and `App::settle()` when its answer arrives: the change stays on top of fetched data until a fetch started after the server confirmed it, and is undone if the server rejects it; once it gives way, an older change to the same row that is still in flight stops showing, and shows again if the server confirms it later

## Key Patterns

### Adding a New API Operation
1. Add the HTTP method to `AirflowClient` in `crates/flowrs-airflow/src/client/airflow.rs`, matching on `AirflowVersion` only where the versions differ
2. Add response model types if needed in `client/model.rs`, with the fields a user of the crate needs; the view models in `src/airflow/model/` hold only the fields the TUI reads
3. Add the method to `FlowrsClient` in `src/airflow/client/mod.rs`, with a From conversion in `convert.rs`
4. Add a fake-server test for each API version in `src/airflow/client/tests/v{1,2}.rs`, stating the request sent and the view model returned
5. Add a variant to `Refresh` or `Action` in `src/app/worker/message.rs`
6. Implement a handler in the worker that takes a `Context` and reports an `Outcome`, and start it in `Dispatcher::start_refresh()` or `start_action()`, reading there what it needs from `App`
7. Emit message from panel's `update()` method

### Adding a New Panel
1. Create model in `src/app/model/<name>.rs`
2. For a table panel, implement `TablePanel` (and `PanelPopup` for its popup enum); otherwise implement `Model` and `Panel`
3. Add a variant to `Level` (and, if it can be selected, `Selection`) in `src/app/navigation.rs`, and extend `Path`, `select()` and `refreshes()` (which also drives polling)
4. For a table panel, implement `Filterable` for its rows in `src/app/model/filter/impls.rs`; `FilterableTable::set_items()` fills the filter's suggestions from it
5. Add the new level to `App::active_panel()`, `App::apply()` and `App::sync_panel()`, and a tab in `src/ui.rs`

## Managed Services

Feature-gated integrations in `crates/flowrs-airflow/src/managed_services/`:
- **Conveyor** (`conveyor` feature): Discovers environments via Conveyor CLI
- **MWAA** (`mwaa` feature): AWS MWAA via aws-sdk-mwaa
- **Astronomer** (`astronomer` feature): Astronomer API via `ASTRO_API_TOKEN`
- **Cloud Composer** (`composer` feature): GCP Composer via google-cloud-auth

All features are enabled by default. A discovered server whose name is taken is renamed when `App` is created (`with_discovered()` in `src/app/state/mod.rs`), for example to `prod (MWAA)`, since clients are keyed by name. Each `get_*_environment_servers()` returns a `Discovery` with pre-configured auth, recording failures with `Discovery::fail()` rather than returning an error.

## Navigation

- `q`: Quit application
- `Ctrl+C` or `Ctrl+D`: Exit
- `Enter` / `Right` / `l`: Move to next panel
- `Esc` / `Left` / `h`: Move to previous panel
- Panel-specific keys are listed in each panel's `commands.rs`
