//! Safe Rust port of Desbordante's **ORDER** minimal order dependency discovery engine.
//!
//! Traverses the attribute-list lattice level by level, caching intersected
//! [`SortedPartition`]s, pruning via prefix validity, merge invalidation, and
//! minimality checks, and emitting deterministic minimal [`OrderDependency`]s.
//!
//! See the [`crate::algorithms::od`] module docs for the upstream directionality
//! convention (`CheckForSwap(sp(lhs), sp(rhs)) == Valid`).

use std::collections::BTreeSet;

use crate::algorithms::od::sorted_partitions::{
    build_single_column_partitions, check_for_swap, SortedPartition, ValidityType,
};
use crate::algorithms::od::OrderDependency;
use crate::error::{DesbordanteError, Result};
use crate::io::csv::CsvData;
use crate::model::bitset::{FxMap, FxSet};

type AttributeList = Vec<usize>;
type CandidateSets = FxMap<AttributeList, FxSet<AttributeList>>;
type DependencyMap = FxMap<AttributeList, FxSet<AttributeList>>;

/// Configuration for the [`OrderEngine`].
#[derive(Debug, Clone, Default)]
pub struct OrderConfig {
    /// Optional maximum LHS attribute list length (`None` = unlimited, matching upstream).
    pub max_lhs: Option<usize>,
    /// Optional maximum lattice level `|lhs| + |rhs|` (`None` = unlimited, matching upstream).
    pub max_level: Option<usize>,
}

impl OrderConfig {
    /// Validates configuration parameters.
    ///
    /// # Errors
    ///
    /// Returns [`DesbordanteError::InvalidConfig`] if `max_lhs` or `max_level` is `Some(0)`.
    pub fn validate(&self) -> Result<()> {
        if self.max_lhs == Some(0) {
            return Err(DesbordanteError::InvalidConfig(
                "ORDER config error: max_lhs must be >= 1 when specified.".to_string(),
            ));
        }
        if self.max_level == Some(0) {
            return Err(DesbordanteError::InvalidConfig(
                "ORDER config error: max_level must be >= 1 when specified.".to_string(),
            ));
        }
        Ok(())
    }
}

/// Safe Rust port of Desbordante's **ORDER** algorithm.
pub struct OrderEngine;

impl OrderEngine {
    /// Discovers minimal order dependencies from a CSV dataset.
    ///
    /// # Errors
    ///
    /// Returns [`DesbordanteError::InvalidConfig`] if `config` contains invalid bounds.
    pub fn discover(data: &CsvData, config: &OrderConfig) -> Result<Vec<OrderDependency>> {
        config.validate()?;

        let built = build_single_column_partitions(data);
        if built.non_null_rows == 0 || built.partitions.len() < 2 {
            return Ok(Vec::new());
        }

        let mut single_attributes = Vec::with_capacity(built.partitions.len());
        let mut sorted_partitions = FxMap::default();
        for (col_idx, partition) in built.partitions {
            let attr = vec![col_idx];
            single_attributes.push(attr.clone());
            sorted_partitions.insert(attr, partition);
        }

        let mut state = OrderState {
            single_attributes,
            sorted_partitions,
            candidate_sets: FxMap::default(),
            valid: FxMap::default(),
            merge_invalidated: FxMap::default(),
            non_null_rows: built.non_null_rows,
            max_lhs: config.max_lhs,
        };

        state.prune_single_eq_class_partitions();

        if state.single_attributes.len() >= 2 {
            let mut lattice = ListLattice::new(&mut state.candidate_sets, &state.single_attributes);
            while !lattice.is_empty()
                && config
                    .max_level
                    .is_none_or(|max_level| lattice.level_num() <= max_level)
            {
                state.compute_dependencies(&lattice);
                lattice.prune(&mut state.candidate_sets);
                lattice.generate_next_level(&mut state.candidate_sets);
            }
        }

        let mut ods = Vec::new();
        for (lhs, rhs_set) in state.valid {
            for rhs in rhs_set {
                ods.push(OrderDependency::new(lhs.clone(), rhs));
            }
        }
        ods.sort();
        Ok(ods)
    }
}

struct ListLattice {
    lattice_level: BTreeSet<AttributeList>,
    level_num: usize,
}

impl ListLattice {
    fn new(candidate_sets: &mut CandidateSets, single_attributes: &[AttributeList]) -> Self {
        let mut lattice_level = BTreeSet::new();
        for single in single_attributes {
            lattice_level.insert(single.clone());
            let mut rhs_set = FxSet::default();
            for other in single_attributes {
                if other != single {
                    rhs_set.insert(other.clone());
                }
            }
            candidate_sets.insert(single.clone(), rhs_set);
        }
        Self {
            lattice_level,
            level_num: 1,
        }
    }

    fn level_num(&self) -> usize {
        self.level_num
    }

    fn is_empty(&self) -> bool {
        self.lattice_level.is_empty()
    }

    fn obtain_candidates(node: &[usize]) -> Vec<(AttributeList, AttributeList)> {
        if node.len() <= 1 {
            return Vec::new();
        }
        (1..node.len())
            .map(|i| (node[..i].to_vec(), node[i..].to_vec()))
            .collect()
    }

    fn prune(&mut self, candidate_sets: &mut CandidateSets) {
        if self.level_num < 2 {
            return;
        }
        self.lattice_level.retain(|node| {
            (1..node.len()).any(|i| {
                candidate_sets
                    .get(&node[..i])
                    .is_some_and(|set| !set.is_empty())
            })
        });
        candidate_sets.retain(|_, rhs_set| !rhs_set.is_empty());
    }

    fn generate_next_level(&mut self, candidate_sets: &mut CandidateSets) {
        let mut prefix_blocks: FxMap<AttributeList, Vec<AttributeList>> = FxMap::default();
        for node in &self.lattice_level {
            let prefix = max_prefix(node);
            prefix_blocks.entry(prefix).or_default().push(node.clone());
        }

        let mut next_level = BTreeSet::new();
        for block in prefix_blocks.values() {
            for node in block {
                for join_node in block {
                    if node == join_node {
                        continue;
                    }
                    if let Some(&last) = join_node.last() {
                        let mut joined = node.clone();
                        joined.push(last);
                        next_level.insert(joined);
                    }
                }
            }
        }

        if self.level_num > 1 && !candidate_sets.is_empty() {
            for node in &self.lattice_level {
                candidate_sets.entry(node.clone()).or_default();
            }
        }

        self.lattice_level = next_level;
        self.level_num += 1;
    }
}

struct OrderState {
    single_attributes: Vec<AttributeList>,
    sorted_partitions: FxMap<AttributeList, SortedPartition>,
    candidate_sets: CandidateSets,
    valid: DependencyMap,
    merge_invalidated: DependencyMap,
    non_null_rows: usize,
    max_lhs: Option<usize>,
}

impl OrderState {
    /// Records `[const] ~> [other]` for constant columns (single equivalence class)
    /// and removes them from lattice expansion.
    ///
    /// Unlike upstream, all constant columns are collected before removal so
    /// multiple constant columns produce symmetric, deterministic output.
    fn prune_single_eq_class_partitions(&mut self) {
        let all_attrs = self.single_attributes.clone();
        let constants: Vec<AttributeList> = self
            .single_attributes
            .iter()
            .filter(|attr| {
                self.sorted_partitions
                    .get(attr.as_slice())
                    .is_some_and(|p| p.len() == 1)
            })
            .cloned()
            .collect();

        if constants.is_empty() {
            return;
        }

        let const_set: FxSet<usize> = constants.iter().map(|a| a[0]).collect();
        for attr in constants {
            let entry = self.valid.entry(attr.clone()).or_default();
            for other in &all_attrs {
                if *other != attr {
                    entry.insert(other.clone());
                }
            }
        }
        self.single_attributes
            .retain(|attr| !const_set.contains(&attr[0]));
    }

    fn ensure_sorted_partition(&mut self, attr_list: &[usize]) {
        if self.sorted_partitions.contains_key(attr_list) || attr_list.is_empty() {
            return;
        }
        let first = [attr_list[0]];
        let Some(mut combined) = self.sorted_partitions.get(first.as_slice()).cloned() else {
            return;
        };
        for &col_idx in &attr_list[1..] {
            let key = [col_idx];
            if let Some(other) = self.sorted_partitions.get(key.as_slice()) {
                combined.intersect(other);
            }
        }
        self.sorted_partitions.insert(attr_list.to_vec(), combined);
    }

    fn has_valid_prefix(&self, lhs: &[usize], rhs: &[usize]) -> bool {
        (1..rhs.len()).any(|i| contains_od(&self.valid, lhs, &rhs[..i]))
    }

    fn check_candidate_validity(&mut self, lhs: &[usize], rhs: &[usize]) -> ValidityType {
        let is_merge_immediately =
            (1..lhs.len()).any(|i| contains_od(&self.merge_invalidated, &lhs[..i], rhs));
        if is_merge_immediately {
            return ValidityType::Merge;
        }

        self.ensure_sorted_partition(lhs);
        if self
            .sorted_partitions
            .get(lhs)
            .is_some_and(|p| p.len() == 1)
        {
            if let Some(set) = self.candidate_sets.get_mut(lhs) {
                set.remove(rhs);
            }
            return ValidityType::Valid;
        }

        self.ensure_sorted_partition(rhs);
        match (
            self.sorted_partitions.get(lhs),
            self.sorted_partitions.get(rhs),
        ) {
            (Some(l_part), Some(r_part)) => check_for_swap(l_part, r_part),
            _ => ValidityType::Swap,
        }
    }

    fn compute_dependencies(&mut self, lattice: &ListLattice) {
        let level_num = lattice.level_num();
        if level_num < 2 {
            return;
        }

        self.update_candidate_sets(level_num);

        for node in &lattice.lattice_level {
            for (lhs, rhs) in ListLattice::obtain_candidates(node) {
                if self.max_lhs.is_some_and(|max| lhs.len() > max) {
                    continue;
                }
                if !contains_od(&self.candidate_sets, &lhs, &rhs) {
                    continue;
                }
                if self.has_valid_prefix(&lhs, &rhs) {
                    continue;
                }

                match self.check_candidate_validity(&lhs, &rhs) {
                    ValidityType::Valid => {
                        let non_minimal_by_merge = (1..lhs.len())
                            .any(|i| contains_od(&self.merge_invalidated, &lhs[..i], &rhs));
                        if non_minimal_by_merge {
                            continue;
                        }
                        self.valid
                            .entry(lhs.clone())
                            .or_default()
                            .insert(rhs.clone());
                        let lhs_unique = self
                            .sorted_partitions
                            .get(lhs.as_slice())
                            .is_some_and(|p| p.len() == self.non_null_rows);
                        if lhs_unique {
                            if let Some(set) = self.candidate_sets.get_mut(lhs.as_slice()) {
                                set.remove(rhs.as_slice());
                            }
                        }
                    }
                    ValidityType::Swap => {
                        if let Some(set) = self.candidate_sets.get_mut(lhs.as_slice()) {
                            set.remove(rhs.as_slice());
                        }
                    }
                    ValidityType::Merge => {
                        self.merge_invalidated.entry(lhs).or_default().insert(rhs);
                    }
                }
            }
        }

        self.merge_prune(level_num);
    }

    fn extend(&self, lhs: &[usize], rhs: &[usize]) -> Vec<AttributeList> {
        let mut extended = Vec::new();
        for single in &self.single_attributes {
            let col = single[0];
            if !lhs.contains(&col) && !rhs.contains(&col) {
                let mut next = rhs.to_vec();
                next.push(col);
                extended.push(next);
            }
        }
        extended
    }

    fn is_minimal(&self, attrs: &[usize]) -> bool {
        for (lhs, rhs_set) in &self.valid {
            for rhs in rhs_set {
                let Some(rhs_pos) = find_subslice(attrs, rhs) else {
                    continue;
                };
                if find_subslice(&attrs[rhs_pos + rhs.len()..], lhs).is_some() {
                    return false;
                }
                if lhs.len() <= rhs_pos && &attrs[rhs_pos - lhs.len()..rhs_pos] == lhs.as_slice() {
                    return false;
                }
            }
        }
        true
    }

    fn extended_rhs_is_prunable(&self, lhs: &[usize], extended_rhs: &[usize]) -> bool {
        let lhs_max_prefix = max_prefix(lhs);
        let has_valid_prefix = (1..extended_rhs.len())
            .any(|i| contains_od(&self.valid, &lhs_max_prefix, &extended_rhs[..i]));
        !has_valid_prefix && !contains_od(&self.candidate_sets, &lhs_max_prefix, extended_rhs)
    }

    fn update_candidate_sets(&mut self, level_num: usize) {
        if level_num < 3 {
            return;
        }
        let mut next_candidates: CandidateSets = FxMap::default();
        for (lhs, rhs_set) in &self.candidate_sets {
            if self.max_lhs.is_some_and(|max| lhs.len() > max) {
                continue;
            }
            let mut next_rhs = FxSet::default();
            if lhs.len() != level_num - 1 {
                for rhs in rhs_set {
                    if contains_od(&self.valid, lhs, rhs) {
                        continue;
                    }
                    for extended in self.extend(lhs, rhs) {
                        if lhs.len() > 1 && self.extended_rhs_is_prunable(lhs, &extended) {
                            continue;
                        }
                        if !self.is_minimal(&extended) {
                            continue;
                        }
                        next_rhs.insert(extended);
                    }
                }
            } else if self.is_minimal(lhs) {
                let lhs_max_prefix = max_prefix(lhs);
                if let Some(prefix_rhs_set) = self.candidate_sets.get(&lhs_max_prefix) {
                    for rhs in prefix_rhs_set {
                        if are_disjoint(lhs, rhs) {
                            next_rhs.insert(rhs.clone());
                        }
                    }
                }
            }
            if !next_rhs.is_empty() {
                next_candidates.insert(lhs.clone(), next_rhs);
            }
        }
        self.candidate_sets = next_candidates;
    }

    fn merge_prune(&mut self, level_num: usize) {
        if level_num < 3 {
            return;
        }
        let lhs_keys: Vec<AttributeList> = self
            .candidate_sets
            .keys()
            .filter(|lhs| lhs.len() > 1)
            .cloned()
            .collect();
        for lhs in lhs_keys {
            let lhs_max_prefix = max_prefix(&lhs);
            let to_remove: Vec<AttributeList> = self
                .candidate_sets
                .get(lhs.as_slice())
                .into_iter()
                .flat_map(|set| set.iter())
                .filter(|rhs| {
                    if !contains_od(&self.merge_invalidated, &lhs_max_prefix, rhs) {
                        return false;
                    }
                    let has_extension =
                        self.candidate_sets
                            .get(&lhs_max_prefix)
                            .is_some_and(|prefix_cands| {
                                prefix_cands.iter().any(|other_rhs| {
                                    !other_rhs.is_empty()
                                        && &other_rhs[..other_rhs.len() - 1] == rhs.as_slice()
                                })
                            });
                    !has_extension
                })
                .cloned()
                .collect();
            if let Some(set) = self.candidate_sets.get_mut(lhs.as_slice()) {
                for rhs in to_remove {
                    set.remove(rhs.as_slice());
                }
            }
        }
    }
}

fn max_prefix(attrs: &[usize]) -> AttributeList {
    if attrs.len() <= 1 {
        Vec::new()
    } else {
        attrs[..attrs.len() - 1].to_vec()
    }
}

fn contains_od(map: &DependencyMap, lhs: &[usize], rhs: &[usize]) -> bool {
    map.get(lhs).is_some_and(|set| set.contains(rhs))
}

fn are_disjoint(a: &[usize], b: &[usize]) -> bool {
    a.iter().all(|attr| !b.contains(attr))
}

fn find_subslice(haystack: &[usize], needle: &[usize]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}
