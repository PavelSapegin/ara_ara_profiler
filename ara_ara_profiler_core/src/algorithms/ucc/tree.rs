//! Arena-free safe prefix trie (`UccTree`) for minimal UCC candidates.
//!
//! Direct port of Desbordante's `algos::hyucc::UCCTree` and `UCCTreeVertex`
//! using safe `Option<Box<UccNode>>` ownership instead of raw pointers.

use crate::model::bitset::ColSet;

/// Trie node storing child branches indexed by attribute ID.
#[derive(Debug, Clone)]
pub struct UccNode {
    num_attrs: usize,
    is_ucc: bool,
    children: Vec<Option<Box<UccNode>>>,
}

impl UccNode {
    fn new(num_attrs: usize, is_ucc: bool) -> Self {
        Self {
            num_attrs,
            is_ucc,
            children: Vec::new(),
        }
    }

    fn ensure_children(&mut self) {
        if self.children.is_empty() {
            self.children.resize_with(self.num_attrs, || None);
        }
    }

    fn is_obsolete(&self) -> bool {
        !self.is_ucc && self.children.iter().all(Option::is_none)
    }

    fn add_child(&mut self, pos: usize, is_ucc: bool) -> bool {
        self.ensure_children();
        if self.children[pos].is_none() {
            self.children[pos] = Some(Box::new(Self::new(self.num_attrs, is_ucc)));
            true
        } else {
            false
        }
    }

    fn get_ucc_and_generalizations(
        &self,
        ucc: &[usize],
        pos: usize,
        cur: &mut ColSet,
        out: &mut Vec<ColSet>,
    ) {
        if self.is_ucc {
            out.push(cur.clone());
        }
        if self.children.is_empty() {
            return;
        }
        for i in pos..ucc.len() {
            let attr = ucc[i];
            if let Some(child) = self.children[attr].as_deref() {
                cur.insert(attr);
                child.get_ucc_and_generalizations(ucc, i + 1, cur, out);
                cur.remove(attr);
            }
        }
    }

    fn remove_path(&mut self, ucc: &[usize], pos: usize) {
        if pos == ucc.len() {
            self.is_ucc = false;
            return;
        }
        if self.children.is_empty() {
            return;
        }
        let attr = ucc[pos];
        if let Some(child) = self.children[attr].as_deref_mut() {
            child.remove_path(ucc, pos + 1);
            if child.is_obsolete() {
                self.children[attr] = None;
            }
        }
    }

    fn has_ucc_or_generalization(&self, ucc: &[usize], pos: usize) -> bool {
        if self.is_ucc {
            return true;
        }
        if pos == ucc.len() || self.children.is_empty() {
            return false;
        }
        let attr = ucc[pos];
        if let Some(child) = self.children[attr].as_deref() {
            if child.has_ucc_or_generalization(ucc, pos + 1) {
                return true;
            }
        }
        self.has_ucc_or_generalization(ucc, pos + 1)
    }

    fn collect_level(
        &self,
        target: usize,
        cur_level: usize,
        cur: &mut ColSet,
        out: &mut Vec<(ColSet, bool)>,
    ) {
        if cur_level == target {
            out.push((cur.clone(), self.is_ucc));
            return;
        }
        if self.children.is_empty() {
            return;
        }
        for (i, slot) in self.children.iter().enumerate() {
            if let Some(child) = slot.as_deref() {
                cur.insert(i);
                child.collect_level(target, cur_level + 1, cur, out);
                cur.remove(i);
            }
        }
    }

    fn fill_uccs(&self, cur: &mut ColSet, out: &mut Vec<ColSet>) {
        if self.is_ucc {
            out.push(cur.clone());
        }
        if self.children.is_empty() {
            return;
        }
        for (i, slot) in self.children.iter().enumerate() {
            if let Some(child) = slot.as_deref() {
                cur.insert(i);
                child.fill_uccs(cur, out);
                cur.remove(i);
            }
        }
    }
}

/// Prefix-trie storing active minimal UCC candidates and confirmed UCCs.
#[derive(Debug, Clone)]
pub struct UccTree {
    root: UccNode,
    num_attrs: usize,
}

impl UccTree {
    /// Creates a tree initialized with every singleton attribute marked as a candidate UCC.
    pub fn new(num_attrs: usize) -> Self {
        let mut root = UccNode::new(num_attrs, false);
        for i in 0..num_attrs {
            root.add_child(i, true);
        }
        Self { root, num_attrs }
    }

    /// Number of attributes in the schema.
    #[inline]
    pub fn num_attrs(&self) -> usize {
        self.num_attrs
    }

    /// Inserts `ucc` and marks it as a UCC; returns `true` if a new node was created.
    pub fn add_ucc(&mut self, ucc: &ColSet) -> bool {
        debug_assert!(!ucc.is_empty());
        let mut node = &mut self.root;
        let mut is_new = false;
        for attr in ucc.iter() {
            is_new = node.add_child(attr, false);
            node = node.children[attr].as_deref_mut().expect("child created");
        }
        node.is_ucc = true;
        is_new
    }

    /// Removes `ucc` and prunes obsolete empty subtrees.
    pub fn remove(&mut self, ucc: &ColSet) {
        let idx = ucc.indices();
        self.root.remove_path(&idx, 0);
    }

    /// Collects all stored UCCs that are subsets of `non_ucc`.
    pub fn get_ucc_and_generalizations(&self, non_ucc: &ColSet) -> Vec<ColSet> {
        let idx = non_ucc.indices();
        let mut cur = ColSet::empty(self.num_attrs);
        let mut out = Vec::new();
        self.root
            .get_ucc_and_generalizations(&idx, 0, &mut cur, &mut out);
        out
    }

    /// Returns `true` if any subset of `ucc` is currently marked as a UCC.
    pub fn has_ucc_or_generalization(&self, ucc: &ColSet) -> bool {
        let idx = ucc.indices();
        self.root.has_ucc_or_generalization(&idx, 0)
    }

    /// Collects all trie nodes at `target_level` as `(cols, is_ucc_candidate)`.
    ///
    /// Includes internal branching nodes (`is_ucc == false`) so validation can
    /// descend past invalidated upper levels, matching C++ `UCCTree::GetLevel`.
    pub fn get_level(&self, target_level: usize) -> Vec<(ColSet, bool)> {
        let mut cur = ColSet::empty(self.num_attrs);
        let mut out = Vec::new();
        self.root.collect_level(target_level, 0, &mut cur, &mut out);
        out
    }

    /// Collects all confirmed minimal UCCs stored in the tree.
    pub fn fill_uccs(&self) -> Vec<ColSet> {
        let mut cur = ColSet::empty(self.num_attrs);
        let mut out = Vec::new();
        self.root.fill_uccs(&mut cur, &mut out);
        out
    }
}
