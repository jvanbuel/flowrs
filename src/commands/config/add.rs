use std::path::PathBuf;

use super::model::AddCommand;
use crate::commands::config::model::{prompt_auth, validate_endpoint};
use anyhow::Result;
use flowrs_config::{AirflowConfig, AirflowVersion, FlowrsConfig};

impl AddCommand {
    pub fn run(&self) -> Result<()> {
        let name = inquire::Text::new("name").prompt()?;
        let endpoint = inquire::Text::new("endpoint")
            .with_validator(validate_endpoint)
            .prompt()?;

        let version_str = inquire::Select::new("Airflow version", vec!["v2", "v3"])
            .with_help_message("Select the Airflow API version")
            .prompt()?;

        let version = match version_str {
            "v3" => AirflowVersion::V3,
            _ => AirflowVersion::V2,
        };

        let insecure = if self.insecure {
            inquire::Confirm::new("Are you sure you want to allow insecure SSL connections? (danger)")
                .with_help_message("Disables TLS certificate verification (MITM risk). Use only for local/dev port-forwarded endpoints.")
                .with_default(false)
                .prompt()?
        } else {
            false
        };

        let new_config = AirflowConfig {
            name,
            endpoint,
            auth: prompt_auth()?,
            managed: None,
            version,
            timeout_secs: 30,
            insecure,
        };

        let path = self.file.as_ref().map(PathBuf::from);
        let mut config = FlowrsConfig::from_file(path.as_ref(), &crate::CONFIG_PATHS)?;

        // If the user provided a custom path, override the config path so write_to_file
        // uses the user-specified location even if it didn't exist during from_file
        if let Some(user_path) = path {
            config.path = Some(user_path);
        }

        config
            .servers
            .retain(|server| server.name != new_config.name && server.managed.is_none());
        config.servers.push(new_config);

        config.write_to_file(&crate::CONFIG_PATHS)?;

        println!("✅ Config added successfully!");
        Ok(())
    }
}
