//! Safe Rust port of Desbordante's flagship **HyFD** hybrid FD discovery engine.
//!
//! Combines row-efficient deterministic sampling + agree-set induction with
//! column-efficient breadth-first PLI validation, dynamically switching between
//! phases using Desbordante's efficiency threshold (`0.01`).
//!
//! Reference: Thorsten Papenbrock and Felix Naumann, *A Hybrid Approach to
//! Functional Dependency Discovery*, SIGMOD 2016.
//!
//! Null semantics match Desbordante's `ToValueIdColumns` /
//! `CreateStrippedPartitions` pipeline: empty strings are interned identically
//! to non-empty values (`null == null`).
//!
//! Fixes a correctness bug in upstream Desbordante's `HyFD::ExecuteInternal` /
//! `Validator::ValidateAndExtendCandidates` where returning an empty
//! `comparison_suggestions` vector at level 0 or level 1 caused early loop
//! termination with unvalidated candidates left in the FD tree.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

use super::hyfd_tree::{FdTree, NodeId};
use crate::algorithms::fd::Fd;
use crate::error::{DesbordanteError, Result};
use crate::model::bitset::{ColSet, FxMap, FxSet};
use crate::model::pli::{PositionListIndex, SINGLETON_VALUE_ID};
use crate::model::table::Relation;

/// Default efficiency threshold matching Desbordante's `algos::hy::kEfficiencyThreshold`.
pub const DEFAULT_EFFICIENCY_THRESHOLD: f64 = 0.01;

/// Configuration for [`HyFdEngine`].
#[derive(Debug, Clone)]
pub struct HyFdConfig {
    /// Maximum LHS arity (`None` for unlimited).
    pub max_lhs: Option<usize>,
    /// Efficiency threshold for switching between sampling and validation
    /// (Desbordante default: `0.01`).
    pub efficiency_threshold: f64,
}

impl Default for HyFdConfig {
    fn default() -> Self {
        Self {
            max_lhs: None,
            efficiency_threshold: DEFAULT_EFFICIENCY_THRESHOLD,
        }
    }
}

impl HyFdConfig {
    /// Validates configuration parameters.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::InvalidConfig`] if `efficiency_threshold` is
    /// not finite or outside `[0.0, 1.0]`.
    pub fn validate(&self) -> Result<()> {
        if !self.efficiency_threshold.is_finite()
            || !(0.0..=1.0).contains(&self.efficiency_threshold)
        {
            return Err(DesbordanteError::InvalidConfig(
                "ERROR: efficiency_threshold should be between 0 and 1.".to_string(),
            ));
        }
        Ok(())
    }
}

/// Safe Rust **HyFD** functional dependency discovery engine.
pub struct HyFdEngine;

impl HyFdEngine {
    /// Discovers all minimal exact functional dependencies on `relation`.
    ///
    /// Columns are internally sorted by cluster count descending (matching
    /// Desbordante's `hy::Preprocess`), mapped back to original column indices,
    /// and returned deterministically sorted.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if the relation has zero
    /// columns, or [`DesbordanteError::InvalidConfig`] if `config` is invalid.
    pub fn discover(relation: &Relation, config: &HyFdConfig) -> Result<Vec<Fd>> {
        config.validate()?;

        let n_cols = relation.num_columns();
        if n_cols == 0 {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty dataset: FD mining is meaningless.".to_string(),
            ));
        }

        let max_lhs = config.max_lhs.unwrap_or(n_cols).min(n_cols);
        let (mut plis, records, og_mapping) = preprocess(relation);

        let mut tree = FdTree::new(n_cols);
        let mut sampler = Sampler::new(n_cols, config.efficiency_threshold);
        let mut validator = Validator::new(config.efficiency_threshold);
        let mut comparison_suggestions: Vec<(usize, usize)> = Vec::new();

        loop {
            let non_fds = sampler.get_non_fds(&mut plis, &records, &comparison_suggestions);
            induce(&mut tree, non_fds, max_lhs);

            let step = validator.validate_and_extend(&mut tree, &plis, &records, max_lhs);
            if step.done {
                break;
            }
            comparison_suggestions = step.comparison_suggestions;
        }

        let mut fds: Vec<Fd> = tree
            .fill_fds()
            .into_iter()
            .filter(|fd| fd.lhs.count() <= max_lhs)
            .map(|fd| {
                let mut orig_lhs = ColSet::empty(n_cols);
                for col in fd.lhs.iter() {
                    orig_lhs.insert(og_mapping[col]);
                }
                Fd::new(orig_lhs, og_mapping[fd.rhs])
            })
            .collect();
        fds.sort();
        Ok(fds)
    }
}

/// Contiguous mutable SoA storage of a single column's non-singleton clusters.
struct PliClusters {
    data: Vec<u32>,
    offsets: Vec<u32>,
    is_constant: bool,
}

impl PliClusters {
    fn from_pli(pli: &PositionListIndex) -> Self {
        let mut data = Vec::with_capacity(pli.size());
        let mut offsets = Vec::with_capacity(pli.num_non_singleton_clusters() + 1);
        offsets.push(0);
        for cluster in pli.iter_clusters() {
            data.extend_from_slice(cluster);
            offsets.push(data.len() as u32);
        }
        Self {
            data,
            offsets,
            is_constant: pli.is_constant(),
        }
    }

    #[inline]
    fn iter_clusters(&self) -> impl Iterator<Item = &[u32]> + '_ {
        self.offsets
            .windows(2)
            .map(move |w| &self.data[w[0] as usize..w[1] as usize])
    }

    /// Sorts each cluster by `(col1, col2)` descending so non-singleton cluster
    /// IDs (`>= 1`) are grouped together and singletons (`0`) trail at the end.
    fn sort_clusters_by(&mut self, records: &RecordTable, col1: usize, col2: usize) {
        for w in self.offsets.windows(2) {
            let start = w[0] as usize;
            let end = w[1] as usize;
            self.data[start..end].sort_unstable_by(|&a, &b| {
                let ra = a as usize;
                let rb = b as usize;
                let va1 = records.get(ra, col1);
                let vb1 = records.get(rb, col1);
                vb1.cmp(&va1)
                    .then_with(|| records.get(rb, col2).cmp(&records.get(ra, col2)))
            });
        }
    }
}

/// Flat row-major compressed cluster-ID table (`SINGLETON_VALUE_ID` for singletons).
struct RecordTable {
    data: Vec<u32>,
    n_cols: usize,
}

impl RecordTable {
    fn new(n_rows: usize, n_cols: usize) -> Self {
        Self {
            data: vec![SINGLETON_VALUE_ID; n_rows * n_cols],
            n_cols,
        }
    }

    #[inline]
    fn get(&self, row: usize, col: usize) -> u32 {
        self.data[row * self.n_cols + col]
    }

    #[inline]
    fn row(&self, row: usize) -> &[u32] {
        let start = row * self.n_cols;
        &self.data[start..start + self.n_cols]
    }
}

/// Builds sorted PLIs, row-major compressed records, and original column mapping.
fn preprocess(relation: &Relation) -> (Vec<PliClusters>, RecordTable, Vec<usize>) {
    let n_cols = relation.num_columns();
    let n_rows = relation.num_rows();

    let mut order: Vec<(usize, usize)> = (0..n_cols)
        .map(|c| (relation.column_pli(c).num_clusters(), c))
        .collect();
    // Sort by cluster count descending; tie-break by column index ascending.
    order.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut plis = Vec::with_capacity(n_cols);
    let mut records = RecordTable::new(n_rows, n_cols);
    let mut og_mapping = Vec::with_capacity(n_cols);

    for (sorted_col, &(_, orig_col)) in order.iter().enumerate() {
        let pli = relation.column_pli(orig_col);
        plis.push(PliClusters::from_pli(pli));
        og_mapping.push(orig_col);

        let probing: Cow<'_, [u32]> = match pli.cached_probing_table() {
            Some(cached) => Cow::Borrowed(cached),
            None => Cow::Owned(pli.build_probing_table()),
        };
        for (row, &cid) in probing.iter().enumerate() {
            records.data[row * n_cols + sorted_col] = cid;
        }
    }

    (plis, records, og_mapping)
}

/// Level-bucketed batch of newly discovered agree sets (non-FDs).
struct NonFdBatch {
    levels: Vec<Vec<ColSet>>,
    depth: usize,
    total_count: usize,
}

impl NonFdBatch {
    fn new(n_cols: usize) -> Self {
        Self {
            levels: (0..=n_cols).map(|_| Vec::new()).collect(),
            depth: 0,
            total_count: 0,
        }
    }

    fn push(&mut self, cols: ColSet) {
        let level = cols.count();
        self.levels[level].push(cols);
        if level > self.depth {
            self.depth = level;
        }
        self.total_count += 1;
    }

    #[inline]
    fn count(&self) -> usize {
        self.total_count
    }
}

/// Deduplicated lifetime collection of agree sets discovered by [`Sampler`].
struct AllColumnCombinations {
    n_cols: usize,
    total: FxSet<ColSet>,
    pending: NonFdBatch,
}

impl AllColumnCombinations {
    fn new(n_cols: usize) -> Self {
        Self {
            n_cols,
            total: FxSet::default(),
            pending: NonFdBatch::new(n_cols),
        }
    }

    fn add(&mut self, cols: ColSet) {
        if self.total.insert(cols.clone()) {
            self.pending.push(cols);
        }
    }

    #[inline]
    fn pending_count(&self) -> usize {
        self.pending.count()
    }

    fn take_pending(&mut self) -> NonFdBatch {
        std::mem::replace(&mut self.pending, NonFdBatch::new(self.n_cols))
    }
}

/// Sampling efficiency entry ordered by violation-discovery rate.
#[derive(Debug, Clone)]
struct Efficiency {
    column_id: usize,
    num_violations: usize,
    num_comparisons: usize,
    window: usize,
}

impl Efficiency {
    fn new(column_id: usize) -> Self {
        Self {
            column_id,
            num_violations: 0,
            num_comparisons: 0,
            window: 0,
        }
    }

    #[inline]
    fn calc(&self) -> f64 {
        if self.num_comparisons == 0 {
            0.0
        } else {
            self.num_violations as f64 / self.num_comparisons as f64
        }
    }
}

impl PartialEq for Efficiency {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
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
        self.calc()
            .total_cmp(&other.calc())
            .then_with(|| other.column_id.cmp(&self.column_id))
    }
}

/// Deterministic window-based agree-set sampler.
struct Sampler {
    n_cols: usize,
    base_threshold: f64,
    efficiency_threshold: f64,
    queue: BinaryHeap<Efficiency>,
    agree_sets: AllColumnCombinations,
    initialized: bool,
    match_buf: ColSet,
}

impl Sampler {
    fn new(n_cols: usize, base_threshold: f64) -> Self {
        Self {
            n_cols,
            base_threshold,
            efficiency_threshold: base_threshold,
            queue: BinaryHeap::new(),
            agree_sets: AllColumnCombinations::new(n_cols),
            initialized: false,
            match_buf: ColSet::empty(n_cols),
        }
    }

    fn get_non_fds(
        &mut self,
        plis: &mut [PliClusters],
        records: &RecordTable,
        suggestions: &[(usize, usize)],
    ) -> NonFdBatch {
        self.process_suggestions(records, suggestions);

        if !self.initialized {
            self.initialized = true;
            self.initialize(plis, records);
        } else if let Some(top) = self.queue.peek() {
            const THRESHOLD_DECREASE: f64 = 0.9;
            self.efficiency_threshold =
                (self.efficiency_threshold / 2.0).min(top.calc() * THRESHOLD_DECREASE);
        }

        while let Some(top) = self.queue.peek() {
            if top.calc() < self.efficiency_threshold {
                break;
            }
            if let Some(mut eff) = self.queue.pop() {
                let col_id = eff.column_id;
                self.run_window(&mut eff, &plis[col_id], records);
                if eff.calc() > 0.0 {
                    self.queue.push(eff);
                }
            }
        }

        self.agree_sets.take_pending()
    }

    fn initialize(&mut self, plis: &mut [PliClusters], records: &RecordTable) {
        let n_cols = self.n_cols;
        if n_cols >= 3 {
            for (col, pli) in plis.iter_mut().enumerate().take(n_cols) {
                let left = if col == 0 { n_cols - 1 } else { col - 1 };
                let right = if col == n_cols - 1 { 0 } else { col + 1 };
                pli.sort_clusters_by(records, left, right);
            }
        }

        for (attr, pli) in plis.iter().enumerate() {
            let mut eff = Efficiency::new(attr);
            self.run_window(&mut eff, pli, records);
            if eff.calc() > 0.0 {
                self.queue.push(eff);
            }
        }

        if let Some(top) = self.queue.peek() {
            self.efficiency_threshold = self.base_threshold.min(top.calc() / 2.0);
        }
    }

    fn process_suggestions(&mut self, records: &RecordTable, suggestions: &[(usize, usize)]) {
        for &(r1, r2) in suggestions {
            self.fill_match(records, r1, r2);
            self.agree_sets.add(self.match_buf.clone());
        }
    }

    fn run_window(&mut self, eff: &mut Efficiency, pli: &PliClusters, records: &RecordTable) {
        eff.window += 1;
        let window = eff.window;
        let prev_count = self.agree_sets.pending_count();
        let mut comparisons = 0usize;

        for cluster in pli.iter_clusters() {
            if window >= cluster.len() {
                continue;
            }
            for i in 0..(cluster.len() - window) {
                let r1 = cluster[i] as usize;
                let r2 = cluster[i + window] as usize;
                self.fill_match(records, r1, r2);
                self.agree_sets.add(self.match_buf.clone());
                comparisons += 1;
            }
        }

        eff.num_violations = self.agree_sets.pending_count() - prev_count;
        eff.num_comparisons = comparisons;
    }

    #[inline]
    fn fill_match(&mut self, records: &RecordTable, r1: usize, r2: usize) {
        self.match_buf.clear();
        let row1 = records.row(r1);
        let row2 = records.row(r2);
        for (col, (&v1, &v2)) in row1.iter().zip(row2.iter()).enumerate() {
            if v1 != SINGLETON_VALUE_ID && v1 == v2 {
                self.match_buf.insert(col);
            }
        }
    }
}

/// Specializes the FD tree against every newly discovered agree set (non-FD).
fn induce(tree: &mut FdTree, non_fds: NonFdBatch, max_lhs: usize) {
    let n_cols = tree.num_attributes();
    for level in (1..=non_fds.depth).rev() {
        for lhs_bits in &non_fds.levels[level] {
            for rhs_id in 0..n_cols {
                if !lhs_bits.contains(rhs_id) {
                    specialize_tree_for_non_fd(tree, lhs_bits, rhs_id, max_lhs);
                }
            }
        }
    }
}

fn specialize_tree_for_non_fd(tree: &mut FdTree, lhs_bits: &ColSet, rhs_id: usize, max_lhs: usize) {
    let n_cols = tree.num_attributes();
    let invalid_lhss = tree.get_fd_and_generals(lhs_bits, rhs_id);

    for mut invalid_lhs in invalid_lhss {
        tree.remove(&invalid_lhs, rhs_id);
        if invalid_lhs.count() >= max_lhs {
            continue;
        }

        for attr in 0..n_cols {
            if attr == rhs_id || lhs_bits.contains(attr) {
                continue;
            }
            invalid_lhs.insert(attr);
            if !tree.find_fd_or_general(&invalid_lhs, rhs_id) {
                tree.add_fd(&invalid_lhs, rhs_id);
            }
            invalid_lhs.remove(attr);
        }
    }
}

struct ValidationStep {
    comparison_suggestions: Vec<(usize, usize)>,
    done: bool,
}

#[derive(Default)]
struct LevelStats {
    invalid_fds: Vec<(ColSet, usize)>,
    comparison_suggestions: Vec<(usize, usize)>,
    num_validations: usize,
}

/// Breadth-first PLI validator that specializes invalidated candidates.
struct Validator {
    current_level: usize,
    efficiency_threshold: f64,
    lhs_key_buf: Vec<u32>,
    lhs_map: FxMap<Vec<u32>, usize>,
}

impl Validator {
    fn new(efficiency_threshold: f64) -> Self {
        Self {
            current_level: 0,
            efficiency_threshold,
            lhs_key_buf: Vec::new(),
            lhs_map: FxMap::default(),
        }
    }

    fn validate_and_extend(
        &mut self,
        tree: &mut FdTree,
        plis: &[PliClusters],
        records: &RecordTable,
        max_lhs: usize,
    ) -> ValidationStep {
        let n_cols = plis.len();
        let mut cur_level = if self.current_level == 0 {
            vec![(tree.root(), ColSet::empty(n_cols))]
        } else {
            tree.get_level(self.current_level)
        };

        let mut prev_num_invalid = 0usize;
        let mut comparison_suggestions = Vec::new();

        while !cur_level.is_empty() {
            let stats = match self.current_level {
                0 => self.process_zero_level(tree, plis, &cur_level),
                1 => self.process_first_level(tree, plis, records, &cur_level),
                _ => self.process_higher_level(tree, plis, records, &cur_level),
            };

            comparison_suggestions.extend(stats.comparison_suggestions);

            if self.current_level == max_lhs {
                return ValidationStep {
                    comparison_suggestions,
                    done: true,
                };
            }

            let mut next_level = tree.collect_children(&cur_level);
            add_extended_candidates_from_invalid(&mut next_level, tree, &stats.invalid_fds, n_cols);

            let num_invalid = stats.invalid_fds.len();
            let num_valid = stats.num_validations.saturating_sub(num_invalid);

            cur_level = next_level;
            self.current_level += 1;

            if !cur_level.is_empty()
                && !comparison_suggestions.is_empty()
                && (num_invalid as f64) > self.efficiency_threshold * (num_valid as f64)
                && prev_num_invalid < num_invalid
            {
                return ValidationStep {
                    comparison_suggestions,
                    done: false,
                };
            }
            prev_num_invalid = num_invalid;
        }

        ValidationStep {
            comparison_suggestions: Vec::new(),
            done: true,
        }
    }

    fn process_zero_level(
        &self,
        tree: &mut FdTree,
        plis: &[PliClusters],
        cur_level: &[(NodeId, ColSet)],
    ) -> LevelStats {
        let mut stats = LevelStats::default();
        for (node_id, lhs) in cur_level {
            let rhs = tree.vertex(*node_id).fds().clone();
            stats.num_validations += rhs.count();
            for attr in rhs.iter() {
                if !plis[attr].is_constant {
                    tree.remove_fd_direct(*node_id, attr);
                    stats.invalid_fds.push((lhs.clone(), attr));
                }
            }
        }
        stats
    }

    fn process_first_level(
        &self,
        tree: &mut FdTree,
        plis: &[PliClusters],
        records: &RecordTable,
        cur_level: &[(NodeId, ColSet)],
    ) -> LevelStats {
        let mut stats = LevelStats::default();
        for (node_id, lhs) in cur_level {
            let lhs_attr = match lhs.first_one() {
                Some(col) => col,
                None => continue,
            };
            let rhs = tree.vertex(*node_id).fds().clone();
            stats.num_validations += rhs.count();

            for attr in rhs.iter() {
                for cluster in plis[lhs_attr].iter_clusters() {
                    let first_row = cluster[0] as usize;
                    let cid = records.get(first_row, attr);
                    if cid == SINGLETON_VALUE_ID {
                        tree.remove_fd_direct(*node_id, attr);
                        stats
                            .comparison_suggestions
                            .push((first_row, cluster[1] as usize));
                        stats.invalid_fds.push((lhs.clone(), attr));
                        break;
                    }
                    if let Some(&violator) = cluster[1..]
                        .iter()
                        .find(|&&row| records.get(row as usize, attr) != cid)
                    {
                        tree.remove_fd_direct(*node_id, attr);
                        stats
                            .comparison_suggestions
                            .push((first_row, violator as usize));
                        stats.invalid_fds.push((lhs.clone(), attr));
                        break;
                    }
                }
            }
        }
        stats
    }

    fn process_higher_level(
        &mut self,
        tree: &mut FdTree,
        plis: &[PliClusters],
        records: &RecordTable,
        cur_level: &[(NodeId, ColSet)],
    ) -> LevelStats {
        let n_cols = plis.len();
        let mut stats = LevelStats::default();

        for (node_id, lhs) in cur_level {
            let rhs = tree.vertex(*node_id).fds().clone();
            let rhs_count = rhs.count();
            if rhs_count == 0 {
                continue;
            }
            stats.num_validations += rhs_count;

            let first_attr = match lhs.first_one() {
                Some(col) => col,
                None => continue,
            };
            let lhs_rest: Vec<usize> = lhs.iter().filter(|&col| col != first_attr).collect();
            let mut valid_rhss: Vec<usize> = rhs.indices();

            self.refine(
                &plis[first_attr],
                records,
                &lhs_rest,
                &mut valid_rhss,
                &mut stats.comparison_suggestions,
            );

            let mut valid_rhs_set = ColSet::empty(n_cols);
            for &attr in &valid_rhss {
                valid_rhs_set.insert(attr);
            }
            for attr in rhs.iter() {
                if !valid_rhs_set.contains(attr) {
                    stats.invalid_fds.push((lhs.clone(), attr));
                }
            }
            tree.vertex_mut(*node_id).set_fds(valid_rhs_set);
        }

        stats
    }

    fn refine(
        &mut self,
        pli: &PliClusters,
        records: &RecordTable,
        lhs_rest: &[usize],
        valid_rhss: &mut Vec<usize>,
        comparison_suggestions: &mut Vec<(usize, usize)>,
    ) {
        for cluster in pli.iter_clusters() {
            if valid_rhss.is_empty() {
                break;
            }
            self.lhs_map.clear();

            for &row_u32 in cluster {
                let row = row_u32 as usize;
                let row_vals = records.row(row);

                self.lhs_key_buf.clear();
                let mut has_singleton = false;
                for &col in lhs_rest {
                    let cid = row_vals[col];
                    if cid == SINGLETON_VALUE_ID {
                        has_singleton = true;
                        break;
                    }
                    self.lhs_key_buf.push(cid);
                }
                if has_singleton {
                    continue;
                }

                if let Some(&first_row) = self.lhs_map.get(&self.lhs_key_buf) {
                    let first_vals = records.row(first_row);
                    let mut i = 0;
                    while i < valid_rhss.len() {
                        let rhs_col = valid_rhss[i];
                        let val = row_vals[rhs_col];
                        if val == SINGLETON_VALUE_ID || val != first_vals[rhs_col] {
                            comparison_suggestions.push((row, first_row));
                            valid_rhss.swap_remove(i);
                        } else {
                            i += 1;
                        }
                    }
                    if valid_rhss.is_empty() {
                        break;
                    }
                } else {
                    self.lhs_map.insert(self.lhs_key_buf.clone(), row);
                }
            }
        }
    }
}

fn add_extended_candidates_from_invalid(
    next_level: &mut Vec<(NodeId, ColSet)>,
    tree: &mut FdTree,
    invalid_fds: &[(ColSet, usize)],
    n_cols: usize,
) {
    for (lhs, rhs) in invalid_fds {
        let rhs = *rhs;
        for attr in 0..n_cols {
            if lhs.contains(attr)
                || rhs == attr
                || tree.find_fd_or_general(lhs, attr)
                || tree.root_child_is_fd(attr, rhs)
            {
                continue;
            }

            let mut lhs_ext = lhs.clone();
            lhs_ext.insert(attr);

            if tree.find_fd_or_general(&lhs_ext, rhs) {
                continue;
            }

            let (child_id, is_new) = tree.add_fd(&lhs_ext, rhs);
            if is_new {
                next_level.push((child_id, lhs_ext));
            }
        }
    }
}
