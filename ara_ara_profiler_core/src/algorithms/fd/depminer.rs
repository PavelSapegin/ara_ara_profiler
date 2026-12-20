//! Safe Rust **Dep-Miner** exact FD discovery engine.
//!
//! Ports Desbordante's `algos::Depminer` (`fd/depminer`):
//! 1. Compute agree sets from single-column stripped partitions (PLIs) via maximal
//!    equivalence-class representation and sparse tuple identifier sets (equivalent to
//!    `model::AgreeSetFactory` with its default `kUsingMapOfIDSets` configuration).
//! 2. Compute `CMAX` sets per RHS attribute: complements of maximal agree sets that do
//!    not contain the attribute.
//! 3. Perform level-wise Apriori-gen hitting-set search (`LhsForColumn`) to enumerate all
//!    minimal non-trivial left-hand sides (and `{} -> A` for constant columns).
//!
//! Note on upstream parity:
//! Desbordante's `Depminer::CheckJoin` calls `intersection.intersects(q)` (which returns
//! a `bool` without mutating `intersection`), so upstream accidentally checks only
//! `|p| == |q|` and `p_last < q_last` before pruning oversized candidates in `GenNextLevel`.
//! This port uses [`ColSet::shares_prefix_before`] for exact Apriori-gen joining, producing
//! the identical set of valid `(k + 1)`-candidates and identical minimal FDs without
//! generating dead oversized candidates.

use std::borrow::Cow;
use std::cmp::Ordering;

use crate::algorithms::fd::Fd;
use crate::error::{DesbordanteError, Result};
use crate::model::bitset::{ColSet, FxMap, FxSet};
use crate::model::pli::SINGLETON_VALUE_ID;
use crate::model::table::Relation;

/// Exact functional dependency discovery engine mirroring `algos::Depminer`.
pub struct DepMinerEngine;

impl DepMinerEngine {
    /// Discovers all minimal exact functional dependencies emitted by Desbordante's `Depminer`.
    ///
    /// Returns dependencies sorted deterministically by [`Fd::cmp`].
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if `relation` has zero columns.
    pub fn discover(relation: &Relation) -> Result<Vec<Fd>> {
        let n_cols = relation.num_columns();
        if n_cols == 0 {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty dataset: FD mining is meaningless.".to_string(),
            ));
        }

        // For 0 or 1 rows every column PLI satisfies `is_constant()`, so upstream emits `{} -> col`.
        if relation.num_rows() <= 1 {
            return Ok((0..n_cols)
                .map(|col| Fd::new(ColSet::empty(n_cols), col))
                .collect());
        }

        let agree_sets = generate_agree_sets(relation);
        let cmax_sets = generate_cmax_sets(n_cols, &agree_sets);

        let mut fds = Vec::new();
        for (col, cmax) in cmax_sets.iter().enumerate() {
            lhs_for_column(relation, n_cols, col, cmax, &mut fds);
        }

        fds.sort();
        Ok(fds)
    }
}

/// Computes the exact set of agree sets (always including the empty set) from column PLIs.
fn generate_agree_sets(relation: &Relation) -> FxSet<ColSet> {
    let n_cols = relation.num_columns();
    let num_rows = relation.num_rows();

    let mut agree_sets: FxSet<ColSet> = FxSet::default();
    agree_sets.insert(ColSet::empty(n_cols));

    let non_unique_cols: Vec<usize> = (0..n_cols)
        .filter(|&col| !relation.column_pli(col).all_values_unique())
        .collect();
    if non_unique_cols.is_empty() {
        return agree_sets;
    }

    let probing: Vec<Cow<'_, [u32]>> = (0..n_cols)
        .map(|col| {
            let pli = relation.column_pli(col);
            match pli.cached_probing_table() {
                Some(slice) => Cow::Borrowed(slice),
                None => Cow::Owned(pli.build_probing_table()),
            }
        })
        .collect();

    let maximal = build_max_representation(relation, num_rows);
    if maximal.is_empty() {
        return agree_sets;
    }

    // Deduplicate identical rows by their exact non-singleton identifier set signature.
    // Two rows sharing the same signature agree on every column in that signature (and
    // on no other column), and have identical agree sets against every third row.
    let mut row_group = vec![usize::MAX; num_rows];
    let mut id_set_to_group: FxMap<Vec<(usize, u32)>, usize> = FxMap::default();
    let mut group_id_sets: Vec<Vec<(usize, u32)>> = Vec::new();
    let mut group_counts: Vec<usize> = Vec::new();
    let mut cluster_groups: Vec<usize> = Vec::new();
    let mut buf = ColSet::empty(n_cols);

    for cluster in &maximal {
        cluster_groups.clear();
        for &row in cluster {
            let r = row as usize;
            let gid = if row_group[r] != usize::MAX {
                row_group[r]
            } else {
                let mut id_set = Vec::with_capacity(non_unique_cols.len());
                for &col in &non_unique_cols {
                    let cid = probing[col][r];
                    if cid != SINGLETON_VALUE_ID {
                        id_set.push((col, cid));
                    }
                }
                let assigned = if let Some(&existing) = id_set_to_group.get(&id_set) {
                    group_counts[existing] += 1;
                    if group_counts[existing] == 2 {
                        fill_cols_from_id_set(&id_set, &mut buf);
                        if !agree_sets.contains(&buf) {
                            agree_sets.insert(buf.clone());
                        }
                    }
                    existing
                } else {
                    let new_id = group_id_sets.len();
                    id_set_to_group.insert(id_set.clone(), new_id);
                    group_id_sets.push(id_set);
                    group_counts.push(1);
                    new_id
                };
                row_group[r] = assigned;
                assigned
            };
            cluster_groups.push(gid);
        }

        cluster_groups.sort_unstable();
        cluster_groups.dedup();

        for (i, &ga) in cluster_groups.iter().enumerate() {
            let id_a = &group_id_sets[ga];
            for &gb in &cluster_groups[i + 1..] {
                intersect_id_sets_into(id_a, &group_id_sets[gb], &mut buf);
                if !agree_sets.contains(&buf) {
                    agree_sets.insert(buf.clone());
                }
            }
        }
    }

    agree_sets
}

/// Computes the maximal equivalence-class representation across all column PLIs.
fn build_max_representation(relation: &Relation, num_rows: usize) -> Vec<Vec<u32>> {
    // If any column is constant (with num_rows >= 2), the full row set dominates all clusters.
    if (0..relation.num_columns()).any(|col| relation.column_pli(col).is_constant()) {
        return vec![(0..num_rows as u32).collect()];
    }

    let mut all_clusters: Vec<Vec<u32>> = Vec::new();
    for col in 0..relation.num_columns() {
        for cluster in relation.column_pli(col).iter_clusters() {
            let mut copy = cluster.to_vec();
            if !copy.windows(2).all(|w| w[0] < w[1]) {
                copy.sort_unstable();
                copy.dedup();
            }
            if copy.len() >= 2 {
                all_clusters.push(copy);
            }
        }
    }

    if all_clusters.is_empty() {
        return Vec::new();
    }

    all_clusters.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    all_clusters.dedup();

    let mut row_to_cids: Vec<Vec<usize>> = vec![Vec::new(); num_rows];
    let mut maximal: Vec<Vec<u32>> = Vec::new();
    let mut candidates: Vec<usize> = Vec::new();
    let mut filtered: Vec<usize> = Vec::new();

    for cluster in all_clusters {
        if let Some(best_r) = cluster
            .iter()
            .copied()
            .min_by_key(|&r| row_to_cids[r as usize].len())
        {
            let best_list = &row_to_cids[best_r as usize];
            if !best_list.is_empty() {
                candidates.clear();
                candidates.extend_from_slice(best_list);
                for &row in &cluster {
                    if row == best_r {
                        continue;
                    }
                    sorted_intersect_into(&candidates, &row_to_cids[row as usize], &mut filtered);
                    std::mem::swap(&mut candidates, &mut filtered);
                    if candidates.is_empty() {
                        break;
                    }
                }
                if !candidates.is_empty() {
                    continue;
                }
            }
        }

        let cid = maximal.len();
        for &row in &cluster {
            row_to_cids[row as usize].push(cid);
        }
        maximal.push(cluster);
    }

    maximal
}

fn fill_cols_from_id_set(id_set: &[(usize, u32)], out: &mut ColSet) {
    out.clear();
    for &(col, _) in id_set {
        out.insert(col);
    }
}

fn intersect_id_sets_into(a: &[(usize, u32)], b: &[(usize, u32)], out: &mut ColSet) {
    out.clear();
    let mut i = 0;
    let mut j = 0;
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                if a[i].1 == b[j].1 {
                    out.insert(a[i].0);
                }
                i += 1;
                j += 1;
            }
        }
    }
}

fn sorted_intersect_into(a: &[usize], b: &[usize], out: &mut Vec<usize>) {
    out.clear();
    let mut i = 0;
    let mut j = 0;
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
}

/// For each attribute, computes the complements of maximal agree sets not containing it.
fn generate_cmax_sets(n_cols: usize, agree_sets: &FxSet<ColSet>) -> Vec<Vec<ColSet>> {
    // Sorting by descending cardinality guarantees no later agree set can be a strict superset
    // of an already-accepted maximal agree set.
    let mut sorted_ag: Vec<ColSet> = agree_sets.iter().cloned().collect();
    sorted_ag.sort_unstable_by(|a, b| b.count().cmp(&a.count()).then_with(|| a.cmp(b)));

    let full = ColSet::full(n_cols);
    let mut cmax_sets = Vec::with_capacity(n_cols);

    for col in 0..n_cols {
        let mut max_ag: Vec<&ColSet> = Vec::new();
        for ag in &sorted_ag {
            if ag.contains(col) {
                continue;
            }
            if max_ag.iter().any(|existing| ag.is_subset_of(existing)) {
                continue;
            }
            max_ag.push(ag);
        }

        // Order complements by ascending cardinality so hitting-set checks short-circuit fastest.
        let mut cmax: Vec<ColSet> = max_ag.into_iter().map(|s| full.difference(s)).collect();
        cmax.sort_unstable();
        cmax_sets.push(cmax);
    }

    cmax_sets
}

/// Enumerates all minimal non-trivial left-hand sides determining `col`.
fn lhs_for_column(
    relation: &Relation,
    n_cols: usize,
    col: usize,
    cmax: &[ColSet],
    fds: &mut Vec<Fd>,
) {
    if relation.column_pli(col).is_constant() {
        fds.push(Fd::new(ColSet::empty(n_cols), col));
        return;
    }

    let mut level = gen_first_level(n_cols, cmax);
    while !level.is_empty() {
        let mut survivors = Vec::with_capacity(level.len());
        for lhs in level {
            if cmax.iter().all(|comb| lhs.intersects(comb)) {
                if !lhs.contains(col) {
                    fds.push(Fd::new(lhs, col));
                }
            } else {
                survivors.push(lhs);
            }
        }
        level = gen_next_level(&survivors);
    }
}

fn gen_first_level(n_cols: usize, cmax: &[ColSet]) -> Vec<ColSet> {
    let mut present = ColSet::empty(n_cols);
    for comb in cmax {
        present.union_with(comb);
    }
    present
        .iter()
        .map(|col| ColSet::singleton(n_cols, col))
        .collect()
}

/// Apriori-gen level expansion over a lexicographically sorted slice of equal-size sets.
fn gen_next_level(prev_level: &[ColSet]) -> Vec<ColSet> {
    if prev_level.len() < 2 {
        return Vec::new();
    }

    let k = prev_level[0].count();
    let shared_prefix_len = k.saturating_sub(1);
    let prev_set: FxSet<&ColSet> = prev_level.iter().collect();
    let mut result = Vec::new();

    for (i, p) in prev_level.iter().enumerate() {
        for q in &prev_level[i + 1..] {
            if !p.shares_prefix_before(q) {
                break;
            }
            let mut candidate = p.union(q);
            // Removing p_last gives q and removing q_last gives p (both already in prev_set),
            // so only subsets formed by dropping one of the shared prefix bits need checking.
            let mut valid = true;
            for col in p.iter().take(shared_prefix_len) {
                candidate.remove(col);
                if !prev_set.contains(&candidate) {
                    valid = false;
                    break;
                }
                candidate.insert(col);
            }
            if valid {
                result.push(candidate);
            }
        }
    }

    result
}
