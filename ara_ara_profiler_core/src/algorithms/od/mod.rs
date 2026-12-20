//! Order Dependency (OD) discovery algorithms.
//!
//! Currently provides a 100% Safe Rust port of Desbordante's **ORDER**
//! algorithm (`od/order`), which discovers minimal list-based order
//! dependencies over typed relational columns.
//!
//! ## Directionality Convention
//!
//! Matches Desbordante's upstream `CheckForSwap(sp(lhs), sp(rhs))` semantics
//! exactly: an [`OrderDependency`] `{ lhs, rhs }` is reported as valid when
//! every equivalence class of `sp(rhs)` refines the equivalence classes of
//! `sp(lhs)` in matching order without swaps — equivalently, sorting rows by
//! `rhs` also leaves them sorted by `lhs`. Constant columns therefore appear
//! on the left-hand side (`[const] ~> [other]`).

pub mod order;
pub mod sorted_partitions;

use std::fmt;

pub use order::{OrderConfig, OrderEngine};
pub use sorted_partitions::{SortedPartition, ValidityType};

/// Minimal list-based order dependency `lhs ~> rhs` represented by ordered column indices.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OrderDependency {
    /// Left-hand side attribute list (coarser ordered partition in upstream `ORDER`).
    pub lhs: Vec<usize>,
    /// Right-hand side attribute list (finer ordered partition in upstream `ORDER`).
    pub rhs: Vec<usize>,
}

impl OrderDependency {
    /// Constructs a new [`OrderDependency`].
    pub fn new(lhs: Vec<usize>, rhs: Vec<usize>) -> Self {
        Self { lhs, rhs }
    }
}

impl fmt::Display for OrderDependency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_attr_list(f, &self.lhs)?;
        f.write_str(" ~> ")?;
        write_attr_list(f, &self.rhs)
    }
}

fn write_attr_list(f: &mut fmt::Formatter<'_>, attrs: &[usize]) -> fmt::Result {
    f.write_str("[")?;
    for (i, attr) in attrs.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{attr}")?;
    }
    f.write_str("]")
}
