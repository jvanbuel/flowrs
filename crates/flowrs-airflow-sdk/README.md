# flowrs-airflow-sdk

Airflow REST API clients for Rust, generated from the OpenAPI document that each
Airflow release publishes. The generator is
[openapi-to-rust](https://github.com/gpu-cli/openapi-to-rust).

Nothing in flowrs uses this crate yet; the TUI still talks to Airflow through
the hand-written clients in `flowrs-airflow`.

## Versions

Each Airflow minor version is a module behind a feature of the same name. No
feature is on by default.

| Feature | Generated from | API base path |
|---|---|---|
| `v2_11` | Airflow 2.11.2 | `/api/v1` (add it to the base URL) |
| `v3_0` | Airflow 3.0.6 | `/api/v2` (part of every path) |
| `v3_1` | Airflow 3.1.8 | `/api/v2` |
| `v3_2` | Airflow 3.2.2 | `/api/v2` |
| `v3_3` | Airflow 3.3.2 | `/api/v2` |
| `v3_4` | Airflow 3.4.1 | `/api/v2` |

## Usage

```rust
use flowrs_airflow_sdk::v3_4::HttpClient;

let client = HttpClient::new()
    .with_base_url("https://airflow.example.com")
    .with_api_key(token); // sent as `Authorization: Bearer <token>`

let runs = client
    .get_dag_runs_builder("my_dag")
    .limit(20)
    .send()
    .await?;
```

- For other authentication, set a header with `with_header`, or pass a
  configured `reqwest::Client` to `HttpClient::with_client`.
- Operations with more than three optional values have a `*_builder()` next to
  the flat method.
- A field that is both optional and nullable is an `Option<Option<T>>`:
  `None` when absent, `Some(None)` when `null`.

## Regenerating

```sh
cargo install openapi-to-rust --version 0.26.0 --locked
make generate-sdk
```

`codegen/generate.sh` downloads each document from the Airflow tag listed in the
script and rewrites `src/<version>/`. To add or bump a version, edit the
`VERSIONS` table there, then add the feature in `Cargo.toml`, the module in
`src/lib.rs` and a test in `tests/smoke.rs`. `codegen/generate.sh --check` fails
if the committed code no longer matches.
