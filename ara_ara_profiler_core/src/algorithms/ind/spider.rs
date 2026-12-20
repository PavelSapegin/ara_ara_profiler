//! Safe Rust port of Desbordante's **Spider** unary IND/AIND engine.
//!
//! Uses a cache-sequential CSR inverted index (`value_id -> attribute IDs`)
//! and bitwise [`ColSet`] intersections instead of a string `std::priority_queue`
//! over `std::set<std::string>`. Preserves Desbordante's exact `equal_nulls`,
//! all-NULL column skipping, and approximate error semantics (`1 - |A∩B|/|A|`).

use crate::algorithms::ind::{ColumnRef, Ind};
use crate::error::{DesbordanteError, Result};
use crate::model::bitset::ColSet;
use crate::model::domain::ColumnDomains;

/// Configuration mirroring Desbordante's `Spider` options.
#[derive(Debug, Clone)]
pub struct IndConfig {
    /// Whether empty strings (`""`, treated as NULL) match across columns (C++ default `true`).
    pub equal_nulls: bool,
    /// Maximum allowed error fraction in `[0.0, 1.0]` (`0.0` for exact INDs).
    pub max_error: f64,
}

impl Default for IndConfig {
    fn default() -> Self {
        Self {
            equal_nulls: true,
            max_error: 0.0,
        }
    }
}

impl IndConfig {
    /// Validates `max_error` bounds.
    pub fn validate(&self) -> Result<()> {
        if !(0.0..=1.0).contains(&self.max_error) {
            return Err(DesbordanteError::InvalidConfig(
                "ERROR: error should be between 0 and 1.".to_string(),
            ));
        }
        Ok(())
    }
}

/// Unary inclusion dependency discovery engine mirroring `algos::Spider`.
pub struct SpiderEngine;

impl SpiderEngine {
    /// Discovers all exact or approximate unary INDs over `domains`.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::InvalidConfig`] if `max_error` is outside `[0.0, 1.0]`.
    pub fn discover(domains: &ColumnDomains, config: &IndConfig) -> Result<Vec<Ind>> {
        config.validate()?;
        let n_attrs = domains.num_attributes();
        if n_attrs <= 1 {
            return Ok(Vec::new());
        }

        // Build flat CSR inverted index: value_id -> slice of attr IDs containing it.
        let n_vals = domains.num_values;
        let mut counts = vec![0u32; n_vals];
        for dom in &domains.domains {
            for &vid in &dom.value_ids {
                counts[vid as usize] += 1;
            }
        }
        let mut offsets = Vec::with_capacity(n_vals + 1);
        offsets.push(0usize);
        for &c in &counts {
            offsets.push(offsets[offsets.len() - 1] + c as usize);
        }
        let mut cursor = offsets[..n_vals].to_vec();
        let mut attr_lists = vec![0u32; offsets[n_vals]];
        for (attr_id, dom) in domains.domains.iter().enumerate() {
            for &vid in &dom.value_ids {
                let pos = cursor[vid as usize];
                attr_lists[pos] = attr_id as u32;
                cursor[vid as usize] = pos + 1;
            }
        }

        let results = if config.max_error == 0.0 {
            mine_exact_inds(domains, &offsets, &attr_lists, config.equal_nulls)
        } else {
            mine_approx_inds(domains, &offsets, &attr_lists, config)
        };
        Ok(results)
    }
}

fn mine_exact_inds(
    domains: &ColumnDomains,
    offsets: &[usize],
    attr_lists: &[u32],
    equal_nulls: bool,
) -> Vec<Ind> {
    let n_attrs = domains.num_attributes();
    let mut refs: Vec<ColSet> = (0..n_attrs)
        .map(|a| {
            let mut s = ColSet::full(n_attrs);
            s.remove(a);
            s
        })
        .collect();

    let empty_vid = domains.empty_value_id;
    let mut group_mask = ColSet::empty(n_attrs);

    for vid in 0..domains.num_values {
        let group = &attr_lists[offsets[vid]..offsets[vid + 1]];
        if group.is_empty() {
            continue;
        }
        if Some(vid as u32) == empty_vid && !equal_nulls {
            // Each attribute containing "" gets isolated and loses all refs.
            for &a in group {
                refs[a as usize].clear();
            }
            continue;
        }
        if group.len() == 1 {
            // Value appears only in one attribute -> cannot be a subset of any other.
            refs[group[0] as usize].clear();
            continue;
        }
        group_mask.clear();
        for &a in group {
            group_mask.insert(a as usize);
        }
        for &a in group {
            refs[a as usize].intersect_with(&group_mask);
        }
    }

    let mut inds = Vec::new();
    for (lhs_idx, ref_set) in refs.iter().enumerate() {
        let lhs_dom = &domains.domains[lhs_idx];
        for rhs_idx in ref_set.iter() {
            let rhs_dom = &domains.domains[rhs_idx];
            inds.push(Ind::new(
                ColumnRef::new(lhs_dom.table_id, lhs_dom.column_id),
                ColumnRef::new(rhs_dom.table_id, rhs_dom.column_id),
                0.0,
            ));
        }
    }
    inds.sort_by(|a, b| a.lhs.cmp(&b.lhs).then_with(|| a.rhs.cmp(&b.rhs)));
    inds
}

fn mine_approx_inds(
    domains: &ColumnDomains,
    offsets: &[usize],
    attr_lists: &[u32],
    config: &IndConfig,
) -> Vec<Ind> {
    let n_attrs = domains.num_attributes();
    let mut occ = vec![0u32; n_attrs * n_attrs];
    let empty_vid = domains.empty_value_id;

    for vid in 0..domains.num_values {
        let group = &attr_lists[offsets[vid]..offsets[vid + 1]];
        if group.is_empty() {
            continue;
        }
        if Some(vid as u32) == empty_vid && !config.equal_nulls {
            for &a in group {
                let ai = a as usize;
                occ[ai * n_attrs + ai] += 1;
            }
            continue;
        }
        for &a in group {
            let row = a as usize * n_attrs;
            for &b in group {
                occ[row + b as usize] += 1;
            }
        }
    }

    let mut inds = Vec::new();
    for lhs_idx in 0..n_attrs {
        let dep_count = occ[lhs_idx * n_attrs + lhs_idx] as f64;
        if dep_count == 0.0 {
            continue;
        }
        let lhs_dom = &domains.domains[lhs_idx];
        for rhs_idx in 0..n_attrs {
            if lhs_idx == rhs_idx {
                continue;
            }
            let shared = occ[lhs_idx * n_attrs + rhs_idx] as f64;
            let err = 1.0 - shared / dep_count;
            if err <= config.max_error {
                let rhs_dom = &domains.domains[rhs_idx];
                inds.push(Ind::new(
                    ColumnRef::new(lhs_dom.table_id, lhs_dom.column_id),
                    ColumnRef::new(rhs_dom.table_id, rhs_dom.column_id),
                    err,
                ));
            }
        }
    }
    inds.sort_by(|a, b| a.lhs.cmp(&b.lhs).then_with(|| a.rhs.cmp(&b.rhs)));
    inds
}
