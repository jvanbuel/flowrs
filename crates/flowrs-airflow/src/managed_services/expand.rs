use std::future::Future;

use log::info;

use crate::config::{AirflowConfig, ManagedService};
use crate::error::AirflowError;

#[cfg(feature = "astronomer")]
use super::astronomer::get_astronomer_environment_servers;
#[cfg(feature = "composer")]
use super::composer::{get_composer_environment_servers, get_gcloud_default_region};
#[cfg(feature = "conveyor")]
use super::conveyor::get_conveyor_environment_servers;
#[cfg(feature = "mwaa")]
use super::mwaa::get_mwaa_environment_servers;

/// Configuration for managed service expansion, decomposed from `FlowrsConfig`
/// so that flowrs-airflow does not depend on the config crate.
#[derive(Debug)]
pub struct ManagedServiceConfig {
    pub services: Vec<ManagedService>,
    pub gcc_regions: Vec<String>,
    pub gcc_projects: Option<Vec<String>>,
}

/// What discovering managed services found: the servers that could be set
/// up, and one message per thing that could not, naming its service.
///
/// Discovery never fails as a whole. A service, account or environment that
/// cannot be reached becomes an error here and the rest are still returned,
/// so one broken integration does not stop flowrs from starting.
#[derive(Debug, Default)]
pub struct Discovery {
    pub servers: Vec<AirflowConfig>,
    pub errors: Vec<String>,
}

impl Discovery {
    /// A discovery of `service` that found nothing because of `error`.
    #[cfg_attr(
        not(any(
            feature = "conveyor",
            feature = "mwaa",
            feature = "astronomer",
            feature = "composer"
        )),
        allow(dead_code, reason = "only the service integrations report failures")
    )]
    pub(crate) fn failed(service: &'static str, error: &anyhow::Error) -> Self {
        let mut discovery = Self::default();
        discovery.fail(service, error);
        discovery
    }

    /// Record that part of `service` could not be discovered.
    #[cfg_attr(
        not(any(
            feature = "conveyor",
            feature = "mwaa",
            feature = "astronomer",
            feature = "composer"
        )),
        allow(dead_code, reason = "only the service integrations report failures")
    )]
    pub(crate) fn fail(&mut self, service: &'static str, error: &anyhow::Error) {
        log::error!("{service} discovery failed: {error:#}");
        self.errors.push(
            AirflowError::Discovery {
                service,
                message: format!("{error:#}"),
            }
            .to_string(),
        );
    }

    fn extend(&mut self, other: Discovery) {
        self.servers.extend(other.servers);
        self.errors.extend(other.errors);
    }
}

/// Discover the servers of every configured managed service.
pub async fn expand_managed_services(config: ManagedServiceConfig) -> Discovery {
    let discovery = discover_all(&config.services, |service| discover(service, &config)).await;
    info!(
        "Expanded managed services: servers={}, errors={}",
        discovery.servers.len(),
        discovery.errors.len()
    );
    discovery
}

/// Run `discover` for each service in turn and collect what they found.
async fn discover_all<F, Fut>(services: &[ManagedService], mut discover: F) -> Discovery
where
    F: FnMut(ManagedService) -> Fut,
    Fut: Future<Output = Discovery>,
{
    let mut all = Discovery::default();
    for service in services {
        all.extend(discover(*service).await);
    }
    all
}

#[cfg_attr(
    not(any(feature = "mwaa", feature = "astronomer", feature = "composer")),
    allow(
        clippy::unused_async,
        reason = "the awaited service resolvers are gated behind async features"
    )
)]
#[cfg_attr(
    not(feature = "composer"),
    allow(unused_variables, reason = "only Composer reads the config")
)]
async fn discover(service: ManagedService, config: &ManagedServiceConfig) -> Discovery {
    match service {
        #[cfg(feature = "conveyor")]
        ManagedService::Conveyor => get_conveyor_environment_servers(),
        #[cfg(feature = "mwaa")]
        ManagedService::Mwaa => get_mwaa_environment_servers().await,
        #[cfg(feature = "astronomer")]
        ManagedService::Astronomer => get_astronomer_environment_servers().await,
        #[cfg(feature = "composer")]
        ManagedService::Gcc => discover_composer(config).await,
        #[cfg_attr(
            all(
                feature = "conveyor",
                feature = "mwaa",
                feature = "astronomer",
                feature = "composer"
            ),
            expect(
                unreachable_patterns,
                reason = "every service is compiled in, so none is left over"
            )
        )]
        not_compiled_in => Discovery {
            servers: Vec::new(),
            errors: vec![feature_not_enabled(not_compiled_in).to_string()],
        },
    }
}

/// The error for a service whose Cargo feature was not compiled in.
fn feature_not_enabled(service: ManagedService) -> AirflowError {
    let (service, feature) = match service {
        ManagedService::Conveyor => ("Conveyor", "conveyor"),
        ManagedService::Mwaa => ("MWAA", "mwaa"),
        ManagedService::Astronomer => ("Astronomer", "astronomer"),
        ManagedService::Gcc => ("Google Cloud Composer", "composer"),
    };
    AirflowError::FeatureNotEnabled { service, feature }
}

/// Discover Composer environments in the configured regions, or in gcloud's
/// default region when none are configured.
#[cfg(feature = "composer")]
async fn discover_composer(config: &ManagedServiceConfig) -> Discovery {
    let regions = if config.gcc_regions.is_empty() {
        let default_region = tokio::task::spawn_blocking(get_gcloud_default_region)
            .await
            .ok()
            .flatten();
        let Some(region) = default_region else {
            return Discovery::failed(
                "Google Cloud Composer",
                &anyhow::anyhow!(
                    "no regions configured.\n\
                     Add a [gcc] section to your config:\n\n\
                     [gcc]\n\
                     regions = [\"europe-west1\"]\n\n\
                     Or set a default region: gcloud config set compute/region <region>"
                ),
            );
        };
        info!("No [gcc] regions configured, using gcloud default: {region}");
        vec![region]
    } else {
        config.gcc_regions.clone()
    };

    let project_ids = config.gcc_projects.as_ref().filter(|p| !p.is_empty());
    get_composer_environment_servers(&regions, project_ids.map(Vec::as_slice)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::AirflowAuth;
    use crate::config::AirflowVersion;

    fn server(name: &str) -> AirflowConfig {
        AirflowConfig {
            name: name.to_string(),
            endpoint: format!("https://{name}.example.com/"),
            auth: AirflowAuth::Conveyor,
            managed: None,
            version: AirflowVersion::V2,
            timeout_secs: 30,
            insecure: false,
        }
    }

    #[tokio::test]
    async fn a_service_that_fails_does_not_stop_the_others() {
        let services = [
            ManagedService::Conveyor,
            ManagedService::Mwaa,
            ManagedService::Astronomer,
        ];
        let discovery = discover_all(&services, |service| async move {
            match service {
                ManagedService::Mwaa => {
                    Discovery::failed("MWAA", &anyhow::anyhow!("no AWS credentials"))
                }
                ManagedService::Astronomer => Discovery {
                    servers: vec![server("astro")],
                    errors: vec!["one deployment failed".to_string()],
                },
                _ => Discovery {
                    servers: vec![server("conveyor")],
                    errors: Vec::new(),
                },
            }
        })
        .await;

        let names: Vec<_> = discovery.servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["conveyor", "astro"]);
        assert_eq!(
            discovery.errors,
            [
                "MWAA discovery failed: no AWS credentials",
                "one deployment failed"
            ]
        );
    }

    #[test]
    fn a_failure_names_its_service_and_the_whole_cause() {
        let cause = anyhow::anyhow!("token expired").context("environment 'prod'");
        let discovery = Discovery::failed("MWAA", &cause);
        assert_eq!(
            discovery.errors,
            ["MWAA discovery failed: environment 'prod': token expired"]
        );
        assert!(discovery.servers.is_empty());
    }
}
