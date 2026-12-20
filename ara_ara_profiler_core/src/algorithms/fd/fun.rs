//! Exact **FUN** functional dependency discovery engine.
//!
//! Mirrors Desbordante's `algos::FUN` level-wise free-set lattice algorithm:
//! computes closures and quasi-closures across levels `L_{k-1}` / `L_k`, emits
//! minimal non-trivial FDs from `closure \ quasiclosure`, and prunes non-free
//! candidates (`PurePrune`). Uses [`ProbeArena`] with per-level PLI caching
//! and `FxMap` index lookups instead of linear scans and repeated full-column
//! intersections.

use crate::algorithms::fd::Fd;
use crate::error::{DesbordanteError, Result};
use crate::model::bitset::{ColSet, FxMap, FxSet};
use crate::model::pli::{PositionListIndex, ProbeArena};
use crate::model::table::Relation;

/// Configuration options for [`FunEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunConfig {
    /// Maximum allowed LHS arity (`usize::MAX` for unlimited).
    pub max_lhs: usize,
}

impl FunConfig {
    /// Default configuration discovering all minimal exact FDs without arity cap.
    pub fn exact() -> Self {
        Self {
            max_lhs: usize::MAX,
        }
    }
}

impl Default for FunConfig {
    fn default() -> Self {
        Self::exact()
    }
}

/// Lattice node matching Desbordante's `FunQuadruple`, plus optional cached PLI.
struct FunEntry {
    candidate: ColSet,
    count: usize,
    quasiclosure: ColSet,
    closure: ColSet,
    /// Cached PLI for non-key entries with arity `>= 2`; singletons borrow from `Relation`.
    pli: Option<PositionListIndex>,
}

impl FunEntry {
    fn new(candidate: ColSet, count: usize, n_cols: usize, pli: Option<PositionListIndex>) -> Self {
        Self {
            candidate,
            count,
            quasiclosure: ColSet::empty(n_cols),
            closure: ColSet::empty(n_cols),
            pli,
        }
    }
}

/// Exact functional dependency discovery engine mirroring `algos::FUN`.
pub struct FunEngine;

impl FunEngine {
    /// Discovers all minimal non-trivial exact functional dependencies.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if `relation` has zero columns.
    pub fn discover(relation: &Relation) -> Result<Vec<Fd>> {
        Self::discover_with_config(relation, &FunConfig::default())
    }

    /// Discovers minimal non-trivial exact functional dependencies up to `config.max_lhs`.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if `relation` has zero columns.
    pub fn discover_with_config(relation: &Relation, config: &FunConfig) -> Result<Vec<Fd>> {
        let n_cols = relation.num_columns();
        if n_cols == 0 {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty dataset: FD mining is meaningless.".to_string(),
            ));
        }

        let num_rows = relation.num_rows();
        if num_rows == 0 {
            // Mirrors upstream FUN: empty_vertical.count_ == 0 == num_rows marks it a key
            // and PurePrune eliminates every singleton column (0 == 0), yielding no FDs.
            return Ok(Vec::new());
        }

        let mut arena = ProbeArena::new(num_rows);
        let r = ColSet::full(n_cols);
        let mut r_prime = ColSet::empty(n_cols);
        let mut fds: Vec<Vec<ColSet>> = (0..n_cols).map(|_| Vec::new()).collect();

        let empty = ColSet::empty(n_cols);
        let mut l_k_minus_1 = vec![FunEntry::new(empty.clone(), 0, n_cols, None)];
        let mut l_k_minus_1_index = build_index(&l_k_minus_1);

        let mut l_k = Vec::with_capacity(n_cols);
        for (col, col_fds) in fds.iter_mut().enumerate().take(n_cols) {
            let count = relation.column_pli(col).num_clusters();
            let cand = ColSet::singleton(n_cols, col);
            if count != num_rows {
                r_prime.insert(col);
            }
            if count == 1 {
                col_fds.push(empty.clone());
            }
            l_k.push(FunEntry::new(cand, count, n_cols, None));
        }
        let mut l_k_index = build_index(&l_k);
        let mut level_arity: usize = 0;

        while !l_k.is_empty() {
            compute_closure(&mut l_k_minus_1, &l_k_index, &l_k, &r_prime, num_rows);
            if level_arity >= config.max_lhs {
                display_fd(&l_k_minus_1, &mut fds);
                l_k_minus_1.clear();
                break;
            }
            compute_quasi_closure(&l_k_minus_1_index, &l_k_minus_1, &mut l_k, &r, num_rows);
            display_fd(&l_k_minus_1, &mut fds);
            pure_prune(&l_k_minus_1_index, &l_k_minus_1, &mut l_k);

            l_k_minus_1 = l_k;
            l_k_minus_1_index = build_index(&l_k_minus_1);
            level_arity += 1;
            l_k = generate_candidates(relation, &l_k_minus_1, &r_prime, num_rows, &mut arena);
            for entry in &mut l_k_minus_1 {
                entry.pli = None;
            }
            l_k_index = build_index(&l_k);
        }

        if !l_k_minus_1.is_empty() {
            display_fd(&l_k_minus_1, &mut fds);
        }

        let mut results = Vec::new();
        for (rhs, lhs_list) in fds.into_iter().enumerate() {
            for lhs in lhs_list {
                results.push(Fd::new(lhs, rhs));
            }
        }
        results.sort();
        Ok(results)
    }
}

fn build_index(level: &[FunEntry]) -> FxMap<ColSet, usize> {
    let mut index = FxMap::default();
    index.reserve(level.len());
    for (i, entry) in level.iter().enumerate() {
        index.insert(entry.candidate.clone(), i);
    }
    index
}

fn compute_closure(
    l_k_minus_1: &mut [FunEntry],
    l_k_index: &FxMap<ColSet, usize>,
    l_k: &[FunEntry],
    r_prime: &ColSet,
    num_rows: usize,
) {
    for entry in l_k_minus_1.iter_mut() {
        if entry.count == num_rows {
            continue;
        }
        entry.closure = entry.quasiclosure.clone();
        let remaining = r_prime.difference(&entry.quasiclosure);
        let mut union = entry.candidate.clone();
        for a in remaining.iter() {
            union.insert(a);
            if l_k_index
                .get(&union)
                .is_some_and(|&idx| l_k[idx].count == entry.count)
            {
                entry.closure.insert(a);
            }
            union.remove(a);
        }
    }
}

fn compute_quasi_closure(
    l_k_minus_1_index: &FxMap<ColSet, usize>,
    l_k_minus_1: &[FunEntry],
    l_k: &mut [FunEntry],
    r: &ColSet,
    num_rows: usize,
) {
    for entry in l_k.iter_mut() {
        if entry.count == num_rows {
            entry.closure = r.clone();
        }
        entry.quasiclosure = entry.candidate.clone();
        let mut sub = entry.candidate.clone();
        for col in entry.candidate.iter() {
            sub.remove(col);
            if let Some(&idx) = l_k_minus_1_index.get(&sub) {
                entry.quasiclosure.union_with(&l_k_minus_1[idx].closure);
            }
            sub.insert(col);
        }
    }
}

fn display_fd(l_k_minus_1: &[FunEntry], fds: &mut [Vec<ColSet>]) {
    for entry in l_k_minus_1 {
        let new_rhs = entry.closure.difference(&entry.quasiclosure);
        for rhs in new_rhs.iter() {
            let existing = &mut fds[rhs];
            if existing
                .iter()
                .any(|lhs| lhs.is_subset_of(&entry.candidate))
            {
                continue;
            }
            existing.push(entry.candidate.clone());
        }
    }
}

fn pure_prune(
    l_k_minus_1_index: &FxMap<ColSet, usize>,
    l_k_minus_1: &[FunEntry],
    l_k: &mut Vec<FunEntry>,
) {
    l_k.retain(|entry| {
        let mut sub = entry.candidate.clone();
        for col in entry.candidate.iter() {
            sub.remove(col);
            if l_k_minus_1_index
                .get(&sub)
                .is_some_and(|&idx| l_k_minus_1[idx].count == entry.count)
            {
                return false;
            }
            sub.insert(col);
        }
        true
    });
}

fn generate_candidates(
    relation: &Relation,
    l_k: &[FunEntry],
    r_prime: &ColSet,
    num_rows: usize,
    arena: &mut ProbeArena,
) -> Vec<FunEntry> {
    let n_cols = r_prime.len();
    let mut seen: FxSet<ColSet> = FxSet::default();
    let mut next: Vec<FunEntry> = Vec::new();

    for entry in l_k {
        if entry.count == num_rows {
            continue;
        }
        let base_pli = match &entry.pli {
            Some(pli) => pli,
            None => match entry.candidate.first_one() {
                Some(col) => relation.column_pli(col),
                None => continue,
            },
        };
        let remaining = r_prime.difference(&entry.candidate);
        for a in remaining.iter() {
            let mut cand = entry.candidate.clone();
            cand.insert(a);
            if !seen.insert(cand.clone()) {
                continue;
            }
            let joint_pli = arena.intersect(base_pli, relation.column_pli(a));
            let count = joint_pli.num_clusters();
            let pli = if count == num_rows {
                None
            } else {
                Some(joint_pli)
            };
            next.push(FunEntry::new(cand, count, n_cols, pli));
        }
    }

    next.sort_unstable_by(|a, b| a.candidate.cmp(&b.candidate));
    next
}
