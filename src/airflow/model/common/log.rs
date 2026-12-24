use serde::{Deserialize, Serialize};

/// The log of one try of a task instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Log {
    pub try_number: u32,
    pub content: String,
}
