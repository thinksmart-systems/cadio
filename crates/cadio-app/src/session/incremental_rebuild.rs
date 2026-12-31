//! Dirty-body incremental rebuild fast path for coupled kinematic + deformable-body assemblies.
//!
//! Sits between the placement-only kinematic fast path (`apply_fast_record_updates`) and full
//! document replay: when a parameter or motion scrub updates rigid assembly mates/occurrences AND
//! `1..N` standalone body-producing primitives (such as `doc.create_coil_spring`), re-evaluates
//! ONLY the dirty body record(s), replaces ONLY those `Arc<Body>` references (and their
//! occurrences) in-place, re-solves assembly mates, and preserves every untouched rigid body's
//! `Arc<Body>` pointer and Studio RT / display template cache.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cadio_model::commands::{
    CREATE_BODY, CREATE_COIL_SPRING, MATE, MateParams, OCCURRENCE, OccurrenceParams,
    PATTERN_CIRCULAR, PATTERN_LINEAR, REMOVE_MATE, SET_MATE_VALUE, SetMateValueParams, TORUS,
    recipe::SET_PARAMS,
};
use cadio_model::{Document, Record};

use super::rebuild_cache::RebuildStats;
use super::{Placement, Recipe, Session};

/// Summary of the most recent dirty-body incremental rebuild executed on a [`Session`].
#[derive(Clone, Debug, PartialEq)]
pub struct DirtyBodyRebuildReport {
    /// Canonical definition feature IDs whose B-Rep bodies were rebuilt.
    pub rebuilt_definitions: Vec<String>,
    /// Untouched definition feature IDs whose `Arc<Body>` and GPU/display templates were reused.
    pub skipped_definitions: Vec<String>,
    /// Occurrence feature IDs whose `Arc<Body>` references were refreshed from rebuilt definitions.
    pub refreshed_occurrences: Vec<String>,
    /// Wall-clock time spent rebuilding dirty bodies and re-solving assembly mates, in ms.
    pub elapsed_ms: f64,
}

/// Returns `true` when `cmd` creates a standalone parametric body that can be re-evaluated in-place
/// by [`Session::try_dirty_body_incremental_rebuild`] when no downstream geometric modifier depends
/// on it.
pub(super) fn is_dirty_body_creation_command(cmd: &str) -> bool {
    matches!(
        cmd,
        CREATE_COIL_SPRING
            | CREATE_BODY
            | "doc.create_cylinder"
            | "doc.create_slot"
            | TORUS
            | "doc.revolve"
    )
}

/// Returns `true` when `cmd` is eligible for either placement-only or dirty-body incremental commit.
pub(super) fn is_fast_or_dirty_body_command(cmd: &str) -> bool {
    matches!(cmd, MATE | SET_MATE_VALUE | OCCURRENCE | SET_PARAMS)
        || is_dirty_body_creation_command(cmd)
}

impl Session {
    /// Diagnostic report of the most recent dirty-body incremental rebuild, if any.
    pub fn last_dirty_body_rebuild(&self) -> Option<&DirtyBodyRebuildReport> {
        self.last_dirty_body_rebuild.as_ref()
    }

    /// Motion-playback update dispatcher: tries placement-only fast path first, then falls through
    /// to dirty-body incremental rebuild when `1..N` eligible deformable bodies also changed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_motion_record_updates(
        &mut self,
        changed_records: Vec<(usize, Record)>,
        parameters: BTreeMap<String, String>,
        bindings: BTreeMap<String, String>,
        configurations: BTreeMap<String, cadio_model::Configuration>,
        active_configuration: Option<String>,
        eval_params: &BTreeMap<String, f64>,
        eval_bindings: &BTreeMap<String, f64>,
    ) -> Result<bool, String> {
        let has_dirty_body = changed_records.iter().any(|&(idx, _)| {
            let cmd = self.program[idx].command.as_str();
            is_dirty_body_creation_command(cmd) || cmd == SET_PARAMS
        });
        if !has_dirty_body {
            return self.apply_fast_record_updates(
                changed_records,
                parameters,
                bindings,
                configurations,
                active_configuration,
                eval_params,
                eval_bindings,
                false,
            );
        }
        self.try_dirty_body_incremental_rebuild(
            changed_records,
            parameters,
            bindings,
            configurations,
            active_configuration,
            eval_params,
            eval_bindings,
            false,
            false,
        )
    }

    /// Document-level entry point for dirty-body incremental rebuild during `doc.set_parameter` /
    /// configuration updates.
    pub(super) fn try_dirty_body_incremental_rebuild_doc(
        &mut self,
        doc: &Document,
        eval_params: &BTreeMap<String, f64>,
        eval_bindings: &BTreeMap<String, f64>,
        record_undo: bool,
        preserve_authored_source: bool,
    ) -> Result<bool, String> {
        if doc.program.len() != self.program.len()
            || !doc.links.is_empty()
            || !self.document.subassemblies.is_empty()
        {
            return Ok(false);
        }
        let changed_records: Vec<(usize, Record)> = self
            .program
            .iter()
            .zip(doc.program.iter())
            .enumerate()
            .filter(|&(_, (old, new))| old != new)
            .map(|(idx, (_, new))| (idx, new.clone()))
            .collect();
        self.try_dirty_body_incremental_rebuild(
            changed_records,
            doc.parameters.clone(),
            doc.bindings.clone(),
            doc.configurations.clone(),
            doc.active_configuration.clone(),
            eval_params,
            eval_bindings,
            record_undo,
            preserve_authored_source,
        )
    }

    /// Re-evaluate ONLY the dirty body-producing record(s) alongside any changed rigid mates and
    /// occurrences, leaving every untouched rigid body's `Arc<Body>` pointer and GPU/display
    /// template intact.
    ///
    /// - Returns `Ok(false)` (fail-closed, zero mutation) when the change touches unsupported
    ///   commands, downstream geometric modifiers, finishes, or auto-arranged neighbor widths.
    /// - Returns `Err(reason)` (transactional refusal, zero mutation) when an eligible dirty body
    ///   or mate fails domain validation (for example coil bind on `doc.create_coil_spring`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_dirty_body_incremental_rebuild(
        &mut self,
        changed_records: Vec<(usize, Record)>,
        parameters: BTreeMap<String, String>,
        bindings: BTreeMap<String, String>,
        configurations: BTreeMap<String, cadio_model::Configuration>,
        active_configuration: Option<String>,
        eval_params: &BTreeMap<String, f64>,
        eval_bindings: &BTreeMap<String, f64>,
        record_undo: bool,
        preserve_authored_source: bool,
    ) -> Result<bool, String> {
        if changed_records.is_empty()
            || self.rollback != self.document.features.len()
            || !self.document.subassemblies.is_empty()
            || self
                .program
                .iter()
                .any(|r| r.command == cadio_model::commands::LINK_COMPONENT)
        {
            return Ok(false);
        }

        let started = crate::time::Instant::now();
        let mut mate_updates = Vec::new();
        let mut mate_value_updates = Vec::new();
        let mut occurrence_updates = Vec::new();
        let mut dirty_body_plans: Vec<DirtyBodyPlan> = Vec::new();
        let mut seen_dirty_defs: BTreeSet<String> = BTreeSet::new();

        for &(idx, ref new) in &changed_records {
            let old = &self.program[idx];
            if old.id != new.id || old.command != new.command || old.resolved != new.resolved {
                return Ok(false);
            }
            match old.command.as_str() {
                MATE => {
                    let (Ok(old_p), Ok(new_p)) = (
                        serde_json::from_value::<MateParams>(old.params.clone()),
                        serde_json::from_value::<MateParams>(new.params.clone()),
                    ) else {
                        return Ok(false);
                    };
                    if old_p.id != new_p.id
                        || !self.document.mates.iter().any(|m| m.id == new_p.id)
                        || has_later_mate_mutation(&self.program[idx + 1..], &new_p.id)
                    {
                        return Ok(false);
                    }
                    let mate = new_p.to_mate();
                    mate.validate().map_err(|err| err.to_string())?;
                    mate_updates.push(mate);
                }
                SET_MATE_VALUE => {
                    let (Ok(old_p), Ok(new_p)) = (
                        serde_json::from_value::<SetMateValueParams>(old.params.clone()),
                        serde_json::from_value::<SetMateValueParams>(new.params.clone()),
                    ) else {
                        return Ok(false);
                    };
                    if old_p.id != new_p.id
                        || !self.document.mates.iter().any(|m| m.id == new_p.id)
                        || has_later_mate_mutation(&self.program[idx + 1..], &new_p.id)
                    {
                        return Ok(false);
                    }
                    mate_value_updates.push((new_p.id, new_p.value));
                }
                OCCURRENCE => {
                    let (Ok(old_p), Ok(new_p)) = (
                        serde_json::from_value::<OccurrenceParams>(old.params.clone()),
                        serde_json::from_value::<OccurrenceParams>(new.params.clone()),
                    ) else {
                        return Ok(false);
                    };
                    if !super::focus_params::occurrence_params_fast_updatable(&old_p, &new_p) {
                        return Ok(false);
                    }
                    let world = new_p.world_placement();
                    if !world.is_finite() {
                        return Ok(false);
                    }
                    let Some(feat_id) = record_single_created_id(old) else {
                        return Ok(false);
                    };
                    if !self
                        .document
                        .features
                        .iter()
                        .any(|f| f.id == feat_id && !f.suppressed)
                    {
                        return Ok(false);
                    }
                    if later_record_mutates_occurrence(&self.program[idx + 1..], &feat_id) {
                        return Ok(false);
                    }
                    let recipe_params = super::focus_params::occurrence_recipe_params(
                        &new.params,
                        self.resolve_feature_alias(&new_p.definition),
                    );
                    occurrence_updates.push((feat_id, world, recipe_params));
                }
                cmd if is_dirty_body_creation_command(cmd) => {
                    let Some(feat_id) = record_single_created_id(old) else {
                        return Ok(false);
                    };
                    if !seen_dirty_defs.insert(feat_id.clone()) {
                        return Ok(false);
                    }
                    let Some(feature) = self
                        .document
                        .features
                        .iter()
                        .find(|f| f.id == feat_id && !f.suppressed)
                    else {
                        return Ok(false);
                    };
                    let Some(existing_recipe) = feature.recipe.as_ref() else {
                        return Ok(false);
                    };
                    if existing_recipe.command != cmd
                        || !existing_recipe.direct_edits.is_empty()
                        || feature.top_fillet.is_some()
                        || feature.four_edge.is_some()
                        || feature.fillet.is_some()
                        || old.params.get("name") != new.params.get("name")
                        || old.params.get("plane") != new.params.get("plane")
                    {
                        return Ok(false);
                    }
                    if self.later_record_blocks_dirty_body(&self.program[idx + 1..], &feat_id, None)
                    {
                        return Ok(false);
                    }
                    let Some(mut next_params) = normalize_dirty_creation_params(cmd, &new.params)
                    else {
                        return Ok(false);
                    };
                    // Preserve canonical datum plane IDs rewritten by `build_recipe` so a
                    // datum rename or name reuse after creation cannot retarget this body.
                    if let Some(canonical_plane) = existing_recipe.params.get("plane")
                        && let Some(obj) = next_params.as_object_mut()
                    {
                        obj.insert("plane".to_owned(), canonical_plane.clone());
                    }
                    let next_recipe = Recipe {
                        params: next_params,
                        ..existing_recipe.clone()
                    };
                    let check_extent_invariant =
                        dirty_record_needs_extent_invariant(&self.program, idx, &feat_id);
                    let prev_extent = feature
                        .body
                        .as_deref()
                        .map(Self::body_extent)
                        .unwrap_or_default();
                    dirty_body_plans.push(DirtyBodyPlan {
                        feature_id: feat_id,
                        next_recipe,
                        check_extent_invariant,
                        prev_extent,
                    });
                }
                SET_PARAMS => {
                    let Some(target_raw) = old
                        .params
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .or_else(|| {
                            old.resolved
                                .get("target")
                                .and_then(|ids| ids.first())
                                .map(String::as_str)
                        })
                    else {
                        return Ok(false);
                    };
                    let feat_id = self.resolve_feature_alias(target_raw).to_owned();
                    if new.params.get("id").and_then(serde_json::Value::as_str)
                        != old.params.get("id").and_then(serde_json::Value::as_str)
                        || !seen_dirty_defs.insert(feat_id.clone())
                    {
                        return Ok(false);
                    }
                    let Some(feature) = self
                        .document
                        .features
                        .iter()
                        .find(|f| f.id == feat_id && !f.suppressed)
                    else {
                        return Ok(false);
                    };
                    let Some(existing_recipe) = feature.recipe.as_ref() else {
                        return Ok(false);
                    };
                    if !is_dirty_body_creation_command(&existing_recipe.command)
                        || !existing_recipe.direct_edits.is_empty()
                        || feature.top_fillet.is_some()
                        || feature.four_edge.is_some()
                        || feature.fillet.is_some()
                    {
                        return Ok(false);
                    }
                    let Some(create_idx) = self.program[..idx]
                        .iter()
                        .position(|rec| record_single_created_id(rec).as_deref() == Some(&feat_id))
                    else {
                        return Ok(false);
                    };
                    // Scan from the definition's creation record (skipping only this `SET_PARAMS`
                    // at `idx`) so existing dependents created before `idx` (e.g. `doc.mirror`,
                    // booleans, projections, or earlier edits) fall back cleanly to full replay.
                    if self.later_record_blocks_dirty_body(
                        &self.program[create_idx + 1..],
                        &feat_id,
                        Some(idx - (create_idx + 1)),
                    ) {
                        return Ok(false);
                    }
                    let Some(patch) = new.params.get("params") else {
                        return Ok(false);
                    };
                    if patch.get("plane").is_some() {
                        return Ok(false);
                    }
                    let mut merged = existing_recipe.params.clone();
                    if cadio_model::commands::recipe::apply_recipe_edit(
                        SET_PARAMS,
                        &mut merged,
                        patch,
                    )
                    .is_err()
                    {
                        return Ok(false);
                    }
                    let next_recipe = Recipe {
                        params: merged,
                        ..existing_recipe.clone()
                    };
                    let check_extent_invariant =
                        dirty_record_needs_extent_invariant(&self.program, idx, &feat_id);
                    let prev_extent = feature
                        .body
                        .as_deref()
                        .map(Self::body_extent)
                        .unwrap_or_default();
                    dirty_body_plans.push(DirtyBodyPlan {
                        feature_id: feat_id,
                        next_recipe,
                        check_extent_invariant,
                        prev_extent,
                    });
                }
                _ => return Ok(false),
            }
        }

        if dirty_body_plans.is_empty() {
            return Ok(false);
        }

        // 1. Transactional B-Rep evaluation of ONLY the dirty body records.
        // Any domain refusal (such as coil bind) aborts immediately with Err BEFORE mutating state.
        let mut rebuilt_bodies: Vec<(String, Recipe, Arc<cadio_model::Body>)> =
            Vec::with_capacity(dirty_body_plans.len());
        for mut plan in dirty_body_plans {
            let body = self.build_recipe(&mut plan.next_recipe, None)?;
            if plan.check_extent_invariant
                && (Self::body_extent(&body) - plan.prev_extent).abs() > 1e-12
            {
                return Ok(false);
            }
            rebuilt_bodies.push((plan.feature_id, plan.next_recipe, Arc::new(body)));
        }

        // 2. Transactional mate solve and dependent body validation (zero mutation on Err).
        let mut candidate_mates = self.document.mates.clone();
        for updated in mate_updates {
            if let Some(slot) = candidate_mates.iter_mut().find(|m| m.id == updated.id) {
                *slot = updated;
            }
        }
        for (id, value) in mate_value_updates {
            cadio_model::mate::apply_mate_value(&mut candidate_mates, &id, value)
                .map_err(|err| err.to_string())?;
        }

        let mut base = self.build_base_placements();
        for (feat_id, world, _) in &occurrence_updates {
            base.insert(feat_id.clone(), *world);
        }

        let solved = if !candidate_mates.is_empty() {
            let active_mates: Vec<cadio_model::mate::AssemblyMate> = candidate_mates
                .iter()
                .filter(|m| {
                    base.contains_key(&m.parent.entity) && base.contains_key(&m.child.entity)
                })
                .cloned()
                .collect();
            Some(self.solve_active_mates_placements(&base, &active_mates)?)
        } else {
            None
        };

        let dependents = if let Some(ref solved_tree) = solved {
            Some(self.dependent_bodies_after_mates(solved_tree)?)
        } else if !occurrence_updates.is_empty() {
            let occ_tree = cadio_model::mate::SolvedMateTree {
                roots: Vec::new(),
                mates: Vec::new(),
                placements: occurrence_updates
                    .iter()
                    .map(|(id, wp, _)| (id.clone(), *wp))
                    .collect(),
            };
            Some(self.dependent_bodies_after_mates(&occ_tree)?)
        } else {
            None
        };

        // 3. Atomic commit in-place: replace ONLY dirty definitions & their occurrences.
        if record_undo {
            if preserve_authored_source {
                self.checkpoint_preserving_authored_source();
            } else {
                self.checkpoint();
            }
        }

        let mut rebuilt_map: BTreeMap<String, Arc<cadio_model::Body>> = BTreeMap::new();
        let mut rebuilt_definitions = Vec::with_capacity(rebuilt_bodies.len());
        for (feat_id, next_recipe, arc_body) in rebuilt_bodies {
            let size = match next_recipe.command.as_str() {
                "doc.create_slot" | "doc.create_cylinder" => next_recipe
                    .params
                    .get("height")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or_else(|| Self::body_extent(&arc_body)),
                _ => Self::body_extent(&arc_body),
            } as f32;
            self.brep_scope.seed_body(&feat_id, &arc_body);
            if let Some(feature) = self.document.features.iter_mut().find(|f| f.id == feat_id) {
                feature.body = Some(Arc::clone(&arc_body));
                feature.recipe = Some(next_recipe);
                feature.size = size;
            }
            self.rebuild_cache.evict_definition(&feat_id);
            rebuilt_map.insert(feat_id.clone(), arc_body);
            rebuilt_definitions.push(feat_id);
        }

        let mut skipped_definitions = Vec::new();
        let mut refreshed_occurrences = Vec::new();
        let mut total_occurrences = 0usize;
        let feature_aliases = self.document.feature_aliases.clone();
        let known_feature_ids: BTreeSet<String> = self
            .document
            .features
            .iter()
            .map(|f| f.id.clone())
            .collect();
        for feature in &mut self.document.features {
            if let Some(def_raw) = feature.occurrence_definition() {
                total_occurrences += 1;
                let resolved_def =
                    resolve_alias_in_map(&feature_aliases, &known_feature_ids, def_raw);
                if let Some(new_body) = rebuilt_map.get(resolved_def) {
                    feature.body = Some(Arc::clone(new_body));
                    refreshed_occurrences.push(feature.id.clone());
                }
            } else if feature.body.is_some()
                && !feature.suppressed
                && !rebuilt_map.contains_key(&feature.id)
            {
                skipped_definitions.push(feature.id.clone());
            }
        }

        let moved_occurrences = occurrence_updates.len();
        for (feat_id, world, params) in occurrence_updates {
            self.document.base_placements.insert(feat_id.clone(), world);
            if let Some(feature) = self.document.features.iter_mut().find(|f| f.id == feat_id) {
                feature.placement = Placement::from_degrees(
                    world.x, world.y, world.z, world.spin, world.tilt, world.roll,
                )
                .normalised();
                feature.recipe = Some(Recipe::new(OCCURRENCE, params));
            }
        }
        if let Some(solved_tree) = solved {
            for (id, placement) in base {
                self.document.base_placements.entry(id).or_insert(placement);
            }
            self.document.mates = candidate_mates;
            self.apply_solved_placements(&solved_tree);
            self.document.solved_mates = Some(solved_tree);
        }
        if let Some(dependents) = dependents {
            self.install_dependent_bodies(dependents);
        }
        for (prog_idx, new_rec) in changed_records {
            self.program[prog_idx] = new_rec;
        }
        self.document.parameters = parameters;
        self.document.bindings = bindings;
        self.document.configurations = configurations;
        self.document.active_configuration = active_configuration;
        self.document.evaluated_parameters = eval_params.clone();
        self.document.evaluated_bindings = eval_bindings.clone();
        if !record_undo {
            self.mark_motion_edited();
        }
        self.pending = None;
        self.invalidate_caches();

        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let evaluated_occurrences =
            (refreshed_occurrences.len() + moved_occurrences).min(total_occurrences);
        self.rebuild_cache.set_last_stats(RebuildStats {
            evaluated_definitions: rebuilt_definitions.len(),
            cached_definitions: skipped_definitions.len(),
            evaluated_occurrences,
            cached_occurrences: total_occurrences.saturating_sub(evaluated_occurrences),
            rebuild_ms: elapsed_ms,
            full_replay_fallback: false,
        });
        self.last_dirty_body_rebuild = Some(DirtyBodyRebuildReport {
            rebuilt_definitions,
            skipped_definitions,
            refreshed_occurrences,
            elapsed_ms,
        });
        Ok(true)
    }
}

struct DirtyBodyPlan {
    feature_id: String,
    next_recipe: Recipe,
    check_extent_invariant: bool,
    prev_extent: f64,
}

pub(super) fn has_later_mate_mutation(later: &[Record], mate_id: &str) -> bool {
    later.iter().any(|rec| {
        matches!(rec.command.as_str(), MATE | REMOVE_MATE | SET_MATE_VALUE)
            && rec.params.get("id").and_then(serde_json::Value::as_str) == Some(mate_id)
    })
}

/// Normalize raw record parameters using the exact command parameter struct & defaults used by
/// `Session::create_*` (e.g. `doc.revolve` normalizing omitted/zero `top` to `0.0` for solid
/// profiles and `outer` for annular profiles) so incremental rebuilds match cold replay bit-for-bit.
fn normalize_dirty_creation_params(
    cmd: &str,
    raw: &serde_json::Value,
) -> Option<serde_json::Value> {
    match cmd {
        CREATE_COIL_SPRING => {
            let params: cadio_model::commands::CoilSpringParams =
                serde_json::from_value(raw.clone()).ok()?;
            let mut value = serde_json::to_value(&params).ok()?;
            if let Some(obj) = value.as_object_mut() {
                obj.remove("name");
            }
            Some(value)
        }
        CREATE_BODY => {
            let p: super::builtin::CreateBodyParams = serde_json::from_value(raw.clone()).ok()?;
            let mut value = serde_json::json!({
                "width": p.width,
                "height": p.height,
                "below": p.below,
                "above": p.above,
            });
            if let Some(plane) = p.plane {
                value["plane"] = serde_json::Value::from(plane);
            }
            Some(value)
        }
        "doc.create_cylinder" => {
            let p: super::builtin::CylinderParams = serde_json::from_value(raw.clone()).ok()?;
            Some(serde_json::json!({
                "radius": p.radius,
                "height": p.height,
            }))
        }
        "doc.create_slot" => {
            let p: super::builtin::SlotParams = serde_json::from_value(raw.clone()).ok()?;
            let mut value = serde_json::json!({
                "length": p.length,
                "width": p.width,
                "height": p.height,
            });
            if let Some(plane) = p.plane {
                value["plane"] = serde_json::Value::from(plane);
            }
            Some(value)
        }
        TORUS => {
            let p: super::builtin::TorusParams = serde_json::from_value(raw.clone()).ok()?;
            let mut value = serde_json::json!({
                "major_radius": p.major_radius,
                "minor_radius": p.minor_radius,
            });
            if let Some(inner_radius) = p.inner_radius {
                value["inner_radius"] = serde_json::Value::from(inner_radius);
            }
            Some(value)
        }
        "doc.revolve" => {
            let p: super::builtin::RevolveParams = serde_json::from_value(raw.clone()).ok()?;
            let top = if p.top > 0.0 {
                p.top
            } else if p.inner > 0.0 {
                p.outer
            } else {
                0.0
            };
            Some(serde_json::json!({
                "inner": p.inner,
                "outer": p.outer,
                "top": top,
                "height": p.height,
                "angle": p.angle,
                "axis": p.axis,
            }))
        }
        _ => None,
    }
}

fn record_single_created_id(record: &Record) -> Option<String> {
    match record.resolved.get("created") {
        Some(created) if created.len() == 1 => Some(created[0].clone()),
        None if record.at.is_some() => Some(record.id.clone()),
        _ => None,
    }
}

fn resolve_alias_in_map<'a>(
    aliases: &'a BTreeMap<String, String>,
    known: &BTreeSet<String>,
    id: &'a str,
) -> &'a str {
    let mut current = id;
    for _ in 0..16 {
        if known.contains(current) {
            return current;
        }
        let Some(next) = aliases.get(current) else {
            return current;
        };
        if next == current {
            return current;
        }
        current = next.as_str();
    }
    current
}

fn later_record_mutates_occurrence(later: &[Record], feat_id: &str) -> bool {
    later.iter().any(|rec| {
        rec.resolved
            .get("beside")
            .is_some_and(|ids| ids.iter().any(|id| id == feat_id))
            || match rec.command.as_str() {
                "doc.place" | SET_PARAMS | "doc.delete" | "doc.set_suppressed" => {
                    rec.params.get("id").and_then(serde_json::Value::as_str) == Some(feat_id)
                        || rec
                            .resolved
                            .get("target")
                            .is_some_and(|ids| ids.iter().any(|id| id == feat_id))
                }
                PATTERN_LINEAR | PATTERN_CIRCULAR => {
                    rec.params
                        .get("definition")
                        .and_then(serde_json::Value::as_str)
                        == Some(feat_id)
                }
                _ => false,
            }
    })
}

fn has_prior_feature_record(earlier: &[Record]) -> bool {
    earlier.iter().any(|rec| {
        rec.resolved
            .get("created")
            .is_some_and(|ids| !ids.is_empty())
            || (rec.at.is_some()
                && rec.may_create_feature()
                && !rec.resolved.contains_key("target"))
    })
}

/// Returns `true` when any later record creates a feature whose placement can be auto-arranged
/// via `Session::next_placement` (primitives, profiles, STEP/DXF/SVG imports, sweeps, lofts,
/// partitions, weld/sheet primitives, or any record carrying an explicit `beside` hint).
fn has_later_auto_arranged_record(later: &[Record]) -> bool {
    later.iter().any(|rec| {
        if matches!(
            rec.command.as_str(),
            OCCURRENCE
                | PATTERN_LINEAR
                | PATTERN_CIRCULAR
                | cadio_model::commands::BOOLEAN
                | cadio_model::commands::CUT
                | cadio_model::commands::SHELL
                | MATE
                | SET_MATE_VALUE
                | REMOVE_MATE
                | SET_PARAMS
                | "doc.place"
                | "doc.show"
                | "doc.hide"
                | "doc.set_material"
        ) || rec.command.starts_with("doc.export_")
        {
            return false;
        }
        let anchored_profile = rec.command == cadio_model::commands::CREATE_PROFILE
            && !cadio_model::Record::can_arrange(&rec.command, &rec.params);
        if anchored_profile {
            return false;
        }
        let creates_feature = rec
            .resolved
            .get("created")
            .is_some_and(|ids| !ids.is_empty())
            || rec.may_create_feature();
        creates_feature && (rec.at.is_none() || rec.resolved.contains_key("beside"))
    })
}

/// Returns `true` when changing the dirty body's `layout_width()` would alter either its own
/// auto-arranged `next_placement` (`adjacent_x` after a prior body or explicit `beside`) or any
/// later auto-arranged primitive's placement.
fn dirty_record_needs_extent_invariant(
    program: &[Record],
    record_idx: usize,
    feat_id: &str,
) -> bool {
    let create_idx = if is_dirty_body_creation_command(&program[record_idx].command) {
        Some(record_idx)
    } else {
        program[..record_idx]
            .iter()
            .position(|rec| record_single_created_id(rec).as_deref() == Some(feat_id))
    };
    let Some(c_idx) = create_idx else {
        return true;
    };
    let create_rec = &program[c_idx];
    if create_rec.resolved.contains_key("beside")
        || has_later_auto_arranged_record(&program[c_idx + 1..])
    {
        return true;
    }
    create_rec.at.is_none() && has_prior_feature_record(&program[..c_idx])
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

impl Session {
    /// Returns `true` when any later record depends on `feat_id` OR transitively on any
    /// occurrence/pattern of `feat_id` (booleans, fillets, shells, projections, mirrors, drafts,
    /// deletes, suppressions, later `set_params`, or `beside` auto-arrangement).
    /// Passive consumers (`doc.occurrence`, `doc.mate`, `doc.place`, visibility, materials,
    /// exports) are safe.
    fn later_record_blocks_dirty_body(
        &self,
        later: &[Record],
        feat_id: &str,
        ignore_rel_idx: Option<usize>,
    ) -> bool {
        let mut affected: BTreeSet<String> = BTreeSet::new();
        affected.insert(feat_id.to_owned());

        for (rel_idx, rec) in later.iter().enumerate() {
            if ignore_rel_idx == Some(rel_idx) {
                continue;
            }
            if rec.resolved.get("beside").is_some_and(|ids| {
                ids.iter()
                    .any(|id| affected.contains(self.resolve_feature_alias(id)))
            }) {
                return true;
            }
            let cmd = rec.command.as_str();
            if matches!(cmd, OCCURRENCE | PATTERN_LINEAR | PATTERN_CIRCULAR) {
                if let Some(def_raw) = rec
                    .params
                    .get("definition")
                    .and_then(serde_json::Value::as_str)
                    && affected.contains(self.resolve_feature_alias(def_raw))
                {
                    for created_id in record_created_ids(rec) {
                        affected.insert(created_id);
                    }
                }
                continue;
            }
            if cmd.starts_with("doc.export_")
                || matches!(
                    cmd,
                    MATE | SET_MATE_VALUE
                        | REMOVE_MATE
                        | "doc.place"
                        | "doc.show"
                        | "doc.hide"
                        | "doc.set_material"
                )
            {
                continue;
            }
            if record_references_any_id(rec, &affected, |raw| self.resolve_feature_alias(raw)) {
                return true;
            }
        }
        // Also guard against any active feature whose recipe carries live edge projections
        // referencing `feat_id` or any of its occurrences (even if added via an edit).
        self.document.features.iter().any(|f| {
            !f.suppressed
                && f.recipe.as_ref().is_some_and(|recipe| {
                    super::projection::has_projections(recipe)
                        && value_projections_reference_any(&recipe.params, &affected, |raw| {
                            self.resolve_feature_alias(raw)
                        })
                })
        })
    }
}

fn id_matches<'a>(
    raw: &'a str,
    targets: &BTreeSet<String>,
    resolve: &impl Fn(&'a str) -> &'a str,
) -> bool {
    targets.contains(raw) || targets.contains(resolve(raw))
}

fn record_references_any_id<'a>(
    record: &'a Record,
    targets: &BTreeSet<String>,
    resolve: impl Fn(&'a str) -> &'a str,
) -> bool {
    for ids in record.resolved.values() {
        if ids.iter().any(|id| id_matches(id, targets, &resolve)) {
            return true;
        }
    }
    for key in [
        "id",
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
        if record
            .params
            .get(key)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|raw| id_matches(raw, targets, &resolve))
        {
            return true;
        }
    }
    if record
        .params
        .get("tools")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|arr| {
            arr.iter().any(|v| {
                v.as_str()
                    .is_some_and(|raw| id_matches(raw, targets, &resolve))
            })
        })
    {
        return true;
    }
    value_projections_reference_any(&record.params, targets, resolve)
}

fn value_projections_reference_any<'a>(
    params: &'a serde_json::Value,
    targets: &BTreeSet<String>,
    resolve: impl Fn(&'a str) -> &'a str,
) -> bool {
    for nested_arr in [
        params.get("projections"),
        params.get("sections"),
        params.get("params").and_then(|p| p.get("projections")),
    ]
    .into_iter()
    .flatten()
    .filter_map(serde_json::Value::as_array)
    {
        for item in nested_arr {
            for key in ["entity", "feature", "source", "body", "target"] {
                if item
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|raw| id_matches(raw, targets, &resolve))
                {
                    return true;
                }
            }
        }
    }
    false
}
