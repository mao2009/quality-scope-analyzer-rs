//! Contract load/parse errors. Every variant is a hard error.

use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ContractError {
    #[error("failed to read contract {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("contract {path} is not valid UTF-8")]
    InvalidEncoding { path: PathBuf },
    #[error("contract TOML is invalid: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("unsupported contract schema_version {found}; this build supports {supported}")]
    UnsupportedSchema { found: u32, supported: u32 },
    #[error("invalid contract: {0}")]
    Invalid(String),
}
