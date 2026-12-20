//! Approximate Functional Dependency (AFD) error measures using zero-alloc arenas.

use crate::algorithms::fd::AfdErrorMeasure;
use crate::model::pli::{PositionListIndex, ProbeArena};

/// Computes `Tane::CalculateZeroAryFdError` for `{} -> A`.
pub fn zero_ary_fd_error(
    measure: AfdErrorMeasure,
    rhs: &PositionListIndex,
    num_tuple_pairs: u64,
) -> f64 {
    match measure {
        AfdErrorMeasure::G3 => {
            let max_c = rhs.iter_clusters().map(<[u32]>::len).max().unwrap_or(1);
            1.0 - (max_c as f64) / (rhs.relation_size() as f64)
        }
        AfdErrorMeasure::G1 => 1.0 - (rhs.nep() as f64) / (num_tuple_pairs as f64),
        AfdErrorMeasure::Rho => {
            let k = rhs.num_clusters() as f64;
            (k - 1.0) / k
        }
        AfdErrorMeasure::Pdep => 1.0 - calculate_pdep_self(rhs),
        AfdErrorMeasure::G2
        | AfdErrorMeasure::Fi
        | AfdErrorMeasure::Tau
        | AfdErrorMeasure::MuPlus => {
            if rhs.is_constant() {
                0.0
            } else {
                1.0
            }
        }
    }
}

/// Computes `Tane::CalculateFdError` for `X -> A` using reusable scratch buffers.
#[allow(clippy::too_many_arguments)]
pub fn fd_error_with_arena(
    measure: AfdErrorMeasure,
    lhs_pli: &PositionListIndex,
    rhs_pli: &PositionListIndex,
    rhs_entropy: f64,
    joint_pli: &PositionListIndex,
    num_rows: usize,
    num_tuple_pairs: u64,
    arena: &mut ProbeArena,
    freq_keys: &mut Vec<u32>,
) -> f64 {
    match measure {
        AfdErrorMeasure::G1 => calculate_g1_error(lhs_pli, joint_pli, num_tuple_pairs),
        AfdErrorMeasure::Rho => 1.0 - calculate_rho(lhs_pli, joint_pli),
        AfdErrorMeasure::Pdep => 1.0 - calculate_pdep(lhs_pli, rhs_pli, arena, freq_keys),
        AfdErrorMeasure::Tau => 1.0 - calculate_tau(lhs_pli, rhs_pli, arena, freq_keys),
        AfdErrorMeasure::MuPlus => 1.0 - calculate_mu_plus(lhs_pli, rhs_pli, arena, freq_keys),
        AfdErrorMeasure::Fi => {
            1.0 - calculate_fi(lhs_pli, rhs_pli, rhs_entropy, num_rows, arena, freq_keys)
        }
        AfdErrorMeasure::G2 => calculate_g2_error(lhs_pli, rhs_pli, num_rows, arena, freq_keys),
        AfdErrorMeasure::G3 => 1.0 - calculate_g3(lhs_pli, rhs_pli, num_rows, arena, freq_keys),
    }
}

/// `g1` error (matches Desbordante's intentional `num_tuple_pairs` denominator).
#[inline]
pub fn calculate_g1_error(
    lhs_pli: &PositionListIndex,
    joint_pli: &PositionListIndex,
    num_tuple_pairs: u64,
) -> f64 {
    (lhs_pli.nep() as f64 - joint_pli.nep() as f64) / (num_tuple_pairs as f64)
}

/// `rho` measure: `|dom(X)| / |dom(XA)|` (zero copies).
#[inline]
pub fn calculate_rho(lhs_pli: &PositionListIndex, joint_pli: &PositionListIndex) -> f64 {
    (lhs_pli.num_clusters() as f64) / (joint_pli.num_clusters() as f64)
}

/// Self-dependency `pdep(Y)`.
pub fn calculate_pdep_self(pli: &PositionListIndex) -> f64 {
    let n = pli.relation_size() as f64;
    let mut sum = (pli.relation_size() - pli.size()) as f64;
    for cluster in pli.iter_clusters() {
        let sz = cluster.len() as f64;
        sum += sz * sz;
    }
    sum / (n * n)
}

/// `g2` error: fraction of tuples participating in at least one violation.
pub fn calculate_g2_error(
    lhs_pli: &PositionListIndex,
    rhs_pli: &PositionListIndex,
    num_rows: usize,
    arena: &mut ProbeArena,
    freq_keys: &mut Vec<u32>,
) -> f64 {
    let pt = rhs_pli.cached_probing_table().expect("rhs PT cached");
    let mut err_rows = 0.0f64;
    for cluster in lhs_pli.iter_clusters() {
        let _singletons = arena.count_frequencies(cluster, pt, freq_keys);
        let sz = cluster.len();
        if freq_keys.len() != 1 || arena.freq_of(freq_keys[0]) as usize != sz {
            err_rows += sz as f64;
        }
    }
    err_rows / (num_rows as f64)
}

/// `g3` measure: fraction of rows remaining after minimal deletions.
pub fn calculate_g3(
    lhs_pli: &PositionListIndex,
    rhs_pli: &PositionListIndex,
    num_rows: usize,
    arena: &mut ProbeArena,
    freq_keys: &mut Vec<u32>,
) -> f64 {
    let pt = rhs_pli.cached_probing_table().expect("rhs PT cached");
    let mut holds = lhs_pli.relation_size() - lhs_pli.size();
    for cluster in lhs_pli.iter_clusters() {
        let _singletons = arena.count_frequencies(cluster, pt, freq_keys);
        let mut max_in_cluster = 1usize;
        for &val_id in freq_keys.iter() {
            let cnt = arena.freq_of(val_id) as usize;
            if cnt > max_in_cluster {
                max_in_cluster = cnt;
            }
        }
        holds += max_in_cluster;
    }
    (holds as f64) / (num_rows as f64)
}

/// Probabilistic dependency `pdep(X, A)`.
pub fn calculate_pdep(
    lhs_pli: &PositionListIndex,
    rhs_pli: &PositionListIndex,
    arena: &mut ProbeArena,
    freq_keys: &mut Vec<u32>,
) -> f64 {
    let n = lhs_pli.relation_size() as f64;
    let mut sum = (lhs_pli.relation_size() - lhs_pli.size()) as f64;
    let pt = rhs_pli.cached_probing_table().expect("rhs PT cached");
    for cluster in lhs_pli.iter_clusters() {
        let x_sz = cluster.len() as f64;
        let singletons = arena.count_frequencies(cluster, pt, freq_keys);
        let mut inner = singletons as f64;
        for &val_id in freq_keys.iter() {
            let c = arena.freq_of(val_id) as f64;
            inner += c * c;
        }
        sum += inner / x_sz;
    }
    sum / n
}

/// Goodman-Kruskal `tau(X, A)`.
pub fn calculate_tau(
    lhs_pli: &PositionListIndex,
    rhs_pli: &PositionListIndex,
    arena: &mut ProbeArena,
    freq_keys: &mut Vec<u32>,
) -> f64 {
    let p1 = calculate_pdep_self(rhs_pli);
    if p1 == 1.0 {
        return 1.0;
    }
    (calculate_pdep(lhs_pli, rhs_pli, arena, freq_keys) - p1) / (1.0 - p1)
}

/// Adjusted probabilistic dependency `mu+(X, A)`.
pub fn calculate_mu_plus(
    lhs_pli: &PositionListIndex,
    rhs_pli: &PositionListIndex,
    arena: &mut ProbeArena,
    freq_keys: &mut Vec<u32>,
) -> f64 {
    let pdep_y = calculate_pdep_self(rhs_pli);
    if pdep_y == 1.0 {
        return 1.0;
    }
    let n = lhs_pli.relation_size();
    let k = lhs_pli.num_clusters();
    if k == n {
        return 1.0;
    }
    let pdep_xy = calculate_pdep(lhs_pli, rhs_pli, arena, freq_keys);
    (1.0 - (1.0 - pdep_xy) / (1.0 - pdep_y) * ((n - 1) as f64) / ((n - k) as f64)).max(0.0)
}

/// Normalized mutual information `FI(X, A)` via `O(|X_non_singleton|)` probing.
pub fn calculate_fi(
    lhs_pli: &PositionListIndex,
    rhs_pli: &PositionListIndex,
    rhs_entropy: f64,
    num_rows: usize,
    arena: &mut ProbeArena,
    freq_keys: &mut Vec<u32>,
) -> f64 {
    if rhs_pli.num_clusters() < 2 {
        return 0.0;
    }
    let pt = rhs_pli.cached_probing_table().expect("rhs PT cached");
    let mut cond_entropy = 0.0f64;
    for cluster in lhs_pli.iter_clusters() {
        let log_x = (cluster.len() as f64).ln();
        let singletons = arena.count_frequencies(cluster, pt, freq_keys);
        for &val_id in freq_keys.iter() {
            let sz = arena.freq_of(val_id) as f64;
            cond_entropy -= sz * (sz.ln() - log_x);
        }
        cond_entropy -= (singletons as f64) * (-log_x);
    }
    cond_entropy /= num_rows as f64;
    (rhs_entropy - cond_entropy) / rhs_entropy
}
