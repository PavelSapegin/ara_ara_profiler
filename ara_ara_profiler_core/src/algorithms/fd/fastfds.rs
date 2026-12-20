//! Safe Rust **FastFDs** exact FD discovery engine.
//!
//! Mirrors Desbordante's `algos::FastFDs` difference-set / depth-first minimal
//! hitting-set search (`FindCovers`) while keeping 100% safe, deterministic Rust:
//! - Uses [`ColSet`] so wide schemas (`> 64` columns) work without bit-shift overflow.
//! - Uses collision-free PLI probing tables to derive exact difference sets.
//! - Handles 0/1 rows, constant columns, and duplicate rows cleanly.
//! - Sorts discovered FDs deterministically.

use std::borrow::Cow;
use std::cmp::Ordering;

use crate::algorithms::fd::Fd;
use crate::error::{DesbordanteError, Result};
use crate::model::bitset::{ColSet, FxSet};
use crate::model::pli::SINGLETON_VALUE_ID;
use crate::model::table::Relation;

/// Exact functional dependency discovery engine mirroring `algos::FastFDs`.
pub struct FastFdsEngine;

impl FastFdsEngine {
    /// Discovers all minimal exact functional dependencies holding on `relation`.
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

        let mut fds = Vec::new();
        let mut non_const_cols = Vec::with_capacity(n_cols);
        let mut non_const_mask = ColSet::empty(n_cols);

        for col in 0..n_cols {
            if relation.column_pli(col).is_constant() {
                fds.push(Fd::new(ColSet::empty(n_cols), col));
            } else {
                non_const_cols.push(col);
                non_const_mask.insert(col);
            }
        }

        // Handles 0/1 rows and all-constant relations without scanning tuple pairs.
        if non_const_cols.is_empty() {
            fds.sort();
            return Ok(fds);
        }

        let diff_sets = gen_diff_sets(relation, &non_const_cols, &non_const_mask);
        let mut path = ColSet::empty(n_cols);

        for &col in &non_const_cols {
            let diff_sets_mod = get_diff_sets_mod(&diff_sets, col);
            if diff_sets_mod.is_empty() || (diff_sets_mod.len() == 1 && diff_sets_mod[0].is_empty())
            {
                continue;
            }

            let diff_refs: Vec<&ColSet> = diff_sets_mod.iter().collect();
            let init_ordering = order_columns(
                non_const_cols.iter().copied().filter(|&c| c != col),
                &diff_refs,
                n_cols,
            );
            path.clear();
            find_covers(
                col,
                &diff_sets_mod,
                &diff_refs,
                &mut path,
                &init_ordering,
                &mut fds,
            );
        }

        fds.sort();
        Ok(fds)
    }
}

/// Generates sorted unique difference sets over non-constant columns from PLIs.
///
/// Mirrors Desbordante's `AgreeSetFactory` + complementation, with two exact
/// optimizations:
/// - Constant columns are excluded (they agree on every pair and never appear
///   in minimal LHS sets), avoiding O(n^2) blowup from constant clusters.
/// - `non_const_mask` is always included (matching Desbordante's unconditional
///   empty agree set), capturing pairs that disagree on all non-constant columns.
fn gen_diff_sets(
    relation: &Relation,
    non_const_cols: &[usize],
    non_const_mask: &ColSet,
) -> Vec<ColSet> {
    let n_cols = relation.num_columns();
    let num_rows = relation.num_rows();

    let probing_tables: Vec<Cow<'_, [u32]>> = non_const_cols
        .iter()
        .map(|&col| {
            let pli = relation.column_pli(col);
            match pli.cached_probing_table() {
                Some(slice) => Cow::Borrowed(slice),
                None => Cow::Owned(pli.build_probing_table()),
            }
        })
        .collect();

    let max_clusters = gen_maximal_clusters(relation, non_const_cols, num_rows);

    let mut diff_set_map: FxSet<ColSet> = FxSet::default();
    diff_set_map.insert(non_const_mask.clone());

    let mut diff = ColSet::empty(n_cols);
    for cluster in &max_clusters {
        for (i, &r1_u32) in cluster.iter().enumerate() {
            let r1 = r1_u32 as usize;
            for &r2_u32 in &cluster[i + 1..] {
                let r2 = r2_u32 as usize;
                diff.clear();
                for (&col, table) in non_const_cols.iter().zip(&probing_tables) {
                    let v1 = table[r1];
                    if v1 == SINGLETON_VALUE_ID || v1 != table[r2] {
                        diff.insert(col);
                    }
                }
                // Duplicate rows (empty diff) never constrain any non-constant column.
                if !diff.is_empty() && !diff_set_map.contains(&diff) {
                    diff_set_map.insert(diff.clone());
                }
            }
        }
    }

    let mut diff_sets: Vec<ColSet> = diff_set_map.into_iter().collect();
    diff_sets.sort_unstable();
    diff_sets
}

/// Computes inclusion-maximal non-singleton equivalence classes across the
/// non-constant columns' PLIs, eliminating redundant subset clusters.
fn gen_maximal_clusters(
    relation: &Relation,
    non_const_cols: &[usize],
    num_rows: usize,
) -> Vec<Vec<u32>> {
    let mut all_clusters: Vec<Vec<u32>> = Vec::new();
    for &col in non_const_cols {
        for cluster in relation.column_pli(col).iter_clusters() {
            if cluster.len() > 1 {
                all_clusters.push(cluster.to_vec());
            }
        }
    }

    // Processing largest-first ensures every strict superset and identical
    // duplicate is already indexed before any subset is checked.
    all_clusters.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));

    let mut index: Vec<Vec<usize>> = vec![Vec::new(); num_rows];
    let mut max_clusters: Vec<Vec<u32>> = Vec::new();
    let mut scratch: Vec<usize> = Vec::new();
    let mut next: Vec<usize> = Vec::new();

    for cluster in all_clusters {
        if is_subset_of_any(&cluster, &index, &mut scratch, &mut next) {
            continue;
        }
        let mc_id = max_clusters.len();
        for &row in &cluster {
            index[row as usize].push(mc_id);
        }
        max_clusters.push(cluster);
    }

    max_clusters
}

/// Returns `true` if `cand` is a subset of at least one indexed maximal cluster.
fn is_subset_of_any(
    cand: &[u32],
    index: &[Vec<usize>],
    scratch: &mut Vec<usize>,
    next: &mut Vec<usize>,
) -> bool {
    let Some(&seed_row) = cand.iter().min_by_key(|&&r| index[r as usize].len()) else {
        return true;
    };

    let seed = &index[seed_row as usize];
    if seed.is_empty() {
        return false;
    }

    scratch.clear();
    scratch.extend_from_slice(seed);

    for &row in cand {
        if row == seed_row {
            continue;
        }
        let posting = &index[row as usize];
        next.clear();
        intersect_sorted(scratch, posting, next);
        if next.is_empty() {
            return false;
        }
        std::mem::swap(scratch, next);
    }

    true
}

/// Intersects two strictly ascending slices into `out`.
fn intersect_sorted(a: &[usize], b: &[usize], out: &mut Vec<usize>) {
    let (mut i, mut j) = (0, 0);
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

/// Computes inclusion-minimal difference sets modulo `col`.
///
/// Requires `diff_sets` to be sorted so every proper subset precedes its supersets
/// (`ColSet::cmp` orders by cardinality first, then lexicographically).
fn get_diff_sets_mod(diff_sets: &[ColSet], col: usize) -> Vec<ColSet> {
    let mut diff_sets_mod: Vec<ColSet> = Vec::new();
    for ds in diff_sets {
        if !ds.contains(col) {
            continue;
        }
        if diff_sets_mod.iter().any(|m| m.is_subset_of(ds)) {
            continue;
        }
        let mut reduced = ds.clone();
        reduced.remove(col);
        diff_sets_mod.push(reduced);
    }
    diff_sets_mod
}

/// Orders `candidates` that appear in `diff_sets` by descending coverage count,
/// tie-breaking by ascending column index (matching upstream `OrderingComp`,
/// where `Column::operator>` is defined as `index_ < rhs.index_`).
fn order_columns(
    candidates: impl IntoIterator<Item = usize>,
    diff_sets: &[&ColSet],
    n_cols: usize,
) -> Vec<usize> {
    let mut counts = vec![0usize; n_cols];
    for ds in diff_sets {
        for col in ds.iter() {
            counts[col] += 1;
        }
    }

    let mut ordered: Vec<(usize, usize)> = candidates
        .into_iter()
        .filter(|&col| counts[col] > 0)
        .map(|col| (counts[col], col))
        .collect();
    ordered.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    ordered.into_iter().map(|(_, col)| col).collect()
}

/// Depth-first minimal cover search matching upstream `FastFDs::FindCovers`.
fn find_covers(
    attribute: usize,
    diff_sets_mod: &[ColSet],
    cur_diff_sets: &[&ColSet],
    path: &mut ColSet,
    ordering: &[usize],
    out: &mut Vec<Fd>,
) {
    if cur_diff_sets.is_empty() {
        if is_cover_minimal(path, diff_sets_mod) {
            out.push(Fd::new(path.clone(), attribute));
        }
        return;
    }

    if ordering.is_empty() {
        return;
    }

    let n_cols = path.len();
    for (pos, &col) in ordering.iter().enumerate() {
        let next_diff_sets: Vec<&ColSet> = cur_diff_sets
            .iter()
            .copied()
            .filter(|ds| !ds.contains(col))
            .collect();

        path.insert(col);
        if next_diff_sets.is_empty() {
            if is_cover_minimal(path, diff_sets_mod) {
                out.push(Fd::new(path.clone(), attribute));
            }
        } else if pos + 1 < ordering.len() {
            let next_ordering =
                order_columns(ordering[pos + 1..].iter().copied(), &next_diff_sets, n_cols);
            find_covers(
                attribute,
                diff_sets_mod,
                &next_diff_sets,
                path,
                &next_ordering,
                out,
            );
        }
        path.remove(col);
    }
}

/// Returns `true` if removing any single column from `cover` leaves at least one
/// set in `diff_sets_mod` uncovered (matching upstream `FastFDs::CoverMinimal`).
fn is_cover_minimal(cover: &mut ColSet, diff_sets_mod: &[ColSet]) -> bool {
    let cols = cover.indices();
    for col in cols {
        cover.remove(col);
        let still_covers = diff_sets_mod.iter().all(|ds| ds.intersects(cover));
        cover.insert(col);
        if still_covers {
            return false;
        }
    }
    true
}
