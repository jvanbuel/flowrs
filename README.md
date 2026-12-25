![flowrs_logo](https://raw.githubusercontent.com/jvanbuel/flowrs/main/image/README/logo.svg)

[![CI](https://github.com/jvanbuel/flowrs/actions/workflows/ci.yml/badge.svg)](https://github.com/jvanbuel/flowrs/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/flowrs-tui.svg)](https://crates.io/crates/flowrs-tui)
[![Downloads](https://img.shields.io/crates/d/flowrs-tui.svg)](https://crates.io/crates/flowrs-tui)
[![License](https://img.shields.io/crates/l/flowrs-tui.svg)](https://github.com/jvanbuel/flowrs/blob/main/LICENSE)
[![MSRV](https://img.shields.io/badge/MSRV-1.94.1-blue)](https://github.com/jvanbuel/flowrs)
[![Built With Ratatui](https://ratatui.rs/built-with-ratatui/badge.svg)](https://ratatui.rs/)

Flowrs is a terminal UI for [Apache Airflow](https://airflow.apache.org/). Monitor, inspect and manage your DAGs, DAG runs, task instances and logs from the comfort of your terminal, across every Airflow environment you work with. It is built with the [ratatui](https://ratatui.rs/) library.

![flowrs demo](https://media.githubusercontent.com/media/jvanbuel/flowrs/main/vhs/flowrs.gif)

## Why flowrs?

- **Stay in your terminal.** No more juggling browser tabs, logins and slow page loads to find out why a task failed.
- **All your environments in one place.** Flowrs discovers your MWAA, Cloud Composer, Astronomer and Conveyor environments on startup, and you switch between them, or between self-hosted servers, in a keystroke.
- **Keyboard-driven, vim-style.** Move with `j`/`k`, drill down with `l`/`Enter`, go back with `h`/`Esc`, filter any list with `/`.
- **Fast triage.** Jump from a failed DAG run to its task instances to the log of each try, then clear or mark many runs or task instances at once.

## Features

- Browse DAGs, DAG runs, task instances and task logs, refreshed live
- Pause and unpause DAGs, and trigger DAG runs (with run parameters)
- Clear DAG runs and task instances, and mark them as success, failed, queued or skipped, one at a time or in bulk with visual selection (`V`)
- Read task logs per try, search them with `/`, `n` and `N`, and follow running tasks with `F`
- See the task dependency graph of a DAG, and a Gantt chart of a DAG run's task instances
- View a DAG's source code
- Open any DAG, DAG run, task instance or log in the Airflow web UI with `o`
- Supports Airflow 2 and Airflow 3, Basic Auth, bearer tokens (static or from a command), and session cookies
- Six themes, including four Catppuccin flavors

## Installation

You can install `flowrs` via Homebrew if you're on macOS / Linux / WSL2:

```
brew install flowrs
```

or with `uv` on macOS (Apple silicon and Intel) and Linux x86_64:

```bash
uv tool install flowrs
```

You can also download the binary directly from GitHub:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/jvanbuel/flowrs/releases/latest/download/flowrs-tui-installer.sh | sh
```

Alternatively, you can build `flowrs` from source with `cargo`:

```bash
cargo install flowrs-tui --locked
```

## Quickstart

Want to try flowrs without connecting it to a real Airflow? Spin up a local Airflow with the example DAGs, using the `docker-compose.yaml` in this repository:

```bash
git clone https://github.com/jvanbuel/flowrs && cd flowrs
docker compose up airflow-init
docker compose up -d
```

Once the webserver is healthy on `http://localhost:8080`, register it with flowrs (it asks for the endpoint, Airflow version `v2` and the credentials `airflow` / `airflow`) and start exploring:

```bash
flowrs config add
flowrs
```

## Usage

### Managed Airflow services

The easiest way to use `flowrs` is with a managed Airflow service. The currently supported managed services are:

- [x] Conveyor
- [x] Amazon Managed Workflows for Apache Airflow (MWAA)
- [x] Google Cloud Composer
- [x] Astronomer

To enable a managed service, run `flowrs config enable -m <service>`. This will add the configuration for the managed service to your configuration file, or prompt you for the necessary configuration details. On startup `flowrs` will then try to find and connect to all available managed service's Airflow instances.

Note that for Astronomer, you need to set the `ASTRO_API_TOKEN` environment variable with your Astronomer API token (Organization, Workspace or Deployment) to be able to connect to the service.

### Custom Airflow instances

If you're self-hosting an Airflow instance, or your favorite managed service is not yet supported, you can register an Airflow server instance with the `flowrs config add` command:

![flowrs config add demo](https://media.githubusercontent.com/media/jvanbuel/flowrs/main/vhs/add_config.gif)

This creates an entry in your configuration file at `$XDG_CONFIG_HOME/flowrs/config.toml` (following the XDG Base Directory Specification, which defaults to `~/.config/flowrs/config.toml`). For backwards compatibility, flowrs also reads from `~/.flowrs` if the XDG location doesn't exist. If you have multiple Airflow servers configured, you can easily switch between them in `flowrs` configuration screen.

Flowrs supports authenticating with HTTP Basic Auth, bearer tokens, or a session cookie. On Airflow 3, which does not accept Basic Auth, flowrs uses the username and password to log in and get a token. When selecting the bearer token option, you can either provide a static token or a command that generates a token. The cookie option lets you either paste a `Cookie` header value copied from an authenticated browser session (for example `session=abc123`) or provide a command that prints the cookie, which flowrs re-runs to refresh a rotating cookie; the value is sent verbatim on every request. This is useful when programmatic auth is only possible by logging in through the browser and copying the cookie out. To avoid leaking the cookie, flowrs refuses to send it over plaintext HTTP unless the endpoint is a loopback address (for example a port-forwarded `http://localhost:8080`).

### Themes

Flowrs ships with six themes, including four [Catppuccin](https://github.com/catppuccin/catppuccin) flavors. The active theme is configured with `flowrs config --theme <theme>`:

| Theme | Description |
|---|---|
| `auto` | Detects your terminal background and picks dark or light (default) |
| `dark` | Dark theme |
| `light` | Light theme |
| `catppuccin-latte` | Catppuccin Latte (light) |
| `catppuccin-frappe` | Catppuccin Frappé (medium-dark) |
| `catppuccin-macchiato` | Catppuccin Macchiato (dark) |
| `catppuccin-mocha` | Catppuccin Mocha (darkest) |

## Keybindings

Press `?` in any panel to see the keys it supports.

| Key | Action |
|---|---|
| `j` / `Down`, `k` / `Up` | Move to the next / previous item |
| `l` / `Right` / `Enter` | Open the selected item |
| `h` / `Left` / `Esc` | Go back to the previous panel |
| `/` | Filter the list |
| `o` | Open the selected item in the Airflow web UI |
| `?` | Show help |
| `q` / `Ctrl+C` | Quit |

| Panel | Key | Action |
|---|---|---|
| DAGs | `p` | Pause / unpause the DAG |
| DAGs, DAG runs | `t` | Trigger a DAG run |
| DAGs, DAG runs | `v` | Show the DAG's code |
| DAG runs, task instances | `c` | Clear |
| DAG runs, task instances | `m` | Mark with a new state (success, failed, ...) |
| DAG runs, task instances | `V` | Visual selection, to act on many rows at once |
| DAG runs, task instances | `d` | Show the DAG's task dependency graph |
| Logs | `h` / `l` | Previous / next try |
| Logs | `/`, `n`, `N` | Search, next match, previous match |
| Logs | `gg`, `G` | Jump to the top / bottom |
| Logs | `F` | Follow the log of a running task |

## Compatibility

| | Supported |
|---|---|
| Airflow | 2.x (`/api/v1`) and 3.x (`/api/v2`) |
| Managed services | Amazon MWAA, Google Cloud Composer, Astronomer, Conveyor |
| Authentication | Basic Auth, bearer token (static or command), session cookie (static or command), managed service credentials |
| Platforms | macOS (Apple silicon and Intel), Linux x86_64, Windows via WSL2 |

## Contributing

Bug reports, feature requests and pull requests are welcome! Have a look at the [open issues](https://github.com/jvanbuel/flowrs/issues), and see [CLAUDE.md](CLAUDE.md) for an overview of the architecture and the commands to build, test and lint the project.
