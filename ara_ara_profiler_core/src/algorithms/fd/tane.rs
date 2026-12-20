//! Exact and approximate TANE functional dependency discovery engine.

use crate::algorithms::fd::afd_metrics::{fd_error_with_arena, zero_ary_fd_error};
use crate::algorithms::fd::{Afd, AfdErrorMeasure, Fd};
use crate::error::{DesbordanteError, Result};
use crate::model::bitset::{ColSet, FxMap};
use crate::model::pli::{PositionListIndex, ProbeArena};
use crate::model::table::Relation;

/// Configuration mirroring Desbordante's `Tane` options.
#[derive(Debug, Clone)]
pub struct TaneConfig {
    /// Maximum allowed FD error in `[0.0, 1.0]`.
    pub max_error: f64,
    /// Maximum allowed UCC error in `[0.0, 1.0]`.
    pub max_ucc_error: f64,
    /// Error measure used for AFD evaluation.
    pub measure: AfdErrorMeasure,
    /// Maximum LHS arity (`usize::MAX` for unlimited).
    pub max_lhs: usize,
}

impl TaneConfig {
    /// Configuration for exact FD discovery.
    pub fn exact() -> Self {
        Self {
            max_error: 0.0,
            max_ucc_error: 0.0,
            measure: AfdErrorMeasure::G1,
            max_lhs: usize::MAX,
        }
    }

    /// Validates parameter bounds.
    pub fn validate(&self) -> Result<()> {
        if !(0.0..=1.0).contains(&self.max_error) {
            return Err(DesbordanteError::InvalidConfig(
                "ERROR: error should be between 0 and 1.".to_string(),
            ));
        }
        if !(0.0..=1.0).contains(&self.max_ucc_error) {
            return Err(DesbordanteError::InvalidConfig(
                "ERROR: ucc_error should be between 0 and 1.".to_string(),
            ));
        }
        Ok(())
    }
}

struct LatticeVertex {
    cols: ColSet,
    rhs_candidates: ColSet,
    parents: Vec<usize>,
    pli: Option<PositionListIndex>,
    is_key_candidate: bool,
    is_invalid: bool,
}

struct LatticeLevel {
    vertices: Vec<LatticeVertex>,
    lookup: FxMap<ColSet, usize>,
}

impl LatticeLevel {
    fn new() -> Self {
        Self {
            vertices: Vec::new(),
            lookup: FxMap::default(),
        }
    }

    fn insert(&mut self, v: LatticeVertex) {
        let idx = self.vertices.len();
        self.lookup.insert(v.cols.clone(), idx);
        self.vertices.push(v);
    }

    #[inline]
    fn get_idx(&self, cols: &ColSet) -> Option<usize> {
        self.lookup.get(cols).copied()
    }
}

/// Functional dependency discovery engine mirroring `algos::Tane`.
pub struct TaneEngine;

impl TaneEngine {
    /// Discovers all minimal exact FDs holding on `relation`.
    ///
    /// # Errors
    /// Returns an error if `relation` has zero columns or config is invalid.
    pub fn discover(relation: &Relation, config: &TaneConfig) -> Result<Vec<Fd>> {
        Ok(Self::discover_afd(relation, config)?
            .into_iter()
            .map(|a| a.as_fd())
            .collect())
    }

    /// Discovers all minimal exact/approximate FDs with error scores.
    ///
    /// # Errors
    /// Returns an error if `relation` has zero columns or config is invalid.
    pub fn discover_afd(relation: &Relation, config: &TaneConfig) -> Result<Vec<Afd>> {
        config.validate()?;
        let n_cols = relation.num_columns();
        if n_cols == 0 {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty dataset: AFD mining is meaningless.".to_string(),
            ));
        }

        let num_rows = relation.num_rows();
        let num_pairs = relation.num_tuple_pairs();
        let col_entropies: Vec<f64> = if config.measure == AfdErrorMeasure::Fi {
            (0..n_cols)
                .map(|c| relation.column_pli(c).entropy())
                .collect()
        } else {
            vec![0.0; n_cols]
        };

        let mut arena = ProbeArena::new(num_rows);
        let mut freq_keys = Vec::with_capacity(num_rows.min(1024));
        let mut results: Vec<Afd> = Vec::new();
        let mut register = |lhs: ColSet, rhs: usize, err: f64| {
            if lhs.count() <= config.max_lhs {
                results.push(Afd::new(lhs, rhs, err));
            }
        };

        let mut zeroary_rhs = ColSet::empty(n_cols);
        let mut level1 = LatticeLevel::new();
        let all_cols = ColSet::full(n_cols);

        for c in 0..n_cols {
            let col_pli = relation.column_pli(c);
            let mut rhs_cand = all_cols.clone();
            let err = zero_ary_fd_error(config.measure, col_pli, num_pairs);
            if err <= config.max_error {
                zeroary_rhs.insert(c);
                register(ColSet::empty(n_cols), c, err);
                rhs_cand.remove(c);
                if err == 0.0 {
                    rhs_cand.clear();
                }
            }
            level1.insert(LatticeVertex {
                cols: ColSet::singleton(n_cols, c),
                rhs_candidates: rhs_cand,
                parents: Vec::new(),
                pli: None,
                is_key_candidate: true,
                is_invalid: false,
            });
        }

        for v in &mut level1.vertices {
            v.rhs_candidates.subtract_with(&zeroary_rhs);
            let col_idx = v.cols.first_one().expect("level 1 vertex");
            let col_pli = relation.column_pli(col_idx);
            let ucc_err = (col_pli.nep() as f64) / (num_pairs as f64);
            if ucc_err <= config.max_ucc_error {
                v.is_key_candidate = false;
                if ucc_err == 0.0 && config.max_lhs != 0 {
                    let rhs_list: Vec<usize> = v.rhs_candidates.iter().collect();
                    for rhs_idx in rhs_list {
                        if rhs_idx != col_idx {
                            register(v.cols.clone(), rhs_idx, ucc_err);
                        }
                    }
                    v.rhs_candidates.intersect_with(&v.cols);
                    if config.max_error == 0.0 && config.max_ucc_error == 0.0 {
                        v.is_invalid = true;
                    }
                }
            }
        }

        let max_arity = if config.max_lhs == usize::MAX {
            usize::MAX
        } else {
            config.max_lhs.saturating_add(1)
        };

        let mut prev_level = level1;
        let mut arity = 2usize;
        while arity <= max_arity {
            let mut next_level = generate_next_level(&prev_level, arity - 1);
            if next_level.vertices.is_empty() {
                break;
            }
            compute_dependencies(
                relation,
                &prev_level,
                &mut next_level,
                config,
                num_rows,
                num_pairs,
                &col_entropies,
                &mut arena,
                &mut freq_keys,
                &mut register,
            );
            if arity == max_arity {
                break;
            }
            prune_level(&mut next_level, config, num_pairs, &mut register);
            prev_level = next_level;
            arity += 1;
        }
        Ok(results)
    }
}

fn generate_next_level(prev: &LatticeLevel, arity: usize) -> LatticeLevel {
    let mut order: Vec<usize> = (0..prev.vertices.len()).collect();
    order.sort_by(|&a, &b| prev.vertices[a].cols.cmp(&prev.vertices[b].cols));

    let mut next = LatticeLevel::new();
    for i in 0..order.len() {
        let idx1 = order[i];
        let v1 = &prev.vertices[idx1];
        if v1.rhs_candidates.is_empty() && !v1.is_key_candidate {
            continue;
        }
        for &idx2 in &order[i + 1..] {
            let v2 = &prev.vertices[idx2];
            if !v1.cols.shares_prefix_before(&v2.cols) {
                break;
            }
            if !v1.rhs_candidates.intersects(&v2.rhs_candidates) && !v2.is_key_candidate {
                continue;
            }
            let child_cols = v1.cols.union(&v2.cols);
            let mut rhs_cand = v1.rhs_candidates.intersect(&v2.rhs_candidates);
            let mut is_key = v1.is_key_candidate && v2.is_key_candidate;
            let mut is_invalid = v1.is_invalid || v2.is_invalid;
            let mut parents = Vec::with_capacity(arity + 1);
            let mut skip_cols = child_cols.clone();
            let mut valid = true;

            for _ in 0..(arity - 1) {
                let skip = skip_cols.first_one().expect("arity - 1 bits");
                skip_cols.remove(skip);
                let mut p_cols = child_cols.clone();
                p_cols.remove(skip);
                let Some(p_idx) = prev.get_idx(&p_cols) else {
                    valid = false;
                    break;
                };
                let pv = &prev.vertices[p_idx];
                rhs_cand.intersect_with(&pv.rhs_candidates);
                if rhs_cand.is_empty() {
                    valid = false;
                    break;
                }
                parents.push(p_idx);
                is_key = is_key && pv.is_key_candidate;
                is_invalid = is_invalid || pv.is_invalid;
                if !is_key && rhs_cand.is_empty() {
                    valid = false;
                    break;
                }
            }
            if valid && !rhs_cand.is_empty() {
                parents.push(idx1);
                parents.push(idx2);
                next.insert(LatticeVertex {
                    cols: child_cols,
                    rhs_candidates: rhs_cand,
                    parents,
                    pli: None,
                    is_key_candidate: is_key,
                    is_invalid,
                });
            }
        }
    }
    next
}

#[allow(clippy::too_many_arguments)]
fn compute_dependencies<F>(
    relation: &Relation,
    prev: &LatticeLevel,
    level: &mut LatticeLevel,
    config: &TaneConfig,
    num_rows: usize,
    num_pairs: u64,
    col_entropies: &[f64],
    arena: &mut ProbeArena,
    freq_keys: &mut Vec<u32>,
    register: &mut F,
) where
    F: FnMut(ColSet, usize, f64),
{
    for xa in &mut level.vertices {
        if xa.is_invalid {
            continue;
        }
        if xa.pli.is_none() {
            let p0 = vertex_pli(&prev.vertices[xa.parents[0]], relation);
            let p1 = vertex_pli(&prev.vertices[xa.parents[1]], relation);
            xa.pli = Some(arena.intersect(p0, p1));
        }
        let a_candidates = xa.rhs_candidates.clone();
        let xa_pli = xa.pli.as_ref().expect("joint PLI");
        for &p_idx in &xa.parents {
            let x_v = &prev.vertices[p_idx];
            let Some(a_idx) = xa.cols.single_diff(&x_v.cols) else {
                continue;
            };
            if !a_candidates.contains(a_idx) {
                continue;
            }
            let x_pli = vertex_pli(x_v, relation);
            let a_pli = relation.column_pli(a_idx);
            let err = fd_error_with_arena(
                config.measure,
                x_pli,
                a_pli,
                col_entropies[a_idx],
                xa_pli,
                num_rows,
                num_pairs,
                arena,
                freq_keys,
            );
            if err <= config.max_error {
                register(x_v.cols.clone(), a_idx, err);
                xa.rhs_candidates.remove(a_idx);
                if err == 0.0 {
                    xa.rhs_candidates.intersect_with(&x_v.cols);
                }
            }
        }
    }
}

fn prune_level<F>(level: &mut LatticeLevel, config: &TaneConfig, num_pairs: u64, register: &mut F)
where
    F: FnMut(ColSet, usize, f64),
{
    let mut key_indices = Vec::new();
    for i in 0..level.vertices.len() {
        if !level.vertices[i].is_key_candidate {
            continue;
        }
        let Some(pli) = level.vertices[i].pli.as_ref() else {
            continue;
        };
        let ucc_err = (pli.nep() as f64) / (num_pairs as f64);
        if ucc_err <= config.max_ucc_error {
            level.vertices[i].is_key_candidate = false;
            if ucc_err == 0.0 {
                let cols = level.vertices[i].cols.clone();
                let outer_rhs: Vec<usize> = level.vertices[i]
                    .rhs_candidates
                    .iter()
                    .filter(|&r| !cols.contains(r))
                    .collect();
                for rhs_idx in outer_rhs {
                    let mut all_have = true;
                    for c in cols.iter() {
                        let mut sibling = cols.clone();
                        sibling.remove(c);
                        sibling.insert(rhs_idx);
                        match level.get_idx(&sibling) {
                            Some(s) if level.vertices[s].rhs_candidates.contains(rhs_idx) => {}
                            _ => {
                                all_have = false;
                                break;
                            }
                        }
                    }
                    if all_have {
                        register(cols.clone(), rhs_idx, ucc_err);
                    }
                }
                key_indices.push(i);
            }
        }
    }
    if config.max_error == 0.0 && config.max_ucc_error == 0.0 {
        for idx in key_indices {
            let v = &mut level.vertices[idx];
            v.rhs_candidates.intersect_with(&v.cols);
            v.is_invalid = true;
        }
    }
}

#[inline]
fn vertex_pli<'a>(v: &'a LatticeVertex, relation: &'a Relation) -> &'a PositionListIndex {
    v.pli
        .as_ref()
        .unwrap_or_else(|| relation.column_pli(v.cols.first_one().expect("level 1 vertex")))
}
