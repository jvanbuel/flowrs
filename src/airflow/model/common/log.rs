use serde::{Deserialize, Serialize};

/// Common Log model used by the application
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Log {
    pub content: String,
}
