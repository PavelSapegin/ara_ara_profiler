//! Safe Rust **FDEP** bottom-up exact FD discovery engine.
//!
//! Mirrors Desbordante's `algos::FDep` negative-cover / positive-cover
//! specialization algorithm while fixing two latent C++ defects:
//! 1. Uses exact interned `u32` value IDs instead of `std::hash<std::string>`
//!    (eliminating false FDs on hash collisions).
//! 2. Uses dynamic [`ColSet`] instead of `(2 << num_attrs) - 1` (eliminating
//!    shift overflow UB on schemas with `>= 63` columns).

use crate::algorithms::fd::Fd;
use crate::error::{DesbordanteError, Result};
use crate::io::csv::CsvData;
use crate::model::bitset::{ColSet, FxMap};

/// Prefix trie storing minimal/maximal FD left-hand sides per RHS column.
#[derive(Debug)]
struct FdCoverTree {
    n_cols: usize,
    /// Per-RHS active LHS cover sets (kept minimal for positive cover, maximal for negative).
    sets: Vec<Vec<ColSet>>,
}

impl FdCoverTree {
    fn new(n_cols: usize) -> Self {
        Self {
            n_cols,
            sets: (0..n_cols).map(|_| Vec::new()).collect(),
        }
    }

    /// Inserts a maximal violating LHS for `rhs`, pruning subsets already dominated.
    fn add_negative(&mut self, lhs: ColSet, rhs: usize) {
        let list = &mut self.sets[rhs];
        if list.iter().any(|existing| lhs.is_subset_of(existing)) {
            return;
        }
        list.retain(|existing| !existing.is_subset_of(&lhs));
        list.push(lhs);
    }

    /// Initializes the positive cover with the empty-LHS dependency `{} -> A` for every `A`.
    fn init_most_general(&mut self) {
        for list in &mut self.sets {
            list.clear();
            list.push(ColSet::empty(self.n_cols));
        }
    }

    /// Specializes positive cover for `rhs` against maximal violating set `neg_lhs`.
    fn specialize(&mut self, neg_lhs: &ColSet, rhs: usize) {
        let list = &mut self.sets[rhs];
        let mut invalidated = Vec::new();
        let mut i = 0;
        while i < list.len() {
            if list[i].is_subset_of(neg_lhs) {
                invalidated.push(list.swap_remove(i));
            } else {
                i += 1;
            }
        }
        if invalidated.is_empty() {
            return;
        }
        for spec_base in invalidated {
            for attr in 0..self.n_cols {
                if attr == rhs || neg_lhs.contains(attr) {
                    continue;
                }
                let mut cand = spec_base.clone();
                cand.insert(attr);
                if !list.iter().any(|existing| existing.is_subset_of(&cand)) {
                    list.push(cand);
                }
            }
        }
    }

    fn into_fds(self, max_lhs: usize) -> Vec<Fd> {
        let mut out = Vec::new();
        for (rhs, list) in self.sets.into_iter().enumerate() {
            for lhs in list {
                if lhs.count() <= max_lhs {
                    out.push(Fd::new(lhs, rhs));
                }
            }
        }
        out.sort();
        out
    }
}

/// Bottom-up exact FD discovery engine mirroring `algos::FDep`.
pub struct FdepEngine;

impl FdepEngine {
    /// Discovers all minimal exact FDs holding on `data` using negative/positive covers.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if `data` has zero columns.
    pub fn discover(data: &CsvData, max_lhs: usize) -> Result<Vec<Fd>> {
        let n_cols = data.headers.len();
        if n_cols == 0 {
            return Err(DesbordanteError::EmptyDataset(
                "Unable to work on an empty dataset.".to_string(),
            ));
        }
        let n_rows = data.rows.len();

        // Exact collision-free interning of row cells (fixes C++ std::hash bug).
        let mut intern: FxMap<&str, u32> = FxMap::default();
        let mut next_id = 0u32;
        let mut tuples: Vec<u32> = Vec::with_capacity(n_rows * n_cols);
        for row in &data.rows {
            for cell in row {
                let id = *intern.entry(cell.as_str()).or_insert_with(|| {
                    let v = next_id;
                    next_id += 1;
                    v
                });
                tuples.push(id);
            }
        }

        // Build negative cover from all violating tuple pairs.
        let mut neg = FdCoverTree::new(n_cols);
        let mut equal_mask = ColSet::empty(n_cols);
        let mut diff_cols = Vec::with_capacity(n_cols);

        for i in 0..n_rows {
            let base_i = i * n_cols;
            let row_i = &tuples[base_i..base_i + n_cols];
            for j in (i + 1)..n_rows {
                let base_j = j * n_cols;
                let row_j = &tuples[base_j..base_j + n_cols];
                equal_mask.clear();
                diff_cols.clear();
                for c in 0..n_cols {
                    if row_i[c] == row_j[c] {
                        equal_mask.insert(c);
                    } else {
                        diff_cols.push(c);
                    }
                }
                for &rhs in &diff_cols {
                    neg.add_negative(equal_mask.clone(), rhs);
                }
            }
        }

        // Invert negative cover into minimal positive cover.
        let mut pos = FdCoverTree::new(n_cols);
        pos.init_most_general();
        for (rhs, neg_list) in neg.sets.iter().enumerate() {
            for neg_lhs in neg_list {
                pos.specialize(neg_lhs, rhs);
            }
        }

        Ok(pos.into_fds(max_lhs))
    }
}
