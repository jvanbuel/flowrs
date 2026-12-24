use anyhow::{Context, Result};
use futures::future::join_all;
use google_cloud_auth::credentials::Builder;
use log::{debug, info};
use reqwest::header::AUTHORIZATION;
use serde::Deserialize;
use std::future::Future;
use std::time::Duration;

use crate::auth::AirflowAuth;
use crate::config::{AirflowConfig, AirflowVersion, ManagedService};
use crate::managed_services::expand::Discovery;

use super::ComposerAuth;

const RESOURCE_MANAGER_URL: &str = "https://cloudresourcemanager.googleapis.com/v1/projects";
const COMPOSER_API_URL: &str = "https://composer.googleapis.com/v1";

/// GCP Project from Resource Manager API
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub project_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProjectsResponse {
    pub projects: Option<Vec<Project>>,
    #[serde(rename = "nextPageToken")]
    pub next_page_token: Option<String>,
}

/// Composer Environment from Composer API
#[derive(Debug, Clone, Deserialize)]
pub struct ComposerEnvironment {
    pub name: String,
    pub config: Option<EnvironmentConfig>,
    pub state: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentConfig {
    pub airflow_uri: Option<String>,
    pub software_config: Option<SoftwareConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftwareConfig {
    pub image_version: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EnvironmentsResponse {
    pub environments: Option<Vec<ComposerEnvironment>>,
    #[serde(rename = "nextPageToken")]
    pub next_page_token: Option<String>,
}

/// Composer client for managing authentication and environment discovery
#[derive(Debug)]
pub struct ComposerClient {
    http_client: reqwest::Client,
}

impl ComposerClient {
    /// Creates a new Composer client
    pub fn new() -> Result<Self> {
        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .context("Failed to build HTTP client")?;

        Ok(Self { http_client })
    }

    /// Gets an access token using Application Default Credentials
    pub async fn get_access_token() -> Result<String> {
        let credentials = Builder::default()
            .build_access_token_credentials()
            .context("Failed to build GCP credentials")?;

        let token = credentials
            .access_token()
            .await
            .context("Failed to get access token")?;

        Ok(token.token)
    }

    /// Lists all active projects the user has access to
    pub async fn list_projects(&self, access_token: &str) -> Result<Vec<Project>> {
        let all_projects = collect_pages(|page_token| async move {
            let mut request = self
                .http_client
                .get(RESOURCE_MANAGER_URL)
                .query(&[("filter", "lifecycleState:ACTIVE")])
                .header(AUTHORIZATION, format!("Bearer {access_token}"));

            if let Some(token) = &page_token {
                request = request.query(&[("pageToken", token.as_str())]);
            }

            debug!("Fetching projects");

            let response = request
                .send()
                .await
                .context("Failed to list GCP projects")?;

            if !response.status().is_success() {
                let status = response.status();
                let body = response.text().await.unwrap_or_default();
                anyhow::bail!("Failed to list projects: HTTP {status} - {body}");
            }

            let page: ProjectsResponse = response
                .json()
                .await
                .context("Failed to parse projects response")?;
            Ok((page.projects.unwrap_or_default(), page.next_page_token))
        })
        .await?;

        info!("Found {} GCP project(s)", all_projects.len());
        Ok(all_projects)
    }

    /// Lists Composer environments in a specific region
    async fn list_environments_in_region(
        &self,
        project_id: &str,
        region: &str,
        access_token: &str,
    ) -> Result<Vec<ComposerEnvironment>> {
        let url =
            format!("{COMPOSER_API_URL}/projects/{project_id}/locations/{region}/environments");
        let url = url.as_str();

        collect_pages(|page_token| async move {
            let mut request = self
                .http_client
                .get(url)
                .header(AUTHORIZATION, format!("Bearer {access_token}"));

            if let Some(token) = &page_token {
                request = request.query(&[("pageToken", token.as_str())]);
            }

            debug!("Fetching environments for {project_id}/{region}");

            let response = request.send().await.context(format!(
                "Failed to list Composer environments for {project_id}/{region}"
            ))?;

            let status = response.status();
            if is_composer_unavailable(status) {
                // Projects without the Composer API, or a region it does not
                // serve, are expected while scanning: they have no environments.
                debug!("Skipping region {region} for {project_id}: HTTP {status}");
                return Ok((Vec::new(), None));
            }
            if !status.is_success() {
                let body = response.text().await.unwrap_or_default();
                anyhow::bail!(
                    "HTTP {status}: {}",
                    body.chars().take(200).collect::<String>().trim()
                );
            }

            let page: EnvironmentsResponse = response
                .json()
                .await
                .context("Failed to parse environments response")?;
            Ok((page.environments.unwrap_or_default(), page.next_page_token))
        })
        .await
    }

    /// Lists all Composer environments in a project across the specified
    /// regions, with an error for each region whose listing failed. A region
    /// without the Composer API is not a failure: it has no environments.
    pub async fn list_environments(
        &self,
        project_id: &str,
        regions: &[impl AsRef<str>],
        access_token: &str,
    ) -> (Vec<ComposerEnvironment>, Vec<anyhow::Error>) {
        let futures: Vec<_> = regions
            .iter()
            .map(|region| async move {
                self.list_environments_in_region(project_id, region.as_ref(), access_token)
                    .await
                    .with_context(|| format!("region '{}'", region.as_ref()))
            })
            .collect();

        let mut all_environments = Vec::new();
        let mut errors = Vec::new();
        for result in join_all(futures).await {
            match result {
                Ok(envs) => all_environments.extend(envs),
                Err(e) => errors.push(e),
            }
        }
        (all_environments, errors)
    }
}

/// Fetches pages until one has no token for the next. `fetch` gets the token
/// of the page to fetch, `None` for the first.
async fn collect_pages<T, F, Fut>(mut fetch: F) -> Result<Vec<T>>
where
    F: FnMut(Option<String>) -> Fut,
    Fut: Future<Output = Result<(Vec<T>, Option<String>)>>,
{
    let mut items = Vec::new();
    let mut page_token = None;
    loop {
        let (page, next_page_token) = fetch(page_token).await?;
        items.extend(page);
        page_token = next_page_token.filter(|token| !token.is_empty());
        if page_token.is_none() {
            return Ok(items);
        }
    }
}

/// Whether a listing failed only because Composer is not available to the
/// project or region (API disabled, no access, unknown location), which is
/// expected while scanning every project and not worth reporting.
fn is_composer_unavailable(status: reqwest::StatusCode) -> bool {
    matches!(
        status,
        reqwest::StatusCode::BAD_REQUEST
            | reqwest::StatusCode::FORBIDDEN
            | reqwest::StatusCode::NOT_FOUND
    )
}

/// Parses Airflow version from Composer image version string
/// Format: "composer-X.Y.Z-airflow-A.B.C"
fn parse_airflow_version(image_version: &str) -> AirflowVersion {
    if let Some(airflow_part) = image_version.split("-airflow-").nth(1) {
        if airflow_part.starts_with("3.") {
            return AirflowVersion::V3;
        }
    }
    AirflowVersion::V2
}

/// Extracts the environment name from the full resource name
/// Format: "projects/{project}/locations/{location}/environments/{name}"
fn extract_environment_name(full_name: &str) -> Option<&str> {
    full_name.rsplit('/').next()
}

const SERVICE: &str = "Google Cloud Composer";

/// Lists Composer environments and returns them as `AirflowConfig` instances.
/// If `project_ids` is `Some`, only those projects are searched. Otherwise, all accessible projects are searched.
pub async fn get_composer_environment_servers(
    regions: &[impl AsRef<str>],
    project_ids: Option<&[String]>,
) -> Discovery {
    let client = match ComposerClient::new() {
        Ok(client) => client,
        Err(e) => return Discovery::failed(SERVICE, &e),
    };
    let access_token = match ComposerClient::get_access_token().await {
        Ok(token) => token,
        Err(e) => return Discovery::failed(SERVICE, &e),
    };

    let projects = match project_ids {
        Some(ids) => ids
            .iter()
            .map(|id| Project {
                project_id: id.clone(),
            })
            .collect(),
        None => match client.list_projects(&access_token).await {
            Ok(projects) => projects,
            Err(e) => return Discovery::failed(SERVICE, &e.context("listing projects")),
        },
    };
    let mut discovery = Discovery::default();

    for project in projects {
        let (environments, errors) = client
            .list_environments(&project.project_id, regions, &access_token)
            .await;
        for error in errors {
            discovery.fail(
                SERVICE,
                &error.context(format!(
                    "listing environments of project '{}'",
                    project.project_id
                )),
            );
        }

        for env in environments {
            // Only include running environments
            if env.state.as_deref() != Some("RUNNING") {
                debug!(
                    "Skipping environment {} with state {:?}",
                    env.name, env.state
                );
                continue;
            }

            let Some(config) = &env.config else {
                discovery.fail(
                    SERVICE,
                    &anyhow::anyhow!("environment {} has no config", env.name),
                );
                continue;
            };

            let Some(airflow_uri) = &config.airflow_uri else {
                discovery.fail(
                    SERVICE,
                    &anyhow::anyhow!("environment {} has no Airflow URI", env.name),
                );
                continue;
            };
            let airflow_uri = airflow_uri.clone();

            let image_version = config
                .software_config
                .as_ref()
                .and_then(|sc| sc.image_version.as_ref())
                .map_or("unknown", String::as_str);

            let version = parse_airflow_version(image_version);

            let env_name = extract_environment_name(&env.name).unwrap_or("unknown");

            // Ensure endpoint has trailing slash
            let endpoint = if airflow_uri.ends_with('/') {
                airflow_uri
            } else {
                format!("{airflow_uri}/")
            };

            info!(
                "Discovered Composer environment: {}/{} ({})",
                project.project_id, env_name, endpoint
            );

            discovery.servers.push(AirflowConfig {
                name: format!("{}/{}", project.project_id, env_name),
                endpoint,
                auth: AirflowAuth::Composer(ComposerAuth {
                    project_id: project.project_id.clone(),
                    environment_name: env_name.to_string(),
                }),
                managed: Some(ManagedService::Gcc),
                version,
                timeout_secs: 30,
                insecure: false,
            });
        }
    }

    info!("Found {} Composer environment(s)", discovery.servers.len());
    discovery
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pages_are_read_until_there_is_no_next_token() {
        for last in [None, Some(String::new())] {
            let mut tokens = Vec::new();
            let items = collect_pages(|token| {
                let page = if token.is_none() {
                    (vec![1, 2], Some("next".to_string()))
                } else {
                    (vec![3], last.clone())
                };
                tokens.push(token);
                async move { Ok(page) }
            })
            .await
            .unwrap();

            assert_eq!(items, [1, 2, 3]);
            assert_eq!(tokens, [None, Some("next".to_string())]);
        }
    }

    #[test]
    fn only_composer_being_unavailable_is_skipped() {
        use reqwest::StatusCode;
        for skipped in [
            StatusCode::BAD_REQUEST,
            StatusCode::FORBIDDEN,
            StatusCode::NOT_FOUND,
        ] {
            assert!(is_composer_unavailable(skipped), "{skipped}");
        }
        for reported in [
            StatusCode::UNAUTHORIZED,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::SERVICE_UNAVAILABLE,
        ] {
            assert!(!is_composer_unavailable(reported), "{reported}");
        }
    }

    #[test]
    fn test_parse_airflow_version_v2() {
        assert_eq!(
            parse_airflow_version("composer-2.9.7-airflow-2.9.3"),
            AirflowVersion::V2
        );
        assert_eq!(
            parse_airflow_version("composer-2.0.0-airflow-2.0.0"),
            AirflowVersion::V2
        );
    }

    #[test]
    fn test_parse_airflow_version_v3() {
        assert_eq!(
            parse_airflow_version("composer-3.0.0-airflow-3.0.0"),
            AirflowVersion::V3
        );
        assert_eq!(
            parse_airflow_version("composer-3.1.0-airflow-3.1.0"),
            AirflowVersion::V3
        );
    }

    #[test]
    fn test_parse_airflow_version_unknown() {
        // Unknown formats default to V2
        assert_eq!(parse_airflow_version("unknown"), AirflowVersion::V2);
        assert_eq!(parse_airflow_version(""), AirflowVersion::V2);
    }

    #[test]
    fn test_extract_environment_name() {
        assert_eq!(
            extract_environment_name("projects/my-project/locations/us-central1/environments/prod"),
            Some("prod")
        );
        assert_eq!(
            extract_environment_name("projects/p/locations/l/environments/my-env"),
            Some("my-env")
        );
        assert_eq!(extract_environment_name("simple-name"), Some("simple-name"));
    }
}
