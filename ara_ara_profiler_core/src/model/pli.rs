//! Contiguous Struct-of-Arrays (SoA) Position List Index (PLI) and zero-alloc `ProbeArena`.

use crate::model::bitset::FxMap;

/// Sentinel value ID representing singleton (unique) tuples in a probing table.
pub const SINGLETON_VALUE_ID: u32 = 0;

/// Reusable scratch workspace for zero-allocation PLI intersections and probes.
#[derive(Debug)]
pub struct ProbeArena {
    probing_buf: Vec<u32>,
    stamps: Vec<u32>,
    heads: Vec<u32>,
    counts: Vec<u32>,
    next: Vec<u32>,
    touched: Vec<u32>,
    generation: u32,
}

impl ProbeArena {
    /// Creates an arena sized for a relation of `num_rows` tuples.
    pub fn new(num_rows: usize) -> Self {
        let cap = num_rows.saturating_add(1);
        Self {
            probing_buf: vec![SINGLETON_VALUE_ID; num_rows],
            stamps: vec![0; cap],
            heads: vec![0; cap],
            counts: vec![0; cap],
            next: vec![u32::MAX; num_rows],
            touched: Vec::with_capacity(num_rows.min(1024)),
            generation: 1,
        }
    }

    #[inline]
    fn bump_gen(&mut self) -> u32 {
        let g = self.generation;
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.stamps.fill(0);
            self.generation = 1;
        }
        g
    }

    /// Intersects `a` and `b` using reusable scratch buffers.
    pub fn intersect(&mut self, a: &PositionListIndex, b: &PositionListIndex) -> PositionListIndex {
        debug_assert_eq!(a.relation_size, b.relation_size);
        let (probe_src, table_src) = if a.size() > b.size() { (b, a) } else { (a, b) };

        if let Some(cached) = table_src.cached_probing_table() {
            return self.probe_slice(probe_src, cached);
        }

        self.probing_buf.fill(SINGLETON_VALUE_ID);
        for (i, cluster) in table_src.iter_clusters().enumerate() {
            let cid = (i as u32) + 1;
            for &pos in cluster {
                self.probing_buf[pos as usize] = cid;
            }
        }
        let mut temp_buf = std::mem::take(&mut self.probing_buf);
        let res = self.probe_slice(probe_src, &temp_buf);
        temp_buf.clear();
        temp_buf.resize(probe_src.relation_size, SINGLETON_VALUE_ID);
        self.probing_buf = temp_buf;
        res
    }

    /// Refines `source` against `probing_table` without hash tables.
    pub fn probe_slice(
        &mut self,
        source: &PositionListIndex,
        probing_table: &[u32],
    ) -> PositionListIndex {
        let mut new_data = Vec::with_capacity(source.total_clustered_rows);
        let mut new_offsets = Vec::with_capacity(source.num_non_singleton_clusters() + 1);
        new_offsets.push(0);
        let mut new_nep = 0u64;

        for cluster in source.iter_clusters() {
            let gen = self.bump_gen();
            self.touched.clear();

            for &pos in cluster {
                let Some(&val_id) = probing_table.get(pos as usize) else {
                    continue;
                };
                if val_id == SINGLETON_VALUE_ID {
                    continue;
                }
                let vi = val_id as usize;
                let pi = pos as usize;
                if self.stamps[vi] != gen {
                    self.stamps[vi] = gen;
                    self.heads[vi] = pos;
                    self.counts[vi] = 1;
                    self.next[pi] = u32::MAX;
                    self.touched.push(val_id);
                } else {
                    self.next[pi] = self.heads[vi];
                    self.heads[vi] = pos;
                    self.counts[vi] += 1;
                }
            }

            for &val_id in &self.touched {
                let vi = val_id as usize;
                let cnt = self.counts[vi];
                if cnt <= 1 {
                    continue;
                }
                new_nep += calculate_nep(cnt as usize);
                let mut cur = self.heads[vi];
                while cur != u32::MAX {
                    new_data.push(cur);
                    cur = self.next[cur as usize];
                }
                new_offsets.push(new_data.len() as u32);
            }
        }

        let total_clustered_rows = new_data.len();
        PositionListIndex {
            data: new_data,
            offsets: new_offsets,
            relation_size: source.relation_size,
            total_clustered_rows,
            nep: new_nep,
            probing_table: None,
        }
    }

    /// Counts non-singleton frequencies within `cluster` into `out`.
    #[inline]
    pub fn count_frequencies(
        &mut self,
        cluster: &[u32],
        probing_table: &[u32],
        out: &mut Vec<u32>,
    ) -> usize {
        let gen = self.bump_gen();
        out.clear();
        let mut singletons = 0usize;
        for &pos in cluster {
            let val = probing_table[pos as usize];
            if val == SINGLETON_VALUE_ID {
                singletons += 1;
                continue;
            }
            let vi = val as usize;
            if self.stamps[vi] != gen {
                self.stamps[vi] = gen;
                self.counts[vi] = 1;
                out.push(val);
            } else {
                self.counts[vi] += 1;
            }
        }
        singletons
    }

    /// Returns count for `val_id` from the last [`Self::count_frequencies`] call.
    #[inline]
    pub fn freq_of(&self, val_id: u32) -> u32 {
        self.counts[val_id as usize]
    }
}

/// Stripped partition storing all non-singleton equivalence classes contiguously (SoA).
#[derive(Debug, Clone)]
pub struct PositionListIndex {
    data: Vec<u32>,
    offsets: Vec<u32>,
    relation_size: usize,
    total_clustered_rows: usize,
    nep: u64,
    probing_table: Option<Vec<u32>>,
}

impl PositionListIndex {
    /// Builds a PLI from a column of integer value IDs.
    pub fn from_values(values: &[u32]) -> Self {
        let relation_size = values.len();
        let mut groups: FxMap<u32, Vec<u32>> = FxMap::default();
        for (pos, &val_id) in values.iter().enumerate() {
            groups.entry(val_id).or_default().push(pos as u32);
        }

        let mut clusters: Vec<Vec<u32>> = groups.into_values().filter(|c| c.len() > 1).collect();
        clusters.sort_unstable_by_key(|c| c[0]);

        let total_clustered_rows: usize = clusters.iter().map(Vec::len).sum();
        let mut data = Vec::with_capacity(total_clustered_rows);
        let mut offsets = Vec::with_capacity(clusters.len() + 1);
        offsets.push(0);
        let mut nep = 0u64;

        for cluster in clusters {
            nep += calculate_nep(cluster.len());
            data.extend_from_slice(&cluster);
            offsets.push(data.len() as u32);
        }

        Self {
            data,
            offsets,
            relation_size,
            total_clustered_rows,
            nep,
            probing_table: None,
        }
    }

    /// Computes and caches the probing table (`0` = singleton, `1..=k` = cluster ID).
    pub fn cache_probing_table(&mut self) {
        if self.probing_table.is_none() {
            self.probing_table = Some(self.build_probing_table());
        }
    }

    /// Builds a fresh probing table or clones the cached one.
    pub fn build_probing_table(&self) -> Vec<u32> {
        if let Some(cached) = &self.probing_table {
            return cached.clone();
        }
        let mut table = vec![SINGLETON_VALUE_ID; self.relation_size];
        for (i, cluster) in self.iter_clusters().enumerate() {
            let cid = (i as u32) + 1;
            for &pos in cluster {
                table[pos as usize] = cid;
            }
        }
        table
    }

    /// Returns cached probing table slice, if materialized.
    #[inline]
    pub fn cached_probing_table(&self) -> Option<&[u32]> {
        self.probing_table.as_deref()
    }

    /// Convenience intersection creating a temporary [`ProbeArena`].
    pub fn intersect(&self, other: &Self) -> Self {
        let mut arena = ProbeArena::new(self.relation_size);
        arena.intersect(self, other)
    }

    /// Iterates over non-singleton clusters as contiguous slices.
    #[inline]
    pub fn iter_clusters(&self) -> impl Iterator<Item = &[u32]> + '_ {
        self.offsets
            .windows(2)
            .map(move |w| &self.data[w[0] as usize..w[1] as usize])
    }

    /// Materializes clusters as `Vec<Vec<u32>>`.
    pub fn clusters(&self) -> Vec<Vec<u32>> {
        self.iter_clusters().map(|s| s.to_vec()).collect()
    }

    /// Number of non-singleton clusters.
    #[inline]
    pub fn num_non_singleton_clusters(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    /// Total number of clusters (non-singleton + singleton rows).
    #[inline]
    pub fn num_clusters(&self) -> usize {
        self.num_non_singleton_clusters() + self.relation_size - self.total_clustered_rows
    }

    /// Total rows inside non-singleton clusters.
    #[inline]
    pub fn size(&self) -> usize {
        self.total_clustered_rows
    }

    /// Total relation rows.
    #[inline]
    pub fn relation_size(&self) -> usize {
        self.relation_size
    }

    /// Number of equivalent tuple pairs.
    #[inline]
    pub fn nep(&self) -> u64 {
        self.nep
    }

    /// Shannon entropy `H(X)` in nats (computed lazily).
    pub fn entropy(&self) -> f64 {
        if self.relation_size == 0 {
            return 0.0;
        }
        let n_f = self.relation_size as f64;
        let key_gap: f64 = self
            .iter_clusters()
            .map(|c| {
                let sz = c.len() as f64;
                sz * sz.ln()
            })
            .sum();
        n_f.ln() - key_gap / n_f
    }

    /// Returns `true` if all values are identical (or `<= 1` rows).
    #[inline]
    pub fn is_constant(&self) -> bool {
        self.relation_size <= 1
            || (self.num_non_singleton_clusters() == 1
                && self.total_clustered_rows == self.relation_size)
    }

    /// Returns `true` if every row value is unique.
    #[inline]
    pub fn all_values_unique(&self) -> bool {
        self.num_non_singleton_clusters() == 0
    }
}

/// Number of unordered pairs within a cluster of size `n`.
#[inline]
pub fn calculate_nep(n: usize) -> u64 {
    let n = n as u64;
    n.saturating_mul(n.saturating_sub(1)) / 2
}
