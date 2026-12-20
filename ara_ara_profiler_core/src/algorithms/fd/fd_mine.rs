//! Exact FD-Mine algorithm port matching Desbordante's `FdMine`.

use std::collections::{BTreeSet, VecDeque};

use crate::algorithms::fd::Fd;
use crate::error::{DesbordanteError, Result};
use crate::model::bitset::{ColSet, FxMap, FxSet};
use crate::model::pli::{PositionListIndex, ProbeArena};
use crate::model::table::Relation;

/// Exact functional dependency discovery engine mirroring `algos::FdMine`.
pub struct FdMineEngine;

impl FdMineEngine {
    /// Discovers all exact functional dependencies emitted by Desbordante's `FdMine`.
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

        let relation_indices = ColSet::full(n_cols);
        let mut arena = ProbeArena::new(relation.num_rows());
        let mut candidate_set: BTreeSet<ColSet> = BTreeSet::new();
        let mut eq_set: FxMap<ColSet, FxSet<ColSet>> = FxMap::default();
        let mut fd_set: FxMap<ColSet, ColSet> = FxMap::default();
        let mut final_fd_set: FxMap<ColSet, ColSet> = FxMap::default();
        let mut key_set: BTreeSet<ColSet> = BTreeSet::new();
        let mut closure: FxMap<ColSet, ColSet> = FxMap::default();
        let mut plis: FxMap<ColSet, PositionListIndex> = FxMap::default();

        for c in 0..n_cols {
            let s = ColSet::singleton(n_cols, c);
            closure.insert(s.clone(), ColSet::empty(n_cols));
            candidate_set.insert(s);
        }

        while !candidate_set.is_empty() {
            let current: Vec<ColSet> = candidate_set.iter().cloned().collect();
            for xi in &current {
                compute_non_trivial_closure(
                    relation,
                    &relation_indices,
                    xi,
                    &mut closure,
                    &mut plis,
                    &mut arena,
                );
                let cl = closure[xi].clone();
                fd_set.insert(xi.clone(), cl.clone());
                if xi.union(&cl) == relation_indices {
                    key_set.insert(xi.clone());
                }
            }
            obtain_eq_set(&candidate_set, &fd_set, &closure, &mut eq_set);
            prune_candidates(&mut candidate_set, &eq_set, &key_set);
            generate_next_level_candidates(
                relation,
                &relation_indices,
                &mut candidate_set,
                &fd_set,
                &closure,
                &mut key_set,
                &mut plis,
                &mut arena,
            );
        }

        reconstruct(&fd_set, &eq_set, &mut final_fd_set);
        let mut results = Vec::new();
        for (lhs, rhs) in &final_fd_set {
            for j in rhs.iter() {
                if !lhs.contains(j) {
                    results.push(Fd::new(lhs.clone(), j));
                }
            }
        }
        results.sort();
        Ok(results)
    }
}

fn compute_non_trivial_closure(
    relation: &Relation,
    relation_indices: &ColSet,
    xi: &ColSet,
    closure: &mut FxMap<ColSet, ColSet>,
    plis: &mut FxMap<ColSet, PositionListIndex>,
    arena: &mut ProbeArena,
) {
    let n_cols = relation_indices.len();
    let cur_cl = closure
        .entry(xi.clone())
        .or_insert_with(|| ColSet::empty(n_cols))
        .clone();
    let mut remaining = relation_indices.difference(xi);
    remaining.subtract_with(&cur_cl);

    for col in remaining.iter() {
        let mut xy = xi.clone();
        xy.insert(col);
        let y_pli = relation.column_pli(col);
        if xi.count() == 1 {
            let x_pli = relation.column_pli(xi.first_one().expect("singleton"));
            let xy_pli = arena.intersect(x_pli, y_pli);
            let same = x_pli.num_clusters() == xy_pli.num_clusters();
            plis.insert(xy, xy_pli);
            if same {
                closure.get_mut(xi).expect("closure").insert(col);
            }
            continue;
        }
        if !plis.contains_key(&xy) {
            let xy_pli = arena.intersect(&plis[xi], y_pli);
            plis.insert(xy.clone(), xy_pli);
        }
        if plis[xi].num_clusters() == plis[&xy].num_clusters() {
            closure.get_mut(xi).expect("closure").insert(col);
        }
    }
}

fn obtain_eq_set(
    candidate_set: &BTreeSet<ColSet>,
    fd_set: &FxMap<ColSet, ColSet>,
    closure: &FxMap<ColSet, ColSet>,
    eq_set: &mut FxMap<ColSet, FxSet<ColSet>>,
) {
    for cand in candidate_set {
        let cand_cl = &closure[cand];
        for (lhs, lhs_cl) in fd_set {
            if lhs == cand {
                continue;
            }
            let common = cand.intersect(lhs);
            if cand.difference(&common).is_subset_of(lhs_cl)
                && lhs.difference(&common).is_subset_of(cand_cl)
            {
                eq_set.entry(lhs.clone()).or_default().insert(cand.clone());
                eq_set.entry(cand.clone()).or_default().insert(lhs.clone());
            }
        }
    }
}

fn prune_candidates(
    candidate_set: &mut BTreeSet<ColSet>,
    eq_set: &FxMap<ColSet, FxSet<ColSet>>,
    key_set: &BTreeSet<ColSet>,
) {
    let items: Vec<ColSet> = candidate_set.iter().cloned().collect();
    for xi in items {
        let has_eq = eq_set
            .get(&xi)
            .is_some_and(|s| s.iter().any(|xj| candidate_set.contains(xj)));
        if has_eq || key_set.contains(&xi) {
            candidate_set.remove(&xi);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn generate_next_level_candidates(
    relation: &Relation,
    relation_indices: &ColSet,
    candidate_set: &mut BTreeSet<ColSet>,
    fd_set: &FxMap<ColSet, ColSet>,
    closure: &FxMap<ColSet, ColSet>,
    key_set: &mut BTreeSet<ColSet>,
    plis: &mut FxMap<ColSet, PositionListIndex>,
    arena: &mut ProbeArena,
) {
    let candidates: Vec<ColSet> = candidate_set.iter().cloned().collect();
    for i in 0..candidates.len() {
        let ci = &candidates[i];
        for cj in &candidates[i + 1..] {
            if !ci.shares_prefix_before(cj) {
                break;
            }
            let cij = ci.union(cj);
            if !cj.is_subset_of(&fd_set[ci]) && !ci.is_subset_of(&fd_set[cj]) {
                let new_pli = if ci.count() == 1 {
                    let pi = relation.column_pli(ci.first_one().expect("singleton"));
                    let pj = relation.column_pli(cj.first_one().expect("singleton"));
                    arena.intersect(pi, pj)
                } else {
                    arena.intersect(&plis[ci], &plis[cj])
                };
                plis.insert(cij.clone(), new_pli);
                let cl_ij = closure[ci].union(&closure[cj]);
                if cij.union(&cl_ij) == *relation_indices {
                    key_set.insert(cij);
                } else {
                    candidate_set.insert(cij);
                }
            }
        }
        candidate_set.remove(ci);
    }
}

fn reconstruct(
    fd_set: &FxMap<ColSet, ColSet>,
    eq_set: &FxMap<ColSet, FxSet<ColSet>>,
    final_fd_set: &mut FxMap<ColSet, ColSet>,
) {
    for (lhs, rhs) in fd_set {
        let mut observed: FxSet<ColSet> = FxSet::default();
        let mut queue: VecDeque<ColSet> = VecDeque::new();
        observed.insert(lhs.clone());
        let mut rhs_copy = rhs.clone();
        queue.push_back(lhs.clone());

        for (eq, eqs) in eq_set {
            if eq.is_subset_of(&rhs_copy) {
                for eq_rhs in eqs {
                    rhs_copy.union_with(eq_rhs);
                }
            }
        }
        let mut rhs_may_change = true;
        while let Some(current_lhs) = queue.pop_front() {
            let rhs_count = rhs_copy.count();
            for (eq, eqs) in eq_set {
                if rhs_may_change && eq.is_subset_of(&rhs_copy) {
                    for eq_rhs in eqs {
                        rhs_copy.union_with(eq_rhs);
                    }
                }
                if eq.is_subset_of(&current_lhs) {
                    let tmp = current_lhs.difference(eq);
                    for new_eq in eqs {
                        let gen = tmp.union(new_eq);
                        if observed.insert(gen.clone()) {
                            queue.push_back(gen);
                        }
                    }
                }
            }
            if rhs_count == rhs_copy.count() {
                rhs_may_change = false;
            }
        }
        for obs_lhs in observed {
            final_fd_set
                .entry(obs_lhs)
                .and_modify(|existing| existing.union_with(&rhs_copy))
                .or_insert_with(|| rhs_copy.clone());
        }
    }
}
