//! Arena-backed FD prefix tree for HyFD minimal cover maintenance.
//!
//! Direct 100% safe Rust port of Desbordante's `algos::hyfd::fd_tree::FDTree`
//! and `FDTreeVertex`. Uses a flat `Vec` arena with `NodeId` indices and a free
//! list instead of `std::shared_ptr`, eliminating reference-counting overhead.

use crate::algorithms::fd::Fd;
use crate::model::bitset::ColSet;

/// Dense arena index identifying a node inside [`FdTree`].
pub type NodeId = usize;

/// Node of an [`FdTree`] prefix tree.
///
/// The LHS represented by a node is the strictly ascending sequence of child
/// edge indices from the root to this node.
#[derive(Debug, Clone)]
pub struct FdTreeVertex {
    children: Vec<Option<NodeId>>,
    fds: ColSet,
    /// Union of RHS columns present in this subtree (pruning hint).
    attributes: ColSet,
    children_count: usize,
}

impl FdTreeVertex {
    fn new(num_attributes: usize) -> Self {
        Self {
            children: Vec::new(),
            fds: ColSet::empty(num_attributes),
            attributes: ColSet::empty(num_attributes),
            children_count: 0,
        }
    }

    /// Returns the bitset of RHS columns with an FD terminating at this node.
    #[inline]
    pub fn fds(&self) -> &ColSet {
        &self.fds
    }

    /// Replaces the RHS bitset stored at this node.
    #[inline]
    pub fn set_fds(&mut self, new_fds: ColSet) {
        self.fds = new_fds;
    }

    /// Marks `rhs` as a valid/candidate FD at this node.
    #[inline]
    pub fn set_fd(&mut self, rhs: usize) {
        self.fds.insert(rhs);
    }

    /// Clears `rhs` from this node's FD set.
    #[inline]
    pub fn remove_fd(&mut self, rhs: usize) {
        self.fds.remove(rhs);
    }

    /// Returns `true` if `rhs` is currently set at this node.
    #[inline]
    pub fn is_fd(&self, rhs: usize) -> bool {
        self.fds.contains(rhs)
    }

    /// Returns `true` if `rhs` appears anywhere in this node's subtree hint.
    #[inline]
    pub fn is_attribute(&self, rhs: usize) -> bool {
        self.attributes.contains(rhs)
    }

    /// Returns `true` if this node has at least one allocated child.
    #[inline]
    pub fn has_children(&self) -> bool {
        self.children_count > 0
    }

    /// Returns the child node ID at edge `pos`, if present.
    #[inline]
    pub fn child(&self, pos: usize) -> Option<NodeId> {
        self.children.get(pos).copied().flatten()
    }
}

/// Prefix tree storing candidate and validated minimal functional dependencies.
#[derive(Debug, Clone)]
pub struct FdTree {
    nodes: Vec<FdTreeVertex>,
    free_list: Vec<NodeId>,
    num_attributes: usize,
}

impl FdTree {
    /// Arena index of the root vertex (empty LHS `{}`).
    pub const ROOT: NodeId = 0;

    /// Creates a new tree initialized with the most general candidates `{} -> A`
    /// for every column `A` in `0..num_attributes`.
    pub fn new(num_attributes: usize) -> Self {
        let mut root = FdTreeVertex::new(num_attributes);
        root.fds = ColSet::full(num_attributes);
        root.attributes = ColSet::full(num_attributes);
        Self {
            nodes: vec![root],
            free_list: Vec::new(),
            num_attributes,
        }
    }

    /// Number of schema attributes tracked by this tree.
    #[inline]
    pub fn num_attributes(&self) -> usize {
        self.num_attributes
    }

    /// Returns the root node ID.
    #[inline]
    pub fn root(&self) -> NodeId {
        Self::ROOT
    }

    /// Borrows a vertex by node ID.
    #[inline]
    pub fn vertex(&self, id: NodeId) -> &FdTreeVertex {
        &self.nodes[id]
    }

    /// Mutably borrows a vertex by node ID.
    #[inline]
    pub fn vertex_mut(&mut self, id: NodeId) -> &mut FdTreeVertex {
        &mut self.nodes[id]
    }

    /// Removes `rhs` from `node` without detaching children or pruning ancestors.
    ///
    /// Used by the validator during a level scan so sibling/child handles stay valid
    /// until after [`Self::collect_children`] completes.
    #[inline]
    pub fn remove_fd_direct(&mut self, node: NodeId, rhs: usize) {
        self.nodes[node].remove_fd(rhs);
    }

    /// Inserts `lhs -> rhs` into the tree.
    ///
    /// Returns `(node_id, is_new_leaf)` where `is_new_leaf` is `true` only if the
    /// final node for `lhs` was newly allocated by this call.
    pub fn add_fd(&mut self, lhs: &ColSet, rhs: usize) -> (NodeId, bool) {
        let mut cur = Self::ROOT;
        self.nodes[cur].attributes.insert(rhs);

        let mut is_new_leaf = false;
        let mut iter = lhs.iter().peekable();
        while let Some(bit) = iter.next() {
            let (child_id, is_new) = self.ensure_child(cur, bit);
            if is_new && iter.peek().is_none() {
                is_new_leaf = true;
            }
            cur = child_id;
            self.nodes[cur].attributes.insert(rhs);
        }
        self.nodes[cur].fds.insert(rhs);
        (cur, is_new_leaf)
    }

    /// Returns `true` if `lhs -> rhs` is stored exactly at the node for `lhs`.
    pub fn contains_fd(&self, lhs: &ColSet, rhs: usize) -> bool {
        let mut cur = Self::ROOT;
        for bit in lhs.iter() {
            match self.nodes[cur].child(bit) {
                Some(next) => cur = next,
                None => return false,
            }
        }
        self.nodes[cur].is_fd(rhs)
    }

    /// Removes `lhs -> rhs` and prunes any ancestor subtree hints and empty nodes.
    pub fn remove(&mut self, lhs: &ColSet, rhs: usize) {
        let path: Vec<usize> = lhs.indices();
        self.remove_recursive(Self::ROOT, &path, rhs);
    }

    /// Collects the LHS of every stored FD `X -> rhs` such that `X` is a subset of `lhs`.
    pub fn get_fd_and_generals(&self, lhs: &ColSet, rhs: usize) -> Vec<ColSet> {
        let lhs_bits: Vec<usize> = lhs.indices();
        let mut result = Vec::new();
        let mut cur_lhs = ColSet::empty(self.num_attributes);
        self.get_fd_and_generals_recursive(
            Self::ROOT,
            &lhs_bits,
            0,
            &mut cur_lhs,
            rhs,
            &mut result,
        );
        result
    }

    /// Returns `true` if any stored FD `X -> rhs` satisfies `X ⊆ lhs`.
    pub fn find_fd_or_general(&self, lhs: &ColSet, rhs: usize) -> bool {
        let lhs_bits: Vec<usize> = lhs.indices();
        self.find_fd_or_general_recursive(Self::ROOT, &lhs_bits, 0, rhs)
    }

    /// Returns all `(node_id, lhs)` pairs at `target_level` that have at least one FD set.
    pub fn get_level(&self, target_level: usize) -> Vec<(NodeId, ColSet)> {
        let mut vertices = Vec::new();
        let mut lhs = ColSet::empty(self.num_attributes);
        self.get_level_recursive(Self::ROOT, target_level, 0, 0, &mut lhs, &mut vertices);
        vertices
    }

    /// Collects all existing direct children of `cur_level` vertices (regardless of
    /// whether their `fds` bitset is currently non-empty).
    pub fn collect_children(&self, cur_level: &[(NodeId, ColSet)]) -> Vec<(NodeId, ColSet)> {
        let mut next_level = Vec::new();
        for (node_id, lhs) in cur_level {
            let node = &self.nodes[*node_id];
            if !node.has_children() {
                continue;
            }
            for (attr, slot) in node.children.iter().enumerate() {
                if let Some(child_id) = *slot {
                    let mut child_lhs = lhs.clone();
                    child_lhs.insert(attr);
                    next_level.push((child_id, child_lhs));
                }
            }
        }
        next_level
    }

    /// Returns `true` if `root.child(attr)` exists and has `rhs` set as an FD.
    #[inline]
    pub fn root_child_is_fd(&self, attr: usize, rhs: usize) -> bool {
        match self.nodes[Self::ROOT].child(attr) {
            Some(child_id) => self.nodes[child_id].is_fd(rhs),
            None => false,
        }
    }

    /// Extracts all stored FDs from the tree in DFS order.
    pub fn fill_fds(&self) -> Vec<Fd> {
        let mut fds = Vec::new();
        let mut lhs = ColSet::empty(self.num_attributes);
        self.fill_fds_recursive(Self::ROOT, &mut lhs, &mut fds);
        fds
    }

    fn alloc_node(&mut self) -> NodeId {
        if let Some(id) = self.free_list.pop() {
            self.nodes[id] = FdTreeVertex::new(self.num_attributes);
            id
        } else {
            let id = self.nodes.len();
            self.nodes.push(FdTreeVertex::new(self.num_attributes));
            id
        }
    }

    fn ensure_child(&mut self, parent: NodeId, pos: usize) -> (NodeId, bool) {
        if self.nodes[parent].children.is_empty() {
            self.nodes[parent]
                .children
                .resize(self.num_attributes, None);
        }
        if let Some(existing) = self.nodes[parent].children[pos] {
            return (existing, false);
        }
        let child_id = self.alloc_node();
        self.nodes[parent].children[pos] = Some(child_id);
        self.nodes[parent].children_count += 1;
        (child_id, true)
    }

    fn get_level_recursive(
        &self,
        node_id: NodeId,
        target_level: usize,
        cur_level: usize,
        start_attr: usize,
        lhs: &mut ColSet,
        vertices: &mut Vec<(NodeId, ColSet)>,
    ) {
        let node = &self.nodes[node_id];
        if cur_level == target_level {
            if !node.fds.is_empty() {
                vertices.push((node_id, lhs.clone()));
            }
            return;
        }
        if !node.has_children() {
            return;
        }
        for i in start_attr..self.num_attributes {
            if let Some(child_id) = node.child(i) {
                lhs.insert(i);
                self.get_level_recursive(
                    child_id,
                    target_level,
                    cur_level + 1,
                    i + 1,
                    lhs,
                    vertices,
                );
                lhs.remove(i);
            }
        }
    }

    fn get_fd_and_generals_recursive(
        &self,
        node_id: NodeId,
        lhs_bits: &[usize],
        start_idx: usize,
        cur_lhs: &mut ColSet,
        rhs: usize,
        result: &mut Vec<ColSet>,
    ) {
        let node = &self.nodes[node_id];
        if node.is_fd(rhs) {
            result.push(cur_lhs.clone());
            return;
        }
        if !node.has_children() {
            return;
        }
        for (offset, &bit) in lhs_bits[start_idx..].iter().enumerate() {
            if let Some(child_id) = node.child(bit) {
                if self.nodes[child_id].is_attribute(rhs) {
                    cur_lhs.insert(bit);
                    self.get_fd_and_generals_recursive(
                        child_id,
                        lhs_bits,
                        start_idx + offset + 1,
                        cur_lhs,
                        rhs,
                        result,
                    );
                    cur_lhs.remove(bit);
                }
            }
        }
    }

    fn find_fd_or_general_recursive(
        &self,
        node_id: NodeId,
        lhs_bits: &[usize],
        start_idx: usize,
        rhs: usize,
    ) -> bool {
        let node = &self.nodes[node_id];
        if node.is_fd(rhs) {
            return true;
        }
        if start_idx >= lhs_bits.len() || !node.has_children() {
            return false;
        }
        for (offset, &bit) in lhs_bits[start_idx..].iter().enumerate() {
            if let Some(child_id) = node.child(bit) {
                if self.nodes[child_id].is_attribute(rhs)
                    && self.find_fd_or_general_recursive(
                        child_id,
                        lhs_bits,
                        start_idx + offset + 1,
                        rhs,
                    )
                {
                    return true;
                }
            }
        }
        false
    }

    fn remove_recursive(&mut self, node_id: NodeId, path: &[usize], rhs: usize) -> bool {
        if path.is_empty() {
            self.nodes[node_id].remove_fd(rhs);
            if self.is_last_node_of(node_id, rhs) {
                self.nodes[node_id].attributes.remove(rhs);
                return true;
            }
            return false;
        }

        let attr = path[0];
        if let Some(child_id) = self.nodes[node_id].child(attr) {
            if !self.nodes[child_id].is_attribute(rhs) {
                return false;
            }
            if !self.remove_recursive(child_id, &path[1..], rhs) {
                return false;
            }
            if self.nodes[child_id].attributes.is_empty()
                && self.nodes[child_id].fds.is_empty()
                && !self.nodes[child_id].has_children()
            {
                self.nodes[node_id].children[attr] = None;
                self.nodes[node_id].children_count -= 1;
                self.free_list.push(child_id);
            }
        }

        if self.is_last_node_of(node_id, rhs) {
            self.nodes[node_id].attributes.remove(rhs);
            true
        } else {
            false
        }
    }

    fn is_last_node_of(&self, node_id: NodeId, rhs: usize) -> bool {
        let node = &self.nodes[node_id];
        if node.is_fd(rhs) {
            return false;
        }
        if !node.has_children() {
            return true;
        }
        node.children
            .iter()
            .flatten()
            .all(|&child_id| !self.nodes[child_id].is_attribute(rhs))
    }

    fn fill_fds_recursive(&self, node_id: NodeId, lhs: &mut ColSet, fds: &mut Vec<Fd>) {
        let node = &self.nodes[node_id];
        for rhs in node.fds.iter() {
            fds.push(Fd::new(lhs.clone(), rhs));
        }
        if !node.has_children() {
            return;
        }
        for (i, slot) in node.children.iter().enumerate() {
            if let Some(child_id) = *slot {
                lhs.insert(i);
                self.fill_fds_recursive(child_id, lhs, fds);
                lhs.remove(i);
            }
        }
    }
}
