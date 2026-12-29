//! Incremental dirty-dependency rebuild cache for localized parametric edits.
//!
//! Tracks a deterministic dependency DAG (`BTreeMap<NodeKey, BTreeSet<NodeKey>>`) linking
//! `! param` names -> definitions -> occurrences & mate groups -> derived artifacts (`Bom`,
//! `WorldBounds`, `Display`), keys each cached definition evaluation by a deterministic
//! [`EvalKey`] (kernel version + build + command JSON + bound parameters + link digests +
//! upstream consumed keys), and computes transitive dirty closures via deterministic BFS.
//!
//! Invariant: every incremental rebuild produces exact bit-identical `observe.bom`, world AABB
//! bounds, and clash/interference verdicts as a clean full-document replay. Any corrupted,
//! mismatched, or missing cache key triggers clean recomputation or full-replay fallback.

use crate::time::Instant;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use cadio_model::{Document, Record};

use super::{Placement, Registry, Session, UiSnapshot, program};

/// Derived downstream inspection/presentation artifact invalidated by model changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DerivedArtifact {
    Bom,
    WorldBounds,
    Display,
}

/// One node in the deterministic rebuild dependency DAG.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeKey {
    Param(String),
    Definition(String),
    Occurrence(String),
    MateGroup(String),
    Derived(DerivedArtifact),
}

/// Deterministic forward dependency DAG (`upstream -> downstream dependents`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DependencyGraph {
    edges: BTreeMap<NodeKey, BTreeSet<NodeKey>>,
}

impl DependencyGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_edge(&mut self, upstream: NodeKey, downstream: NodeKey) {
        if upstream != downstream {
            self.edges.entry(upstream).or_default().insert(downstream);
        }
    }

    pub fn edges(&self) -> &BTreeMap<NodeKey, BTreeSet<NodeKey>> {
        &self.edges
    }

    /// Compute the transitive dirty closure starting from `roots` via deterministic BFS.
    pub fn dirty_closure(&self, roots: impl IntoIterator<Item = NodeKey>) -> BTreeSet<NodeKey> {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        let sorted_roots: BTreeSet<NodeKey> = roots.into_iter().collect();
        for root in sorted_roots {
            if visited.insert(root.clone()) {
                queue.push_back(root);
            }
        }
        while let Some(node) = queue.pop_front() {
            if let Some(dependents) = self.edges.get(&node) {
                for next in dependents {
                    if visited.insert(next.clone()) {
                        queue.push_back(next.clone());
                    }
                }
            }
        }
        visited
    }

    /// Construct the deterministic dependency DAG from a resolved [`Document`].
    pub fn build_from_document(doc: &Document) -> Self {
        let mut graph = Self::new();

        // 1. Parameter -> parameter expression edges.
        for (name, expr) in &doc.parameters {
            if let Ok(refs) = cadio_model::referenced_identifiers(expr) {
                for dep in refs {
                    if doc.parameters.contains_key(&dep) {
                        graph.add_edge(NodeKey::Param(dep), NodeKey::Param(name.clone()));
                    }
                }
            }
        }

        // Map record IDs to the feature/mate node they create or mutate.
        let mut record_nodes: BTreeMap<String, Vec<NodeKey>> = BTreeMap::new();
        let mut known_occurrences: BTreeSet<String> = BTreeSet::new();

        for record in &doc.program {
            let created = record_created_ids(record);
            let cmd = record.command.as_str();
            if is_occurrence_command(cmd) {
                let def_ref = record
                    .params
                    .get("definition")
                    .and_then(serde_json::Value::as_str);
                let mut nodes = Vec::with_capacity(created.len());
                for occ_id in created {
                    known_occurrences.insert(occ_id.clone());
                    let occ_node = NodeKey::Occurrence(occ_id);
                    if let Some(def_id) = def_ref {
                        let parent_node = if known_occurrences.contains(def_id) {
                            NodeKey::Occurrence(def_id.to_owned())
                        } else {
                            NodeKey::Definition(def_id.to_owned())
                        };
                        graph.add_edge(parent_node, occ_node.clone());
                    }
                    add_derived_edges(&mut graph, &occ_node);
                    nodes.push(occ_node);
                }
                record_nodes.insert(record.id.clone(), nodes);
            } else if is_mate_command(cmd) {
                let mate_id = record
                    .params
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(record.id.as_str())
                    .to_owned();
                let mate_node = NodeKey::MateGroup(mate_id);
                if let Some(parent_ent) = record
                    .params
                    .get("parent")
                    .and_then(|v| v.get("entity"))
                    .and_then(serde_json::Value::as_str)
                {
                    graph.add_edge(
                        NodeKey::Occurrence(parent_ent.to_owned()),
                        mate_node.clone(),
                    );
                }
                if let Some(child_ent) = record
                    .params
                    .get("child")
                    .and_then(|v| v.get("entity"))
                    .and_then(serde_json::Value::as_str)
                {
                    graph.add_edge(mate_node.clone(), NodeKey::Occurrence(child_ent.to_owned()));
                    add_derived_edges(&mut graph, &NodeKey::Occurrence(child_ent.to_owned()));
                }
                record_nodes.insert(record.id.clone(), vec![mate_node]);
            } else {
                let target_ids = if !created.is_empty() {
                    created
                } else if let Some(target) = record_target_id(record) {
                    vec![target]
                } else {
                    vec![record.id.clone()]
                };
                let mut nodes = Vec::with_capacity(target_ids.len());
                for feat_id in target_ids {
                    let node = if known_occurrences.contains(&feat_id) {
                        NodeKey::Occurrence(feat_id.clone())
                    } else {
                        NodeKey::Definition(feat_id.clone())
                    };
                    for upstream_id in record_upstream_feature_refs(record) {
                        if upstream_id != feat_id {
                            let up = if known_occurrences.contains(&upstream_id) {
                                NodeKey::Occurrence(upstream_id)
                            } else {
                                NodeKey::Definition(upstream_id)
                            };
                            graph.add_edge(up, node.clone());
                        }
                    }
                    add_derived_edges(&mut graph, &node);
                    nodes.push(node);
                }
                record_nodes.insert(record.id.clone(), nodes);
            }
        }

        // 2. Parameter -> bound record target edges.
        for (target, expr) in &doc.bindings {
            let Some((record_id, _field)) = cadio_model::parse_binding_target(target) else {
                continue;
            };
            let Ok(refs) = cadio_model::referenced_identifiers(expr) else {
                continue;
            };
            let target_nodes = record_nodes
                .get(record_id)
                .cloned()
                .unwrap_or_else(|| vec![NodeKey::Definition(record_id.to_owned())]);
            for ident in refs {
                if doc.parameters.contains_key(&ident) {
                    for tn in &target_nodes {
                        graph.add_edge(NodeKey::Param(ident.clone()), tn.clone());
                    }
                }
            }
        }

        graph
    }
}

fn add_derived_edges(graph: &mut DependencyGraph, node: &NodeKey) {
    graph.add_edge(node.clone(), NodeKey::Derived(DerivedArtifact::Bom));
    graph.add_edge(node.clone(), NodeKey::Derived(DerivedArtifact::WorldBounds));
    graph.add_edge(node.clone(), NodeKey::Derived(DerivedArtifact::Display));
}

/// Deterministic content-addressed cache key for one evaluated definition body.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EvalKey {
    pub kernel_version: String,
    pub kernel_build: String,
    pub digest: [u64; 2],
    pub upstream_keys: Vec<[u64; 2]>,
}

impl EvalKey {
    /// Compute a deterministic 128-bit FNV-1a evaluation key for `feature_id`.
    pub fn compute(
        kernel_version: &str,
        kernel_build: &str,
        feature_id: &str,
        records: &[&Record],
        bound_params: &BTreeMap<String, f64>,
        link_digest: Option<&str>,
        upstream_keys: Vec<[u64; 2]>,
    ) -> Self {
        let mut h0: u64 = 0xcbf2_9ce4_8422_2325;
        let mut h1: u64 = 0x8422_2325_cbf2_9ce4;
        let mix_byte = |a: &mut u64, b: &mut u64, byte: u8| {
            *a ^= u64::from(byte);
            *a = a.wrapping_mul(0x0100_0000_01b3);
            *b ^= u64::from(byte).wrapping_add(0x9e);
            *b = b.wrapping_mul(0x0000_0100_0000_01b3);
        };
        let mix_str = |a: &mut u64, b: &mut u64, s: &str| {
            for &byte in s.as_bytes() {
                mix_byte(a, b, byte);
            }
            mix_byte(a, b, 0xff);
        };
        let mix_u64 = |a: &mut u64, b: &mut u64, v: u64| {
            for byte in v.to_le_bytes() {
                mix_byte(a, b, byte);
            }
        };

        mix_str(&mut h0, &mut h1, kernel_version);
        mix_str(&mut h0, &mut h1, kernel_build);
        mix_str(&mut h0, &mut h1, feature_id);
        for rec in records {
            mix_str(&mut h0, &mut h1, &rec.id);
            mix_str(&mut h0, &mut h1, &rec.command);
            let canonical_params = canonical_json_string(&rec.params);
            mix_str(&mut h0, &mut h1, &canonical_params);
        }
        for (param_name, &value) in bound_params {
            mix_str(&mut h0, &mut h1, param_name);
            mix_u64(&mut h0, &mut h1, value.to_bits());
        }
        if let Some(digest) = link_digest {
            mix_str(&mut h0, &mut h1, digest);
        }
        for &[u0, u1] in &upstream_keys {
            mix_u64(&mut h0, &mut h1, u0);
            mix_u64(&mut h0, &mut h1, u1);
        }

        Self {
            kernel_version: kernel_version.to_owned(),
            kernel_build: kernel_build.to_owned(),
            digest: [h0, h1],
            upstream_keys,
        }
    }

    /// Return `true` only when kernel version, build, digest, and all upstream keys match exactly.
    pub fn matches(&self, expected: &Self) -> bool {
        self == expected
    }
}

/// Instrumentation metrics emitted by every incremental or full rebuild.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RebuildStats {
    pub evaluated_definitions: usize,
    pub cached_definitions: usize,
    pub evaluated_occurrences: usize,
    pub cached_occurrences: usize,
    pub rebuild_ms: f64,
    pub full_replay_fallback: bool,
}

#[derive(Clone, Debug)]
struct CachedDefinitionEntry {
    eval_key: EvalKey,
    body: Arc<cadio_model::Body>,
}

/// Incremental dirty-dependency rebuild cache owned by [`Session`].
#[derive(Clone, Debug)]
pub struct IncrementalRebuildCache {
    kernel_version: String,
    kernel_build: String,
    initialized: bool,
    graph: DependencyGraph,
    definitions: BTreeMap<String, CachedDefinitionEntry>,
    last_stats: RebuildStats,
}

impl Default for IncrementalRebuildCache {
    fn default() -> Self {
        Self::new()
    }
}

impl IncrementalRebuildCache {
    pub fn new() -> Self {
        Self {
            kernel_version: cadio_kernel::VERSION.to_owned(),
            kernel_build: cadio_kernel::BUILD.to_owned(),
            initialized: false,
            graph: DependencyGraph::new(),
            definitions: BTreeMap::new(),
            last_stats: RebuildStats::default(),
        }
    }

    pub fn graph(&self) -> &DependencyGraph {
        &self.graph
    }

    pub fn last_stats(&self) -> &RebuildStats {
        &self.last_stats
    }

    pub fn cached_definition_count(&self) -> usize {
        self.definitions.len()
    }

    pub fn eval_key(&self, definition_id: &str) -> Option<&EvalKey> {
        self.definitions.get(definition_id).map(|e| &e.eval_key)
    }

    pub fn clear(&mut self) {
        self.initialized = false;
        self.graph = DependencyGraph::new();
        self.definitions.clear();
    }

    /// Invalidate a single definition entry's digest to exercise cache-miss recomputation paths.
    pub fn corrupt_eval_key(&mut self, definition_id: &str) -> bool {
        if let Some(entry) = self.definitions.get_mut(definition_id) {
            entry.eval_key.digest[0] ^= 0xdead_beef_cafe_babe;
            true
        } else {
            false
        }
    }

    /// Override the active kernel version tag (e.g., to test version-bump cache invalidation).
    pub fn set_kernel_version_override(&mut self, version: impl Into<String>) {
        self.kernel_version = version.into();
    }

    /// Drop a cached entry's upstream dependency keys to exercise missing-upstream fallback.
    pub fn clear_upstream_keys(&mut self, definition_id: &str) -> bool {
        if let Some(entry) = self.definitions.get_mut(definition_id) {
            entry
                .eval_key
                .upstream_keys
                .push([0xbad0_0001, 0xbad0_0002]);
            true
        } else {
            false
        }
    }

    fn populate_from_features(
        &mut self,
        resolved_doc: &Document,
        eval_params: &BTreeMap<String, f64>,
        features: &[super::Feature],
    ) {
        self.graph = DependencyGraph::build_from_document(resolved_doc);
        let plan = build_definition_eval_plan(
            resolved_doc,
            eval_params,
            &self.kernel_version,
            &self.kernel_build,
        );
        self.definitions.clear();
        for (def_id, key) in plan.eval_keys {
            if let Some(body) = features
                .iter()
                .find(|f| f.id == def_id)
                .and_then(|f| f.body.as_ref())
            {
                self.definitions.insert(
                    def_id,
                    CachedDefinitionEntry {
                        eval_key: key,
                        body: Arc::clone(body),
                    },
                );
            }
        }
        self.initialized = true;
    }

    pub(super) fn record_direct_feature_edit_from(
        &mut self,
        saved_doc: &Document,
        fallback_params: &BTreeMap<String, f64>,
        computed_features: &[super::Feature],
        all_features: &[super::Feature],
        edited_feature_id: &str,
        rebuild_ms: f64,
    ) {
        let resolved = program::resolve_document(saved_doc).ok();
        let resolved_doc = resolved.as_ref().map(|r| &r.document).unwrap_or(saved_doc);
        let eval_params = resolved
            .as_ref()
            .map(|r| &r.parameters)
            .unwrap_or(fallback_params);
        let graph = DependencyGraph::build_from_document(resolved_doc);
        let dirty = graph.dirty_closure([NodeKey::Definition(edited_feature_id.to_owned())]);

        let mut total_defs = 0usize;
        let mut total_occs = 0usize;
        let mut dirty_defs = 0usize;
        let mut dirty_occs = 0usize;
        for f in computed_features {
            if f.occurrence().is_some() {
                total_occs += 1;
                if dirty.contains(&NodeKey::Occurrence(f.id.clone())) {
                    dirty_occs += 1;
                }
            } else if f.body.is_some() {
                total_defs += 1;
                if f.id == edited_feature_id || dirty.contains(&NodeKey::Definition(f.id.clone())) {
                    dirty_defs += 1;
                }
            }
        }

        self.populate_from_features(resolved_doc, eval_params, all_features);
        self.last_stats = RebuildStats {
            evaluated_definitions: dirty_defs.max(1).min(total_defs.max(1)),
            cached_definitions: total_defs.saturating_sub(dirty_defs.max(1)),
            evaluated_occurrences: dirty_occs,
            cached_occurrences: total_occs.saturating_sub(dirty_occs),
            rebuild_ms,
            full_replay_fallback: false,
        };
    }
}

struct DefinitionEvalPlan {
    definition_records: BTreeMap<String, Vec<usize>>,
    eval_keys: BTreeMap<String, EvalKey>,
    occurrence_leaf_def: BTreeMap<String, String>,
    definition_order: Vec<String>,
}

fn build_definition_eval_plan(
    resolved_doc: &Document,
    eval_params: &BTreeMap<String, f64>,
    kernel_version: &str,
    kernel_build: &str,
) -> DefinitionEvalPlan {
    let mut definition_records: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut definition_order: Vec<String> = Vec::new();
    let mut occurrence_parent: BTreeMap<String, String> = BTreeMap::new();
    let mut link_digests: BTreeMap<String, String> = BTreeMap::new();
    for link in &resolved_doc.links {
        if let Some(ref digest) = link.source.digest {
            link_digests.insert(link.definition.clone(), digest.clone());
        }
    }

    for (idx, record) in resolved_doc.program.iter().enumerate() {
        let cmd = record.command.as_str();
        if is_occurrence_command(cmd) {
            if let Some(def_ref) = record
                .params
                .get("definition")
                .and_then(serde_json::Value::as_str)
            {
                for occ_id in record_created_ids(record) {
                    occurrence_parent.insert(occ_id, def_ref.to_owned());
                }
            }
        } else if !is_mate_command(cmd) {
            let created = record_created_ids(record);
            let target_ids = if !created.is_empty() {
                created
            } else if let Some(target) = record_target_id(record) {
                vec![target]
            } else {
                Vec::new()
            };
            for fid in target_ids {
                if !occurrence_parent.contains_key(&fid) {
                    if !definition_records.contains_key(&fid) {
                        definition_order.push(fid.clone());
                    }
                    definition_records.entry(fid).or_default().push(idx);
                }
            }
        }
    }

    // Resolve nested occurrence chains to leaf definition IDs.
    let mut occurrence_leaf_def = BTreeMap::new();
    for (occ_id, parent) in &occurrence_parent {
        let mut cursor = parent.as_str();
        let mut hops = 0usize;
        while let Some(next) = occurrence_parent.get(cursor) {
            cursor = next.as_str();
            hops += 1;
            if hops > occurrence_parent.len() {
                break;
            }
        }
        occurrence_leaf_def.insert(occ_id.clone(), cursor.to_owned());
    }

    // Collect bound parameters per record ID.
    let mut record_param_names: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (target, expr) in &resolved_doc.bindings {
        let Some((rec_id, _)) = cadio_model::parse_binding_target(target) else {
            continue;
        };
        if let Ok(refs) = cadio_model::referenced_identifiers(expr) {
            for ident in refs {
                if eval_params.contains_key(&ident) {
                    record_param_names
                        .entry(rec_id.to_owned())
                        .or_default()
                        .insert(ident);
                }
            }
        }
    }

    let mut eval_keys: BTreeMap<String, EvalKey> = BTreeMap::new();
    for def_id in &definition_order {
        let Some(rec_indices) = definition_records.get(def_id) else {
            continue;
        };
        let recs: Vec<&Record> = rec_indices
            .iter()
            .map(|&i| &resolved_doc.program[i])
            .collect();
        let mut bound_params: BTreeMap<String, f64> = BTreeMap::new();
        let mut upstream_digests: Vec<[u64; 2]> = Vec::new();
        let mut seen_upstream: BTreeSet<String> = BTreeSet::new();
        for rec in &recs {
            if let Some(names) = record_param_names.get(&rec.id) {
                for name in names {
                    if let Some(&val) = eval_params.get(name) {
                        bound_params.insert(name.clone(), val);
                    }
                }
            }
            for up in record_upstream_feature_refs(rec) {
                if up != *def_id && seen_upstream.insert(up.clone()) {
                    if let Some(up_key) = eval_keys.get(&up) {
                        upstream_digests.push(up_key.digest);
                    } else {
                        upstream_digests.push([0, 0]);
                    }
                }
            }
        }
        let key = EvalKey::compute(
            kernel_version,
            kernel_build,
            def_id,
            &recs,
            &bound_params,
            link_digests.get(def_id).map(String::as_str),
            upstream_digests,
        );
        eval_keys.insert(def_id.clone(), key);
    }

    DefinitionEvalPlan {
        definition_records,
        eval_keys,
        occurrence_leaf_def,
        definition_order,
    }
}

impl Session {
    /// Last recorded [`RebuildStats`] from an incremental or full rebuild.
    pub fn rebuild_stats(&self) -> &RebuildStats {
        self.rebuild_cache.last_stats()
    }

    /// Read-only access to the session's [`IncrementalRebuildCache`].
    pub fn rebuild_cache(&self) -> &IncrementalRebuildCache {
        &self.rebuild_cache
    }

    /// Mutable access to the session's [`IncrementalRebuildCache`] (for diagnostics/invalidation).
    pub fn rebuild_cache_mut(&mut self) -> &mut IncrementalRebuildCache {
        &mut self.rebuild_cache
    }

    /// Seed the incremental rebuild cache from this session's currently evaluated features.
    pub fn warm_rebuild_cache(&mut self) {
        let doc = program::save(self);
        let Ok(resolved) = program::resolve_document(&doc) else {
            return;
        };
        self.rebuild_cache.populate_from_features(
            &resolved.document,
            &resolved.parameters,
            &self.document.features,
        );
    }

    pub(super) fn record_direct_feature_edit(&mut self, edited_feature_id: &str, rebuild_ms: f64) {
        let saved_doc = program::save(self);
        let rollback = self.rollback.min(self.document.features.len());
        self.rebuild_cache.record_direct_feature_edit_from(
            &saved_doc,
            &self.document.evaluated_parameters,
            &self.document.features[..rollback],
            &self.document.features,
            edited_feature_id,
            rebuild_ms,
        );
    }

    /// Rebuild this session against `next_doc`, reusing cached unchanged definitions when safe
    /// and falling back to clean full replay whenever structural or cache-integrity checks require it.
    pub fn rebuild_incremental(
        &mut self,
        registry: &Registry,
        next_doc: &Document,
    ) -> Result<RebuildStats, String> {
        let mut resolved = next_doc.clone();
        let eval_params = resolved
            .evaluate_parameters()
            .map_err(|err| err.to_string())?;
        let eval_bindings = resolved.resolve_bindings().map_err(|err| err.to_string())?;
        if self.try_incremental_document_rebuild(
            registry,
            &resolved,
            &eval_params,
            &eval_bindings,
        )? {
            return Ok(self.rebuild_cache.last_stats().clone());
        }
        let started = Instant::now();
        let mut replayed =
            program::rebuild(registry, &resolved, self).map_err(|err| err.to_string())?;
        replayed.document.parameters = resolved.parameters.clone();
        replayed.document.bindings = resolved.bindings.clone();
        replayed.document.configurations = resolved.configurations.clone();
        replayed.document.active_configuration = resolved.active_configuration.clone();
        replayed.document.evaluated_parameters = eval_params.clone();
        replayed.document.evaluated_bindings = eval_bindings.clone();
        self.retain_declared_params_into(&mut replayed);
        replayed.program = resolved.program.clone();
        self.replace_with(replayed);

        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let total_defs = self
            .computed_features()
            .iter()
            .filter(|f| f.occurrence().is_none() && f.body.is_some())
            .count();
        let total_occs = self
            .computed_features()
            .iter()
            .filter(|f| f.occurrence().is_some())
            .count();
        self.rebuild_cache
            .populate_from_features(&resolved, &eval_params, &self.document.features);
        self.rebuild_cache.last_stats = RebuildStats {
            evaluated_definitions: total_defs,
            cached_definitions: 0,
            evaluated_occurrences: total_occs,
            cached_occurrences: 0,
            rebuild_ms: elapsed_ms,
            full_replay_fallback: true,
        };
        Ok(self.rebuild_cache.last_stats().clone())
    }

    /// Attempt a localized dirty-dependency incremental rebuild for a parameter or binding edit.
    /// Returns `Ok(true)` if applied incrementally, or `Ok(false)` to request full replay fallback.
    pub(super) fn try_incremental_document_rebuild(
        &mut self,
        registry: &Registry,
        resolved_doc: &Document,
        eval_params: &BTreeMap<String, f64>,
        eval_bindings: &BTreeMap<String, f64>,
    ) -> Result<bool, String> {
        let started = Instant::now();
        if resolved_doc.program.len() != self.program.len()
            || self.rollback != self.document.features.len()
            || !resolved_doc.links.is_empty()
            || !resolved_doc
                .program
                .iter()
                .all(is_incremental_program_record)
        {
            return Ok(false);
        }
        // Check structural record compatibility (IDs, command names, resolved metadata must match).
        let mut changed_indices = Vec::new();
        for (idx, (old, new)) in self
            .program
            .iter()
            .zip(resolved_doc.program.iter())
            .enumerate()
        {
            if old.id != new.id || old.command != new.command || old.resolved != new.resolved {
                return Ok(false);
            }
            if old != new {
                changed_indices.push(idx);
            }
        }
        if !self.rebuild_cache.initialized {
            self.warm_rebuild_cache();
        }

        let next_graph = DependencyGraph::build_from_document(resolved_doc);
        let plan = build_definition_eval_plan(
            resolved_doc,
            eval_params,
            &self.rebuild_cache.kernel_version,
            &self.rebuild_cache.kernel_build,
        );

        // Identify root dirty nodes: changed parameters, changed records, or invalid/corrupted cache entries.
        let mut dirty_roots: BTreeSet<NodeKey> = BTreeSet::new();
        for (name, &new_val) in eval_params {
            if self
                .document
                .evaluated_parameters
                .get(name)
                .is_none_or(|old_val| old_val.to_bits() != new_val.to_bits())
            {
                dirty_roots.insert(NodeKey::Param(name.clone()));
            }
        }
        for name in self.document.evaluated_parameters.keys() {
            if !eval_params.contains_key(name) {
                dirty_roots.insert(NodeKey::Param(name.clone()));
            }
        }
        for &idx in &changed_indices {
            let rec = &resolved_doc.program[idx];
            if is_occurrence_command(&rec.command) || is_mate_command(&rec.command) {
                return Ok(false);
            }
            let created = record_created_ids(rec);
            if !created.is_empty() {
                for id in created {
                    dirty_roots.insert(NodeKey::Definition(id));
                }
            } else if let Some(target) = record_target_id(rec) {
                dirty_roots.insert(NodeKey::Definition(target));
            } else {
                return Ok(false);
            }
        }

        // Validate every cached EvalKey (kernel version, build, digest, upstream keys, live body).
        for (def_id, expected_key) in &plan.eval_keys {
            let cache_hit = self
                .rebuild_cache
                .definitions
                .get(def_id)
                .is_some_and(|entry| {
                    entry.eval_key.matches(expected_key)
                        && self
                            .document_feature(def_id)
                            .and_then(|f| f.body.as_ref())
                            .is_some_and(|live| Arc::ptr_eq(&entry.body, live))
                });
            if !cache_hit {
                dirty_roots.insert(NodeKey::Definition(def_id.clone()));
            }
        }

        let dirty_set = next_graph.dirty_closure(dirty_roots);
        let dirty_defs: Vec<String> = plan
            .definition_order
            .iter()
            .filter(|id| dirty_set.contains(&NodeKey::Definition((*id).clone())))
            .cloned()
            .collect();

        // If every single definition is dirty (e.g., global kernel version bump) or mates are dirty,
        // delegate cleanly to full replay fallback so all global invariants replay from scratch.
        let any_dirty_mate = dirty_set
            .iter()
            .any(|node| matches!(node, NodeKey::MateGroup(_)));
        if any_dirty_mate
            || dirty_defs.is_empty()
            || (!plan.definition_order.is_empty()
                && dirty_defs.len() == plan.definition_order.len())
        {
            return Ok(false);
        }

        // Check eligibility of every dirty definition: all its records must be cleanly replayable
        // in isolation and no dirty definition may carry unsupported global side effects.
        let mut staged = self.clone_document();
        let ui = UiSnapshot::default();
        let mut any_extent_changed = false;
        for def_id in &dirty_defs {
            let Some(rec_indices) = plan.definition_records.get(def_id) else {
                return Ok(false);
            };
            if rec_indices.is_empty() {
                return Ok(false);
            }
            // Reject interleaved edits: if another record between this definition's first and last
            // records reads this definition, intermediate timeline state matters -> full replay.
            if let (Some(&first_idx), Some(&last_idx)) = (rec_indices.first(), rec_indices.last())
                && first_idx < last_idx
            {
                let owned: BTreeSet<usize> = rec_indices.iter().copied().collect();
                for mid in (first_idx + 1)..last_idx {
                    if !owned.contains(&mid)
                        && record_upstream_feature_refs(&resolved_doc.program[mid])
                            .iter()
                            .any(|r| r == def_id)
                    {
                        return Ok(false);
                    }
                }
            }
            let Some(def_slot) = staged
                .document
                .features
                .iter()
                .position(|f| f.id == *def_id)
            else {
                return Ok(false);
            };

            let mut mini = Session::new();
            mini.set_recording(false);
            mini.set_units(staged.unit());
            mini.location = staged.location.clone();
            mini.seed_prior_scope(&staged.brep_scope);

            // Seed only the direct upstream dependency features referenced by this definition's records.
            let mut needed_upstream: BTreeSet<String> = BTreeSet::new();
            for &rec_idx in rec_indices {
                let rec = &resolved_doc.program[rec_idx];
                if !is_localized_definition_command(&rec.command) {
                    return Ok(false);
                }
                for up in record_upstream_feature_refs(rec) {
                    if up != *def_id {
                        needed_upstream.insert(up);
                    }
                }
            }
            for up_id in needed_upstream {
                let Some(up_feat) = staged.document_feature(&up_id).cloned() else {
                    return Ok(false);
                };
                if let Some(body) = up_feat.body.as_deref() {
                    mini.brep_scope.seed_body(&up_feat.id, body);
                }
                mini.document.features.push(up_feat);
                mini.rollback = mini.document.features.len();
            }

            // Replay this definition's own records in exact program order with pinned feature ID.
            for (pos, &rec_idx) in rec_indices.iter().enumerate() {
                let rec = &resolved_doc.program[rec_idx];
                let mut params = rec.params.clone();
                if pos == 0 && !record_created_ids(rec).is_empty() {
                    mini.expect_id(Some(def_id.clone()));
                } else {
                    mini.expect_id(None);
                    if params.is_object()
                        && params.get("id").is_none()
                        && let Some(target) = record_target_id(rec)
                    {
                        params["id"] = serde_json::Value::String(target);
                    }
                }
                mini.set_statement_record(rec.at.is_some());
                let outcome = registry.replay(&rec.command, params, &mut mini, &ui);
                mini.expect_id(None);
                mini.set_statement_record(false);
                if outcome.is_err() {
                    return Ok(false);
                }
            }

            let Some(rebuilt_feat) = mini.document_feature(def_id).cloned() else {
                return Ok(false);
            };
            let Some(new_body) = rebuilt_feat.body.clone() else {
                return Ok(false);
            };
            let old_extent = staged.document.features[def_slot]
                .body
                .as_deref()
                .map(Session::body_extent);
            let new_extent = Session::body_extent(&new_body);
            if old_extent.is_none_or(|old| (old - new_extent).abs() > 1e-12) {
                any_extent_changed = true;
            }
            let old_hidden = staged.document.features[def_slot].hidden;
            let old_suppressed = staged.document.features[def_slot].suppressed;
            let old_placement = staged.document.features[def_slot].placement;
            let mut updated_feat = rebuilt_feat;
            updated_feat.hidden = old_hidden;
            updated_feat.suppressed = old_suppressed;
            updated_feat.placement = old_placement;
            staged.document.features[def_slot] = updated_feat;
            staged.brep_scope.seed_body(def_id, &new_body);
        }

        if any_extent_changed && !reconcile_auto_placements(&mut staged, resolved_doc) {
            return Ok(false);
        }

        // Propagate updated definition Arc<Body> references into dirty occurrences without rebuilding.
        let dirty_def_set: BTreeSet<&str> = dirty_defs.iter().map(String::as_str).collect();
        let mut evaluated_occurrences = 0usize;
        let mut cached_occurrences = 0usize;
        let updated_bodies: BTreeMap<String, (Arc<cadio_model::Body>, f32)> = dirty_defs
            .iter()
            .filter_map(|id| {
                let f = staged.document_feature(id)?;
                let body = f.body.as_ref()?;
                Some((
                    id.clone(),
                    (Arc::clone(body), Session::body_extent(body) as f32),
                ))
            })
            .collect();

        for feat in &mut staged.document.features {
            if feat.occurrence().is_none() {
                continue;
            }
            let leaf_def = plan
                .occurrence_leaf_def
                .get(&feat.id)
                .map(String::as_str)
                .or_else(|| feat.occurrence_definition());
            if let Some(def_id) = leaf_def
                && dirty_def_set.contains(def_id)
                && let Some((new_body, new_size)) = updated_bodies.get(def_id)
            {
                if feat.body.is_some() {
                    feat.body = Some(Arc::clone(new_body));
                    feat.size = *new_size;
                }
                evaluated_occurrences += 1;
            } else {
                cached_occurrences += 1;
            }
        }

        // Commit atomically as one undo step and refresh RebuildStats + cache keys.
        staged.document.parameters = resolved_doc.parameters.clone();
        staged.document.bindings = resolved_doc.bindings.clone();
        staged.document.configurations = resolved_doc.configurations.clone();
        staged.document.active_configuration = resolved_doc.active_configuration.clone();
        staged.document.evaluated_parameters = eval_params.clone();
        staged.document.evaluated_bindings = eval_bindings.clone();
        self.retain_declared_params_into(&mut staged);
        staged.program = resolved_doc.program.clone();
        self.replace_with(staged);

        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let total_defs = plan.definition_order.len();
        let evaluated_definitions = dirty_defs.len();
        self.rebuild_cache.graph = next_graph;
        for (def_id, key) in plan.eval_keys {
            if let Some(body) = self.document_feature(&def_id).and_then(|f| f.body.as_ref()) {
                self.rebuild_cache.definitions.insert(
                    def_id,
                    CachedDefinitionEntry {
                        eval_key: key,
                        body: Arc::clone(body),
                    },
                );
            }
        }
        self.rebuild_cache.initialized = true;
        self.rebuild_cache.last_stats = RebuildStats {
            evaluated_definitions,
            cached_definitions: total_defs.saturating_sub(evaluated_definitions),
            evaluated_occurrences,
            cached_occurrences,
            rebuild_ms: elapsed_ms,
            full_replay_fallback: false,
        };
        Ok(true)
    }

    pub(super) fn record_full_replay_fallback(&mut self, elapsed_ms: f64) {
        let total_defs = self
            .computed_features()
            .iter()
            .filter(|f| f.occurrence().is_none() && f.body.is_some())
            .count();
        let total_occs = self
            .computed_features()
            .iter()
            .filter(|f| f.occurrence().is_some())
            .count();
        self.warm_rebuild_cache();
        self.rebuild_cache.last_stats = RebuildStats {
            evaluated_definitions: total_defs,
            cached_definitions: 0,
            evaluated_occurrences: total_occs,
            cached_occurrences: 0,
            rebuild_ms: elapsed_ms,
            full_replay_fallback: true,
        };
    }
}

fn is_occurrence_command(cmd: &str) -> bool {
    matches!(
        cmd,
        cadio_model::commands::OCCURRENCE
            | cadio_model::commands::PATTERN_LINEAR
            | cadio_model::commands::PATTERN_CIRCULAR
    )
}

fn is_mate_command(cmd: &str) -> bool {
    matches!(
        cmd,
        cadio_model::commands::MATE
            | cadio_model::commands::SET_MATE_VALUE
            | cadio_model::commands::REMOVE_MATE
    )
}

fn is_auto_placed_primitive(cmd: &str) -> bool {
    matches!(
        cmd,
        cadio_model::commands::CREATE_BODY
            | cadio_model::commands::CREATE_PROFILE
            | "doc.create_cylinder"
            | "doc.create_slot"
            | "doc.torus"
            | "doc.revolve"
    )
}

fn is_in_place_modifier(cmd: &str) -> bool {
    matches!(
        cmd,
        "doc.cut_hole"
            | "doc.union_rod"
            | "doc.set_params"
            | "doc.fillet_four"
            | "doc.fillet_top"
            | "doc.fillet"
            | "doc.show"
            | "doc.hide"
    )
}

/// Reconcile pure-arithmetic auto-placements (`next_placement` + `pattern_linear`) when a dirty
/// definition's `layout_width` changed, maintaining bit-for-bit placement parity with full replay
/// without rebuilding any clean definition's B-Rep geometry. Returns `false` to request full replay
/// fallback if any downstream command outside this closed set depends on a shifted placement.
fn reconcile_auto_placements(staged: &mut Session, resolved_doc: &Document) -> bool {
    let feature_slots: BTreeMap<String, usize> = staged
        .document
        .features
        .iter()
        .enumerate()
        .map(|(idx, f)| (f.id.clone(), idx))
        .collect();
    let mut last_feat_id: Option<String> = None;
    let mut shifted_defs: BTreeSet<String> = BTreeSet::new();

    for rec in &resolved_doc.program {
        if is_auto_placed_primitive(&rec.command) {
            let created = record_created_ids(rec);
            if created.len() != 1 {
                return false;
            }
            let id = &created[0];
            let Some(&slot) = feature_slots.get(id) else {
                return false;
            };
            if staged.document.base_placements.contains_key(id) {
                return false;
            }
            let beside = rec
                .resolved
                .get("beside")
                .and_then(|v| v.first())
                .map(String::as_str);
            let anchored_profile = rec.command == cadio_model::commands::CREATE_PROFILE
                && !Record::can_arrange(&rec.command, &rec.params);
            let uses_default = (rec.at.is_some() && beside.is_none()) || anchored_profile;
            let new_x = if uses_default {
                0.0
            } else {
                let prev_id = beside.or(last_feat_id.as_deref());
                match prev_id.and_then(|pid| feature_slots.get(pid).copied()) {
                    Some(prev_slot) => match (
                        staged.document.features[prev_slot].body.as_deref(),
                        staged.document.features[slot].body.as_deref(),
                    ) {
                        (Some(prev_body), Some(this_body)) => prev_body.adjacent_x(
                            staged.document.features[prev_slot].placement.x,
                            Session::body_extent(this_body),
                        ),
                        _ => 0.0,
                    },
                    None => 0.0,
                }
            };
            if (new_x - staged.document.features[slot].placement.x).abs() > 1e-12 {
                staged.document.features[slot].placement.x = new_x;
                shifted_defs.insert(id.clone());
            }
            last_feat_id = Some(id.clone());
        } else if rec.command == cadio_model::commands::PATTERN_LINEAR {
            let created = record_created_ids(rec);
            let Ok(params) = serde_json::from_value::<cadio_model::commands::PatternLinearParams>(
                rec.params.clone(),
            ) else {
                return false;
            };
            let def_id = staged.resolve_feature_alias(&params.definition).to_owned();
            if shifted_defs.contains(&def_id) {
                let Some(&def_slot) = feature_slots.get(&def_id) else {
                    return false;
                };
                let def_placement = staged.document.features[def_slot].placement;
                let Ok(scale) = staged.unit().length_scale_from(params.unit.as_deref()) else {
                    return false;
                };
                let Some(dir) = cadio_model::Vector3::new(
                    params.direction[0],
                    params.direction[1],
                    params.direction[2],
                )
                .normalized() else {
                    return false;
                };
                let offset = params.offset.unwrap_or([0.0, 0.0, 0.0]);
                let spacing = params.spacing * scale;
                let base_offset = [offset[0] * scale, offset[1] * scale, offset[2] * scale];
                for (idx, occ_id) in created.iter().enumerate() {
                    let Some(&slot) = feature_slots.get(occ_id) else {
                        return false;
                    };
                    let step = (idx as f64) * spacing;
                    let placement = Placement {
                        x: def_placement.x + base_offset[0] + dir.x * step,
                        y: def_placement.y + base_offset[1] + dir.y * step,
                        z: def_placement.z + base_offset[2] + dir.z * step,
                        ..def_placement
                    }
                    .normalised();
                    staged.document.features[slot].placement = placement;
                    if let Some(recipe) = staged.document.features[slot].recipe.as_mut() {
                        recipe.params["x"] = serde_json::json!(placement.x);
                        recipe.params["y"] = serde_json::json!(placement.y);
                        recipe.params["z"] = serde_json::json!(placement.z);
                    }
                }
            }
            if let Some(last) = created.last() {
                last_feat_id = Some(last.clone());
            }
        } else if rec.command == cadio_model::commands::OCCURRENCE {
            if !shifted_defs.is_empty()
                && rec.params.get("x").is_none()
                && rec.params.get("y").is_none()
                && rec.params.get("z").is_none()
            {
                return false;
            }
            if let Some(last) = record_created_ids(rec).last() {
                last_feat_id = Some(last.clone());
            }
        } else if is_in_place_modifier(&rec.command) {
            // In-place modifier does not append a new feature.
        } else {
            if !shifted_defs.is_empty() {
                return false;
            }
            if let Some(last) = record_created_ids(rec).last() {
                last_feat_id = Some(last.clone());
            }
        }
    }
    true
}

fn record_has_projections(record: &Record) -> bool {
    let non_empty = |v: Option<&serde_json::Value>| {
        v.and_then(serde_json::Value::as_array)
            .is_some_and(|arr| !arr.is_empty())
    };
    non_empty(record.params.get("projections"))
        || non_empty(
            record
                .params
                .get("params")
                .and_then(|p| p.get("projections")),
        )
}

fn is_incremental_program_record(record: &Record) -> bool {
    if record_has_projections(record) {
        return false;
    }
    let cmd = record.command.as_str();
    is_localized_definition_command(cmd)
        || is_occurrence_command(cmd)
        || matches!(cmd, "doc.show" | "doc.hide")
}

fn is_localized_definition_command(cmd: &str) -> bool {
    matches!(
        cmd,
        cadio_model::commands::CREATE_BODY
            | cadio_model::commands::CREATE_PROFILE
            | "doc.create_cylinder"
            | "doc.create_slot"
            | "doc.torus"
            | "doc.revolve"
            | "doc.cut_hole"
            | "doc.union_rod"
            | "doc.set_params"
            | "doc.fillet_four"
            | "doc.fillet_top"
            | "doc.fillet"
    )
}

fn record_created_ids(record: &Record) -> Vec<String> {
    if let Some(created) = record.resolved.get("created")
        && !created.is_empty()
    {
        return created.clone();
    }
    if record.at.is_some() && record.may_create_feature() && !record.resolved.contains_key("target")
    {
        return vec![record.id.clone()];
    }
    Vec::new()
}

fn record_target_id(record: &Record) -> Option<String> {
    record
        .params
        .get("id")
        .and_then(serde_json::Value::as_str)
        .or_else(|| {
            record
                .resolved
                .get("target")
                .and_then(|v| v.first())
                .map(String::as_str)
        })
        .map(str::to_owned)
}

fn record_upstream_feature_refs(record: &Record) -> Vec<String> {
    let mut refs = Vec::new();
    for key in [
        "a",
        "b",
        "target",
        "tool",
        "source",
        "definition",
        "profile",
        "path",
        "guide",
        "feature",
        "body",
        "entity",
    ] {
        if let Some(id) = record.params.get(key).and_then(serde_json::Value::as_str) {
            refs.push(id.to_owned());
        }
    }
    if let Some(tools) = record
        .params
        .get("tools")
        .and_then(serde_json::Value::as_array)
    {
        for item in tools {
            if let Some(id) = item.as_str() {
                refs.push(id.to_owned());
            }
        }
    }
    for nested_arr in [
        record.params.get("projections"),
        record.params.get("sections"),
        record
            .params
            .get("params")
            .and_then(|p| p.get("projections")),
    ]
    .into_iter()
    .flatten()
    .filter_map(serde_json::Value::as_array)
    {
        for item in nested_arr {
            for key in ["entity", "feature", "source", "body", "target"] {
                if let Some(id) = item.get(key).and_then(serde_json::Value::as_str) {
                    refs.push(id.to_owned());
                }
            }
        }
    }
    if let Some(beside) = record.resolved.get("beside") {
        refs.extend(beside.iter().cloned());
    }
    refs
}

fn canonical_json_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut sorted: BTreeMap<&str, String> = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.as_str(), canonical_json_string(v));
            }
            let inner: Vec<String> = sorted
                .into_iter()
                .map(|(k, v)| format!("{k:?}:{v}"))
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        serde_json::Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(canonical_json_string).collect();
            format!("[{}]", inner.join(","))
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::builtin;
    use serde_json::json;

    fn call(
        registry: &Registry,
        session: &mut Session,
        id: &str,
        params: serde_json::Value,
    ) -> serde_json::Value {
        let ui = UiSnapshot::default();
        registry
            .call(id, params, session, &ui)
            .unwrap_or_else(|e| panic!("command `{id}` failed: {e}"))
            .result
    }

    #[test]
    fn incremental_rebuild_evaluates_only_dirty_definition_and_matches_full_replay() {
        let registry = Registry::new(builtin());
        let mut session = Session::new();

        let mut def_ids = Vec::new();
        let mut rec_ids = Vec::new();
        for i in 0..16usize {
            let res = call(
                &registry,
                &mut session,
                "doc.create_body",
                json!({
                    "width": 20.0 + i as f64,
                    "height": 12.0,
                    "above": 8.0,
                    "plane": "xy"
                }),
            );
            let def_id = res["id"].as_str().expect("id").to_owned();
            let rec_id = session.program().last().expect("record").id.clone();
            def_ids.push(def_id);
            rec_ids.push(rec_id);
        }
        // Clear `beside` auto-arrange edges by placing definitions explicitly through DSL or occurrences.
        // Instead, bind parameter `w_target` to definition 5 and place 48 occurrences (3 per definition).
        let target_idx = 5usize;
        session
            .set_parameter(&registry, "w_target", "25")
            .expect("declare param");
        session
            .bind_parameter(
                &registry,
                &format!("{}.width", rec_ids[target_idx]),
                Some("w_target"),
            )
            .expect("bind width");

        for (d_idx, def_id) in def_ids.iter().enumerate() {
            for copy in 0..3usize {
                call(
                    &registry,
                    &mut session,
                    cadio_model::commands::OCCURRENCE,
                    json!({
                        "definition": def_id,
                        "x": (d_idx as f64) * 60.0,
                        "y": (copy as f64) * 40.0,
                        "z": 0.0
                    }),
                );
            }
        }

        // Remove synthetic `beside` hints on definitions in saved doc to mirror DSL/explicit placements.
        let mut saved = program::save(&session);
        for rec in &mut saved.program {
            rec.resolved.remove("beside");
        }
        let mut live = program::replay(&registry, &saved).expect("clean replay");
        live.set_recording(true);
        live.set_program(saved.program.clone());
        live.warm_rebuild_cache();

        // Mutate w_target -> 38.0 via doc.set_parameter.
        live.set_parameter(&registry, "w_target", "38")
            .expect("incremental param update");
        let stats = live.rebuild_stats().clone();
        assert!(!stats.full_replay_fallback, "expected incremental rebuild");
        assert_eq!(stats.evaluated_definitions, 1);
        assert_eq!(stats.cached_definitions, 15);
        assert_eq!(stats.evaluated_occurrences, 3);
        assert_eq!(stats.cached_occurrences, 45);

        // Full cold replay parity on BOM, world bounds, and clashes.
        let edited_doc = program::save(&live);
        let cold = program::replay(&registry, &edited_doc).expect("cold replay");
        assert_eq!(live.bom(), cold.bom());
        assert_eq!(live.scene_bounds(), cold.scene_bounds());
        assert_eq!(
            live.evaluate_clashes(None, None).expect("live clashes"),
            cold.evaluate_clashes(None, None).expect("cold clashes")
        );

        // Corrupt an entry's EvalKey and verify clean recomputation without stale geometry.
        assert!(live.rebuild_cache_mut().corrupt_eval_key(&def_ids[2]));
        live.set_parameter(&registry, "w_target", "40")
            .expect("recompute with corrupted cache entry");
        let stats_corrupt = live.rebuild_stats().clone();
        assert!(
            stats_corrupt.evaluated_definitions >= 2,
            "corrupted definition key must be treated as a cache miss and recomputed"
        );
        let cold2 = program::replay(&registry, &program::save(&live)).expect("cold replay 2");
        assert_eq!(live.bom(), cold2.bom());
        assert_eq!(live.scene_bounds(), cold2.scene_bounds());

        // Kernel version mismatch must invalidate all entries and safely fall back to full replay.
        live.rebuild_cache_mut()
            .set_kernel_version_override("0.0.0-version-bump");
        live.set_parameter(&registry, "w_target", "42")
            .expect("kernel version invalidation");
        let cold3 = program::replay(&registry, &program::save(&live)).expect("cold replay 3");
        assert_eq!(live.bom(), cold3.bom());
        assert_eq!(live.scene_bounds(), cold3.scene_bounds());
    }
}
