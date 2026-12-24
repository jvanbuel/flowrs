use crate::auth::{AirflowAuth, AstronomerAuth};
use crate::client::auth::AuthProvider;
use crate::config::{AirflowConfig, ManagedService};
use crate::managed_services::expand::Discovery;
use crate::managed_services::{api_version, with_scheme};
use anyhow::{Context, Result};
use async_trait::async_trait;
use log::info;
use reqwest::header::{HeaderMap, HeaderValue, USER_AGENT};
use reqwest::RequestBuilder;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::env;
use std::fmt;
use std::future::Future;
use std::sync::LazyLock;
use std::time::Duration;

static FLOWRS_USER_AGENT: LazyLock<String> = LazyLock::new(|| {
    let version = env!("CARGO_PKG_VERSION");
    format!("flowrs/{version}")
});

/// Astronomer client for managing authentication and deployment discovery
#[derive(Debug, Clone)]
pub struct AstronomerClient {
    client: reqwest::Client,
    api_token: String,
    base_url: String,
}

impl AstronomerClient {
    /// Creates a new Astronomer client using the `ASTRO_API_TOKEN` environment variable
    pub fn new() -> Result<Self> {
        let api_token =
            env::var("ASTRO_API_TOKEN").context("ASTRO_API_TOKEN environment variable not set")?;

        let mut headers = HeaderMap::new();
        headers.insert(USER_AGENT, HeaderValue::from_static(&FLOWRS_USER_AGENT));

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .connect_timeout(Duration::from_secs(3))
            .default_headers(headers)
            .build()
            .context("Failed to build HTTP client")?;

        Ok(Self {
            client,
            api_token,
            base_url: "https://api.astronomer.io/platform/v1beta1".to_string(),
        })
    }

    /// Lists all organizations
    pub async fn list_organizations(&self) -> Result<Vec<Organization>> {
        collect_pages(|offset| self.page("organizations", offset))
            .await
            .context("Failed to list organizations")
    }

    /// Lists all deployments for a specific organization
    pub async fn list_deployments(&self, organization_id: &str) -> Result<Vec<Deployment>> {
        let path = format!("organizations/{organization_id}/deployments");
        collect_pages(|offset| self.page(&path, offset))
            .await
            .with_context(|| {
                format!("Failed to list deployments for organization {organization_id}")
            })
    }

    /// Fetches the page of the list at `path` that starts at `offset`.
    async fn page<T: DeserializeOwned>(&self, path: &str, offset: u32) -> Result<Page<T>> {
        const PAGE_SIZE: u32 = 100;
        let url = format!("{}/{path}?offset={offset}&limit={PAGE_SIZE}", self.base_url);

        let response = self
            .client
            .get(&url)
            .bearer_auth(&self.api_token)
            .send()
            .await?;

        if !response.status().is_success() {
            anyhow::bail!("HTTP {}", response.status());
        }

        response.json().await.context("Failed to parse response")
    }
}

/// One page of an Astronomer list, which names its items after their type.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    #[serde(alias = "organizations", alias = "deployments")]
    items: Vec<T>,
    total_count: u32,
    limit: u32,
}

/// Fetches pages by offset until all items are read. An empty page or a zero
/// limit also ends the list, so a wrong total cannot loop forever.
async fn collect_pages<T, F, Fut>(mut fetch: F) -> Result<Vec<T>>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<Page<T>>>,
{
    let mut items = Vec::new();
    let mut offset = 0;
    loop {
        let page = fetch(offset).await?;
        let is_empty = page.items.is_empty();
        items.extend(page.items);
        offset += page.limit;
        if is_empty || page.limit == 0 || offset >= page.total_count {
            return Ok(items);
        }
    }
}

/// Astronomer organization metadata
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Organization {
    pub id: String,
    pub name: String,
    pub status: String,
}

/// Astronomer deployment metadata
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    pub id: String,
    pub name: String,
    pub organization_id: String,
    pub airflow_version: String,
    pub web_server_url: String,
    pub status: String,
}

pub struct AstronomerAuthProvider {
    api_token: String,
}

impl fmt::Debug for AstronomerAuthProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AstronomerAuthProvider")
            .field("api_token", &"***redacted***")
            .finish()
    }
}

impl From<&AstronomerAuth> for AstronomerAuthProvider {
    fn from(auth: &AstronomerAuth) -> Self {
        Self {
            api_token: auth.api_token.clone(),
        }
    }
}

#[async_trait]
impl AuthProvider for AstronomerAuthProvider {
    async fn authenticate(&self, request: RequestBuilder) -> crate::error::Result<RequestBuilder> {
        info!("🔑 Astronomer Auth");
        Ok(request.bearer_auth(&self.api_token))
    }
}

const SERVICE: &str = "Astronomer";

/// Discover the deployments of every active Astronomer organization. An
/// organization or deployment that cannot be set up is reported and the
/// others are kept.
pub async fn get_astronomer_environment_servers() -> Discovery {
    let client = match AstronomerClient::new() {
        Ok(client) => client,
        Err(e) => return Discovery::failed(SERVICE, &e.context("creating the client")),
    };

    let organizations = match client.list_organizations().await {
        Ok(orgs) => orgs,
        Err(e) => return Discovery::failed(SERVICE, &e.context("listing organizations")),
    };
    let mut discovery = Discovery::default();

    info!("Found {} Astronomer organization(s)", organizations.len());

    for org in organizations {
        // Skip inactive organizations
        if org.status != "ACTIVE" {
            continue;
        }

        let deployments = match client.list_deployments(&org.id).await {
            Ok(deployments) => deployments,
            Err(e) => {
                discovery.fail(
                    SERVICE,
                    &e.context(format!(
                        "listing deployments of organization '{}'",
                        org.name
                    )),
                );
                continue;
            }
        };

        for deployment in deployments {
            let version = match api_version(&deployment.airflow_version) {
                Ok(version) => version,
                Err(e) => {
                    discovery.fail(
                        SERVICE,
                        &e.context(format!("deployment '{}/{}'", org.name, deployment.name)),
                    );
                    continue;
                }
            };

            let mut endpoint = with_scheme(&deployment.web_server_url);
            // Add trailing slash if not present (required for correct URL joining)
            if !endpoint.ends_with('/') {
                endpoint.push('/');
            }

            info!(
                "Discovered Astronomer deployment: {}/{} ({})",
                org.name, deployment.name, endpoint
            );

            discovery.servers.push(AirflowConfig {
                name: format!("{}/{}", org.name, deployment.name),
                endpoint,
                auth: AirflowAuth::Astronomer(AstronomerAuth {
                    api_token: client.api_token.clone(),
                }),
                managed: Some(ManagedService::Astronomer),
                version,
                timeout_secs: 30,
                insecure: false,
            });
        }
    }

    info!(
        "Found {} Astronomer deployment(s) with {} error(s)",
        discovery.servers.len(),
        discovery.errors.len()
    );
    discovery
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_request() -> RequestBuilder {
        reqwest::Client::new().get("http://localhost:8080/api/v1/dags")
    }

    #[tokio::test]
    async fn test_astronomer_auth_provider() {
        let provider = AstronomerAuthProvider {
            api_token: "astro-token".to_string(),
        };
        let request = provider.authenticate(test_request()).await.unwrap();
        let built = request.build().unwrap();
        let auth_header = built
            .headers()
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(auth_header, "Bearer astro-token");
    }

    /// Serves `items` in pages of `limit`, claiming there are `total_count`.
    async fn collect(items: &[u32], limit: u32, total_count: u32) -> (Vec<u32>, Vec<u32>) {
        let mut offsets = Vec::new();
        let collected = collect_pages(|offset| {
            offsets.push(offset);
            let items = items
                .iter()
                .copied()
                .skip(offset as usize)
                .take(limit as usize)
                .collect();
            async move {
                Ok(Page {
                    items,
                    total_count,
                    limit,
                })
            }
        })
        .await
        .unwrap();
        (collected, offsets)
    }

    #[tokio::test]
    async fn every_page_is_read_by_the_limit_the_server_used() {
        assert_eq!(
            collect(&[1, 2, 3, 4, 5], 2, 5).await,
            (vec![1, 2, 3, 4, 5], vec![0, 2, 4])
        );
        assert_eq!(collect(&[1, 2], 2, 2).await, (vec![1, 2], vec![0]));
    }

    #[tokio::test]
    async fn an_empty_page_or_zero_limit_ends_the_list() {
        assert_eq!(collect(&[1, 2], 2, 99).await, (vec![1, 2], vec![0, 2]));
        assert_eq!(collect(&[1, 2], 0, 99).await, (vec![], vec![0]));
    }

    #[test]
    fn a_page_reads_organizations_and_deployments() {
        let organizations: Page<Organization> = serde_json::from_str(
            r#"{"organizations": [{"id": "o1", "name": "Org", "status": "ACTIVE"}],
                "totalCount": 1, "offset": 0, "limit": 100}"#,
        )
        .unwrap();
        assert_eq!(organizations.items[0].id, "o1");

        let deployments: Page<Deployment> = serde_json::from_str(
            r#"{"deployments": [{"id": "d1", "name": "Prod", "organizationId": "o1",
                "airflowVersion": "3.0.1", "webServerUrl": "example.com", "status": "HEALTHY"}],
                "totalCount": 1, "offset": 0, "limit": 100}"#,
        )
        .unwrap();
        assert_eq!(deployments.items[0].id, "d1");
    }
}
