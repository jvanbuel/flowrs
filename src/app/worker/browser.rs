use anyhow::{Context as _, Result};
use tokio::sync::mpsc::UnboundedSender;

use super::{Context, RequestResult};
use crate::airflow::model::common::OpenItem;
use crate::app::state::{App, Outcome};

/// Open an item (DAG, DAG run, task instance, etc.) in the browser.
///
/// Any failure (an unbuildable URL, or the browser refusing to launch) is
/// surfaced to the user via the active panel's error popup instead of being
/// silently logged.
///
/// Launching a browser can block, so both functions run on a blocking thread.
pub fn handle_open_item(context: &Context, item: &OpenItem) {
    let opened = context.client.build_open_url(item);
    if let Err(e) = opened.and_then(|url| open(&url)) {
        context.report(Outcome::Failed(vec![describe(&e)]));
    }
}

/// Open the web UI of the environment `name`.
pub fn handle_open_environment(
    results: &UnboundedSender<RequestResult>,
    name: String,
    endpoint: &str,
) {
    if let Err(e) = open(endpoint) {
        let _ = results.send((name, Outcome::EnvironmentNotOpened(describe(&e))));
    }
}

/// The error quotes the endpoint, which may carry credentials.
fn describe(error: &anyhow::Error) -> String {
    App::redact_url_credentials(&error.to_string())
}

fn open(url: &str) -> Result<()> {
    webbrowser::open(url).with_context(|| format!("failed to open browser for {url}"))
}
