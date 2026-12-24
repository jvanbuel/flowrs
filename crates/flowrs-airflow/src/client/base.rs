use log::{debug, warn};
use reqwest::header::AUTHORIZATION;
use reqwest::redirect::Policy;
use reqwest::{Method, RequestBuilder, Response, StatusCode, Url};
use std::fmt;
use std::time::Duration;

use super::auth::{create_auth_provider, AuthProvider, LoginProvider};
use crate::auth::AirflowAuth;
use crate::config::{AirflowConfig, AirflowVersion};
use crate::error::{AirflowError, Result, SNIPPET_LEN};

/// Base HTTP client for Airflow API communication.
/// Handles authentication and provides base request building functionality.
pub struct BaseClient {
    client: reqwest::Client,
    config: AirflowConfig,
    /// The endpoint parsed once at construction, so an unusable URL is reported
    /// when the client is created rather than on every request.
    endpoint: Url,
    auth_provider: Box<dyn AuthProvider>,
}

impl fmt::Debug for BaseClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BaseClient")
            .field("client", &self.client)
            .field("config", &self.config)
            .field("endpoint", &self.endpoint)
            .field("auth_provider", &"<AuthProvider>")
            .finish()
    }
}

impl BaseClient {
    pub fn new(config: AirflowConfig) -> Result<Self> {
        if config.insecure {
            warn!(
                "TLS certificate verification is disabled for server '{}'",
                config.name
            );
        }
        let mut endpoint = Url::parse(&config.endpoint)
            .map_err(|e| AirflowError::invalid_url(config.endpoint.clone(), e))?;
        // Ensure the base path ends with a slash so `base_api`'s relative `join`
        // extends the endpoint rather than replacing its final segment. Without
        // this, a reverse-proxy prefix such as `/airflow` would be dropped.
        if !endpoint.path().ends_with('/') {
            let with_slash = format!("{}/", endpoint.path());
            endpoint.set_path(&with_slash);
        }

        // A web session (a cookie, or MWAA's login token) is a bearer credential:
        // over plaintext HTTP it can be read off the wire and replayed. Refuse it
        // unless the endpoint is local (e.g. a port-forwarded dev server), which
        // is the only case where the traffic never leaves the machine.
        if let Some(provider) = session_provider(&config.auth) {
            if endpoint.scheme() != "https" && !endpoint_is_loopback(&endpoint) {
                return Err(AirflowError::Auth {
                    provider,
                    message: format!(
                        "refusing to send a session credential over plaintext {} to '{}'; use https or a loopback address",
                        endpoint.scheme(),
                        config.endpoint,
                    ),
                });
            }
        }

        let client_builder = || {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(config.timeout_secs))
                .tls_danger_accept_invalid_certs(config.insecure)
        };
        let client = client_builder().build()?;

        let auth_provider = match (&config.auth, &config.version) {
            (AirflowAuth::Basic(credentials), AirflowVersion::V3) => {
                let login_url = endpoint
                    .join("auth/token")
                    .map_err(|e| AirflowError::invalid_url(config.endpoint.clone(), e))?;
                // A redirect could send the password in the body elsewhere.
                let login_client = client_builder().redirect(Policy::none()).build()?;
                Box::new(LoginProvider::new(
                    login_client,
                    login_url,
                    credentials.clone(),
                ))
            }
            _ => create_auth_provider(&config.auth)?,
        };

        Ok(Self {
            client,
            config,
            endpoint,
            auth_provider,
        })
    }

    /// The base URL of the Airflow deployment this client talks to.
    pub const fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    pub const fn config(&self) -> &AirflowConfig {
        &self.config
    }

    /// Build an authenticated request to `api_version` followed by `segments`.
    ///
    /// Each segment is percent-encoded on its own, so an id holding `#`, `?`,
    /// `%` or a space stays inside its segment.
    pub(crate) async fn base_api(
        &self,
        method: Method,
        api_version: &str,
        segments: &[impl AsRef<str>],
    ) -> Result<RequestBuilder> {
        let mut url = self.endpoint.clone();
        // Like `Url::join`, keep only the endpoint's path: a query or fragment
        // on it must not reach (or be logged with) every request.
        url.set_query(None);
        url.set_fragment(None);
        url.path_segments_mut()
            .map_err(|()| {
                AirflowError::invalid_url(
                    self.endpoint.as_str(),
                    url::ParseError::RelativeUrlWithCannotBeABaseBase,
                )
            })?
            .pop_if_empty()
            .extend(api_version.split('/'))
            .extend(segments);
        debug!("🔗 Request URL: {url}");

        let request = self.client.request(method, url);
        self.auth_provider.authenticate(request).await
    }

    /// Send a request, turning a non-success status into [`AirflowError::Status`].
    ///
    /// If the server answers 401 and the auth provider can log in again, the
    /// request is sent once more; a rejected request had no effect.
    ///
    /// The request is built rather than sent through `RequestBuilder::send` so that
    /// the method and URL are available for the error message, and the body is read
    /// instead of calling `error_for_status`, which discards Airflow's `detail`.
    pub(crate) async fn execute(&self, request: RequestBuilder) -> Result<Response> {
        let request = request.build()?;
        let method = request.method().clone();
        let url = request.url().clone();

        let again = request.try_clone();
        let mut response = self.client.execute(request).await?;
        if let (StatusCode::UNAUTHORIZED, Some(mut again)) = (response.status(), again) {
            let rejected = again.headers().get(AUTHORIZATION);
            if let Some(authorization) = self.auth_provider.renew(rejected).await? {
                again.headers_mut().insert(AUTHORIZATION, authorization);
                response = self.client.execute(again).await?;
            }
        }
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }

        // Only the first SNIPPET_LEN chars end up in the error, so never buffer
        // more than their UTF-8 upper bound: a misrouted request can come back
        // with an arbitrarily large HTML page rather than Airflow's small JSON.
        let body = read_body_prefix(response, SNIPPET_LEN * 4).await;
        Err(AirflowError::status(&method, &url, status, &body))
    }
}

/// The provider name of an auth method that sends a web session, which must
/// not cross the network in plaintext; `None` for other methods.
const fn session_provider(auth: &AirflowAuth) -> Option<&'static str> {
    match auth {
        AirflowAuth::Cookie(_) => Some("Cookie"),
        AirflowAuth::Mwaa(_) => Some("MWAA"),
        AirflowAuth::Basic(_)
        | AirflowAuth::Token(_)
        | AirflowAuth::Conveyor
        | AirflowAuth::Astronomer(_)
        | AirflowAuth::Composer(_) => None,
    }
}

/// Whether the endpoint points at the local machine, where sending a cookie
/// over plaintext HTTP is acceptable because the traffic never leaves the host.
fn endpoint_is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Read at most `max_bytes` of the response body, stopping at the first read
/// error. Returns whatever was read so far (possibly nothing), lossily decoded.
pub(crate) async fn read_body_prefix(mut response: Response, max_bytes: usize) -> String {
    let mut buf = Vec::new();
    while buf.len() < max_bytes {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let take = chunk.len().min(max_bytes - buf.len());
                buf.extend_from_slice(&chunk[..take]);
            }
            Ok(None) | Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

impl TryFrom<&AirflowConfig> for BaseClient {
    type Error = AirflowError;

    fn try_from(config: &AirflowConfig) -> Result<Self> {
        Self::new(config.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{AirflowAuth, CookieAuth, MwaaAuth, MwaaTokenType, TokenSource};

    fn config(endpoint: &str) -> AirflowConfig {
        AirflowConfig {
            name: "test".to_string(),
            endpoint: endpoint.to_string(),
            auth: AirflowAuth::Token(TokenSource::Static {
                token: "tok".to_string(),
            }),
            managed: None,
            version: crate::config::AirflowVersion::V3,
            timeout_secs: crate::config::default_timeout(),
            insecure: false,
        }
    }

    fn cookie_config(endpoint: &str) -> AirflowConfig {
        AirflowConfig {
            auth: AirflowAuth::Cookie(CookieAuth::Static {
                cookie: "session=abc123".to_string(),
            }),
            ..config(endpoint)
        }
    }

    #[test]
    fn rejects_an_unusable_endpoint_at_construction() {
        let error = BaseClient::new(config("not a url")).expect_err("should reject");
        assert!(
            matches!(error, AirflowError::InvalidUrl { .. }),
            "got: {error:?}"
        );
    }

    #[test]
    fn accepts_a_valid_endpoint() {
        let client = BaseClient::new(config("http://localhost:8080")).expect("should accept");
        assert_eq!(client.endpoint().host_str(), Some("localhost"));
    }

    #[test]
    fn rejects_cookie_auth_over_plaintext_http_to_a_remote_host() {
        let error = BaseClient::new(cookie_config("http://airflow.example.com"))
            .expect_err("should reject");
        assert!(
            matches!(
                error,
                AirflowError::Auth {
                    provider: "Cookie",
                    ..
                }
            ),
            "got: {error:?}"
        );
    }

    #[test]
    fn rejects_mwaa_session_credentials_over_plaintext_http_to_a_remote_host() {
        for token in [
            MwaaTokenType::SessionCookie("abc123".to_string()),
            MwaaTokenType::JwtToken("abc123".to_string()),
        ] {
            let mwaa = AirflowConfig {
                auth: AirflowAuth::Mwaa(MwaaAuth {
                    token,
                    environment_name: "prod".to_string(),
                }),
                ..config("http://airflow.example.com")
            };
            let error = BaseClient::new(mwaa).expect_err("should reject");
            assert!(
                matches!(
                    error,
                    AirflowError::Auth {
                        provider: "MWAA",
                        ..
                    }
                ),
                "got: {error:?}"
            );
        }
    }

    #[test]
    fn allows_cookie_auth_over_https() {
        assert!(BaseClient::new(cookie_config("https://airflow.example.com")).is_ok());
    }

    #[test]
    fn allows_cookie_auth_over_http_to_a_loopback_host() {
        assert!(BaseClient::new(cookie_config("http://localhost:8080")).is_ok());
        assert!(BaseClient::new(cookie_config("http://127.0.0.1:8080")).is_ok());
    }

    #[tokio::test]
    async fn read_body_prefix_is_bounded_and_keeps_a_short_body_intact() {
        let short = Response::from(http::Response::new("short body"));
        assert_eq!(read_body_prefix(short, 64).await, "short body");

        let big = "x".repeat(100_000);
        let response = Response::from(http::Response::new(big));
        let prefix = read_body_prefix(response, SNIPPET_LEN * 4).await;
        assert_eq!(prefix.len(), SNIPPET_LEN * 4);
    }

    #[test]
    fn preserves_a_reverse_proxy_prefix_when_building_requests() {
        let client =
            BaseClient::new(config("http://localhost:8080/airflow")).expect("should accept");
        let url = client.endpoint().join("api/v2/dags").expect("should join");
        assert_eq!(url.as_str(), "http://localhost:8080/airflow/api/v2/dags");
    }
}
