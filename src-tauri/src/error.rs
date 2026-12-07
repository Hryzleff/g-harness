use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Action denied by security policy: {0}")]
    Denied(String),
    /// Persisted history no longer belongs to the pi session the process is
    /// bound to. Kept distinct from `Other` so the UI can tell a genuine
    /// history mismatch from a spawn or transport failure.
    #[error("Session history mismatch: {0}")]
    SessionDrift(String),
    #[error("{0}")]
    Other(String),
}

impl AppError {
    pub fn denied(message: impl Into<String>) -> Self {
        Self::Denied(message.into())
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}
