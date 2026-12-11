//! The error type RPC handlers return.

use bosun_proto::codes;

#[derive(Debug, Clone)]
pub struct RpcErr {
    pub code: i32,
    pub message: String,
}

impl RpcErr {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
    pub fn not_found(what: &str) -> Self {
        Self::new(codes::NOT_FOUND, format!("{what} not found"))
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(codes::INVALID_PARAMS, message)
    }
    pub fn refused(message: impl Into<String>) -> Self {
        Self::new(codes::REFUSED, message)
    }
    pub fn internal(message: impl std::fmt::Display) -> Self {
        Self::new(codes::INTERNAL, message.to_string())
    }
}

impl std::fmt::Display for RpcErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for RpcErr {}

impl From<rusqlite::Error> for RpcErr {
    fn from(e: rusqlite::Error) -> Self {
        match e {
            rusqlite::Error::QueryReturnedNoRows => Self::not_found("row"),
            e => Self::internal(e),
        }
    }
}

impl From<anyhow::Error> for RpcErr {
    fn from(e: anyhow::Error) -> Self {
        match e.downcast::<RpcErr>() {
            Ok(e) => e,
            Err(e) => Self::internal(format!("{e:#}")),
        }
    }
}

impl From<serde_json::Error> for RpcErr {
    fn from(e: serde_json::Error) -> Self {
        Self::invalid(e.to_string())
    }
}

impl From<std::io::Error> for RpcErr {
    fn from(e: std::io::Error) -> Self {
        Self::internal(e)
    }
}

pub type RpcResult<T> = Result<T, RpcErr>;
