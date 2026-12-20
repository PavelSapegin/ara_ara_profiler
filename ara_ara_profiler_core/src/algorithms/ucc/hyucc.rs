//! Safe Rust port of Desbordante's **HyUCC** minimal UCC discovery engine.
//!
//! Implements the classic hybrid **Sample -> Induce -> Validate** loop:
//! 1. Sort columns descending by cluster count (matching `hy::Preprocess`).
//! 2. Build compact SoA inverted records (`SINGLETON_VALUE_ID = 0`).
//! 3. Sample duplicate pairs via sliding windows and efficiency priority queue.
//! 4. Specialize candidate [`UccTree`] with discovered non-UCC agree sets.
//! 5. Validate surviving candidates against the smallest pivot PLI and extend
//!    invalid sets level by level until convergence.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::algorithms::ucc::tree::UccTree;
use crate::algorithms::ucc::Ucc;
use crate::error::{DesbordanteError, Result};
use crate::model::bitset::{ColSet, FxSet};
use crate::model::pli::{PositionListIndex, SINGLETON_VALUE_ID};
use crate::model::table::Relation;

const EFFICIENCY_THRESHOLD: f64 = 0.01;

#[derive(Debug, Clone)]
struct Efficiency {
    attr: usize,
    window: usize,
    violations: usize,
    comparisons: usize,
}

impl Efficiency {
    fn score(&self) -> f64 {
        if self.comparisons == 0 {
            0.0
        } else {
            (self.violations as f64) / (self.comparisons as f64)
        }
    }
}

impl PartialEq for Efficiency {
    fn eq(&self, other: &Self) -> bool {
        self.score().total_cmp(&other.score()) == Ordering::Equal && self.attr == other.attr
    }
}

impl Eq for Efficiency {}

impl PartialOrd for Efficiency {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Efficiency {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score()
            .total_cmp(&other.score())
            .then_with(|| other.attr.cmp(&self.attr))
    }
}

/// Hybrid Unique Column Combination discovery engine mirroring `algos::HyUCC`.
pub struct HyUccEngine;

impl HyUccEngine {
    /// Discovers all minimal Unique Column Combinations holding on `relation`.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if `relation` has zero columns.
    pub fn discover(relation: &Relation) -> Result<Vec<Ucc>> {
        let n_cols = relation.num_columns();
        if n_cols == 0 {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty dataset: UCC mining is meaningless.".to_string(),
            ));
        }
        let n_rows = relation.num_rows();
        if n_rows <= 1 {
            return Ok((0..n_cols)
                .map(|c| Ucc::new(ColSet::singleton(n_cols, c)))
                .collect());
        }

        // 1. Sort columns descending by cluster count (matching hy::Preprocess)
        let mut order: Vec<usize> = (0..n_cols).collect();
        order.sort_by(|&a, &b| {
            relation
                .column_pli(b)
                .num_clusters()
                .cmp(&relation.column_pli(a).num_clusters())
        });

        // Build row-major inverted cluster table: rows[r * n_cols + c] = cluster_id (0 = singleton)
        let mut rows = vec![SINGLETON_VALUE_ID; n_rows * n_cols];
        let mut plis_clusters: Vec<Vec<Vec<u32>>> = Vec::with_capacity(n_cols);
        for (sorted_c, &orig_c) in order.iter().enumerate() {
            let pli = relation.column_pli(orig_c);
            let pt = pli.cached_probing_table().expect("col PT cached");
            for r in 0..n_rows {
                rows[r * n_cols + sorted_c] = pt[r];
            }
            plis_clusters.push(pli.clusters());
        }

        // Sort clusters using neighboring columns when n_cols >= 3 (matching Sampler::SortClusters)
        if n_cols >= 3 {
            for (attr, clusters) in plis_clusters.iter_mut().enumerate().take(n_cols) {
                let left = if attr == 0 { n_cols - 1 } else { attr - 1 };
                let right = if attr == n_cols - 1 { 0 } else { attr + 1 };
                for cluster in clusters {
                    cluster.sort_unstable_by(|&o1, &o2| {
                        let a1 = rows[o1 as usize * n_cols + left];
                        let a2 = rows[o2 as usize * n_cols + left];
                        a2.cmp(&a1).then_with(|| {
                            let b1 = rows[o1 as usize * n_cols + right];
                            let b2 = rows[o2 as usize * n_cols + right];
                            b2.cmp(&b1)
                        })
                    });
                }
            }
        }

        let mut tree = UccTree::new(n_cols);
        let mut seen_agree: FxSet<ColSet> = FxSet::default();
        let mut eff_queue: BinaryHeap<Efficiency> = BinaryHeap::new();
        let mut eff_threshold = EFFICIENCY_THRESHOLD;
        let mut initialized = false;
        let mut suggestions: Vec<(u32, u32)> = Vec::new();
        let mut current_level_num = 1usize;

        loop {
            // --- Sample ---
            let mut new_non_uccs: Vec<ColSet> = Vec::new();
            for (r1, r2) in suggestions.drain(..) {
                let agree = match_rows(&rows, n_cols, r1 as usize, r2 as usize);
                if seen_agree.insert(agree.clone()) {
                    new_non_uccs.push(agree);
                }
            }

            if !initialized {
                initialized = true;
                for (attr, clusters) in plis_clusters.iter().enumerate() {
                    let mut eff = Efficiency {
                        attr,
                        window: 0,
                        violations: 0,
                        comparisons: 0,
                    };
                    run_window(
                        &mut eff,
                        clusters,
                        &rows,
                        n_cols,
                        &mut seen_agree,
                        &mut new_non_uccs,
                    );
                    if eff.score() > 0.0 {
                        eff_queue.push(eff);
                    }
                }
                if let Some(top) = eff_queue.peek() {
                    eff_threshold = EFFICIENCY_THRESHOLD.min(top.score() / 2.0);
                }
            } else if let Some(top) = eff_queue.peek() {
                eff_threshold = (eff_threshold / 2.0).min(top.score() * 0.9);
            }

            while let Some(top) = eff_queue.peek() {
                if top.score() < eff_threshold {
                    break;
                }
                let mut best = eff_queue.pop().expect("non-empty");
                let attr = best.attr;
                run_window(
                    &mut best,
                    &plis_clusters[attr],
                    &rows,
                    n_cols,
                    &mut seen_agree,
                    &mut new_non_uccs,
                );
                if best.score() > 0.0 {
                    eff_queue.push(best);
                }
            }

            // --- Induce (from largest non-UCC down) ---
            new_non_uccs.sort_by_key(|c| std::cmp::Reverse(c.count()));
            for non_ucc in &new_non_uccs {
                specialize_tree(&mut tree, non_ucc);
            }

            // --- Validate & Extend ---
            let mut prev_invalid = 0usize;
            let mut need_resample = false;
            loop {
                let candidates = tree.get_level(current_level_num);
                if candidates.is_empty() {
                    break;
                }
                let mut invalid = Vec::new();
                let mut num_validated = 0usize;
                for (cand, is_ucc_cand) in &candidates {
                    if !*is_ucc_cand {
                        continue;
                    }
                    num_validated += 1;
                    let pivot_attr = cand.first_one().expect("non-empty candidate");
                    let is_unique = if current_level_num == 1 {
                        plis_clusters[pivot_attr].is_empty()
                    } else {
                        let mut rest = cand.clone();
                        rest.remove(pivot_attr);
                        let rest_idx = rest.indices();
                        check_unique_on_pivot(
                            &plis_clusters[pivot_attr],
                            &rows,
                            n_cols,
                            &rest_idx,
                            &mut suggestions,
                        )
                    };
                    if !is_unique {
                        tree.remove(cand);
                        invalid.push(cand.clone());
                    }
                }

                let num_invalid = invalid.len();
                let num_valid = num_validated - num_invalid;

                for inv in &invalid {
                    for attr in 0..n_cols {
                        if inv.contains(attr) {
                            continue;
                        }
                        let mut ext = inv.clone();
                        ext.insert(attr);
                        if !tree.has_ucc_or_generalization(&ext) {
                            tree.add_ucc(&ext);
                        }
                    }
                }

                current_level_num += 1;
                if (num_invalid as f64) > EFFICIENCY_THRESHOLD * (num_valid as f64)
                    && prev_invalid < num_invalid
                {
                    need_resample = true;
                    break;
                }
                prev_invalid = num_invalid;
            }

            if !need_resample {
                break;
            }
        }

        // Map internal sorted attribute IDs back to original column order.
        let mut results: Vec<Ucc> = tree
            .fill_uccs()
            .into_iter()
            .map(|ucc| {
                let mut orig = ColSet::empty(n_cols);
                for bit in ucc.iter() {
                    orig.insert(order[bit]);
                }
                Ucc::new(orig)
            })
            .collect();
        results.sort();
        Ok(results)
    }
}

/// Helper to check whether a [`ColSet`] is actually unique on `relation` (used in tests/verifiers).
pub fn verify_ucc(relation: &Relation, ucc: &ColSet) -> bool {
    let cols = ucc.indices();
    if cols.is_empty() {
        return relation.num_rows() <= 1;
    }
    let mut pli: PositionListIndex = relation.column_pli(cols[0]).clone();
    for &c in &cols[1..] {
        if pli.all_values_unique() {
            return true;
        }
        pli = pli.intersect(relation.column_pli(c));
    }
    pli.all_values_unique()
}

fn match_rows(rows: &[u32], n_cols: usize, r1: usize, r2: usize) -> ColSet {
    let mut equal = ColSet::empty(n_cols);
    let base1 = r1 * n_cols;
    let base2 = r2 * n_cols;
    for c in 0..n_cols {
        let v1 = rows[base1 + c];
        let v2 = rows[base2 + c];
        if v1 != SINGLETON_VALUE_ID && v1 == v2 {
            equal.insert(c);
        }
    }
    equal
}

fn run_window(
    eff: &mut Efficiency,
    clusters: &[Vec<u32>],
    rows: &[u32],
    n_cols: usize,
    seen: &mut FxSet<ColSet>,
    out: &mut Vec<ColSet>,
) {
    eff.window += 1;
    let before = seen.len();
    let mut comps = 0usize;
    let w = eff.window;
    for cluster in clusters {
        if w >= cluster.len() {
            continue;
        }
        for i in 0..(cluster.len() - w) {
            let agree = match_rows(rows, n_cols, cluster[i] as usize, cluster[i + w] as usize);
            if !agree.is_empty() && seen.insert(agree.clone()) {
                out.push(agree);
            }
            comps += 1;
        }
    }
    eff.violations = seen.len() - before;
    eff.comparisons = comps;
}

fn specialize_tree(tree: &mut UccTree, non_ucc: &ColSet) {
    let n_attrs = tree.num_attrs();
    let invalid = tree.get_ucc_and_generalizations(non_ucc);
    for mut inv in invalid {
        tree.remove(&inv);
        for attr in (0..n_attrs).rev() {
            if !non_ucc.contains(attr) {
                inv.insert(attr);
                if !tree.has_ucc_or_generalization(&inv) {
                    tree.add_ucc(&inv);
                }
                inv.remove(attr);
            }
        }
    }
}

fn check_unique_on_pivot(
    pivot_clusters: &[Vec<u32>],
    rows: &[u32],
    n_cols: usize,
    rest_cols: &[usize],
    suggestions: &mut Vec<(u32, u32)>,
) -> bool {
    const EMPTY: u32 = u32::MAX;
    const FX_SEED: u64 = 0x517c_c1b7_2722_0a95;

    let max_cluster = pivot_clusters.iter().map(Vec::len).max().unwrap_or(0);
    if max_cluster <= 1 {
        return true;
    }
    let init_cap = (max_cluster * 2).next_power_of_two().max(16);
    let mut table: Vec<u32> = Vec::with_capacity(init_cap);

    for cluster in pivot_clusters {
        let cap = (cluster.len() * 2).next_power_of_two().max(16);
        let mask = cap - 1;
        table.clear();
        table.resize(cap, EMPTY);

        'records: for &rec in cluster {
            let base = rec as usize * n_cols;
            let mut h = 0u64;
            for &c in rest_cols {
                let v = rows[base + c];
                if v == SINGLETON_VALUE_ID {
                    continue 'records;
                }
                h = (h.rotate_left(5) ^ u64::from(v)).wrapping_mul(FX_SEED);
            }

            let mut slot = (h as usize) & mask;
            loop {
                let existing = table[slot];
                if existing == EMPTY {
                    table[slot] = rec;
                    break;
                }
                let e_base = existing as usize * n_cols;
                let mut same = true;
                for &c in rest_cols {
                    if rows[e_base + c] != rows[base + c] {
                        same = false;
                        break;
                    }
                }
                if same {
                    suggestions.push((rec, existing));
                    return false;
                }
                slot = (slot + 1) & mask;
            }
        }
    }
    true
}
