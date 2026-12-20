//! Unique Column Combination (UCC) discovery algorithms.

pub mod hyucc;
pub mod tree;

use std::fmt;

use crate::model::bitset::ColSet;

pub use hyucc::{verify_ucc, HyUccEngine};

/// Minimal Unique Column Combination represented by column indices.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ucc {
    /// Column indices forming the unique combination.
    pub cols: ColSet,
}

impl Ucc {
    /// Constructs a new [`Ucc`].
    pub fn new(cols: ColSet) -> Self {
        Self { cols }
    }

    /// Returns the sorted column indices.
    pub fn indices(&self) -> Vec<usize> {
        self.cols.indices()
    }
}

impl fmt::Display for Ucc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.cols)
    }
}

/// Computes a deterministic hash over a sorted slice of [`Ucc`]s (for regression checks).
pub fn ucc_signature(uccs: &[Ucc]) -> u64 {
    let mut sorted: Vec<Vec<usize>> = uccs.iter().map(Ucc::indices).collect();
    sorted.sort();
    let mut hash = 14695981039346656037u64;
    for cols in sorted {
        for c in cols {
            hash ^= c as u64;
            hash = hash.wrapping_mul(1099511628211);
        }
        hash ^= 0xFFFF_FFFF;
        hash = hash.wrapping_mul(1099511628211);
    }
    hash
}
