use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};

use crate::airflow::client::FlowrsClient;
use crate::airflow::model::common::OpenItem;
use crate::app::state::{App, Outcome};

/// Open an item (DAG, DAG run, task instance, etc.) in the browser.
///
/// Any failure (an unbuildable URL, or the browser refusing to launch) is
/// surfaced to the user via the active panel's error popup instead of being
/// silently logged.
pub fn handle_open_item(
    app: &Arc<Mutex<App>>,
    client: &Arc<FlowrsClient>,
    item: &OpenItem,
    env_name: &str,
) {
    if let Err(e) = client.build_open_url(item).and_then(|url| open(&url)) {
        super::report(app, env_name, Outcome::Failed(vec![e.to_string()]));
    }
}

/// Open an environment's web UI. This needs no client, so it also works for
/// an environment that is not the active one, or whose client was not built.
pub fn handle_open_environment(app: &Arc<Mutex<App>>, name: &str, endpoint: &str) {
    if let Err(e) = open(endpoint) {
        // The error quotes the endpoint, which may carry credentials.
        let error = App::redact_url_credentials(&e.to_string());
        super::report(app, name, Outcome::EnvironmentNotOpened(error));
    }
}

fn open(url: &str) -> Result<()> {
    webbrowser::open(url).with_context(|| format!("failed to open browser for {url}"))
}
