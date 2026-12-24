use std::path::PathBuf;

use inquire::Select;

use super::model::UpdateCommand;
use crate::commands::config::model::{prompt_auth, validate_endpoint};
use flowrs_config::{AirflowConfig, FlowrsConfig};

use anyhow::{anyhow, Result};

impl UpdateCommand {
    pub fn run(&self) -> Result<()> {
        let path = self.file.as_ref().map(PathBuf::from);
        let mut config = FlowrsConfig::from_file(path.as_ref(), &crate::CONFIG_PATHS)?;

        if config.servers.is_empty() {
            println!("❌ No servers found in config file");
            return Ok(());
        }

        let mut servers = config.servers;

        let name: String = match &self.name {
            Some(name) => name.clone(),
            None => Select::new(
                "name",
                servers.iter().map(|server| server.name.clone()).collect(),
            )
            .prompt()?,
        };

        let index = find_server(&servers, &name)?;
        let airflow_config: &mut AirflowConfig = &mut servers[index];

        let name = inquire::Text::new("name")
            .with_default(&airflow_config.name)
            .prompt()?;
        let endpoint = inquire::Text::new("endpoint")
            .with_default(&airflow_config.endpoint)
            .with_validator(validate_endpoint)
            .prompt()?;

        let insecure = if self.insecure || airflow_config.insecure {
            inquire::Confirm::new("Allow insecure SSL connections? (danger)")
                .with_help_message("Disables TLS certificate verification (MITM risk). Use only for local/dev port-forwarded endpoints.")
                .with_default(airflow_config.insecure)
                .prompt()?
        } else {
            false
        };

        let auth = prompt_auth()?;

        airflow_config.name = name;
        airflow_config.endpoint = endpoint;
        airflow_config.insecure = insecure;
        airflow_config.auth = auth;

        config.servers = servers;
        config.write_to_file(&crate::CONFIG_PATHS)?;

        println!("✅ Config updated successfully!");
        Ok(())
    }
}

fn find_server(servers: &[AirflowConfig], name: &str) -> Result<usize> {
    servers
        .iter()
        .position(|server| server.name == name)
        .ok_or_else(|| anyhow!("no server named '{name}' found in config"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowrs_config::{AirflowAuth, AirflowVersion, BasicAuth};

    fn server(name: &str) -> AirflowConfig {
        AirflowConfig {
            name: name.to_string(),
            endpoint: "http://localhost:8080".to_string(),
            auth: AirflowAuth::Basic(BasicAuth {
                username: "airflow".to_string(),
                password: "airflow".to_string(),
            }),
            managed: None,
            version: AirflowVersion::V2,
            timeout_secs: 30,
            insecure: false,
        }
    }

    #[test]
    fn find_server_locates_known_name() {
        let servers = vec![server("dev"), server("prod")];
        assert_eq!(find_server(&servers, "prod").unwrap(), 1);
    }

    #[test]
    fn find_server_errors_on_unknown_name() {
        let servers = vec![server("dev")];
        assert!(find_server(&servers, "typo").is_err());
    }
}
