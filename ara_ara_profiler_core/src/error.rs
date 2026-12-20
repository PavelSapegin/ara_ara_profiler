//! Error types for `ara_ara_profiler_core`.
//!
//! Designed as a single owned error enum with clear messages so future
//! Python bindings (`PyO3`) can convert cleanly into `PyValueError` / `PyIOError`.

use std::fmt;

/// Unified error type returned by I/O, modeling, and mining engines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesbordanteError {
    /// File system or CSV parsing failure.
    Io(String),
    /// Invalid dataset (e.g. empty file or zero columns).
    EmptyDataset(String),
    /// Invalid algorithm configuration parameter.
    InvalidConfig(String),
}

impl fmt::Display for DesbordanteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::EmptyDataset(msg) => write!(f, "{msg}"),
            Self::InvalidConfig(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for DesbordanteError {}

impl From<DesbordanteError> for String {
    fn from(err: DesbordanteError) -> Self {
        err.to_string()
    }
}

/// Convenience result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, DesbordanteError>;
