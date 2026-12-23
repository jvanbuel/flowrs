pub mod paths;
pub mod theme;

// Auth and server config types are owned by flowrs-airflow; re-export them at
// the crate root so callers get one ergonomic import path.
pub use flowrs_airflow::{
    AirflowAuth, AirflowConfig, AirflowVersion, BasicAuth, CookieAuth, GccConfig, ManagedService,
    TokenSource,
};
pub use paths::ConfigPaths;
pub use theme::Theme;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{anyhow, Context, Result};
use log::info;
use serde::{Deserialize, Serialize};

const TICK_RATE_MS: u64 = 200;
const MIN_POLL_INTERVAL_MS: u64 = 500;

/// Process-local counter that keeps atomic-write temp filenames unique.
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

const fn default_poll_interval_ms() -> u64 {
    2000
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct FlowrsConfig {
    #[serde(default)]
    pub servers: Vec<AirflowConfig>,
    #[serde(default)]
    pub managed_services: Vec<ManagedService>,
    pub active_server: Option<String>,
    /// API poll interval in milliseconds. Controls how often the TUI refreshes
    /// data from the Airflow API. Minimum 500ms, default 2000ms.
    #[serde(default = "default_poll_interval_ms")]
    pub poll_interval_ms: u64,
    /// Theme: "auto" (detect terminal background), "dark", "light", "catppuccin-latte",
    /// "catppuccin-frappe", "catppuccin-macchiato", or "catppuccin-mocha".
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub gcc: Option<GccConfig>,
    #[serde(skip_serializing)]
    pub path: Option<PathBuf>,
}

impl FlowrsConfig {
    /// Creates a new `FlowrsConfig` with default values.
    ///
    /// Returns a `FlowrsConfig` with:
    /// - No servers configured
    /// - No managed services
    /// - No active server
    /// - Default config file path derived from the provided `ConfigPaths`
    pub fn new(config_paths: &ConfigPaths) -> Self {
        Self {
            servers: Vec::new(),
            managed_services: Vec::new(),
            active_server: None,
            poll_interval_ms: default_poll_interval_ms(),
            theme: Theme::default(),
            gcc: None,
            path: Some(config_paths.write_path.clone()),
        }
    }

    /// Compute the tick multiplier for API polling based on `poll_interval_ms`.
    /// Clamps values below the minimum and logs a warning.
    pub fn poll_tick_multiplier(&self) -> u32 {
        let interval = if self.poll_interval_ms < MIN_POLL_INTERVAL_MS {
            log::warn!(
                "poll_interval_ms ({}) is below minimum ({}), clamping",
                self.poll_interval_ms,
                MIN_POLL_INTERVAL_MS
            );
            MIN_POLL_INTERVAL_MS
        } else {
            self.poll_interval_ms
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "poll interval divided by the tick rate is a small multiplier well within u32"
        )]
        let multiplier = (interval / TICK_RATE_MS) as u32;
        multiplier.max(1)
    }

    pub fn from_file(config_path: Option<&PathBuf>, config_paths: &ConfigPaths) -> Result<Self> {
        let path = config_path
            .filter(|p| p.exists())
            .cloned()
            .unwrap_or_else(|| {
                // No valid path was provided by the user, use the default read path
                let default_path = config_paths.read_path.clone();
                info!("Using configuration path: {}", default_path.display());
                default_path
            });

        // Only a missing file becomes an empty config; any other read error must
        // surface, since silently returning empty would clobber the real file on
        // the next write.
        let toml_config = match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                return Err(anyhow::Error::new(e)
                    .context(format!("failed to read config file {}", path.display())))
            }
        };
        let mut config = Self::parse_toml(&toml_config)?;
        config.path = Some(path);
        Ok(config)
    }

    pub fn parse_toml(config: &str) -> Result<Self> {
        let config: Self = toml::from_str(config)?;
        info!(
            "Loaded config: servers={}, managed_services={}",
            config.servers.len(),
            config.managed_services.len()
        );
        Ok(config)
    }

    /// Add discovered servers. One whose name is taken gets its service added
    /// to the name, such as `prod (MWAA)`: clients are looked up by name, so
    /// two servers sharing one would send actions to the wrong server.
    pub fn extend_servers<I>(&mut self, new_servers: I)
    where
        I: IntoIterator<Item = AirflowConfig>,
    {
        for mut server in new_servers {
            let name = server.name.clone();
            let service = server
                .managed
                .map_or_else(|| "discovered".to_string(), |service| service.to_string());
            let mut count = 1;
            while self.servers.iter().any(|other| other.name == server.name) {
                server.name = if count == 1 {
                    format!("{name} ({service})")
                } else {
                    format!("{name} ({service} {count})")
                };
                count += 1;
            }
            self.servers.push(server);
        }
    }

    pub fn to_str(&self) -> Result<String> {
        toml::to_string(self).map_err(std::convert::Into::into)
    }

    pub fn write_to_file(&self, config_paths: &ConfigPaths) -> Result<()> {
        let path = self
            .path
            .clone()
            .unwrap_or_else(|| config_paths.write_path.clone());
        self.write_to(&path)
    }

    /// Set `active_server` in the config file at `path`, keeping whatever else
    /// the file holds now. A file that cannot be read or parsed, for example
    /// because it is being edited, is left as it is.
    pub fn save_active_server(path: &Path, name: &str) -> Result<()> {
        let contents = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read config file {}", path.display()))?;
        // The parse error quotes the file, which may hold credentials.
        let mut config = Self::parse_toml(&contents)
            .map_err(|_| anyhow!("config file {} is not valid", path.display()))?;
        if config.active_server.as_deref() == Some(name) {
            return Ok(());
        }
        config.active_server = Some(name.to_string());
        config.write_to(path)
    }

    fn write_to(&self, path: &Path) -> Result<()> {
        // Create parent directory if it doesn't exist (for XDG path)
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut persisted = self.clone();
        persisted.servers.retain(|server| server.managed.is_none());
        let contents = persisted.to_str()?;

        // Write atomically via a temp file + rename, so a serialization error or
        // crash can't leave the config truncated: the previous file survives
        // until the final rename. The pid and a process-local counter keep the
        // temp name unique across concurrent writers.
        let unique = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = path.with_extension(format!("tmp.{}.{unique}", std::process::id()));

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        // The config can hold credentials, so restrict it to the owner; creating
        // the temp file with 0o600 carries that protection through the rename.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp_path)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_CONFIG: &str = r#"[[servers]]
        name = "test"
        endpoint = "http://localhost:8080"

        [servers.auth.Basic]
        username = "airflow"
        password = "airflow"
        "#;

    #[test]
    fn test_get_config() {
        let result = FlowrsConfig::parse_toml(TEST_CONFIG).unwrap();
        assert_eq!(result.servers.len(), 1);
        assert_eq!(result.servers[0].name, "test");
    }

    const TEST_CONFIG_CONVEYOR: &str = r#"
managed_services = ["Conveyor"]
poll_interval_ms = 2000
theme = "auto"

[[servers]]
name = "bla"
endpoint = "http://localhost:8080"
version = "V2"
timeout_secs = 30
insecure = false

[servers.auth.Basic]
username = "airflow"
password = "airflow"
    "#;
    #[test]
    fn test_get_config_conveyor() {
        let result = FlowrsConfig::parse_toml(TEST_CONFIG_CONVEYOR.trim()).unwrap();
        assert_eq!(result.managed_services.len(), 1);
        assert_eq!(result.managed_services[0], ManagedService::Conveyor);
    }

    #[test]
    fn test_write_config_conveyor() {
        use flowrs_airflow::config::default_timeout;

        let config = FlowrsConfig {
            servers: vec![AirflowConfig {
                name: "bla".to_string(),
                endpoint: "http://localhost:8080".to_string(),
                auth: AirflowAuth::Basic(BasicAuth {
                    username: "airflow".to_string(),
                    password: "airflow".to_string(),
                }),
                managed: None,
                version: AirflowVersion::V2,
                timeout_secs: default_timeout(),
                insecure: false,
            }],
            managed_services: vec![ManagedService::Conveyor],
            active_server: None,
            poll_interval_ms: default_poll_interval_ms(),
            theme: Theme::default(),
            gcc: None,
            path: None,
        };

        let serialized_config = config.to_str().unwrap();
        assert_eq!(serialized_config.trim(), TEST_CONFIG_CONVEYOR.trim());
    }

    const TEST_CONFIG_COOKIE: &str = r#"[[servers]]
        name = "test"
        endpoint = "http://localhost:8080"

        [servers.auth.Cookie]
        cookie = "session=abc123"
        "#;

    #[test]
    fn test_get_config_cookie() {
        let result = FlowrsConfig::parse_toml(TEST_CONFIG_COOKIE).unwrap();
        assert_eq!(result.servers.len(), 1);
        match &result.servers[0].auth {
            AirflowAuth::Cookie(CookieAuth::Static { cookie }) => {
                assert_eq!(cookie, "session=abc123");
            }
            other => panic!("expected static Cookie auth, got {other:?}"),
        }
    }

    const TEST_CONFIG_COOKIE_CMD: &str = r#"[[servers]]
        name = "test"
        endpoint = "http://localhost:8080"

        [servers.auth.Cookie]
        cmd = "get-cookie.sh"
        "#;

    #[test]
    fn test_get_config_cookie_command() {
        let result = FlowrsConfig::parse_toml(TEST_CONFIG_COOKIE_CMD).unwrap();
        assert_eq!(result.servers.len(), 1);
        match &result.servers[0].auth {
            AirflowAuth::Cookie(CookieAuth::Command { cmd }) => {
                assert_eq!(cmd, "get-cookie.sh");
            }
            other => panic!("expected command Cookie auth, got {other:?}"),
        }
    }

    #[test]
    fn non_existing_path() {
        let config_paths = ConfigPaths::resolve();
        let path = PathBuf::from("non-existing.toml");
        let config = FlowrsConfig::from_file(Some(&path), &config_paths);
        assert!(config.is_ok());

        let config = config.unwrap();
        assert!(config.path.is_some());
    }

    #[test]
    fn none_path() {
        let config_paths = ConfigPaths::resolve();
        let config = FlowrsConfig::from_file(None, &config_paths);
        assert!(config.is_ok());

        let config = config.unwrap();
        assert_eq!(config.path.unwrap(), config_paths.read_path);
    }

    #[test]
    fn test_poll_interval_ms_default() {
        let config = FlowrsConfig::parse_toml(TEST_CONFIG).unwrap();
        assert_eq!(config.poll_interval_ms, 2000);
        assert_eq!(config.poll_tick_multiplier(), 10);
    }

    #[test]
    fn test_poll_interval_ms_custom() {
        let toml = r#"
poll_interval_ms = 5000

[[servers]]
name = "test"
endpoint = "http://localhost:8080"

[servers.auth.Basic]
username = "airflow"
password = "airflow"
"#;
        let config = FlowrsConfig::parse_toml(toml).unwrap();
        assert_eq!(config.poll_interval_ms, 5000);
        assert_eq!(config.poll_tick_multiplier(), 25);
    }

    fn unique_temp_path(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("flowrs-cfg-test-{}-{tag}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.toml")
    }

    fn basic_server(name: &str, managed: Option<ManagedService>) -> AirflowConfig {
        AirflowConfig {
            name: name.to_string(),
            endpoint: "http://localhost:8080".to_string(),
            auth: AirflowAuth::Basic(BasicAuth {
                username: "airflow".to_string(),
                password: "airflow".to_string(),
            }),
            managed,
            version: AirflowVersion::V2,
            timeout_secs: flowrs_airflow::config::default_timeout(),
            insecure: false,
        }
    }

    fn config_with(servers: Vec<AirflowConfig>, path: PathBuf) -> FlowrsConfig {
        FlowrsConfig {
            servers,
            managed_services: Vec::new(),
            active_server: None,
            poll_interval_ms: default_poll_interval_ms(),
            theme: Theme::default(),
            gcc: None,
            path: Some(path),
        }
    }

    #[test]
    fn discovered_servers_do_not_share_a_name_with_another_server() {
        let mut config = config_with(vec![basic_server("prod", None)], PathBuf::new());

        config.extend_servers([
            basic_server("prod", Some(ManagedService::Mwaa)),
            basic_server("prod", Some(ManagedService::Mwaa)),
            basic_server("dev", Some(ManagedService::Mwaa)),
        ]);

        let names: Vec<_> = config.servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["prod", "prod (MWAA)", "prod (MWAA 2)", "dev"]);
    }

    #[test]
    fn write_to_file_excludes_managed_servers() {
        let path = unique_temp_path("managed");
        let paths = ConfigPaths::resolve();
        let config = config_with(
            vec![
                basic_server("managed", Some(ManagedService::Conveyor)),
                basic_server("local", None),
            ],
            path.clone(),
        );

        config.write_to_file(&paths).unwrap();

        let persisted = FlowrsConfig::from_file(Some(&path), &paths).unwrap();
        assert_eq!(persisted.servers.len(), 1);
        assert_eq!(persisted.servers[0].name, "local");
    }

    #[test]
    fn saving_the_active_server_keeps_edits_made_by_another_process() {
        let path = unique_temp_path("edited");
        let paths = ConfigPaths::resolve();
        config_with(vec![basic_server("local", None)], path.clone())
            .write_to_file(&paths)
            .unwrap();

        // Another process, such as `flowrs config add`, edits the file.
        let mut edited = FlowrsConfig::from_file(Some(&path), &paths).unwrap();
        edited.servers.push(basic_server("added", None));
        edited.poll_interval_ms = 5000;
        edited.write_to_file(&paths).unwrap();

        FlowrsConfig::save_active_server(&path, "local").unwrap();

        let saved = FlowrsConfig::from_file(Some(&path), &paths).unwrap();
        assert_eq!(saved.active_server.as_deref(), Some("local"));
        assert_eq!(saved.poll_interval_ms, 5000);
        let names: Vec<_> = saved.servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["local", "added"]);
    }

    #[test]
    fn the_active_server_can_be_one_that_is_not_in_the_file() {
        let path = unique_temp_path("discovered");
        let paths = ConfigPaths::resolve();
        config_with(vec![basic_server("local", None)], path.clone())
            .write_to_file(&paths)
            .unwrap();

        FlowrsConfig::save_active_server(&path, "discovered").unwrap();

        let saved = FlowrsConfig::from_file(Some(&path), &paths).unwrap();
        assert_eq!(saved.active_server.as_deref(), Some("discovered"));
        assert_eq!(saved.servers.len(), 1);
    }

    #[test]
    fn saving_the_active_server_leaves_an_invalid_file_alone() {
        let path = unique_temp_path("invalid");
        let half_edited = "[[servers]]\nname = \"local\"\npassword = \"secret";
        std::fs::write(&path, half_edited).unwrap();

        let error = FlowrsConfig::save_active_server(&path, "local").unwrap_err();

        assert!(!format!("{error:?}").contains("secret"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), half_edited);
    }

    #[test]
    fn saving_the_active_server_does_not_recreate_a_deleted_file() {
        let path = unique_temp_path("deleted");

        assert!(FlowrsConfig::save_active_server(&path, "local").is_err());

        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn write_to_file_restricts_permissions_to_owner() {
        use std::os::unix::fs::PermissionsExt;
        let path = unique_temp_path("perms");
        let paths = ConfigPaths::resolve();
        let config = config_with(vec![basic_server("local", None)], path.clone());

        config.write_to_file(&paths).unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn from_file_propagates_read_error_other_than_not_found() {
        let path = unique_temp_path("bad-utf8");
        // Invalid UTF-8 fails `read_to_string` with `InvalidData`, exercising a
        // read error that is not `NotFound`.
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        let paths = ConfigPaths::resolve();

        let result = FlowrsConfig::from_file(Some(&path), &paths);
        assert!(result.is_err());
    }

    #[test]
    fn test_poll_interval_ms_clamped_to_minimum() {
        let toml = r#"
poll_interval_ms = 100

[[servers]]
name = "test"
endpoint = "http://localhost:8080"

[servers.auth.Basic]
username = "airflow"
password = "airflow"
"#;
        let config = FlowrsConfig::parse_toml(toml).unwrap();
        assert_eq!(config.poll_interval_ms, 100);
        // Should clamp to 500ms minimum → 500/200 = 2
        assert_eq!(config.poll_tick_multiplier(), 2);
    }
}
