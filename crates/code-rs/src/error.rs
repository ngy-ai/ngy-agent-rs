use std::fmt;

/// An HTTP-shaped refusal from the coding-mode API: the status code the Python
/// route raised and the sentence it put in `detail`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeError {
    pub status: u16,
    pub detail: String,
}

impl CodeError {
    pub fn new(status: u16, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
        }
    }

    pub fn bad_request(detail: impl Into<String>) -> Self {
        Self::new(400, detail)
    }

    pub fn forbidden() -> Self {
        Self::new(403, "Path is outside the workspace.")
    }

    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::new(404, detail)
    }

    pub fn conflict(detail: impl Into<String>) -> Self {
        Self::new(409, detail)
    }

    pub fn too_large(detail: impl Into<String>) -> Self {
        Self::new(413, detail)
    }

    pub fn unsupported_media_type(detail: impl Into<String>) -> Self {
        Self::new(415, detail)
    }

    pub fn internal(detail: impl Into<String>) -> Self {
        Self::new(500, detail)
    }
}

impl fmt::Display for CodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.detail)
    }
}

impl std::error::Error for CodeError {}
