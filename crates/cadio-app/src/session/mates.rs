use super::*;
use std::collections::BTreeSet;

fn endpoints_available(
    mate: &cadio_model::mate::AssemblyMate,
    available: impl Fn(&str) -> bool,
) -> bool {
    available(&mate.parent.entity) && available(&mate.child.entity)
}

impl Session {
    /// Active parametric assembly mates declared in this document.
    pub fn mates(&self) -> &[cadio_model::mate::AssemblyMate] {
        &self.document.mates
    }

    /// Latest solved mate tree when at least one mate is active.
    pub fn solved_mates(&self) -> Option<&cadio_model::mate::SolvedMateTree> {
        self.document.solved_mates.as_ref()
    }

    /// Live operands read the solved tree. Historical operands need only
    /// the mate graph at that command, not a fresh geometric solve.
    pub(super) fn placement_inputs<'a>(
        &'a self,
        program: &'a [cadio_model::Record],
        mut pending: BTreeSet<(String, bool)>,
        bases: &mut BTreeMap<String, bool>,
        mates: &mut BTreeMap<&'a str, bool>,
    ) -> Option<()> {
        use cadio_model::commands::{MATE, REMOVE_MATE};
        use cadio_model::mate::MateKind::*;
        let mut parents = BTreeMap::<_, Vec<_>>::new();
        let mut declared = BTreeMap::new();
        if program.len() == self.program().len() {
            for m in self.solved_mates().into_iter().flat_map(|s| &s.mates) {
                parents.entry(m.child_entity.as_str()).or_default().push((
                    m.id.as_str(),
                    m.parent_entity.as_str(),
                    &m.kind,
                ));
            }
        } else {
            let mut suppressed = BTreeMap::new();
            for record in program {
                let p = &record.params;
                match record.command.as_str() {
                    MATE => {
                        let mate =
                            serde_json::from_value::<cadio_model::mate::AssemblyMate>(p.clone())
                                .ok()?;
                        declared.insert(p["id"].as_str()?, mate);
                    }
                    REMOVE_MATE => {
                        declared.remove(p["id"].as_str()?);
                    }
                    "doc.set_suppressed" => {
                        suppressed.insert(p["id"].as_str()?, p["suppressed"].as_bool()?);
                    }
                    _ => {}
                }
            }
            for (&id, m) in &declared {
                if endpoints_available(m, |id| suppressed.get(id) != Some(&true)) {
                    parents.entry(m.child.entity.as_str()).or_default().push((
                        id,
                        m.parent.entity.as_str(),
                        &m.kind,
                    ));
                }
            }
        }
        let mut seen = BTreeSet::new();
        while let Some((id, position)) = pending.pop_first() {
            if !seen.insert((id.clone(), position)) {
                continue;
            }
            let Some(incoming) = parents.get(id.as_str()) else {
                *bases.entry(id).or_default() |= position;
                continue;
            };
            for (mate, parent, kind) in incoming {
                *mates.entry(*mate).or_default() |= position;
                let orientation = matches!(kind, Parallel | Perpendicular | Angle { .. });
                let planar = matches!(kind, Coincident | Distance { .. });
                pending.insert(((*parent).to_owned(), position && !orientation));
                // Planar mates keep rotation, concentric mates also keep
                // axial distance and orientation mates keep translation.
                if orientation || planar || matches!(kind, Concentric) {
                    *bases.entry(id.clone()).or_default() |= position && !planar;
                }
            }
        }
        Some(())
    }

    /// Base (pre-mate) occurrence placements keyed by active non-suppressed computed feature ID.
    pub(super) fn build_base_placements(
        &self,
    ) -> std::collections::BTreeMap<String, cadio_model::OccurrencePlacement> {
        self.computed_features()
            .iter()
            .filter(|feature| !feature.suppressed)
            .map(|feature| {
                let placement = self
                    .document
                    .base_placements
                    .get(&feature.id)
                    .copied()
                    .unwrap_or_else(|| feature.placement.to_occurrence_placement());
                (feature.id.clone(), placement)
            })
            .collect()
    }

    pub(super) fn apply_solved_placements(&mut self, solved: &cadio_model::mate::SolvedMateTree) {
        for feature in &mut self.document.features {
            if let Some(placed) = solved.placements.get(&feature.id) {
                feature.placement = Placement::from_degrees(
                    placed.x,
                    placed.y,
                    placed.z,
                    placed.spin,
                    placed.tilt,
                    placed.roll,
                );
            }
        }
    }

    fn active_mates(
        &self,
        base: &BTreeMap<String, cadio_model::OccurrencePlacement>,
    ) -> Vec<cadio_model::mate::AssemblyMate> {
        self.document
            .mates
            .iter()
            .filter(|mate| endpoints_available(mate, |id| base.contains_key(id)))
            .cloned()
            .collect()
    }

    /// A change in active mates can move an otherwise untouched projection source.
    /// Validate its downstream geometry before recording the undo step.
    pub(super) fn commit_assembly_edit(&mut self, mut staged: Session) -> Result<(), String> {
        staged.solve_placements()?;
        self.evaluate_dependencies(&mut staged)?;
        staged.refresh_occurrence_bodies();
        self.checkpoint();
        staged.document.authored_rust_source = None;
        staged.document.ast_bindings = None;
        self.document = staged.document;
        self.brep_scope = staged.brep_scope;
        self.rollback = staged.rollback;
        self.invalidate_caches();
        Ok(())
    }

    /// Re-solve active mates whose parent and child are currently active and apply solved
    /// transforms to child features.
    pub(super) fn resolve_mates(&mut self) {
        if self.solve_placements().is_err() {
            self.document.solved_mates = None;
        }
        self.invalidate_scene_cache();
    }

    /// Enable or disable deferred mate solving during batch document replay.
    pub(super) fn set_defer_mate_solve(&mut self, defer: bool) {
        self.defer_mate_solve = defer;
    }

    /// Return `true` when one or more mates were buffered during deferred replay and have not
    /// yet been solved.
    pub(super) fn has_pending_deferred_mates(&self) -> bool {
        self.deferred_mates_pending
    }

    fn validate_mate_endpoints_exist(
        &self,
        mate: &cadio_model::mate::AssemblyMate,
    ) -> Result<(), String> {
        for (role, entity_id) in [
            ("parent", &mate.parent.entity),
            ("child", &mate.child.entity),
        ] {
            if !self.document.features.iter().any(|f| f.id == *entity_id) {
                return Err(cadio_model::mate::MateError::InvalidAnchor {
                    reason: format!("unknown {role} occurrence `{entity_id}`"),
                }
                .to_string());
            }
        }
        Ok(())
    }

    fn validate_deferred_mate_endpoints(&self) -> Result<(), String> {
        for mate in &self.document.mates {
            self.validate_mate_endpoints_exist(mate)?;
        }
        Ok(())
    }

    /// Occurrence IDs explicitly marked as grounded kinematic roots.
    pub(super) fn grounded_occurrences(&self) -> Vec<String> {
        let mut grounded: BTreeSet<String> = self
            .document
            .features
            .iter()
            .filter(|f| {
                !f.suppressed
                    && f.recipe.as_ref().is_some_and(|r| {
                        r.command == cadio_model::commands::OCCURRENCE
                            && r.params
                                .get("grounded")
                                .and_then(serde_json::Value::as_bool)
                                == Some(true)
                    })
            })
            .map(|f| f.id.clone())
            .collect();
        for r in &self.program {
            if r.command == cadio_model::commands::OCCURRENCE
                && r.params
                    .get("grounded")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
            {
                if let Some(created) = r.resolved.get("created") {
                    for id in created {
                        grounded.insert(id.clone());
                    }
                } else {
                    grounded.insert(r.id.clone());
                }
            }
        }
        grounded.into_iter().collect()
    }

    /// Occurrence IDs marked `flexible: true` so their internal sub-assembly mates participate in
    /// the parent coupled solver.
    pub fn flexible_occurrences(&self) -> Vec<String> {
        let mut flexible: BTreeSet<String> = self
            .document
            .features
            .iter()
            .filter(|f| {
                !f.suppressed
                    && f.recipe.as_ref().is_some_and(|r| {
                        r.command == cadio_model::commands::OCCURRENCE
                            && r.params
                                .get("flexible")
                                .and_then(serde_json::Value::as_bool)
                                == Some(true)
                    })
            })
            .map(|f| f.id.clone())
            .collect();
        for r in &self.program {
            if r.command == cadio_model::commands::OCCURRENCE
                && r.params
                    .get("flexible")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
            {
                if let Some(created) = r.resolved.get("created") {
                    for id in created {
                        flexible.insert(id.clone());
                    }
                } else {
                    flexible.insert(r.id.clone());
                }
            }
        }
        flexible.into_iter().collect()
    }

    pub(super) fn solve_active_mates_placements(
        &self,
        base: &std::collections::BTreeMap<String, cadio_model::OccurrencePlacement>,
        mates: &[cadio_model::mate::AssemblyMate],
    ) -> Result<cadio_model::mate::SolvedMateTree, String> {
        let grounded = self.grounded_occurrences();
        mate_solver::solve_assembly_mates_placements_with_grounded(base, mates, &grounded)
            .map_err(|err| err.to_string())
    }

    pub(super) fn flush_deferred_mates(&mut self) -> Result<(), String> {
        if !self.deferred_mates_pending {
            return Ok(());
        }
        self.deferred_mates_pending = false;
        self.validate_deferred_mate_endpoints()?;
        let base = self.build_base_placements();
        for (id, placement) in &base {
            self.document
                .base_placements
                .entry(id.clone())
                .or_insert(*placement);
        }
        let active_mates = self.active_mates(&base);
        let grounded = self.grounded_occurrences();
        let solved = mate_solver::solve_assembly_mates_placements_with_grounded(
            &base,
            &active_mates,
            &grounded,
        )
        .map_err(|error| error.to_string())?;
        let dependents = self.dependent_bodies_after_mates(&solved)?;
        self.apply_solved_placements(&solved);
        self.document.solved_mates = (!self.document.mates.is_empty()).then_some(solved);
        self.install_dependent_bodies(dependents);
        self.invalidate_caches();
        Ok(())
    }

    pub(super) fn solve_placements(&mut self) -> Result<(), String> {
        if self.document.mates.is_empty() {
            self.document.solved_mates = None;
            return Ok(());
        }
        let base = self.build_base_placements();
        for (id, placement) in &base {
            self.document
                .base_placements
                .entry(id.clone())
                .or_insert(*placement);
        }
        let active_mates = self.active_mates(&base);
        let grounded = self.grounded_occurrences();
        let solved = mate_solver::solve_assembly_mates_placements_with_grounded(
            &base,
            &active_mates,
            &grounded,
        )
        .map_err(|error| error.to_string())?;
        self.apply_solved_placements(&solved);
        self.document.solved_mates = Some(solved);
        Ok(())
    }

    /// Validate, add, and solve a parametric assembly mate atomically in one undo step.
    pub fn add_mate(
        &mut self,
        mate: cadio_model::mate::AssemblyMate,
    ) -> Result<cadio_model::mate::SolvedMateInfo, String> {
        mate.validate().map_err(|error| error.to_string())?;
        if self.defer_mate_solve {
            if self.document.mates.iter().any(|m| m.id == mate.id) {
                return Err(cadio_model::mate::MateError::DuplicateMateId {
                    id: mate.id.clone(),
                }
                .to_string());
            }
            self.validate_mate_endpoints_exist(&mate)?;
            let info = cadio_model::mate::SolvedMateInfo {
                id: mate.id.clone(),
                parent_entity: mate.parent.entity.clone(),
                child_entity: mate.child.entity.clone(),
                kind: mate.kind.clone(),
                dof: cadio_model::mate::MateDofKind::Fixed,
            };
            self.document.mates.push(mate);
            self.deferred_mates_pending = true;
            return Ok(info);
        }
        let base = self.build_base_placements();
        let mut candidate = self.document.mates.clone();
        candidate.push(mate.clone());
        let grounded = self.grounded_occurrences();
        let solved = mate_solver::solve_assembly_mates_placements_with_grounded(
            &base, &candidate, &grounded,
        )
        .map_err(|error| error.to_string())?;
        let info = solved
            .mate(&mate.id)
            .cloned()
            .ok_or_else(|| format!("solved mate `{}` missing from mate tree", mate.id))?;
        self.commit_mate_solution(base, candidate, solved)?;
        Ok(info)
    }

    /// Remove an existing mate by ID and re-solve remaining mates atomically in one undo step.
    pub fn remove_mate(&mut self, id: &str) -> Result<(), String> {
        if id.trim().is_empty() {
            return Err("mate removal names no mate identity".to_owned());
        }
        if !self.document.mates.iter().any(|mate| mate.id == id) {
            return Err(
                cadio_model::mate::MateError::UnknownMate { id: id.to_owned() }.to_string(),
            );
        }
        let base = self.build_base_placements();
        let remaining: Vec<cadio_model::mate::AssemblyMate> = self
            .document
            .mates
            .iter()
            .filter(|mate| mate.id != id)
            .cloned()
            .collect();
        let grounded = self.grounded_occurrences();
        let solved = mate_solver::solve_assembly_mates_placements_with_grounded(
            &base, &remaining, &grounded,
        )
        .map_err(|error| error.to_string())?;
        self.commit_mate_solution(base, remaining, solved)
    }

    /// Update a scalar mate's value (`distance`, `angle`, `revolute`, or `slider`) and re-solve
    /// atomically in one undo step.
    pub fn set_mate_value(
        &mut self,
        id: &str,
        value: f64,
    ) -> Result<cadio_model::mate::SolvedMateInfo, String> {
        if id.trim().is_empty() {
            return Err("mate value update names no mate identity".to_owned());
        }
        let mut candidate = self.document.mates.clone();
        cadio_model::mate::apply_mate_value(&mut candidate, id, value)
            .map_err(|error| error.to_string())?;
        let base = self.build_base_placements();
        let grounded = self.grounded_occurrences();
        let solved = mate_solver::solve_assembly_mates_placements_with_grounded(
            &base, &candidate, &grounded,
        )
        .map_err(|error| error.to_string())?;
        let info = solved
            .mate(id)
            .cloned()
            .ok_or_else(|| format!("solved mate `{id}` missing from mate tree"))?;
        self.commit_mate_solution(base, candidate, solved)?;
        Ok(info)
    }

    fn commit_mate_solution(
        &mut self,
        base: std::collections::BTreeMap<String, cadio_model::OccurrencePlacement>,
        mates: Vec<cadio_model::mate::AssemblyMate>,
        solved: cadio_model::mate::SolvedMateTree,
    ) -> Result<(), String> {
        let dependents = self.dependent_bodies_after_mates(&solved)?;
        self.checkpoint();
        for (id, placement) in base {
            self.document.base_placements.entry(id).or_insert(placement);
        }
        self.document.mates = mates;
        self.apply_solved_placements(&solved);
        self.document.solved_mates = (!self.document.mates.is_empty()).then_some(solved);
        self.install_dependent_bodies(dependents);
        self.invalidate_caches();
        Ok(())
    }

    /// Solve a candidate scalar mate value without mutating `Session`, revision, or undo history.
    pub fn preview_mate_value(
        &self,
        id: &str,
        value: f64,
    ) -> Result<cadio_model::mate::SolvedMateTree, String> {
        if id.trim().is_empty() {
            return Err("mate preview names no mate identity".to_owned());
        }
        let mut candidate = self.document.mates.clone();
        cadio_model::mate::apply_mate_value(&mut candidate, id, value)
            .map_err(|error| error.to_string())?;
        let base = self.build_base_placements();
        let grounded = self.grounded_occurrences();
        mate_solver::solve_assembly_mates_placements_with_grounded(&base, &candidate, &grounded)
            .map_err(|error| error.to_string())
    }

    /// Observe current assembly Jacobian rank, remaining DOF, residual, and cycle status
    /// without mutating `Session`.
    pub fn observe_assembly_dof(&self) -> Result<mate_solver::AssemblySolveOutcome, String> {
        let base = self.build_base_placements();
        let active_mates = self.active_mates(&base);
        let grounded = self.grounded_occurrences();
        mate_solver::solve_assembly_mates_with_grounded(&base, &active_mates, &grounded)
            .map_err(|error| error.to_string())
    }

    /// Observe pure-Rust Jacobian SVD over-constraint diagnostics, remaining DOF, consistent
    /// redundant vs. conflicting mates, active inequality limits, and flexible occurrences
    /// without mutating `Session`, revision, or undo history.
    pub fn observe_assembly_constraints(
        &self,
    ) -> Result<mate_solver::coupled::AssemblyConstraintsSnapshot, String> {
        let base = self.build_base_placements();
        let mut current = std::collections::BTreeMap::new();
        for feature in self.computed_features() {
            if !feature.suppressed && base.contains_key(&feature.id) {
                current.insert(
                    feature.id.clone(),
                    feature.placement.to_occurrence_placement(),
                );
            }
        }
        let active_mates = self.active_mates(&base);
        let grounded = self.grounded_occurrences();
        let flexible = self.flexible_occurrences();
        mate_solver::coupled::analyze_assembly_constraints(
            &base,
            &current,
            &active_mates,
            &grounded,
            flexible,
        )
        .map_err(|error| error.to_string())
    }

    /// Articulate an assembly occurrence or mate along its remaining DOF (non-mutating when
    /// `commit == false`, or 1-step undoable when `commit == true`).
    pub fn drag_dof(
        &mut self,
        params: &cadio_model::commands::DragDofParams,
    ) -> Result<mate_solver::AssemblySolveOutcome, String> {
        params.validate()?;
        let base = self.build_base_placements();
        let mut current = std::collections::BTreeMap::new();
        for feature in self.computed_features() {
            if !feature.suppressed && base.contains_key(&feature.id) {
                current.insert(
                    feature.id.clone(),
                    feature.placement.to_occurrence_placement(),
                );
            }
        }
        let active_mates = self.active_mates(&base);

        let target_is_mate = active_mates.iter().any(|m| m.id == params.target);
        let target_has_scalar_mate = !target_is_mate
            && active_mates
                .iter()
                .filter(|m| m.child.entity == params.target && m.kind.scalar_value().is_some())
                .count()
                == 1;

        let mut eff_delta = params.delta;
        let mut eff_value = params.value;
        if let Some(ax) = params.axis {
            let len = (ax[0] * ax[0] + ax[1] * ax[1] + ax[2] * ax[2]).sqrt();
            let u = [ax[0] / len, ax[1] / len, ax[2] / len];
            if let Some(d) = eff_delta {
                let proj = d[0] * u[0] + d[1] * u[1] + d[2] * u[2];
                eff_delta = Some([u[0] * proj, u[1] * proj, u[2] * proj]);
            } else if let Some(v) = eff_value
                && !target_is_mate
                && !target_has_scalar_mate
            {
                eff_delta = Some([u[0] * v, u[1] * v, u[2] * v]);
                eff_value = None;
            }
        }

        let grounded = self.grounded_occurrences();
        let outcome = mate_solver::drag_assembly_dof_with_grounded(
            &base,
            &current,
            &active_mates,
            &params.target,
            eff_delta,
            eff_value,
            &grounded,
        )
        .map_err(|error| error.to_string())?;

        if params.commit {
            let mut candidate = self.document.mates.clone();
            let scalar_mate = if target_is_mate {
                Some(params.target.as_str())
            } else if target_has_scalar_mate {
                active_mates
                    .iter()
                    .find(|m| m.child.entity == params.target && m.kind.scalar_value().is_some())
                    .map(|m| m.id.as_str())
            } else {
                None
            };
            if let Some((id, value)) = scalar_mate.zip(eff_value) {
                cadio_model::mate::apply_mate_value(&mut candidate, id, value)
                    .map_err(|error| error.to_string())?;
            }
            self.commit_mate_solution(base, candidate, outcome.to_solved_mate_tree())?;
        }
        Ok(outcome)
    }
}
