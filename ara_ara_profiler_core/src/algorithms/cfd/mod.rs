//! Conditional Functional Dependency (CFD) discovery algorithms.

pub mod cfd_miner;

use std::fmt;

pub use cfd_miner::{CfdMinerConfig, CfdMinerEngine};

/// Conditional Functional Dependency `(LHS, pattern) -> (rhs, pattern)`.
///
/// Mirrors Desbordante's `algos::cfd::RawCFD`. A pattern entry of `Some(value)`
/// constrains that attribute to the constant string `value`; `None` represents
/// the wildcard `_`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cfd {
    /// Left-hand side column indices, sorted ascending.
    pub lhs_columns: Vec<usize>,
    /// Left-hand side pattern values parallel to `lhs_columns`.
    pub lhs_patterns: Vec<Option<String>>,
    /// Right-hand side column index.
    pub rhs_column: usize,
    /// Right-hand side pattern value.
    pub rhs_pattern: Option<String>,
    /// Number of tuples matching the CFD pattern.
    pub support: usize,
    /// Rule confidence in `[0.0, 1.0]` (`1.0` for exact CFDs from `CFDMiner`).
    pub confidence: f64,
}

impl Cfd {
    /// Constructs a new conditional functional dependency.
    pub fn new(
        lhs_columns: Vec<usize>,
        lhs_patterns: Vec<Option<String>>,
        rhs_column: usize,
        rhs_pattern: Option<String>,
        support: usize,
        confidence: f64,
    ) -> Self {
        Self {
            lhs_columns,
            lhs_patterns,
            rhs_column,
            rhs_pattern,
            support,
            confidence,
        }
    }
}

fn fmt_pattern_item(f: &mut fmt::Formatter<'_>, col: usize, pattern: Option<&str>) -> fmt::Result {
    write!(f, "({col}, {})", pattern.unwrap_or("_"))
}

impl fmt::Display for Cfd {
    /// Formats using Desbordante's exact `RawCFD::ToString` representation:
    /// `{(col, val),...} -> (rhs_col, rhs_val)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("{")?;
        for (i, (&col, pat)) in self
            .lhs_columns
            .iter()
            .zip(self.lhs_patterns.iter())
            .enumerate()
        {
            if i > 0 {
                f.write_str(",")?;
            }
            fmt_pattern_item(f, col, pat.as_deref())?;
        }
        f.write_str("} -> ")?;
        fmt_pattern_item(f, self.rhs_column, self.rhs_pattern.as_deref())
    }
}
