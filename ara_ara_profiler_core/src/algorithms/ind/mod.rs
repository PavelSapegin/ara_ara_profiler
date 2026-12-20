//! Inclusion Dependency (IND) discovery algorithms.

pub mod mind;
pub mod spider;

use std::fmt;

pub use mind::{MindConfig, MindEngine, NaryInd};
pub use spider::{IndConfig, SpiderEngine};

/// Reference to a single column inside a multi-table dataset.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ColumnRef {
    /// Table index in the loaded [`crate::model::ColumnDomains`].
    pub table_id: usize,
    /// Column index within that table.
    pub column_id: usize,
}

impl ColumnRef {
    /// Constructs a new column reference.
    pub fn new(table_id: usize, column_id: usize) -> Self {
        Self {
            table_id,
            column_id,
        }
    }
}

impl fmt::Display for ColumnRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, [{}])", self.table_id, self.column_id)
    }
}

/// Unary inclusion dependency `lhs ⊆ rhs` with approximate error score.
#[derive(Debug, Clone, PartialEq)]
pub struct Ind {
    /// Dependent column (`LHS`).
    pub lhs: ColumnRef,
    /// Referenced column (`RHS`).
    pub rhs: ColumnRef,
    /// Violation fraction in `[0.0, 1.0]` (`0.0` = exact IND).
    pub error: f64,
}

impl Ind {
    /// Constructs a new [`Ind`].
    pub fn new(lhs: ColumnRef, rhs: ColumnRef, error: f64) -> Self {
        Self { lhs, rhs, error }
    }
}

impl fmt::Display for Ind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.error == 0.0 {
            write!(f, "{} -> {}", self.lhs, self.rhs)
        } else {
            write!(f, "{} -> {} (err={:.6})", self.lhs, self.rhs, self.error)
        }
    }
}
