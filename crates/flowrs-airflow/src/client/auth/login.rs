use async_trait::async_trait;
use log::info;
use reqwest::header::{HeaderValue, AUTHORIZATION};
use reqwest::{Client, Method, RequestBuilder, Url};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Mutex;

use super::AuthProvider;
use crate::auth::BasicAuth;
use crate::client::base::read_body_prefix;
use crate::error::{AirflowError, Result, SNIPPET_LEN};

/// Logs in to Airflow 3 with a username and password.
///
/// Airflow 3's API does not accept HTTP Basic auth. It takes a token, which
/// `POST /auth/token` hands out for a username and password.
pub(crate) struct LoginProvider {
    /// Must not follow redirects, which would pass on the password.
    client: Client,
    login_url: Url,
    credentials: BasicAuth,
    /// The `Authorization` header of the current login. The lock is held
    /// while logging in, so requests that start together share one login.
    authorization: Mutex<Option<HeaderValue>>,
}

#[derive(Deserialize)]
struct Login {
    access_token: String,
}

impl LoginProvider {
    pub(crate) fn new(client: Client, login_url: Url, credentials: BasicAuth) -> Self {
        Self {
            client,
            login_url,
            credentials,
            authorization: Mutex::new(None),
        }
    }

    async fn log_in(&self) -> Result<HeaderValue> {
        info!("🔑 Logging in as {}", self.credentials.username);
        let response = self
            .client
            .post(self.login_url.clone())
            .json(&json!({
                "username": self.credentials.username,
                "password": self.credentials.password,
            }))
            .send()
            .await?;
        let status = response.status();
        if status.is_redirection() {
            return Err(AirflowError::Auth {
                provider: "Airflow login",
                message: "the server redirects the login, and flowrs does not send a password to another address; use the address it redirects to as the endpoint".to_string(),
            });
        }
        if !status.is_success() {
            let body = read_body_prefix(response, SNIPPET_LEN * 4).await;
            return Err(AirflowError::status(
                &Method::POST,
                &self.login_url,
                status,
                &body,
            ));
        }

        let login: Login = response.json().await?;
        let mut authorization = HeaderValue::from_str(&format!("Bearer {}", login.access_token))
            .map_err(|_| AirflowError::Auth {
                provider: "Airflow login",
                message: "the server returned a token that does not fit in a header".to_string(),
            })?;
        authorization.set_sensitive(true);
        Ok(authorization)
    }
}

#[async_trait]
impl AuthProvider for LoginProvider {
    async fn authenticate(&self, request: RequestBuilder) -> Result<RequestBuilder> {
        let mut current = self.authorization.lock().await;
        let authorization = match &*current {
            Some(authorization) => authorization.clone(),
            None => current.insert(self.log_in().await?).clone(),
        };
        Ok(request.header(AUTHORIZATION, authorization))
    }

    async fn renew(&self, rejected: Option<&HeaderValue>) -> Result<Option<HeaderValue>> {
        let mut current = self.authorization.lock().await;
        // Another request may have logged in again since this one was sent.
        if current.is_none() || current.as_ref() == rejected {
            *current = None;
            *current = Some(self.log_in().await?);
        }
        Ok(current.clone())
    }
}
