use crate::auth::AirflowAuth;
use crate::client::auth::AuthProvider;
use crate::config::{AirflowConfig, ManagedService};
use crate::error::AirflowError;
use crate::managed_services::expand::Discovery;
use anyhow::{Context, Result};
use async_trait::async_trait;
use dirs::home_dir;
use log::info;
use reqwest::RequestBuilder;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Timeout in seconds for conveyor CLI commands.
/// If the CLI hangs (e.g., waiting for input), the operation will fail after this duration.
const CONVEYOR_TIMEOUT_SECS: u64 = 30;

/// Run a conveyor command with timeout, returning stdout on success.
fn run_conveyor_command(args: &[&str]) -> Result<String> {
    let mut child = Command::new("conveyor")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Failed to spawn conveyor {} command", args.join(" ")))?;

    let mut stdout = child.stdout.take().context("Failed to capture stdout")?;

    let (tx, rx) = mpsc::channel();

    // Spawn a thread to read stdout - this allows us to implement a timeout
    // since the read operation itself is blocking
    thread::spawn(move || {
        let mut output = String::new();
        let result = stdout.read_to_string(&mut output).map(|_| output);
        let _ = tx.send(result);
    });

    let timeout = Duration::from_secs(CONVEYOR_TIMEOUT_SECS);
    let cmd_desc = args.join(" ");

    let error = match rx.recv_timeout(timeout) {
        Ok(Ok(output)) => {
            let status = child.wait().context("Failed to wait for process")?;
            if !status.success() {
                let stderr = read_stderr(&mut child);
                anyhow::bail!("conveyor {cmd_desc} failed: {stderr}");
            }
            return Ok(output);
        }
        Ok(Err(e)) => Err(e).with_context(|| format!("Failed to read conveyor {cmd_desc} output")),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(anyhow::anyhow!(
            "Conveyor {cmd_desc} command timed out after {CONVEYOR_TIMEOUT_SECS} seconds. \
             The conveyor CLI may be hung or waiting for input."
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(anyhow::anyhow!("Reader thread disconnected unexpectedly"))
        }
    };

    // Kill and reap child process to prevent zombies
    let _ = child.kill();
    let _ = child.wait();
    error
}

fn read_stderr(child: &mut Child) -> String {
    child
        .stderr
        .take()
        .and_then(|mut s| {
            let mut buf = String::new();
            s.read_to_string(&mut buf).ok().map(|_| buf)
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct ConveyorClient {}

impl ConveyorClient {
    pub fn get_token() -> Result<String> {
        let output = run_conveyor_command(&["auth", "get", "--quiet"])?;
        let token = serde_json::from_str::<ConveyorTokenResponse>(&output)
            .context("Failed to parse JSON token from conveyor output")?
            .access_token;
        Ok(token)
    }
}

/// How long a fetched Conveyor token is reused before the CLI is run again.
///
/// `conveyor auth get` spawns a process (and refreshes the token underneath),
/// which previously happened on *every* API request. Conveyor tokens are valid
/// for at least an hour, so a 5-minute window keeps a comfortable safety margin
/// while eliminating the per-request process spawn.
const TOKEN_TTL: Duration = Duration::from_mins(5);

/// How long a failed `conveyor auth get` is reused before the CLI is run
/// again, so a logged-out CLI is not spawned for every request. Short, so a
/// new login is picked up soon.
const FAILURE_TTL: Duration = Duration::from_mins(1);

/// A token or the error message of a failed fetch, with when it was fetched.
type CachedToken = (Result<String, String>, Instant);

/// The cached token of the CLI's login, refreshed once its TTL elapses.
/// `conveyor auth get` takes no environment, so every Conveyor environment
/// uses the same token and they share this one cache. The async mutex also
/// single-flights concurrent refreshes, so a burst of parallel requests
/// triggers at most one `conveyor auth get`.
static CACHED_TOKEN: tokio::sync::Mutex<Option<CachedToken>> = tokio::sync::Mutex::const_new(None);

pub struct ConveyorAuthProvider;

impl ConveyorAuthProvider {
    pub const fn new() -> Self {
        Self
    }
}

impl Default for ConveyorAuthProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for ConveyorAuthProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never render the cached token.
        f.debug_struct("ConveyorAuthProvider")
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl AuthProvider for ConveyorAuthProvider {
    async fn authenticate(&self, request: RequestBuilder) -> crate::error::Result<RequestBuilder> {
        let mut cached = CACHED_TOKEN.lock().await;

        let fresh = cached.as_ref().is_some_and(|(token, fetched)| {
            fetched.elapsed()
                < if token.is_ok() {
                    TOKEN_TTL
                } else {
                    FAILURE_TTL
                }
        });

        if !fresh {
            info!("🔑 Conveyor Auth: refreshing token");
            // Run the blocking CLI off the async runtime.
            let token = tokio::task::spawn_blocking(ConveyorClient::get_token)
                .await
                .context("Conveyor token task panicked")
                .and_then(|result| result)
                .map_err(|e| format!("{e:#}"));
            *cached = Some((token, Instant::now()));
        }

        match cached.as_ref().expect("token cached above") {
            (Ok(token), _) => Ok(request.bearer_auth(token)),
            (Err(message), _) => Err(AirflowError::Auth {
                provider: "Conveyor",
                message: message.clone(),
            }),
        }
    }
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct ConveyorEnvironment {
    pub name: String,
    #[serde(rename = "clusterName")]
    pub cluster_name: String,
    #[serde(rename = "tenantId")]
    pub tenant_id: String,
    #[serde(rename = "airflowVersion")]
    pub airflow_version: String,
}

pub fn list_conveyor_environments() -> Result<Vec<ConveyorEnvironment>> {
    // Ensure authentication before listing environments
    ConveyorClient::get_token()?;

    let output = run_conveyor_command(&["environment", "list", "-o", "json"])?;
    let environments: Vec<ConveyorEnvironment> = serde_json::from_str(&output)
        .context("Failed to parse conveyor environment list output")?;

    info!("Found {} Conveyor environment(s)", environments.len());
    Ok(environments)
}

/// Discover the environments of the active Conveyor profile.
pub fn get_conveyor_environment_servers() -> Discovery {
    match environment_servers() {
        Ok(servers) => Discovery {
            servers,
            errors: Vec::new(),
        },
        Err(e) => Discovery::failed("Conveyor", &e),
    }
}

fn environment_servers() -> Result<Vec<AirflowConfig>> {
    let environments = list_conveyor_environments()?;
    let api_endpoint = get_conveyor_api_endpoint()?;

    let servers = environments
        .iter()
        .map(|env| {
            let version = match env.airflow_version.as_str() {
                "AirflowVersion_V3" => crate::config::AirflowVersion::V3,
                _ => crate::config::AirflowVersion::V2,
            };
            AirflowConfig {
                name: env.name.clone(),
                endpoint: format!("{}/environments/{}/airflow/", api_endpoint, env.name),
                auth: AirflowAuth::Conveyor,
                managed: Some(ManagedService::Conveyor),
                version,
                timeout_secs: 30,
                insecure: false,
            }
        })
        .collect();
    Ok(servers)
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct ConveyorTokenResponse {
    pub access_token: String,
}

#[derive(Deserialize, Debug)]
struct ConveyorProfiles {
    activeprofile: String,
    #[serde(rename = "version")]
    _version: Option<i8>,
    #[serde(flatten)]
    profiles: std::collections::HashMap<String, ConveyorProfile>,
}

#[derive(Deserialize, Debug)]
struct ConveyorProfile {
    api: String,
}

fn get_conveyor_api_endpoint() -> Result<String> {
    let profiles_path = home_dir()
        .context("Could not determine home directory")?
        .join(".conveyor/profiles.toml");

    let profiles_content = std::fs::read_to_string(&profiles_path)
        .context("Failed to read ~/.conveyor/profiles.toml")?;

    let profiles_config: ConveyorProfiles =
        toml::from_str(&profiles_content).context("Failed to parse profiles.toml")?;

    if profiles_config.activeprofile.as_str() == "default" {
        return Ok("https://app.conveyordata.com".to_string());
    }

    let active_profile = profiles_config
        .profiles
        .get(&profiles_config.activeprofile)
        .context(format!(
            "Active profile '{}' not found in profiles.toml",
            profiles_config.activeprofile
        ))?;

    Ok(active_profile.api.clone())
}
