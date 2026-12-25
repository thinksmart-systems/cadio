//! Virtualized assembly tree state for mid-scale (500–2,000+ occurrence) hierarchies.
//!
//! Stores the assembly hierarchy in a flat deterministic pre-order index (`Vec<TreeNodeMeta>`)
//! paired with per-parent Fenwick trees over cached `visible_subtree_len` counts so:
//! - [`VirtualAssemblyTree::total_visible_rows`] is `O(1)`,
//! - [`VirtualAssemblyTree::expand`] and [`VirtualAssemblyTree::collapse`] are `O(depth * log N)`
//!   without traversing collapsed subtrees, and
//! - [`VirtualAssemblyTree::visible_window`] seeks to `scroll_row` in `O(depth * log N)` and
//!   emits at most `viewport_rows + overscan` rows in `O(viewport_rows)` time and memory.

use std::collections::{BTreeMap, BTreeSet};

use crate::session::Session;

/// Default extra rows materialized beyond `viewport_rows` to smooth scrolling.
pub const DEFAULT_OVERSCAN_ROWS: usize = 8;

/// Input descriptor used to construct a [`VirtualAssemblyTree`] deterministically.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNodeInput {
    pub id: String,
    pub label: String,
    pub definition_id: Option<String>,
    pub parent_id: Option<String>,
    pub hidden: bool,
    pub suppressed: bool,
    pub selected: bool,
}

/// Flat pre-order metadata for one node inside [`VirtualAssemblyTree`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNodeMeta {
    pub id: String,
    pub label: String,
    pub definition_id: Option<String>,
    pub parent: Option<usize>,
    /// Position inside parent's `child_indices` (or `roots` when `parent.is_none()`).
    pub sibling_slot: usize,
    pub depth: u16,
    pub has_children: bool,
    pub child_indices: Vec<usize>,
    /// Exclusive pre-order end index of this node's entire subtree (`index + subtree_node_count`).
    pub subtree_end: usize,
    /// Cached visible row count of the subtree rooted at this node (`1` when collapsed or leaf).
    pub visible_subtree_len: usize,
    pub hidden: bool,
    pub suppressed: bool,
    pub selected: bool,
}

/// One materialized visible row returned by [`VirtualAssemblyTree::visible_window`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisibleTreeRow {
    pub visible_row: usize,
    pub node_index: usize,
    pub id: String,
    pub label: String,
    pub definition_id: Option<String>,
    pub depth: u16,
    pub has_children: bool,
    pub is_expanded: bool,
    pub hidden: bool,
    pub suppressed: bool,
    pub selected: bool,
}

/// 1-based Fenwick tree (Binary Indexed Tree) storing positive child visible-row counts for
/// `O(log N)` prefix updates and `O(log N)` order-statistic lookups (`lower_bound`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct FenwickTree {
    tree: Vec<usize>,
}

impl FenwickTree {
    fn from_values(values: &[usize]) -> Self {
        let n = values.len();
        let mut tree = vec![0usize; n + 1];
        for (i, &val) in values.iter().enumerate() {
            let idx = i + 1;
            tree[idx] = tree[idx].saturating_add(val);
            let parent = idx + idx.isolate_lowest_one();
            if parent <= n {
                tree[parent] = tree[parent].saturating_add(tree[idx]);
            }
        }
        Self { tree }
    }

    fn apply_delta(&mut self, zero_based_index: usize, delta: isize) {
        let n = self.tree.len().saturating_sub(1);
        let mut idx = zero_based_index + 1;
        while idx <= n {
            if delta >= 0 {
                self.tree[idx] = self.tree[idx].saturating_add(delta as usize);
            } else {
                self.tree[idx] = self.tree[idx].saturating_sub(delta.unsigned_abs());
            }
            idx += idx.isolate_lowest_one();
        }
    }

    /// Find the smallest 0-based index `i` whose inclusive prefix sum strictly exceeds `target`,
    /// returning `(i, target - prefix_sum(0..i))`.
    fn lower_bound(&self, target: usize) -> Option<(usize, usize)> {
        let n = self.tree.len().saturating_sub(1);
        if n == 0 {
            return None;
        }
        let mut pos = 0usize;
        let mut sum = 0usize;
        let mut bit = 1usize;
        while (bit << 1) <= n {
            bit <<= 1;
        }
        while bit > 0 {
            let next = pos + bit;
            if next <= n && sum.saturating_add(self.tree[next]) <= target {
                sum = sum.saturating_add(self.tree[next]);
                pos = next;
            }
            bit >>= 1;
        }
        (pos < n).then_some((pos, target - sum))
    }
}

/// Virtualized flat-pre-order assembly tree state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VirtualAssemblyTree {
    nodes: Vec<TreeNodeMeta>,
    id_to_index: BTreeMap<String, usize>,
    roots: Vec<usize>,
    root_bit: FenwickTree,
    child_bits: BTreeMap<usize, FenwickTree>,
    expanded: BTreeSet<String>,
    overscan: usize,
    total_visible: usize,
}

impl VirtualAssemblyTree {
    /// Construct a deterministic pre-order virtualized tree from arbitrary parent-linked inputs.
    pub fn from_inputs(inputs: Vec<TreeNodeInput>, initial_expanded: BTreeSet<String>) -> Self {
        let mut by_id: BTreeMap<String, usize> = BTreeMap::new();
        for (idx, item) in inputs.iter().enumerate() {
            by_id.entry(item.id.clone()).or_insert(idx);
        }

        let mut raw_roots: Vec<usize> = Vec::new();
        let mut raw_children: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (idx, item) in inputs.iter().enumerate() {
            if let Some(parent_id) = item.parent_id.as_deref()
                && let Some(&parent_idx) = by_id.get(parent_id)
                && parent_idx != idx
            {
                raw_children.entry(parent_idx).or_default().push(idx);
            } else {
                raw_roots.push(idx);
            }
        }

        let mut nodes: Vec<TreeNodeMeta> = Vec::with_capacity(inputs.len());
        let mut id_to_index: BTreeMap<String, usize> = BTreeMap::new();
        let mut roots: Vec<usize> = Vec::with_capacity(raw_roots.len());
        let mut visited: BTreeSet<usize> = BTreeSet::new();

        // Explicit iterative pre-order traversal (safe against arbitrarily deep trees).
        enum Frame {
            Enter {
                raw_idx: usize,
                parent_pre: Option<usize>,
                sibling_slot: usize,
                depth: u16,
            },
            Exit {
                pre_idx: usize,
            },
        }

        let mut stack: Vec<Frame> = Vec::with_capacity(inputs.len() * 2);
        for (slot, &raw_idx) in raw_roots.iter().enumerate().rev() {
            stack.push(Frame::Enter {
                raw_idx,
                parent_pre: None,
                sibling_slot: slot,
                depth: 0,
            });
        }

        while let Some(frame) = stack.pop() {
            match frame {
                Frame::Enter {
                    raw_idx,
                    parent_pre,
                    sibling_slot,
                    depth,
                } => {
                    if !visited.insert(raw_idx) {
                        continue;
                    }
                    let input = &inputs[raw_idx];
                    let pre_idx = nodes.len();
                    let children_raw = raw_children.get(&raw_idx);
                    let has_children = children_raw.is_some_and(|c| !c.is_empty());

                    if let Some(p) = parent_pre {
                        nodes[p].child_indices.push(pre_idx);
                    } else {
                        roots.push(pre_idx);
                    }
                    id_to_index.insert(input.id.clone(), pre_idx);
                    nodes.push(TreeNodeMeta {
                        id: input.id.clone(),
                        label: input.label.clone(),
                        definition_id: input.definition_id.clone(),
                        parent: parent_pre,
                        sibling_slot,
                        depth,
                        has_children,
                        child_indices: Vec::new(),
                        subtree_end: pre_idx + 1,
                        visible_subtree_len: 1,
                        hidden: input.hidden,
                        suppressed: input.suppressed,
                        selected: input.selected,
                    });

                    stack.push(Frame::Exit { pre_idx });
                    if let Some(children) = children_raw {
                        for (child_slot, &child_raw) in children.iter().enumerate().rev() {
                            stack.push(Frame::Enter {
                                raw_idx: child_raw,
                                parent_pre: Some(pre_idx),
                                sibling_slot: child_slot,
                                depth: depth.saturating_add(1),
                            });
                        }
                    }
                }
                Frame::Exit { pre_idx } => {
                    let end = nodes.len();
                    nodes[pre_idx].subtree_end = end;
                    let is_expanded = nodes[pre_idx].has_children
                        && initial_expanded.contains(&nodes[pre_idx].id);
                    if is_expanded {
                        let sum: usize = nodes[pre_idx]
                            .child_indices
                            .iter()
                            .map(|&c| nodes[c].visible_subtree_len)
                            .sum();
                        nodes[pre_idx].visible_subtree_len = 1 + sum;
                    } else {
                        nodes[pre_idx].visible_subtree_len = 1;
                    }
                }
            }
        }

        let mut child_bits: BTreeMap<usize, FenwickTree> = BTreeMap::new();
        for (idx, node) in nodes.iter().enumerate() {
            if !node.child_indices.is_empty() {
                let lengths: Vec<usize> = node
                    .child_indices
                    .iter()
                    .map(|&c| nodes[c].visible_subtree_len)
                    .collect();
                child_bits.insert(idx, FenwickTree::from_values(&lengths));
            }
        }

        let root_lengths: Vec<usize> = roots
            .iter()
            .map(|&r| nodes[r].visible_subtree_len)
            .collect();
        let total_visible: usize = root_lengths.iter().sum();
        let root_bit = FenwickTree::from_values(&root_lengths);

        Self {
            nodes,
            id_to_index,
            roots,
            root_bit,
            child_bits,
            expanded: initial_expanded,
            overscan: DEFAULT_OVERSCAN_ROWS,
            total_visible,
        }
    }

    /// Build a virtualized assembly tree from a live [`Session`], grouping repeated occurrences
    /// under their canonical part definition nodes while preserving selection and visibility flags.
    pub fn from_session(session: &Session, initial_expanded: BTreeSet<String>) -> Self {
        let features = session.computed_features();
        let selected_ids: BTreeSet<String> = session
            .view()
            .selection()
            .picks()
            .iter()
            .map(|pick| pick.entity.as_str().to_owned())
            .collect();
        let definitions: BTreeMap<&str, &str> = features
            .iter()
            .map(|f| (f.id.as_str(), f.name.as_str()))
            .collect();
        let referenced_defs: BTreeSet<String> = features
            .iter()
            .filter(|f| !f.suppressed)
            .filter_map(|f| f.occurrence().map(|occ| occ.definition))
            .collect();

        let mut group_order: Vec<String> = Vec::new();
        let mut group_members: BTreeMap<String, Vec<TreeNodeInput>> = BTreeMap::new();
        let mut standalone: Vec<TreeNodeInput> = Vec::new();

        for f in features {
            if !f.geometry
                || f.datum.is_some()
                || f.suppressed
                || (f.hidden && referenced_defs.contains(f.id.as_str()))
            {
                continue;
            }
            if let Some(occ) = f.occurrence() {
                let def_id = occ.definition;
                let group_id = format!("group:{def_id}");
                if !group_members.contains_key(&group_id) {
                    group_order.push(group_id.clone());
                }
                group_members
                    .entry(group_id.clone())
                    .or_default()
                    .push(TreeNodeInput {
                        id: f.id.clone(),
                        label: f.name.clone(),
                        definition_id: Some(def_id),
                        parent_id: Some(group_id),
                        hidden: f.hidden,
                        suppressed: f.suppressed,
                        selected: selected_ids.contains(&f.id),
                    });
            } else {
                standalone.push(TreeNodeInput {
                    id: f.id.clone(),
                    label: f.name.clone(),
                    definition_id: None,
                    parent_id: None,
                    hidden: f.hidden,
                    suppressed: f.suppressed,
                    selected: selected_ids.contains(&f.id),
                });
            }
        }

        let mut inputs = Vec::with_capacity(features.len() + group_order.len());
        inputs.extend(standalone);
        for group_id in group_order {
            let Some(members) = group_members.remove(&group_id) else {
                continue;
            };
            let def_id = group_id
                .strip_prefix("group:")
                .unwrap_or(&group_id)
                .to_owned();
            let def_label = definitions
                .get(def_id.as_str())
                .copied()
                .unwrap_or(def_id.as_str());
            let count = members.len();
            inputs.push(TreeNodeInput {
                id: group_id,
                label: format!("{def_label} ({count})"),
                definition_id: Some(def_id),
                parent_id: None,
                hidden: false,
                suppressed: false,
                selected: false,
            });
            inputs.extend(members);
        }

        Self::from_inputs(inputs, initial_expanded)
    }

    /// Override the overscan row count (`default = 8`).
    pub fn with_overscan(mut self, overscan: usize) -> Self {
        self.overscan = overscan;
        self
    }

    /// Total nodes in the full hierarchy (including collapsed subtrees).
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Total currently visible rows (accounting for collapsed subtrees) in `O(1)`.
    pub fn total_visible_rows(&self) -> usize {
        self.total_visible
    }

    /// Read-only access to the flat pre-order metadata table.
    pub fn nodes(&self) -> &[TreeNodeMeta] {
        &self.nodes
    }

    /// Whether node `id` is currently marked expanded.
    pub fn is_expanded(&self, id: &str) -> bool {
        self.expanded.contains(id)
    }

    /// Expand node `id`, updating cached subtree visibility counts in `O(depth * log N)`.
    pub fn expand(&mut self, id: &str) -> bool {
        let Some(&idx) = self.id_to_index.get(id) else {
            return false;
        };
        if !self.nodes[idx].has_children || !self.expanded.insert(id.to_owned()) {
            return false;
        }
        let child_sum: usize = self.nodes[idx]
            .child_indices
            .iter()
            .map(|&c| self.nodes[c].visible_subtree_len)
            .sum();
        let new_len = 1 + child_sum;
        let old_len = self.nodes[idx].visible_subtree_len;
        self.apply_visible_delta(idx, new_len as isize - old_len as isize);
        true
    }

    /// Collapse node `id`, updating cached subtree visibility counts in `O(depth * log N)`.
    pub fn collapse(&mut self, id: &str) -> bool {
        let Some(&idx) = self.id_to_index.get(id) else {
            return false;
        };
        if !self.nodes[idx].has_children || !self.expanded.remove(id) {
            return false;
        }
        let old_len = self.nodes[idx].visible_subtree_len;
        self.apply_visible_delta(idx, 1 - old_len as isize);
        true
    }

    /// Toggle expansion of node `id`, returning the new expanded state.
    pub fn toggle_expanded(&mut self, id: &str) -> bool {
        if self.expanded.contains(id) {
            let _ = self.collapse(id);
            false
        } else {
            self.expand(id)
        }
    }

    /// Expand every branch node in the tree deterministically.
    pub fn expand_all(&mut self) {
        let branch_ids: Vec<String> = self
            .nodes
            .iter()
            .filter(|n| n.has_children)
            .map(|n| n.id.clone())
            .collect();
        for id in branch_ids {
            let _ = self.expand(&id);
        }
    }

    /// Collapse every branch node in the tree deterministically.
    pub fn collapse_all(&mut self) {
        let expanded_ids: Vec<String> = self.expanded.iter().cloned().collect();
        for id in expanded_ids {
            let _ = self.collapse(&id);
        }
    }

    /// Update node selection flags deterministically.
    pub fn set_selected(&mut self, selected_ids: &BTreeSet<String>) {
        for node in &mut self.nodes {
            node.selected = selected_ids.contains(&node.id);
        }
    }

    /// Look up the `visible_row`-th currently visible row in `O(depth * log N)`.
    pub fn row_at(&self, visible_row: usize) -> Option<VisibleTreeRow> {
        let node_idx = self.locate_visible_row(visible_row)?;
        Some(self.make_row(visible_row, node_idx))
    }

    /// Compute the bounded visible window starting at clamped `scroll_row`, emitting at most
    /// `viewport_rows + overscan` rows in `O(viewport_rows + depth * log N)`.
    pub fn visible_window(&self, scroll_row: usize, viewport_rows: usize) -> Vec<VisibleTreeRow> {
        if self.total_visible == 0 || viewport_rows == 0 {
            return Vec::new();
        }
        let max_scroll = self.total_visible.saturating_sub(viewport_rows);
        let start = scroll_row.min(max_scroll);
        let limit = viewport_rows
            .saturating_add(self.overscan)
            .min(self.total_visible.saturating_sub(start));
        let Some(mut node_idx) = self.locate_visible_row(start) else {
            return Vec::new();
        };

        let mut rows = Vec::with_capacity(limit);
        for offset in 0..limit {
            if node_idx >= self.nodes.len() {
                break;
            }
            rows.push(self.make_row(start + offset, node_idx));
            let node = &self.nodes[node_idx];
            node_idx = if node.has_children && self.expanded.contains(&node.id) {
                node_idx + 1
            } else {
                node.subtree_end
            };
        }
        rows
    }

    fn apply_visible_delta(&mut self, mut idx: usize, delta: isize) {
        if delta == 0 {
            return;
        }
        loop {
            if delta >= 0 {
                self.nodes[idx].visible_subtree_len = self.nodes[idx]
                    .visible_subtree_len
                    .saturating_add(delta as usize);
            } else {
                self.nodes[idx].visible_subtree_len = self.nodes[idx]
                    .visible_subtree_len
                    .saturating_sub(delta.unsigned_abs());
            }
            let slot = self.nodes[idx].sibling_slot;
            match self.nodes[idx].parent {
                Some(parent_idx) => {
                    if let Some(bit) = self.child_bits.get_mut(&parent_idx) {
                        bit.apply_delta(slot, delta);
                    }
                    if !self.expanded.contains(&self.nodes[parent_idx].id) {
                        break;
                    }
                    idx = parent_idx;
                }
                None => {
                    self.root_bit.apply_delta(slot, delta);
                    if delta >= 0 {
                        self.total_visible = self.total_visible.saturating_add(delta as usize);
                    } else {
                        self.total_visible =
                            self.total_visible.saturating_sub(delta.unsigned_abs());
                    }
                    break;
                }
            }
        }
    }

    fn locate_visible_row(&self, visible_row: usize) -> Option<usize> {
        if visible_row >= self.total_visible {
            return None;
        }
        let (root_slot, mut rem) = self.root_bit.lower_bound(visible_row)?;
        let mut curr = *self.roots.get(root_slot)?;
        loop {
            if rem == 0 {
                return Some(curr);
            }
            rem -= 1;
            let bit = self.child_bits.get(&curr)?;
            let (child_slot, next_rem) = bit.lower_bound(rem)?;
            curr = *self.nodes[curr].child_indices.get(child_slot)?;
            rem = next_rem;
        }
    }

    fn make_row(&self, visible_row: usize, node_index: usize) -> VisibleTreeRow {
        let node = &self.nodes[node_index];
        VisibleTreeRow {
            visible_row,
            node_index,
            id: node.id.clone(),
            label: node.label.clone(),
            definition_id: node.definition_id.clone(),
            depth: node.depth,
            has_children: node.has_children,
            is_expanded: node.has_children && self.expanded.contains(&node.id),
            hidden: node.hidden,
            suppressed: node.suppressed,
            selected: node.selected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_nested_2000_assembly() -> VirtualAssemblyTree {
        let mut inputs = Vec::with_capacity(2040);
        let mut expanded = BTreeSet::new();
        expanded.insert("asm_root".to_owned());
        inputs.push(TreeNodeInput {
            id: "asm_root".to_owned(),
            label: "Conveyor Assembly".to_owned(),
            definition_id: None,
            parent_id: None,
            hidden: false,
            suppressed: false,
            selected: false,
        });
        for sub in 0..20usize {
            let sub_id = format!("sub_{sub:02}");
            expanded.insert(sub_id.clone());
            inputs.push(TreeNodeInput {
                id: sub_id.clone(),
                label: format!("Station {sub:02}"),
                definition_id: None,
                parent_id: Some("asm_root".to_owned()),
                hidden: false,
                suppressed: false,
                selected: false,
            });
            for occ in 0..100usize {
                let global = sub * 100 + occ;
                inputs.push(TreeNodeInput {
                    id: format!("occ_{global:04}"),
                    label: format!("Part #{global:04}"),
                    definition_id: Some(format!("def_{:02}", occ % 20)),
                    parent_id: Some(sub_id.clone()),
                    hidden: false,
                    suppressed: false,
                    selected: global == 1005,
                });
            }
        }
        VirtualAssemblyTree::from_inputs(inputs, expanded)
    }

    #[test]
    fn virtualized_tree_windows_2000_occurrences_with_exact_order_depth_and_clamping() {
        let mut tree = build_nested_2000_assembly();
        assert_eq!(tree.node_count(), 2021);
        assert_eq!(tree.total_visible_rows(), 2021);

        // Top window (viewport 30 + overscan 8 = 38 rows max).
        let top = tree.visible_window(0, 30);
        assert_eq!(top.len(), 38);
        assert_eq!(top[0].id, "asm_root");
        assert_eq!(top[0].depth, 0);
        assert_eq!(top[1].id, "sub_00");
        assert_eq!(top[1].depth, 1);
        assert_eq!(top[2].id, "occ_0000");
        assert_eq!(top[2].depth, 2);

        // Middle window around selected item occ_1005 (row 1 + 10*101 + 1 + 5 = 1017).
        let mid = tree.visible_window(1010, 30);
        assert!(mid.len() <= 38);
        let selected_row = mid
            .iter()
            .find(|r| r.id == "occ_1005")
            .expect("selected row in middle window");
        assert!(selected_row.selected);
        assert_eq!(selected_row.depth, 2);
        assert_eq!(selected_row.visible_row, 1017);

        // Bottom and out-of-range scroll offsets clamp cleanly without panicking.
        let bottom = tree.visible_window(2000, 30);
        assert_eq!(bottom.len(), 30);
        assert_eq!(bottom.last().expect("last row").id, "occ_1999");

        let clamped = tree.visible_window(999_999, 30);
        assert_eq!(clamped, bottom);

        // Collapsing sub_00 hides its 100 children immediately in O(depth * log N).
        assert!(tree.collapse("sub_00"));
        assert_eq!(tree.total_visible_rows(), 1921);
        let after_collapse = tree.visible_window(0, 30);
        assert_eq!(after_collapse[1].id, "sub_00");
        assert!(!after_collapse[1].is_expanded);
        assert_eq!(after_collapse[2].id, "sub_01");

        // Re-expanding restores the exact pre-order layout.
        assert!(tree.expand("sub_00"));
        assert_eq!(tree.total_visible_rows(), 2021);
        assert_eq!(tree.visible_window(0, 30), top);

        // Collapsing root hides all 2,020 descendants to 1 visible row.
        assert!(tree.collapse("asm_root"));
        assert_eq!(tree.total_visible_rows(), 1);
        let collapsed_root = tree.visible_window(50, 30);
        assert_eq!(collapsed_root.len(), 1);
        assert_eq!(collapsed_root[0].id, "asm_root");
    }

    #[test]
    fn row_at_matches_linear_pre_order_after_nested_toggles() {
        let mut tree = build_nested_2000_assembly();
        tree.collapse("sub_02");
        tree.collapse("sub_07");
        tree.collapse("sub_15");
        let expected_total = 2021 - 300;
        assert_eq!(tree.total_visible_rows(), expected_total);

        let all = tree.visible_window(0, expected_total);
        assert_eq!(all.len(), expected_total);
        for (i, row) in all.iter().enumerate() {
            assert_eq!(row.visible_row, i);
            assert_eq!(tree.row_at(i).as_ref(), Some(row));
        }
        assert!(tree.row_at(expected_total).is_none());
    }
}
