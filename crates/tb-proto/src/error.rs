use serde::{Deserialize, Serialize};

/// Stable error envelope returned on MCP tools, HTTP, and the iroh RPC.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
    pub request_id: String,
}

impl ErrorBody {
    pub fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        request_id: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            request_id: request_id.into(),
        }
    }
}

impl std::fmt::Display for ErrorBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {} ({})", self.code, self.message, self.request_id)
    }
}

impl std::error::Error for ErrorBody {}

/// Suggested `code` values. Wire format stays a string so new codes do not break peers.
#[allow(non_snake_case)]
pub mod ErrorCode {
    pub const UNAUTHORIZED: &str = "unauthorized";
    pub const FORBIDDEN: &str = "forbidden";
    pub const NOT_FOUND: &str = "not_found";
    pub const INVALID: &str = "invalid";
    pub const KILLED: &str = "killed";
    pub const EXPIRED: &str = "expired";
    pub const UNAVAILABLE: &str = "unavailable";
    pub const INTERNAL: &str = "internal";
    pub const PIN_MISMATCH: &str = "pin_mismatch";
    pub const RUNTIME: &str = "runtime";
    pub const STUB: &str = "stub";
    pub const RESOURCE: &str = "resource";
}
