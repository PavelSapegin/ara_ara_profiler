//! Safe Rust port of Desbordante's **MIND** n-ary inclusion dependency engine.
//!
//! Discovers exact unary INDs via [`SpiderEngine`], generates higher-arity
//! candidates using Apriori-gen prefix joining with subset pruning, and verifies
//! candidates via column-major tuple-projection hash sets over globally interned
//! `u32` cell IDs.

use std::fmt;

use crate::algorithms::ind::{ColumnRef, IndConfig, SpiderEngine};
use crate::error::{DesbordanteError, Result};
use crate::io::csv::CsvData;
use crate::model::bitset::{FxBuildHasher, FxMap, FxSet};
use crate::model::domain::ColumnDomains;

/// Exact n-ary inclusion dependency `lhs ⊆ rhs`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NaryInd {
    /// Dependent column sequence (`LHS`).
    pub lhs: Vec<ColumnRef>,
    /// Referenced column sequence (`RHS`), aligned positionally with `lhs`.
    pub rhs: Vec<ColumnRef>,
}

impl fmt::Display for NaryInd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt_column_combination(f, &self.lhs)?;
        f.write_str(" -> ")?;
        fmt_column_combination(f, &self.rhs)
    }
}

fn fmt_column_combination(f: &mut fmt::Formatter<'_>, cols: &[ColumnRef]) -> fmt::Result {
    let Some(first) = cols.first() else {
        return f.write_str("([])");
    };
    if cols.iter().all(|c| c.table_id == first.table_id) {
        write!(f, "({}, [", first.table_id)?;
        for (i, col) in cols.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{}", col.column_id)?;
        }
        f.write_str("])")
    } else {
        f.write_str("[")?;
        for (i, col) in cols.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{col}")?;
        }
        f.write_str("]")
    }
}

/// Configuration mirroring Desbordante's `Mind` exact-IND options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MindConfig {
    /// Whether empty strings (`""`, treated as NULL) match across columns (C++ default `true`).
    pub equal_nulls: bool,
    /// Optional maximum IND arity (`None` matches upstream `max()` = unlimited).
    pub max_arity: Option<usize>,
}

impl Default for MindConfig {
    fn default() -> Self {
        Self {
            equal_nulls: true,
            max_arity: None,
        }
    }
}

impl MindConfig {
    /// Validates `max_arity` against upstream `kMaxArityOpt`.
    pub fn validate(&self) -> Result<()> {
        if self.max_arity == Some(0) {
            return Err(DesbordanteError::InvalidConfig(
                "Mining dependencies with maximum arity 0 is meaningless.".to_string(),
            ));
        }
        Ok(())
    }
}

/// N-ary exact inclusion dependency discovery engine mirroring `algos::Mind`.
pub struct MindEngine;

impl MindEngine {
    /// Discovers all exact unary and n-ary INDs across `datasets`.
    ///
    /// Output is sorted deterministically by [`NaryInd`]`::cmp` (`(lhs, rhs)`).
    ///
    /// # Errors
    /// Returns [`DesbordanteError::InvalidConfig`] if `max_arity` is `Some(0)` or if
    /// the dataset exceeds `u32::MAX` distinct cell values.
    /// Returns [`DesbordanteError::EmptyDataset`] if `datasets` is empty or any table
    /// has no headers or rows.
    pub fn discover(datasets: &[CsvData], config: &MindConfig) -> Result<Vec<NaryInd>> {
        config.validate()?;

        let domains = ColumnDomains::from_csv_datasets(datasets)?;
        let spider_config = IndConfig {
            equal_nulls: config.equal_nulls,
            max_error: 0.0,
        };
        let unary_inds = SpiderEngine::discover(&domains, &spider_config)?;

        let mut prev_level: Vec<RawInd> = unary_inds
            .into_iter()
            .map(|ind| RawInd {
                lhs_table: ind.lhs.table_id,
                lhs_cols: vec![ind.lhs.column_id],
                rhs_table: ind.rhs.table_id,
                rhs_cols: vec![ind.rhs.column_id],
            })
            .collect();

        let mut results: Vec<NaryInd> = prev_level.iter().map(RawInd::to_nary_ind).collect();

        if prev_level.is_empty() || config.max_arity == Some(1) {
            results.sort();
            return Ok(results);
        }

        let empty_set: FxSet<RawInd> = FxSet::default();
        let mut candidates = generate_candidates(&mut prev_level, &empty_set, 2);
        if candidates.is_empty() {
            results.sort();
            return Ok(results);
        }

        // Note: matching upstream `Mind::TestCandidate`, `equal_nulls` is enforced at
        // level 1 by Spider; for exact INDs (`max_error == 0`), when `equal_nulls == false`
        // no LHS column can contain `""`, so raw tuple equality yields identical results.
        let tables = encode_tables(datasets)?;
        let mut current_arity = 2usize;

        loop {
            let need_next_level = config.max_arity.is_none_or(|limit| current_arity < limit);
            let mut next_level = Vec::new();
            let mut next_set: FxSet<RawInd> = FxSet::default();

            for candidate in candidates {
                if verify_candidate(&tables, &candidate) {
                    results.push(candidate.to_nary_ind());
                    if need_next_level {
                        next_set.insert(candidate.clone());
                        next_level.push(candidate);
                    }
                }
            }

            if !need_next_level || next_level.is_empty() {
                break;
            }

            current_arity += 1;
            candidates = generate_candidates(&mut next_level, &next_set, current_arity);
            if candidates.is_empty() {
                break;
            }
        }

        results.sort();
        Ok(results)
    }
}

/// Compact internal representation mirroring `algos::mind::RawIND`.
///
/// Unlike upstream `ColumnCombination::GetHash`, the derived `Hash` includes
/// both `lhs_table` and `rhs_table` to avoid multi-table hash collisions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RawInd {
    lhs_table: usize,
    lhs_cols: Vec<usize>,
    rhs_table: usize,
    rhs_cols: Vec<usize>,
}

impl RawInd {
    fn to_nary_ind(&self) -> NaryInd {
        NaryInd {
            lhs: self
                .lhs_cols
                .iter()
                .map(|&col| ColumnRef::new(self.lhs_table, col))
                .collect(),
            rhs: self
                .rhs_cols
                .iter()
                .map(|&col| ColumnRef::new(self.rhs_table, col))
                .collect(),
        }
    }
}

/// Column-major encoded table using globally interned `u32` cell IDs.
struct EncodedTable {
    cols: Vec<Vec<u32>>,
    num_rows: usize,
}

fn encode_tables(datasets: &[CsvData]) -> Result<Vec<EncodedTable>> {
    let mut intern: FxMap<&str, u32> = FxMap::default();
    let mut tables = Vec::with_capacity(datasets.len());

    for dataset in datasets {
        let num_cols = dataset.headers.len();
        // Match upstream `DatasetStreamFixed`: skip rows with unexpected column counts.
        let valid_rows = dataset
            .rows
            .iter()
            .filter(|row| row.len() == num_cols)
            .count();
        let mut cols: Vec<Vec<u32>> = (0..num_cols)
            .map(|_| Vec::with_capacity(valid_rows))
            .collect();

        for row in &dataset.rows {
            if row.len() != num_cols {
                continue;
            }
            for (c, cell) in row.iter().enumerate() {
                let id = match intern.get(cell.as_str()) {
                    Some(&id) => id,
                    None => {
                        let id = u32::try_from(intern.len()).map_err(|_| {
                            DesbordanteError::InvalidConfig(
                                "Dataset exceeds u32 distinct value limit.".to_string(),
                            )
                        })?;
                        intern.insert(cell.as_str(), id);
                        id
                    }
                };
                cols[c].push(id);
            }
        }

        tables.push(EncodedTable {
            cols,
            num_rows: valid_rows,
        });
    }

    Ok(tables)
}

fn sort_for_apriori_join(level: &mut [RawInd], prefix_len: usize) {
    level.sort_unstable_by(|a, b| {
        a.lhs_table
            .cmp(&b.lhs_table)
            .then_with(|| a.rhs_table.cmp(&b.rhs_table))
            .then_with(|| a.lhs_cols[..prefix_len].cmp(&b.lhs_cols[..prefix_len]))
            .then_with(|| a.rhs_cols[..prefix_len].cmp(&b.rhs_cols[..prefix_len]))
            .then_with(|| a.lhs_cols[prefix_len].cmp(&b.lhs_cols[prefix_len]))
            .then_with(|| a.rhs_cols[prefix_len].cmp(&b.rhs_cols[prefix_len]))
    });
}

fn same_join_prefix(a: &RawInd, b: &RawInd, prefix_len: usize) -> bool {
    a.lhs_table == b.lhs_table
        && a.rhs_table == b.rhs_table
        && a.lhs_cols[..prefix_len] == b.lhs_cols[..prefix_len]
        && a.rhs_cols[..prefix_len] == b.rhs_cols[..prefix_len]
}

fn generate_candidates(
    prev_level: &mut [RawInd],
    prev_set: &FxSet<RawInd>,
    arity: usize,
) -> Vec<RawInd> {
    let prefix_len = arity - 2;
    sort_for_apriori_join(prev_level, prefix_len);

    let mut candidates = Vec::new();
    let mut probe = RawInd {
        lhs_table: 0,
        lhs_cols: Vec::with_capacity(arity - 1),
        rhs_table: 0,
        rhs_cols: Vec::with_capacity(arity - 1),
    };

    let mut group_start = 0;
    while group_start < prev_level.len() {
        let mut group_end = group_start + 1;
        while group_end < prev_level.len()
            && same_join_prefix(&prev_level[group_start], &prev_level[group_end], prefix_len)
        {
            group_end += 1;
        }
        let group = &prev_level[group_start..group_end];

        for (i, p) in group.iter().enumerate() {
            let p_last_lhs = p.lhs_cols[prefix_len];
            let p_last_rhs = p.rhs_cols[prefix_len];

            for q in &group[(i + 1)..] {
                let q_last_lhs = q.lhs_cols[prefix_len];
                if p_last_lhs == q_last_lhs {
                    continue;
                }
                let q_last_rhs = q.rhs_cols[prefix_len];
                if p_last_rhs == q_last_rhs {
                    continue;
                }
                // Match upstream `ColumnCombination::HaveIndicesIntersection`:
                // same-table INDs must have disjoint LHS and RHS column sets.
                // Both `p` and `q` already satisfy disjointness and share `..prefix_len`,
                // so only the cross-pairings of their last columns can overlap.
                if p.lhs_table == p.rhs_table
                    && (q_last_lhs == p_last_rhs || p_last_lhs == q_last_rhs)
                {
                    continue;
                }

                let mut lhs_cols = Vec::with_capacity(arity);
                lhs_cols.extend_from_slice(&p.lhs_cols);
                lhs_cols.push(q_last_lhs);

                let mut rhs_cols = Vec::with_capacity(arity);
                rhs_cols.extend_from_slice(&p.rhs_cols);
                rhs_cols.push(q_last_rhs);

                let candidate = RawInd {
                    lhs_table: p.lhs_table,
                    lhs_cols,
                    rhs_table: p.rhs_table,
                    rhs_cols,
                };

                if arity <= 2 || !can_prune_candidate(&candidate, prev_set, &mut probe) {
                    candidates.push(candidate);
                }
            }
        }

        group_start = group_end;
    }

    candidates
}

fn can_prune_candidate(candidate: &RawInd, prev_set: &FxSet<RawInd>, probe: &mut RawInd) -> bool {
    let arity = candidate.lhs_cols.len();
    probe.lhs_table = candidate.lhs_table;
    probe.rhs_table = candidate.rhs_table;

    // Dropping index `arity - 1` yields `p` and dropping `arity - 2` yields `q`,
    // both already known to be in `prev_set`.
    for drop_idx in 0..(arity - 2) {
        probe.lhs_cols.clear();
        probe
            .lhs_cols
            .extend_from_slice(&candidate.lhs_cols[..drop_idx]);
        probe
            .lhs_cols
            .extend_from_slice(&candidate.lhs_cols[(drop_idx + 1)..]);

        probe.rhs_cols.clear();
        probe
            .rhs_cols
            .extend_from_slice(&candidate.rhs_cols[..drop_idx]);
        probe
            .rhs_cols
            .extend_from_slice(&candidate.rhs_cols[(drop_idx + 1)..]);

        if !prev_set.contains(probe) {
            return true;
        }
    }
    false
}

#[allow(clippy::needless_range_loop)]
fn verify_candidate(tables: &[EncodedTable], candidate: &RawInd) -> bool {
    let lhs_table = &tables[candidate.lhs_table];
    let rhs_table = &tables[candidate.rhs_table];
    let arity = candidate.lhs_cols.len();

    if arity == 2 {
        let rhs_c0 = &rhs_table.cols[candidate.rhs_cols[0]];
        let rhs_c1 = &rhs_table.cols[candidate.rhs_cols[1]];
        let mut rhs_set = FxSet::with_capacity_and_hasher(rhs_table.num_rows, FxBuildHasher);
        for r in 0..rhs_table.num_rows {
            let key = (u64::from(rhs_c0[r]) << 32) | u64::from(rhs_c1[r]);
            rhs_set.insert(key);
        }

        let lhs_c0 = &lhs_table.cols[candidate.lhs_cols[0]];
        let lhs_c1 = &lhs_table.cols[candidate.lhs_cols[1]];
        for r in 0..lhs_table.num_rows {
            let key = (u64::from(lhs_c0[r]) << 32) | u64::from(lhs_c1[r]);
            if !rhs_set.contains(&key) {
                return false;
            }
        }
        return true;
    }

    let mut rhs_set: FxSet<Box<[u32]>> =
        FxSet::with_capacity_and_hasher(rhs_table.num_rows, FxBuildHasher);
    let mut buf = vec![0u32; arity];
    for r in 0..rhs_table.num_rows {
        for (slot, &col) in buf.iter_mut().zip(candidate.rhs_cols.iter()) {
            *slot = rhs_table.cols[col][r];
        }
        if !rhs_set.contains(buf.as_slice()) {
            rhs_set.insert(buf.as_slice().into());
        }
    }

    for r in 0..lhs_table.num_rows {
        for (slot, &col) in buf.iter_mut().zip(candidate.lhs_cols.iter()) {
            *slot = lhs_table.cols[col][r];
        }
        if !rhs_set.contains(buf.as_slice()) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::csv::{read_csv_str, CsvConfig};

    fn parse(name: &str, text: &str) -> CsvData {
        read_csv_str(name, text, &CsvConfig::default()).expect("valid CSV")
    }

    fn fmt_all(inds: &[NaryInd]) -> Vec<String> {
        inds.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn single_table_arity_and_max_arity_limits() {
        let t = parse(
            "t",
            "a,b,c,d,e,f\n\
             1,10,100,1,10,100\n\
             2,20,200,2,20,200\n",
        );
        let tables = [t];

        let r1 = MindEngine::discover(
            &tables,
            &MindConfig {
                max_arity: Some(1),
                ..MindConfig::default()
            },
        )
        .expect("discover arity 1");
        assert_eq!(r1.len(), 6);

        let r2 = MindEngine::discover(
            &tables,
            &MindConfig {
                max_arity: Some(2),
                ..MindConfig::default()
            },
        )
        .expect("discover arity 2");
        assert_eq!(r2.len(), 18);

        let r_all = MindEngine::discover(&tables, &MindConfig::default()).expect("discover all");
        assert_eq!(r_all.len(), 26);
        assert!(r_all.windows(2).all(|w| w[0] <= w[1]));

        let rendered = fmt_all(&r_all);
        assert!(rendered.contains(&"(0, [0, 1, 2]) -> (0, [3, 4, 5])".to_string()));
        assert!(rendered.contains(&"(0, [3, 4, 5]) -> (0, [0, 1, 2])".to_string()));
    }

    #[test]
    fn single_table_excludes_overlapping_indices() {
        let t = parse(
            "t",
            "a,b,c\n\
             1,1,1\n\
             2,2,2\n",
        );
        let inds = MindEngine::discover(&[t], &MindConfig::default()).expect("discover");
        assert_eq!(inds.len(), 6);
        assert!(inds.iter().all(|ind| ind.lhs.len() == 1));
    }

    #[test]
    fn multi_table_allows_overlapping_column_indices() {
        let child = parse(
            "child",
            "k1,k2,val\n\
             1,10,x\n\
             2,20,y\n",
        );
        let parent = parse(
            "parent",
            "k1,k2,extra\n\
             1,10,p\n\
             2,20,q\n\
             1,20,r\n",
        );
        let inds =
            MindEngine::discover(&[child, parent], &MindConfig::default()).expect("discover");
        let rendered = fmt_all(&inds);
        assert!(rendered.contains(&"(0, [0, 1]) -> (1, [0, 1])".to_string()));
        assert!(!rendered.contains(&"(1, [0, 1]) -> (0, [0, 1])".to_string()));
        assert!(rendered.contains(&"(1, [0]) -> (0, [0])".to_string()));
        assert!(rendered.contains(&"(1, [1]) -> (0, [1])".to_string()));
    }

    #[test]
    fn equal_nulls_and_empty_column_skipped() {
        let t0 = parse(
            "t0",
            "a,b,empty\n\
             1,10,\n\
             ,20,\n",
        );
        let t1 = parse(
            "t1",
            "a,b\n\
             1,10\n\
             ,20\n\
             2,30\n",
        );

        let eq = MindEngine::discover(
            &[t0.clone(), t1.clone()],
            &MindConfig {
                equal_nulls: true,
                max_arity: None,
            },
        )
        .expect("discover equal_nulls=true");
        assert_eq!(
            fmt_all(&eq),
            vec![
                "(0, [0]) -> (1, [0])",
                "(0, [0, 1]) -> (1, [0, 1])",
                "(0, [1]) -> (1, [1])",
            ]
        );

        let neq = MindEngine::discover(
            &[t0, t1],
            &MindConfig {
                equal_nulls: false,
                max_arity: None,
            },
        )
        .expect("discover equal_nulls=false");
        assert_eq!(fmt_all(&neq), vec!["(0, [1]) -> (1, [1])"]);
    }

    #[test]
    fn rejects_spurious_ternary_candidate() {
        let lhs = parse("lhs", "a,b,c\n1,2,3\n");
        let rhs = parse(
            "rhs",
            "x,y,z\n\
             1,2,0\n\
             1,0,3\n\
             0,2,3\n",
        );
        let inds = MindEngine::discover(&[lhs, rhs], &MindConfig::default()).expect("discover");
        let rendered = fmt_all(&inds);
        assert!(rendered.contains(&"(0, [0, 1]) -> (1, [0, 1])".to_string()));
        assert!(rendered.contains(&"(0, [0, 2]) -> (1, [0, 2])".to_string()));
        assert!(rendered.contains(&"(0, [1, 2]) -> (1, [1, 2])".to_string()));
        assert!(!rendered.contains(&"(0, [0, 1, 2]) -> (1, [0, 1, 2])".to_string()));
    }

    #[test]
    fn preserves_reordered_rhs_column_alignment() {
        let lhs = parse(
            "lhs",
            "a,b,c\n\
             1,20,300\n\
             2,10,400\n",
        );
        let rhs = parse(
            "rhs",
            "z,y,x\n\
             300,20,1\n\
             400,10,2\n",
        );
        let inds = MindEngine::discover(&[lhs, rhs], &MindConfig::default()).expect("discover");
        let rendered = fmt_all(&inds);
        assert!(rendered.contains(&"(0, [0, 1, 2]) -> (1, [2, 1, 0])".to_string()));
    }

    #[test]
    fn validates_config_and_empty_inputs() {
        let t = parse("t", "a,b\n1,1\n");
        let err = MindEngine::discover(
            &[t],
            &MindConfig {
                equal_nulls: true,
                max_arity: Some(0),
            },
        );
        assert!(matches!(err, Err(DesbordanteError::InvalidConfig(_))));

        assert!(matches!(
            MindEngine::discover(&[], &MindConfig::default()),
            Err(DesbordanteError::EmptyDataset(_))
        ));

        let empty_rows = parse("empty", "a,b\n");
        assert!(matches!(
            MindEngine::discover(&[empty_rows], &MindConfig::default()),
            Err(DesbordanteError::EmptyDataset(_))
        ));
    }

    #[test]
    fn skips_ragged_rows_without_panic() {
        let t0 = CsvData {
            name: "t0".to_string(),
            headers: vec!["a".to_string(), "b".to_string(), "c".to_string()],
            rows: vec![
                vec!["1".to_string(), "10".to_string(), "100".to_string()],
                vec!["1".to_string()],
            ],
        };
        let t1 = CsvData {
            name: "t1".to_string(),
            headers: vec!["a".to_string(), "b".to_string(), "c".to_string()],
            rows: vec![vec!["1".to_string(), "10".to_string(), "100".to_string()]],
        };
        let inds = MindEngine::discover(&[t0, t1], &MindConfig::default()).expect("discover");
        assert!(fmt_all(&inds).contains(&"(0, [0, 1, 2]) -> (1, [0, 1, 2])".to_string()));
    }
}
