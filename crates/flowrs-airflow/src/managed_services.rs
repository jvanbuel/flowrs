#[cfg(feature = "astronomer")]
pub mod astronomer;
#[cfg(feature = "composer")]
pub mod composer;
#[cfg(feature = "conveyor")]
pub mod conveyor;
pub mod expand;
#[cfg(feature = "mwaa")]
pub mod mwaa;

#[cfg(any(feature = "mwaa", feature = "astronomer"))]
use crate::config::AirflowVersion;

/// The API version of an Airflow release such as `2.10.3`.
#[cfg(any(feature = "mwaa", feature = "astronomer"))]
fn api_version(release: &str) -> anyhow::Result<AirflowVersion> {
    if release.starts_with("2.") {
        Ok(AirflowVersion::V2)
    } else if release.starts_with("3.") {
        Ok(AirflowVersion::V3)
    } else {
        anyhow::bail!("unsupported Airflow version '{release}'")
    }
}

/// `url` with `https://` in front, unless it already has a scheme.
#[cfg(any(feature = "mwaa", feature = "astronomer"))]
fn with_scheme(url: &str) -> String {
    if url.starts_with("http://") || url.starts_with("https://") {
        url.to_string()
    } else {
        format!("https://{url}")
    }
}

#[cfg(all(test, any(feature = "mwaa", feature = "astronomer")))]
mod tests {
    use super::*;

    #[test]
    fn a_release_maps_to_its_api_version() {
        assert_eq!(api_version("2.10.3").unwrap(), AirflowVersion::V2);
        assert_eq!(api_version("3.0.1").unwrap(), AirflowVersion::V3);
        assert_eq!(
            api_version("1.10.15").unwrap_err().to_string(),
            "unsupported Airflow version '1.10.15'"
        );
    }

    #[test]
    fn https_is_added_only_without_a_scheme() {
        assert_eq!(with_scheme("example.com/a"), "https://example.com/a");
        assert_eq!(with_scheme("https://example.com"), "https://example.com");
        assert_eq!(with_scheme("http://example.com"), "http://example.com");
    }
}
