mod basic;
mod command;
mod cookie;
mod login;
mod static_token;

use crate::error::Result;

pub use basic::BasicAuthProvider;
pub use command::CommandTokenProvider;
pub use cookie::{CommandCookieProvider, CookieAuthProvider};
pub(crate) use login::LoginProvider;
pub use static_token::StaticTokenProvider;

use async_trait::async_trait;
use reqwest::header::HeaderValue;
use reqwest::RequestBuilder;

use crate::auth::{AirflowAuth, BasicAuth, CookieAuth, TokenSource};
#[cfg(feature = "astronomer")]
use crate::managed_services::astronomer::AstronomerAuthProvider;
#[cfg(feature = "composer")]
use crate::managed_services::composer::ComposerAuthProvider;
#[cfg(feature = "conveyor")]
use crate::managed_services::conveyor::ConveyorAuthProvider;
#[cfg(feature = "mwaa")]
use crate::managed_services::mwaa::MwaaAuthProvider;

/// Authentication provider trait for Airflow API requests.
///
/// Each implementation decorates a `RequestBuilder` with the appropriate
/// authentication headers/cookies for a specific auth method.
#[async_trait]
pub trait AuthProvider: Send + Sync {
    async fn authenticate(&self, request: RequestBuilder) -> Result<RequestBuilder>;

    /// Called when the server answered 401 to a request sent with the
    /// `rejected` `Authorization` header. Returns the header to try again
    /// with, or `None` if this method has nothing new to offer.
    async fn renew(&self, _rejected: Option<&HeaderValue>) -> Result<Option<HeaderValue>> {
        Ok(None)
    }
}

/// Run the helper command of a command-based token or cookie once, by the
/// same rules every request applies, and fail if flowrs could not use what it
/// prints. Other auth types have no command and always pass.
///
/// For `config add` and `config update`, so a broken command is rejected when
/// it is entered rather than on every request in the TUI.
pub fn check_helper_command(auth: &AirflowAuth) -> Result<()> {
    let (cmd, label, provider) = match auth {
        AirflowAuth::Token(TokenSource::Command { cmd }) => (cmd, "Token", "token command"),
        AirflowAuth::Cookie(CookieAuth::Command { cmd }) => (cmd, "Cookie", "cookie command"),
        _ => return Ok(()),
    };
    command::run(cmd, label)
        .map(drop)
        .map_err(|e| crate::error::AirflowError::auth(provider, &e))
}

/// Create an auth provider from an `AirflowAuth` config enum variant.
///
/// A username and password become HTTP Basic auth, which only Airflow 2
/// accepts; for Airflow 3, `BaseClient` logs in with them instead.
pub fn create_auth_provider(auth: &AirflowAuth) -> Result<Box<dyn AuthProvider>> {
    match auth {
        AirflowAuth::Basic(BasicAuth { username, password }) => Ok(Box::new(BasicAuthProvider {
            username: username.clone(),
            password: password.clone(),
        })),
        AirflowAuth::Token(TokenSource::Static { token }) => Ok(Box::new(StaticTokenProvider {
            token: token.clone(),
        })),
        AirflowAuth::Token(TokenSource::Command { cmd }) => {
            Ok(Box::new(CommandTokenProvider::new(cmd.clone())))
        }
        AirflowAuth::Cookie(CookieAuth::Static { cookie }) => Ok(Box::new(CookieAuthProvider {
            cookie: cookie.clone(),
        })),
        AirflowAuth::Cookie(CookieAuth::Command { cmd }) => {
            Ok(Box::new(CommandCookieProvider::new(cmd.clone())))
        }
        #[cfg(feature = "conveyor")]
        AirflowAuth::Conveyor => Ok(Box::new(ConveyorAuthProvider::new())),
        #[cfg(not(feature = "conveyor"))]
        AirflowAuth::Conveyor => Err(crate::error::AirflowError::FeatureNotEnabled {
            service: "Conveyor",
            feature: "conveyor",
        }),
        #[cfg(feature = "mwaa")]
        AirflowAuth::Mwaa(mwaa_auth) => Ok(Box::new(MwaaAuthProvider::from(mwaa_auth))),
        #[cfg(not(feature = "mwaa"))]
        AirflowAuth::Mwaa(_) => Err(crate::error::AirflowError::FeatureNotEnabled {
            service: "MWAA",
            feature: "mwaa",
        }),
        #[cfg(feature = "astronomer")]
        AirflowAuth::Astronomer(astro_auth) => {
            Ok(Box::new(AstronomerAuthProvider::from(astro_auth)))
        }
        #[cfg(not(feature = "astronomer"))]
        AirflowAuth::Astronomer(_) => Err(crate::error::AirflowError::FeatureNotEnabled {
            service: "Astronomer",
            feature: "astronomer",
        }),
        #[cfg(feature = "composer")]
        AirflowAuth::Composer(composer_auth) => {
            Ok(Box::new(ComposerAuthProvider::new(composer_auth)?))
        }
        #[cfg(not(feature = "composer"))]
        AirflowAuth::Composer(_) => Err(crate::error::AirflowError::FeatureNotEnabled {
            service: "Google Cloud Composer",
            feature: "composer",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_auth_provider_basic() {
        let auth = AirflowAuth::Basic(BasicAuth {
            username: "user".to_string(),
            password: "pass".to_string(),
        });
        assert!(create_auth_provider(&auth).is_ok());
    }

    #[test]
    fn test_create_auth_provider_static_token() {
        let auth = AirflowAuth::Token(TokenSource::Static {
            token: "tok".to_string(),
        });
        assert!(create_auth_provider(&auth).is_ok());
    }

    #[test]
    fn test_create_auth_provider_command_token() {
        let auth = AirflowAuth::Token(TokenSource::Command {
            cmd: "echo hi".to_string(),
        });
        assert!(create_auth_provider(&auth).is_ok());
    }

    #[test]
    fn test_create_auth_provider_cookie() {
        let auth = AirflowAuth::Cookie(CookieAuth::Static {
            cookie: "session=abc123".to_string(),
        });
        assert!(create_auth_provider(&auth).is_ok());
    }

    #[test]
    fn test_create_auth_provider_cookie_command() {
        let auth = AirflowAuth::Cookie(CookieAuth::Command {
            cmd: "echo session=abc123".to_string(),
        });
        assert!(create_auth_provider(&auth).is_ok());
    }

    #[test]
    fn check_helper_command_rejects_a_command_that_fails_even_if_it_prints() {
        let auth = AirflowAuth::Token(TokenSource::Command {
            cmd: "echo tok && exit 3".to_string(),
        });
        let error = check_helper_command(&auth).unwrap_err().to_string();
        assert!(error.contains("exit code Some(3)"), "got: {error}");
    }

    #[test]
    fn check_helper_command_rejects_a_command_that_prints_nothing() {
        let auth = AirflowAuth::Cookie(CookieAuth::Command {
            cmd: "exit 0".to_string(),
        });
        let error = check_helper_command(&auth).unwrap_err().to_string();
        assert!(error.contains("printed nothing"), "got: {error}");
    }

    #[test]
    fn check_helper_command_accepts_a_working_command() {
        let auth = AirflowAuth::Cookie(CookieAuth::Command {
            cmd: "echo session=abc123".to_string(),
        });
        assert!(check_helper_command(&auth).is_ok());
    }

    #[test]
    fn check_helper_command_passes_auth_without_a_command() {
        let auth = AirflowAuth::Token(TokenSource::Static {
            token: String::new(),
        });
        assert!(check_helper_command(&auth).is_ok());
    }
}
