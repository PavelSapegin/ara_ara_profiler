//! Safe Rust **Apriori** association rule miner using vertical TID bitsets.
//!
//! Produces mathematically identical frequent itemsets, association rules,
//! supports, and confidences as Desbordante's `algos::Apriori`, while
//! replacing the `CandidateHashTree` traversal with cache-friendly word-level
//! `u64` TID-bitset intersections and hardware `popcnt` (`count_ones`).

use crate::algorithms::ar::AssociationRule;
use crate::error::{DesbordanteError, Result};
use crate::model::bitset::FxMap;
use crate::model::transaction::TransactionalData;

/// Configuration mirroring Desbordante's `Apriori` thresholds.
#[derive(Debug, Clone)]
pub struct AprioriConfig {
    /// Minimum support threshold in `[0.0, 1.0]`.
    pub min_support: f64,
    /// Minimum confidence threshold in `[0.0, 1.0]`.
    pub min_confidence: f64,
}

impl Default for AprioriConfig {
    fn default() -> Self {
        Self {
            min_support: 0.1,
            min_confidence: 0.5,
        }
    }
}

impl AprioriConfig {
    /// Validates threshold ranges.
    pub fn validate(&self) -> Result<()> {
        if !(0.0..=1.0).contains(&self.min_support) {
            return Err(DesbordanteError::InvalidConfig(
                "min_support must be in [0.0, 1.0]".to_string(),
            ));
        }
        if !(0.0..=1.0).contains(&self.min_confidence) {
            return Err(DesbordanteError::InvalidConfig(
                "min_confidence must be in [0.0, 1.0]".to_string(),
            ));
        }
        Ok(())
    }
}

/// Discovered frequent itemset with its support score.
#[derive(Debug, Clone, PartialEq)]
pub struct FrequentItemset {
    /// Sorted item names.
    pub items: Vec<String>,
    /// Support in `[0.0, 1.0]`.
    pub support: f64,
}

/// Output bundle containing both frequent itemsets and association rules.
#[derive(Debug, Clone)]
pub struct AprioriOutput {
    /// All frequent itemsets with `support >= min_support`.
    pub frequent_itemsets: Vec<FrequentItemset>,
    /// All association rules with `confidence >= min_confidence`.
    pub rules: Vec<AssociationRule>,
}

/// Apriori association rule mining engine mirroring `algos::Apriori`.
pub struct AprioriEngine;

impl AprioriEngine {
    /// Discovers frequent itemsets and association rules over `data`.
    ///
    /// # Errors
    /// Returns an error if thresholds are outside `[0.0, 1.0]` or `data` is empty.
    pub fn discover(data: &TransactionalData, config: &AprioriConfig) -> Result<AprioriOutput> {
        config.validate()?;
        let n_tx = data.num_transactions();
        if n_tx == 0 {
            return Err(DesbordanteError::EmptyDataset(
                "Got an empty dataset: AR mining is meaningless.".to_string(),
            ));
        }
        let n_items = data.universe_size();
        let n_words = n_tx.div_ceil(64);
        let n_tx_f = n_tx as f64;

        // Build vertical TID bitsets for each item.
        let mut item_tids: Vec<Vec<u64>> = (0..n_items).map(|_| vec![0u64; n_words]).collect();
        for (tx_idx, tx) in data.transactions.iter().enumerate() {
            let word = tx_idx / 64;
            let bit = 1u64 << (tx_idx % 64);
            for &item_id in tx {
                item_tids[item_id as usize][word] |= bit;
            }
        }

        // Level 1 frequent itemsets.
        let mut support_map: FxMap<Vec<u32>, f64> = FxMap::default();
        let mut current_level: Vec<(Vec<u32>, Vec<u64>, f64)> = Vec::new();
        for (item_id, bits) in item_tids.into_iter().enumerate() {
            let cnt = popcnt(&bits);
            let sup = (cnt as f64) / n_tx_f;
            if sup >= config.min_support {
                let items = vec![item_id as u32];
                support_map.insert(items.clone(), sup);
                current_level.push((items, bits, sup));
            }
        }

        // Level-wise Apriori expansion with vertical bitset intersections.
        let mut all_levels: Vec<Vec<(Vec<u32>, f64)>> = Vec::new();
        let mut scratch = vec![0u64; n_words];

        while !current_level.is_empty() {
            all_levels.push(
                current_level
                    .iter()
                    .map(|(it, _, s)| (it.clone(), *s))
                    .collect(),
            );

            let prev_set: FxMap<&[u32], ()> = current_level
                .iter()
                .map(|(it, _, _)| (it.as_slice(), ()))
                .collect();
            let mut next_level: Vec<(Vec<u32>, Vec<u64>, f64)> = Vec::new();
            let k = current_level[0].0.len();

            for i in 0..current_level.len() {
                let (ref a_items, ref a_bits, _) = current_level[i];
                for (b_items, b_bits, _) in &current_level[(i + 1)..] {
                    if a_items[..k - 1] != b_items[..k - 1] {
                        break;
                    }
                    let mut cand = Vec::with_capacity(k + 1);
                    cand.extend_from_slice(a_items);
                    cand.push(b_items[k - 1]);

                    // Downward-closure pruning: all k-subsets must be frequent.
                    let mut pruned = false;
                    let mut sub = Vec::with_capacity(k);
                    for skip in 0..(k - 1) {
                        sub.clear();
                        for (idx, &v) in cand.iter().enumerate() {
                            if idx != skip {
                                sub.push(v);
                            }
                        }
                        if !prev_set.contains_key(sub.as_slice()) {
                            pruned = true;
                            break;
                        }
                    }
                    if pruned {
                        continue;
                    }

                    let cnt = intersect_popcnt(a_bits, b_bits, &mut scratch);
                    let sup = (cnt as f64) / n_tx_f;
                    if sup >= config.min_support {
                        support_map.insert(cand.clone(), sup);
                        next_level.push((cand, scratch.clone(), sup));
                    }
                }
            }
            current_level = next_level;
        }

        // Convert frequent itemsets to named output.
        let mut frequent_itemsets = Vec::with_capacity(support_map.len());
        for level in &all_levels {
            for (ids, sup) in level {
                let mut names: Vec<String> = ids
                    .iter()
                    .map(|&id| data.item_universe[id as usize].clone())
                    .collect();
                names.sort();
                frequent_itemsets.push(FrequentItemset {
                    items: names,
                    support: *sup,
                });
            }
        }
        frequent_itemsets.sort_by(|a, b| a.items.cmp(&b.items));

        // Generate association rules (matching ARAlgorithm::GenerateRulesFrom).
        let mut rules = Vec::new();
        for level in all_levels.iter().skip(1) {
            for (itemset, sup) in level {
                generate_rules_from(
                    itemset,
                    *sup,
                    config.min_confidence,
                    &support_map,
                    &data.item_universe,
                    &mut rules,
                );
            }
        }
        rules.sort_by(|a, b| a.lhs.cmp(&b.lhs).then_with(|| a.rhs.cmp(&b.rhs)));

        Ok(AprioriOutput {
            frequent_itemsets,
            rules,
        })
    }
}

#[inline]
fn popcnt(bits: &[u64]) -> u32 {
    bits.iter().map(|w| w.count_ones()).sum()
}

#[inline]
fn intersect_popcnt(a: &[u64], b: &[u64], dst: &mut [u64]) -> u32 {
    let mut total = 0u32;
    for ((out, &x), &y) in dst.iter_mut().zip(a.iter()).zip(b.iter()) {
        let v = x & y;
        *out = v;
        total += v.count_ones();
    }
    total
}

fn generate_rules_from(
    itemset: &[u32],
    support: f64,
    min_conf: f64,
    support_map: &FxMap<Vec<u32>, f64>,
    universe: &[String],
    out: &mut Vec<AssociationRule>,
) {
    let mut cur_rhs: Vec<Vec<u32>> = Vec::new();
    let mut lhs_buf = Vec::with_capacity(itemset.len());

    for &item in itemset {
        lhs_buf.clear();
        for &x in itemset {
            if x != item {
                lhs_buf.push(x);
            }
        }
        let Some(&lhs_sup) = support_map.get(lhs_buf.as_slice()) else {
            continue;
        };
        let conf = support / lhs_sup;
        if conf >= min_conf {
            push_rule(&lhs_buf, &[item], support, conf, universe, out);
            cur_rhs.push(vec![item]);
        }
    }

    while !cur_rhs.is_empty() {
        let k = cur_rhs[0].len();
        if k + 1 >= itemset.len() {
            break;
        }
        let mut next_rhs = Vec::new();
        for i in 0..cur_rhs.len() {
            for j in (i + 1)..cur_rhs.len() {
                if cur_rhs[i][..k - 1] != cur_rhs[j][..k - 1] {
                    break;
                }
                let mut rhs = Vec::with_capacity(k + 1);
                rhs.extend_from_slice(&cur_rhs[i]);
                rhs.push(cur_rhs[j][k - 1]);

                lhs_buf.clear();
                for &x in itemset {
                    if !rhs.contains(&x) {
                        lhs_buf.push(x);
                    }
                }
                let Some(&lhs_sup) = support_map.get(lhs_buf.as_slice()) else {
                    continue;
                };
                let conf = support / lhs_sup;
                if conf >= min_conf {
                    push_rule(&lhs_buf, &rhs, support, conf, universe, out);
                    next_rhs.push(rhs);
                }
            }
        }
        cur_rhs = next_rhs;
    }
}

fn push_rule(
    lhs_ids: &[u32],
    rhs_ids: &[u32],
    support: f64,
    confidence: f64,
    universe: &[String],
    out: &mut Vec<AssociationRule>,
) {
    let mut lhs: Vec<String> = lhs_ids
        .iter()
        .map(|&i| universe[i as usize].clone())
        .collect();
    let mut rhs: Vec<String> = rhs_ids
        .iter()
        .map(|&i| universe[i as usize].clone())
        .collect();
    lhs.sort();
    rhs.sort();
    out.push(AssociationRule {
        lhs,
        rhs,
        support,
        confidence,
    });
}
