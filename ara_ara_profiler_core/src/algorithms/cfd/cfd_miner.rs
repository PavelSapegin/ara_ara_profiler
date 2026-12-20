//! Safe Rust **CFDMiner** exact constant CFD discovery algorithm.
//!
//! Port of Desbordante's `algos::cfd::CFDMiner`, `algos::cfd::GCGrowth`, and
//! the minimal `CFDRelationData` model types. Uses an arena-backed prefix tree
//! with fully iterative closure and generator traversal so wide schemas never
//! risk stack overflow or `unsafe` pointers.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::algorithms::cfd::Cfd;
use crate::error::{DesbordanteError, Result};
use crate::io::csv::CsvData;
use crate::model::bitset::FxMap;

type Item = u32;
type Itemset = Vec<Item>;

/// Configuration mirroring Desbordante's `CFDMiner` options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CfdMinerConfig {
    /// Minimum tuple support count (`cfd_minsup`, default `1`).
    pub min_support: usize,
    /// Maximum LHS size (`cfd_max_lhs`, default `usize::MAX`).
    pub max_lhs: usize,
}

impl Default for CfdMinerConfig {
    fn default() -> Self {
        Self {
            min_support: 1,
            max_lhs: usize::MAX,
        }
    }
}

impl CfdMinerConfig {
    /// Validates configuration parameters before mining.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::InvalidConfig`] if `min_support` or
    /// `max_lhs` is zero.
    pub fn validate(&self) -> Result<()> {
        if self.min_support == 0 {
            return Err(DesbordanteError::InvalidConfig(
                "Minimum support must be not less than 1.".to_string(),
            ));
        }
        if self.max_lhs == 0 {
            return Err(DesbordanteError::InvalidConfig(
                "Maximum LHS size must be greater than 0.".to_string(),
            ));
        }
        Ok(())
    }
}

/// Exact constant CFD discovery engine mirroring `algos::cfd::CFDMiner`.
pub struct CfdMinerEngine;

impl CfdMinerEngine {
    /// Discovers all minimal exact constant CFDs holding on `data` under `config`.
    ///
    /// String values are matched verbatim (including empty strings and literal
    /// null markers such as `"NULL"` or `"?"`), matching upstream
    /// `CFDRelationData::CreateFrom`. Rows whose column count differs from
    /// `data.headers.len()` are skipped, matching upstream behavior.
    ///
    /// Returns an empty `Vec` when there are no valid rows or when the number of
    /// valid rows is smaller than `config.min_support`.
    ///
    /// # Errors
    /// Returns [`DesbordanteError::EmptyDataset`] if `data.headers` is empty,
    /// or [`DesbordanteError::InvalidConfig`] if `config` has a zero bound or
    /// the distinct `(column, value)` count exceeds `u32::MAX`.
    pub fn discover(data: &CsvData, config: &CfdMinerConfig) -> Result<Vec<Cfd>> {
        config.validate()?;
        if data.headers.is_empty() {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty .csv file: CFD mining is meaningless.".to_string(),
            ));
        }

        let relation = CfdRelation::from_csv(data)?;
        if relation.rows.len() < config.min_support {
            return Ok(Vec::new());
        }

        let mined = mine_generators(&relation, config.min_support, config.max_lhs);

        let mut cfds = Vec::new();
        for (lhs, &(closure_id, support)) in &mined.gen_to_info {
            let mut rhs = sorted_difference(&mined.closures[closure_id], lhs);
            if rhs.is_empty() {
                continue;
            }
            if !lhs.is_empty() {
                let mut subset = lhs[1..].to_vec();
                for index in 0..lhs.len() {
                    if rhs.is_empty() {
                        break;
                    }
                    if index != 0 {
                        subset[index - 1] = lhs[index - 1];
                    }
                    if let Some(&(subset_closure_id, _)) = mined.gen_to_info.get(&subset) {
                        sorted_retain_difference(&mut rhs, &mined.closures[subset_closure_id]);
                    }
                }
            }
            for item in rhs {
                cfds.push(build_cfd(&relation, lhs, item, support));
            }
        }

        cfds.sort_by(|a, b| {
            a.lhs_columns
                .cmp(&b.lhs_columns)
                .then_with(|| a.lhs_patterns.cmp(&b.lhs_patterns))
                .then_with(|| a.rhs_column.cmp(&b.rhs_column))
                .then_with(|| a.rhs_pattern.cmp(&b.rhs_pattern))
        });

        Ok(cfds)
    }
}

struct ItemInfo {
    attr: usize,
    value: String,
    frequency: usize,
}

struct CfdRelation {
    items: Vec<ItemInfo>,
    rows: Vec<Vec<Item>>,
}

impl CfdRelation {
    fn from_csv(data: &CsvData) -> Result<Self> {
        let num_cols = data.headers.len();
        let mut dicts: Vec<FxMap<&str, Item>> = (0..num_cols).map(|_| FxMap::default()).collect();
        let mut items: Vec<ItemInfo> = Vec::new();
        let mut rows: Vec<Vec<Item>> = Vec::with_capacity(data.rows.len());

        for row in &data.rows {
            if row.len() != num_cols {
                continue;
            }
            let mut encoded = Vec::with_capacity(num_cols);
            for (col, cell) in row.iter().enumerate() {
                let item = if let Some(&existing) = dicts[col].get(cell.as_str()) {
                    existing
                } else {
                    let id = u32::try_from(items.len()).map_err(|_| {
                        DesbordanteError::InvalidConfig(
                            "Distinct (column, value) count exceeds u32::MAX.".to_string(),
                        )
                    })?;
                    items.push(ItemInfo {
                        attr: col,
                        value: cell.clone(),
                        frequency: 0,
                    });
                    dicts[col].insert(cell.as_str(), id);
                    id
                };
                items[item as usize].frequency += 1;
                encoded.push(item);
            }
            rows.push(encoded);
        }

        Ok(Self { items, rows })
    }
}

struct TreeNode {
    item: Item,
    parent: Option<usize>,
    support: usize,
    terminal_count: usize,
    children: FxMap<Item, usize>,
}

struct GcTree {
    nodes: Vec<TreeNode>,
    headers: FxMap<Item, Vec<usize>>,
    frequent_items: Vec<Item>,
}

impl GcTree {
    fn build(relation: &CfdRelation, min_support: usize) -> Self {
        let mut frequent_items = Vec::new();
        for (idx, info) in relation.items.iter().enumerate() {
            if info.frequency >= min_support {
                frequent_items.push(idx as Item);
            }
        }

        let mut nodes = vec![TreeNode {
            item: 0,
            parent: None,
            support: 0,
            terminal_count: 0,
            children: FxMap::default(),
        }];
        let mut headers: FxMap<Item, Vec<usize>> = FxMap::default();
        let mut sorted_row = Vec::new();

        for row in &relation.rows {
            sorted_row.clear();
            sorted_row.extend(
                row.iter()
                    .copied()
                    .filter(|&item| relation.items[item as usize].frequency >= min_support),
            );
            sorted_row.sort_unstable();
            sorted_row.dedup();

            let mut current = 0usize;
            nodes[current].support += 1;
            for &item in &sorted_row {
                let next = if let Some(&child) = nodes[current].children.get(&item) {
                    child
                } else {
                    let child_idx = nodes.len();
                    nodes.push(TreeNode {
                        item,
                        parent: Some(current),
                        support: 0,
                        terminal_count: 0,
                        children: FxMap::default(),
                    });
                    nodes[current].children.insert(item, child_idx);
                    headers.entry(item).or_default().push(child_idx);
                    child_idx
                };
                current = next;
                nodes[current].support += 1;
            }
            nodes[current].terminal_count += 1;
        }

        Self {
            nodes,
            headers,
            frequent_items,
        }
    }

    fn get_path(&self, node_idx: usize) -> Itemset {
        let mut path = Vec::new();
        let mut cur = node_idx;
        while cur != 0 {
            path.push(self.nodes[cur].item);
            match self.nodes[cur].parent {
                Some(parent) => cur = parent,
                None => break,
            }
        }
        path.reverse();
        path
    }

    fn find_extensions(
        &self,
        matching_nodes: &[usize],
        extension_item: Item,
    ) -> BTreeMap<Item, Vec<usize>> {
        let mut extensions: BTreeMap<Item, Vec<usize>> = BTreeMap::new();
        for &node_idx in matching_nodes {
            let mut ancestor = self.nodes[node_idx].parent;
            while let Some(anc_idx) = ancestor {
                if anc_idx == 0 {
                    break;
                }
                let anc_item = self.nodes[anc_idx].item;
                if anc_item < extension_item {
                    extensions.entry(anc_item).or_default().push(node_idx);
                }
                ancestor = self.nodes[anc_idx].parent;
            }
        }
        extensions
    }

    fn compute_closure(&self, tree_nodes: &[usize]) -> Itemset {
        let mut closure = Vec::new();
        let mut initialized = false;
        let mut stack = tree_nodes.to_vec();

        while let Some(node_idx) = stack.pop() {
            let node = &self.nodes[node_idx];
            if node.terminal_count != 0 {
                let path = self.get_path(node_idx);
                if !initialized {
                    closure = path;
                    initialized = true;
                } else {
                    sorted_intersection_in_place(&mut closure, &path);
                }
                if closure.is_empty() {
                    return closure;
                }
            }
            for &child_idx in node.children.values() {
                stack.push(child_idx);
            }
        }

        closure
    }
}

struct MinedGenerators {
    closures: Vec<Itemset>,
    gen_to_info: FxMap<Itemset, (usize, usize)>,
}

struct GrowthTask {
    prefix: Itemset,
    extension_item: Item,
    matching_nodes: Vec<usize>,
}

fn mine_generators(relation: &CfdRelation, min_support: usize, max_lhs: usize) -> MinedGenerators {
    let mut tree = GcTree::build(relation, min_support);
    let mut closures: Vec<Itemset> = Vec::new();
    let mut closure_to_id: FxMap<Itemset, usize> = FxMap::default();
    let mut gen_to_info: FxMap<Itemset, (usize, usize)> = FxMap::default();

    let root_closure = tree.compute_closure(&[0]);
    let root_closure_id = intern_closure(root_closure, &mut closures, &mut closure_to_id);
    gen_to_info.insert(Vec::new(), (root_closure_id, relation.rows.len()));

    let mut tasks = Vec::with_capacity(tree.frequent_items.len());
    for &item in tree.frequent_items.iter().rev() {
        let matching_nodes = tree.headers.remove(&item).unwrap_or_default();
        tasks.push(GrowthTask {
            prefix: Vec::new(),
            extension_item: item,
            matching_nodes,
        });
    }

    while let Some(task) = tasks.pop() {
        let mut candidate = Vec::with_capacity(task.prefix.len() + 1);
        candidate.push(task.extension_item);
        candidate.extend_from_slice(&task.prefix);

        let support: usize = task
            .matching_nodes
            .iter()
            .map(|&node_idx| tree.nodes[node_idx].support)
            .sum();
        if !is_generator(&candidate, support, min_support, &gen_to_info) {
            continue;
        }

        let closure = tree.compute_closure(&task.matching_nodes);
        let closure_id = intern_closure(closure, &mut closures, &mut closure_to_id);
        gen_to_info.insert(candidate.clone(), (closure_id, support));

        if candidate.len() >= max_lhs {
            continue;
        }

        let extensions = tree.find_extensions(&task.matching_nodes, task.extension_item);
        for (ext_item, ext_nodes) in extensions.into_iter().rev() {
            tasks.push(GrowthTask {
                prefix: candidate.clone(),
                extension_item: ext_item,
                matching_nodes: ext_nodes,
            });
        }
    }

    MinedGenerators {
        closures,
        gen_to_info,
    }
}

fn intern_closure(
    closure: Itemset,
    closures: &mut Vec<Itemset>,
    closure_to_id: &mut FxMap<Itemset, usize>,
) -> usize {
    if let Some(&id) = closure_to_id.get(&closure) {
        return id;
    }
    let id = closures.len();
    closure_to_id.insert(closure.clone(), id);
    closures.push(closure);
    id
}

fn is_generator(
    candidate: &[Item],
    support: usize,
    min_support: usize,
    gen_to_info: &FxMap<Itemset, (usize, usize)>,
) -> bool {
    if support < min_support {
        return false;
    }
    let mut subset = candidate[1..].to_vec();
    for index in 0..candidate.len() {
        if index != 0 {
            subset[index - 1] = candidate[index - 1];
        }
        match gen_to_info.get(&subset) {
            Some(&(_, parent_support)) if parent_support > support => {}
            _ => return false,
        }
    }
    true
}

fn build_cfd(relation: &CfdRelation, lhs: &[Item], rhs: Item, support: usize) -> Cfd {
    let mut lhs_pairs: Vec<(usize, &str)> = lhs
        .iter()
        .map(|&item| {
            let info = &relation.items[item as usize];
            (info.attr, info.value.as_str())
        })
        .collect();
    lhs_pairs.sort_unstable_by_key(|&(attr, _)| attr);

    let mut lhs_columns = Vec::with_capacity(lhs_pairs.len());
    let mut lhs_patterns = Vec::with_capacity(lhs_pairs.len());
    for (attr, value) in lhs_pairs {
        lhs_columns.push(attr);
        lhs_patterns.push(Some(value.to_string()));
    }

    let rhs_info = &relation.items[rhs as usize];
    Cfd::new(
        lhs_columns,
        lhs_patterns,
        rhs_info.attr,
        Some(rhs_info.value.clone()),
        support,
        1.0,
    )
}

fn sorted_intersection_in_place(acc: &mut Vec<Item>, other: &[Item]) {
    let (mut read, mut write, mut j) = (0, 0, 0);
    while read < acc.len() && j < other.len() {
        match acc[read].cmp(&other[j]) {
            Ordering::Less => read += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                acc[write] = acc[read];
                write += 1;
                read += 1;
                j += 1;
            }
        }
    }
    acc.truncate(write);
}

fn sorted_difference(a: &[Item], b: &[Item]) -> Vec<Item> {
    let mut out = Vec::with_capacity(a.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            Ordering::Less => {
                out.push(a[i]);
                i += 1;
            }
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                i += 1;
                j += 1;
            }
        }
    }
    out.extend_from_slice(&a[i..]);
    out
}

fn sorted_retain_difference(target: &mut Vec<Item>, excluded: &[Item]) {
    let (mut read, mut write, mut j) = (0, 0, 0);
    while read < target.len() && j < excluded.len() {
        match target[read].cmp(&excluded[j]) {
            Ordering::Less => {
                target[write] = target[read];
                write += 1;
                read += 1;
            }
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                read += 1;
                j += 1;
            }
        }
    }
    if read < target.len() {
        let remaining = target.len() - read;
        target.copy_within(read.., write);
        write += remaining;
    }
    target.truncate(write);
}
