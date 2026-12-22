//! Model-space projection and reevaluation of dependent bodies.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cadio_model::sketch::ProfileProjection;
use cadio_model::{
    Body, CurveDef, Edge, EntityId, Plane, Point3, ProjectedEdgeLink, Segment, TopologyJournal,
};
use serde_json::json;

use super::links::{PlacedBody, placed_body};
use super::{DrawnProfile, Feature, Placement, Recipe, Session, brep_scope::EntityCategory};

impl Session {
    pub fn create_profile(
        &mut self,
        spec: DrawnProfile,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let DrawnProfile {
            points,
            arcs,
            dimensions,
            projections,
            holes,
            width,
            height,
            plane,
            below,
            above,
            at,
        } = spec;
        let mut params = serde_json::json!({
            "points": points
                .iter()
                .map(|point| serde_json::json!([point[0], point[1]]))
                .collect::<Vec<_>>(),
            "below": below,
            "above": above,
            "at": at,
        });
        if !projections.is_empty() {
            params["projections"] = serde_json::json!(projections);
            if width > 0.0 || height > 0.0 {
                return Err("projected outlines take their size from their points".to_owned());
            }
        }
        if !dimensions.is_empty() {
            params["dimensions"] = serde_json::json!(
                dimensions
                    .iter()
                    .map(|(segment, kind, value)| serde_json::json!({
                        "segment": segment,
                        "kind": kind,
                        "value": value,
                    }))
                    .collect::<Vec<_>>()
            );
        }
        if !arcs.is_empty() {
            params["arcs"] = serde_json::json!(
                arcs.iter()
                    .map(|(after, through)| serde_json::json!({
                        "after": after,
                        "through": [through[0], through[1]],
                    }))
                    .collect::<Vec<_>>()
            );
        }
        if !holes.is_empty() {
            params["holes"] = serde_json::json!(
                holes
                    .iter()
                    .map(|hole| hole
                        .iter()
                        .map(|point| serde_json::json!([point[0], point[1]]))
                        .collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            );
        }
        if let Some(plane) = plane {
            params["plane"] = serde_json::Value::from(plane);
        }
        if projections.is_empty() {
            // A drawn outline has a size, and the panel edits it: width and height start at the
            // bounds the points span, and a row that is changed scales the outline to it. The
            // rows therefore come from the points, which is what makes them honest.
            let corners: Vec<cadio_model::Point2> = points
                .iter()
                .map(|point| cadio_model::Point2::new(point[0], point[1]))
                .collect();
            let arc_points: Vec<(usize, cadio_model::Point2)> = arcs
                .iter()
                .map(|(after, through)| (*after, cadio_model::Point2::new(through[0], through[1])))
                .collect();
            let outline =
                cadio_model::Profile::from_segments(Self::segments_of(&corners, &arc_points)?);
            outline
                .check()
                .map_err(|problem| problem.words().to_owned())?;
            let (natural_width, natural_height) = Self::span_of(&corners);
            params["width"] =
                serde_json::Value::from(if width > 0.0 { width } else { natural_width });
            params["height"] =
                serde_json::Value::from(if height > 0.0 { height } else { natural_height });
        }
        self.create_from(
            Recipe::new(cadio_model::commands::CREATE_PROFILE, params),
            name,
        )
    }

    fn projection_source(&self, entity: &str) -> Result<PlacedBody<'_>, String> {
        self.computed_features()
            .iter()
            .find(|feature| feature.id == entity)
            .and_then(|feature| placed_body(self, feature, |f| f.placement))
            .ok_or_else(|| format!("no active body `{entity}` for sketch projection"))
    }

    pub(crate) fn project_picked_edge(
        &self,
        entity: &str,
        index: usize,
        plane: Plane,
    ) -> Result<ProjectedEdgeLink, String> {
        let source = self.projection_source(entity)?;
        let body = source.body;
        let index = super::display::model_edge(body, source.placement, index)
            .ok_or_else(|| format!("the picked line on `{entity}` has no B-Rep edge"))?;
        self.project_edge(entity, index, plane)
    }

    pub(crate) fn saved_projection_links(
        &self,
        recipe: &Recipe,
        plane: Plane,
    ) -> Result<Vec<ProjectedEdgeLink>, String> {
        profile_projections(recipe)?
            .into_iter()
            .map(|reference| {
                let (source, index) = self.resolve_projection_edge(&reference)?;
                self.project_model_edge(source, index, plane)
            })
            .collect()
    }

    pub(crate) fn project_edge(
        &self,
        entity: &str,
        index: usize,
        plane: Plane,
    ) -> Result<ProjectedEdgeLink, String> {
        let source = self.projection_source(entity)?;
        if source.feature.suppressed || source.feature.hidden {
            return Err(format!(
                "`{entity}` is hidden or suppressed and cannot be projected"
            ));
        }
        self.project_model_edge(source, index, plane)
    }

    fn project_model_edge(
        &self,
        source: PlacedBody<'_>,
        index: usize,
        plane: Plane,
    ) -> Result<ProjectedEdgeLink, String> {
        let entity = &source.feature.id;
        let body = source.body;
        let edge = body
            .edges
            .get(index)
            .ok_or_else(|| format!("edge index {index} is out of bounds for `{entity}`"))?;
        let [from, to] = edge_points(body, edge)?;
        let points = match body.curve(edge.curve) {
            Some(CurveDef::Line { .. }) => vec![from, to],
            Some(curve) => {
                let mut points: Vec<_> = (0..=32)
                    .map(|i| curve.point_at(f64::from(i) / 32.0))
                    .collect();
                if points[0].distance(from) > points[32].distance(from) {
                    points.reverse();
                }
                points[0] = from;
                points[32] = to;
                points
            }
            None => return Err(format!("edge {} has no curve", edge.id.value())),
        };
        let points: Vec<_> = points
            .into_iter()
            .map(|point| plane.to_2d(source.placement.apply(point)))
            .collect();
        let segments = points
            .windows(2)
            .filter(|pair| pair[0].distance(pair[1]) > 1e-8)
            .map(|pair| Segment::Line {
                from: pair[0],
                to: pair[1],
            })
            .collect();
        ProjectedEdgeLink::new(
            Some(format!("{entity}/edge/{}", edge.id.value())),
            entity,
            edge.id.value(),
            points,
            segments,
        )
    }

    fn resolve_projection_edge(
        &self,
        projection: &ProfileProjection,
    ) -> Result<(PlacedBody<'_>, usize), String> {
        let source = self.projection_source(&projection.entity)?;
        let body = source.body;
        let (ids, _) = self.brep_scope.resolve_typed_entity(
            &source.feature.id,
            EntityId::new(projection.edge),
            EntityCategory::Edge,
            body,
        );
        let [id] = ids.as_slice() else {
            return Err(format!(
                "projected edge {} on `{}` has no unique successor",
                projection.edge, source.feature.id
            ));
        };
        let index = body
            .edges
            .iter()
            .position(|edge| edge.id == *id)
            .ok_or_else(|| {
                format!(
                    "projected edge {} on `{}` is missing",
                    projection.edge, source.feature.id
                )
            })?;
        Ok((source, index))
    }

    pub(super) fn resolve_profile_projections(
        &self,
        recipe: &mut Recipe,
        before: usize,
        placement: Placement,
    ) -> Result<(), String> {
        let projections = profile_projections(recipe)?;
        if projections.is_empty() {
            return Ok(());
        }
        if ["width", "height"].iter().any(|key| {
            recipe
                .params
                .get(*key)
                .and_then(serde_json::Value::as_f64)
                .is_some_and(|size| size > 0.0)
        }) {
            return Err("projected outlines take their size from their points".to_owned());
        }
        let plane_name = recipe
            .params
            .get("plane")
            .and_then(serde_json::Value::as_str);
        let plane = placement.apply_plane(self.resolve_plane_word(plane_name)?);
        let points = Self::pairs_of(recipe.params.get("points"));
        let points = cadio_model::sketch::projected_points(points, &projections, |projection| {
            if !self
                .computed_features()
                .iter()
                .take(before)
                .any(|feature| feature.id == projection.entity)
            {
                return Err(format!(
                    "projection source `{}` must precede its sketch",
                    projection.entity
                ));
            }
            let (source, index) = self.resolve_projection_edge(projection)?;
            let body = source.body;
            let edge = &body.edges[index];
            Ok(edge_points(body, edge)?.map(|point| plane.to_2d(source.placement.apply(point))))
        })?;
        recipe.params["points"] = json!(points);
        Ok(())
    }

    pub(super) fn solve_profile_constraints(
        id: &str,
        recipe: Recipe,
        constraints: &[super::sketch_constraints::SketchConstraint],
    ) -> Result<Recipe, String> {
        use super::sketch_constraints::{self, ConstraintKind, SketchConstraint};

        let has_projections = has_projections(&recipe);
        if constraints.is_empty() && !has_projections {
            return Ok(recipe);
        }
        let (points, arcs) = Self::recipe_profile_geometry(&recipe);
        let projected: BTreeSet<_> = profile_projections(&recipe)?
            .into_iter()
            .flat_map(|projection| projection.vertices.into_iter().flatten())
            .collect();
        let mut active_constraints = constraints.to_vec();
        for dimension in Self::outline_dimensions(&recipe)? {
            let a = dimension.segment;
            if a >= points.len() {
                return Err(format!("segment {a} of `{id}` is out of bounds"));
            }
            let b = (a + 1) % points.len();
            if !projected.is_empty() {
                let moved = match dimension.kind.as_str() {
                    "length" => [Some(b), None],
                    "radius" => [Some(a), Some(b)],
                    kind => return Err(format!("unsupported outline dimension `{kind}`")),
                };
                if let Some(vertex) = moved.into_iter().flatten().find(|v| projected.contains(v)) {
                    return Err(format!("a dimension cannot move projected vertex {vertex}"));
                }
            }
            let value = dimension.value;
            let kind = if dimension.kind == "length" {
                ConstraintKind::Distance { a, b, value }
            } else {
                ConstraintKind::Radius { arc: a, value }
            };
            active_constraints.push(SketchConstraint::new(kind));
        }
        if active_constraints.is_empty() {
            return Ok(recipe);
        }
        for constraint in &active_constraints {
            sketch_constraints::validate_persisted_constraint(constraint.kind, &points, &arcs)?;
        }
        for &index in &projected {
            let position = points
                .get(index)
                .ok_or_else(|| format!("projected profile vertex {index} is out of bounds"))?;
            active_constraints.push(SketchConstraint::new(ConstraintKind::Fixed {
                vertex: index,
                x: position.x,
                y: position.y,
            }));
        }
        let mut solved_points = points;
        let mut solved_arcs = arcs;
        let report = sketch_constraints::solve_constraints(
            &mut solved_points,
            &mut solved_arcs,
            &active_constraints,
            &[],
            None,
        );
        if report.status == sketch_constraints::ConstraintStatus::Inconsistent {
            let conflicts = if !report.conflict_sources.is_empty() {
                &report.conflict_sources
            } else {
                &report.conflicting_constraints
            };
            if conflicts.is_empty() {
                return Err(format!(
                    "sketch constraints on `{id}` are inconsistent (residual {:.3e})",
                    report.residual
                ));
            }
            return Err(format!(
                "sketch constraints on `{id}` are inconsistent at constraints {conflicts:?} (residual {:.3e})",
                report.residual
            ));
        }

        let mut next_params = recipe.params.clone();
        let Some(params_obj) = next_params.as_object_mut() else {
            return Err(format!("`{id}` profile parameters are not an object"));
        };
        params_obj.insert(
            "points".to_owned(),
            serde_json::json!(
                solved_points
                    .iter()
                    .map(|pt| [pt.x, pt.y])
                    .collect::<Vec<_>>()
            ),
        );
        if !solved_arcs.is_empty() || params_obj.contains_key("arcs") {
            params_obj.insert(
                "arcs".to_owned(),
                serde_json::json!(
                    solved_arcs
                        .iter()
                        .map(|(after, through)| {
                            serde_json::json!({
                                "after": after,
                                "through": [through.x, through.y],
                            })
                        })
                        .collect::<Vec<_>>()
                ),
            );
        }
        let (natural_width, natural_height) = Self::span_of(&solved_points);
        if params_obj.contains_key("width") && !has_projections {
            params_obj.insert("width".to_owned(), serde_json::Value::from(natural_width));
        }
        if params_obj.contains_key("height") && !has_projections {
            params_obj.insert("height".to_owned(), serde_json::Value::from(natural_height));
        }

        Ok(Recipe::new(recipe.command, next_params))
    }

    /// Named inputs of the selected body, including its source geometry.
    /// This describes the body as a whole, even when the pick is a face.
    pub fn selected_body_inputs(&self) -> Option<(String, BTreeSet<String>)> {
        if self.bindings().is_empty() {
            return None;
        }
        let selected = self.selected_feature_id()?;
        let features: BTreeMap<_, _> = self
            .computed_features()
            .iter()
            .map(|feature| (feature.id.as_str(), feature))
            .collect();
        let placed = |id| (id, true);
        // Section and limit commands read the program prefix at creation.
        // Live operands (e.g. booleans) share their consumer's revision.
        #[derive(Default)]
        struct Reads {
            bodies: Vec<(String, bool)>,
            profiles: BTreeMap<String, bool>,
            placements: BTreeSet<(String, bool)>,
        }
        let mut reads = BTreeMap::<usize, Reads>::new();
        reads
            .entry(self.program().len())
            .or_default()
            .bodies
            .push(placed(selected.to_owned()));
        let mut inputs = BTreeSet::new();
        while let Some((end, mut batch)) = reads.pop_last() {
            let program = &self.program()[..end];
            let enqueue_projections =
                |id: &str, batch: &mut Reads, earlier: &mut BTreeMap<usize, Reads>| {
                    let links = self.projected_inputs_at(program, id)?;
                    let projected = !links.is_empty();
                    for (at, source) in links {
                        // Projection reads the source in the profile's local frame.
                        let target = if at == end {
                            &mut *batch
                        } else {
                            earlier.entry(at).or_default()
                        };
                        target.placements.insert(placed(id.to_owned()));
                        target.bodies.push(placed(source));
                    }
                    Some(projected)
                };
            let mut profiles = std::mem::take(&mut batch.profiles);
            for (id, frame) in &mut profiles {
                *frame |= enqueue_projections(id, &mut batch, &mut reads)?;
            }
            let mut sources = BTreeSet::new();
            while let Some((id, use_pose)) = batch.bodies.pop() {
                let mut definition = id;
                if end == self.program().len() {
                    let body = placed_body(self, features.get(definition.as_str())?, |f| {
                        if use_pose {
                            batch.placements.insert(placed(f.id.clone()));
                        }
                        f.placement
                    })?;
                    definition = body.definition.to_owned();
                } else {
                    // A historical instance may have been rebound, deleted or
                    // suppressed. Only instances contribute a pose on this path.
                    let mut seen = BTreeSet::new();
                    while let Some(recipe) = self.input_recipe_at(program, &definition)
                        && recipe.command == cadio_model::commands::OCCURRENCE
                    {
                        if !seen.insert(definition.clone()) {
                            return None;
                        }
                        definition = self
                            .resolve_feature_alias(recipe.params["definition"].as_str()?)
                            .to_owned();
                    }
                    if use_pose {
                        if seen.is_empty() {
                            batch.placements.insert(placed(definition.clone()));
                        } else {
                            batch.placements.extend(seen.into_iter().map(placed));
                        }
                    }
                }
                if !sources.insert(definition.clone()) {
                    continue;
                }
                let Some(recipe) = self.input_recipe_at(program, &definition) else {
                    continue;
                };
                let recipe = recipe.as_ref();
                if solid_operation(recipe).is_some() {
                    batch
                        .bodies
                        .extend(solid_inputs(recipe).ok()?.into_iter().map(placed));
                    continue;
                }
                if let Some(source) = mirror_source(recipe) {
                    batch.bodies.push(placed(source));
                    continue;
                }
                if recipe.command == cadio_model::commands::CREATE_PROFILE {
                    enqueue_projections(&definition, &mut batch, &mut reads)?;
                }
                let stop = recipe.params["target"].as_str().filter(|_| {
                    recipe.command == cadio_model::commands::EXTRUDE_TO_LIMIT
                        && recipe.params["limit"]
                            .as_str()
                            .is_some_and(|mode| mode != "offset")
                });
                let mut sections = section_profiles(recipe).peekable();
                if stop.is_none() && sections.peek().is_none() {
                    continue;
                }
                let (at, created) = super::parameters::input_origin(program, &definition)?;
                // A sweep can also embed its outline directly. A recipe may
                // cache a copy, so check what the command actually supplied.
                if created.command == cadio_model::commands::SWEEP
                    && created.params["source"].is_object()
                {
                    continue;
                }
                let earlier = reads.entry(at).or_default();
                if let Some(target) = stop {
                    earlier
                        .bodies
                        .push((self.resolve_feature_alias(target).to_owned(), false));
                }
                for (source, inherit) in sections {
                    *earlier.profiles.entry(source.to_owned()).or_default() |= inherit;
                }
            }
            inputs.extend(self.named_body_inputs(
                program,
                &sources,
                &profiles,
                batch.placements,
                |at, pose| {
                    reads.entry(at).or_default().placements.insert(pose);
                },
            )?);
        }
        (!inputs.is_empty()).then(|| (selected.to_owned(), inputs))
    }

    pub(super) fn check_dependency_deletion(&self, ids: &[String]) -> Result<(), String> {
        for feature in self
            .features()
            .iter()
            .filter(|feature| !ids.contains(&feature.id))
        {
            let Some(recipe) = &feature.recipe else {
                continue;
            };
            if let Some(operation) = solid_operation(recipe) {
                let inputs = solid_inputs(recipe)?;
                if let Some(input) = inputs.iter().find(|id| ids.contains(id)) {
                    return Err(format!("{operation} `{}` uses `{input}`", feature.id));
                }
            } else if let Some(link) = profile_projections(recipe)?
                .into_iter()
                .find(|link| ids.contains(&link.entity))
            {
                return Err(format!(
                    "sketch `{}` projects an edge of `{}`",
                    feature.id, link.entity
                ));
            }
        }
        Ok(())
    }

    pub(super) fn rebuild_boolean(
        &self,
        recipe: &Recipe,
        params: &cadio_model::commands::BooleanParams,
    ) -> Result<Body, String> {
        let operands = self.boolean_operands(params)?;
        let (mut body, _) = Self::evaluate_boolean(&recipe.command, &operands, params)?;
        if !recipe.direct_edits.is_empty() {
            let cut = super::m5::Cut::new(self, params).ok_or("missing Boolean stock")?;
            for (i, edit) in recipe.direct_edits.iter().enumerate() {
                body = edit.replay(&cut, &body, &recipe.direct_edits[..i])?;
            }
        }
        Ok(body)
    }

    pub(super) fn rebuild_projected_profile(
        &self,
        index: usize,
        mut recipe: Recipe,
        placement: Placement,
    ) -> Result<(Recipe, Arc<Body>), String> {
        let feature = &self.document.features[index];
        self.resolve_profile_projections(&mut recipe, index, placement)?;
        let mut recipe =
            Self::solve_profile_constraints(&feature.id, recipe, &feature.sketch_constraints)?;
        let body = self.rounded_body(
            &mut recipe,
            feature.fillet.clone(),
            feature.top_fillet,
            feature.four_edge,
            false,
        )?;
        Ok((recipe, Arc::new(body)))
    }

    /// Stage the source's topology transition and all dependent rebuilds before the undo step.
    pub(super) fn commit_body_edit(
        &mut self,
        index: usize,
        body: Body,
        journal: Option<&TopologyJournal>,
        update: impl FnOnce(&mut Feature),
    ) -> Result<Feature, String> {
        let body = Arc::new(body);
        let dependents = self.dependent_bodies(index, Some(body.clone()), None, journal, None)?;
        self.checkpoint();
        self.replace_feature_body(index, body, journal);
        update(&mut self.document.features[index]);
        self.apply_dependent_changes(dependents);
        self.invalidate_caches();
        Ok(self.document.features[index].clone())
    }

    pub(super) fn dependent_bodies(
        &self,
        source: usize,
        body: Option<Arc<Body>>,
        placement: Option<Placement>,
        journal: Option<&TopologyJournal>,
        recipe: Option<&Recipe>,
    ) -> Result<DependentRebuild, String> {
        if !self.has_dependent_bodies() {
            return Ok(DependentRebuild::default());
        }
        let mut staged = self.clone_document();
        if let Some(body) = body {
            staged.replace_feature_body(source, body, journal);
        } else {
            staged.document.features[source].body = None;
        }
        let feature = &mut staged.document.features[source];
        if let Some(recipe) = recipe {
            feature.recipe = Some(recipe.clone());
        }
        if let Some(placement) = placement {
            feature.placement = placement;
            staged
                .document
                .base_placements
                .insert(feature.id.clone(), placement.to_occurrence_placement());
            staged.solve_placements()?;
        }
        self.evaluate_dependencies(&mut staged)
    }

    pub(super) fn dependent_bodies_after_mates(
        &self,
        solved: &cadio_model::mate::SolvedMateTree,
    ) -> Result<DependentRebuild, String> {
        if !self.has_dependent_bodies() {
            return Ok(DependentRebuild::default());
        }
        let mut staged = self.clone_document();
        staged.apply_solved_placements(solved);
        self.evaluate_dependencies(&mut staged)
    }

    fn has_dependent_bodies(&self) -> bool {
        self.features()
            .iter()
            .any(|feature| feature.recipe.as_ref().is_some_and(has_body_dependencies))
    }

    pub(super) fn evaluate_dependencies(
        &self,
        staged: &mut Session,
    ) -> Result<DependentRebuild, String> {
        if !self.has_dependent_bodies() {
            return Ok(DependentRebuild::default());
        }
        // The rollback bar limits display. Later dependents still need valid rebuilt bodies.
        let rollback = staged.rollback;
        staged.rollback = staged.features().len();
        let edits = self.features().iter().zip(staged.features()).enumerate();
        let edited = edits
            .clone()
            .filter_map(|(index, (before, after))| {
                let replaced = match (&before.body, &after.body) {
                    (Some(before), Some(after)) => !Arc::ptr_eq(before, after),
                    (None, None) => false,
                    _ => true,
                };
                // Two instances can share the same body but lead to different frames.
                (replaced || before.occurrence_definition() != after.occurrence_definition())
                    .then_some(index)
            })
            .collect();
        let mut rebuild = DependencyEvaluation {
            indices: staged
                .features()
                .iter()
                .enumerate()
                .map(|(i, f)| (f.id.clone(), i))
                .collect(),
            edited,
            moved: edits
                .filter_map(|(i, (before, after))| {
                    (before.placement != after.placement).then_some(i)
                })
                .collect(),
            changed: BTreeMap::new(),
            visiting: BTreeSet::new(),
            updates: DependentRebuild::default(),
        };
        for (index, feature) in self.features().iter().enumerate() {
            if feature.recipe.as_ref().is_some_and(has_body_dependencies) {
                rebuild.evaluate(staged, index)?;
            }
        }
        staged.rollback = rollback;
        Ok(rebuild.updates)
    }

    pub(super) fn apply_dependent_changes(&mut self, updates: DependentRebuild) {
        self.install_dependent_bodies(updates);
        if !self.document.mates.is_empty() {
            self.resolve_mates();
        }
    }

    pub(super) fn install_dependent_bodies(&mut self, updates: DependentRebuild) {
        for (index, recipe, body) in updates.recipes {
            self.replace_recipe_body(index, recipe, body);
        }
        for (index, body) in updates.bodies {
            self.replace_feature_body(index, body, None);
        }
        self.refresh_occurrence_bodies();
    }

    pub(super) fn replace_recipe_body(&mut self, index: usize, recipe: Recipe, body: Arc<Body>) {
        if solid_operation(&recipe).is_some() {
            self.document.features[index].size = Self::body_extent(&body) as f32;
        }
        self.replace_feature_body(index, body, None);
        self.document.features[index].recipe = Some(recipe);
    }

    pub(super) fn replace_feature_body(
        &mut self,
        index: usize,
        body: Arc<Body>,
        journal: Option<&TopologyJournal>,
    ) {
        let feature = &mut self.document.features[index];
        if let Some(before) = feature.body.replace(body.clone()) {
            if let Some(journal) = journal {
                self.brep_scope
                    .record_transition(&feature.id, &before, &body, Some(journal));
            } else if !Arc::ptr_eq(&before, &body) {
                self.brep_scope
                    .record_rebuild_transition(&feature.id, &before, &body);
            }
        } else {
            self.brep_scope.seed_body(&feature.id, &body);
        }
    }
}

#[derive(Default)]
pub(super) struct DependentRebuild {
    recipes: Vec<(usize, Recipe, Arc<Body>)>,
    bodies: Vec<(usize, Arc<Body>)>,
}

struct DependencyEvaluation {
    indices: BTreeMap<String, usize>,
    edited: BTreeSet<usize>,
    moved: BTreeSet<usize>,
    changed: BTreeMap<usize, bool>,
    visiting: BTreeSet<usize>,
    updates: DependentRebuild,
}

impl DependencyEvaluation {
    fn evaluate(&mut self, staged: &mut Session, index: usize) -> Result<bool, String> {
        if let Some(changed) = self.changed.get(&index) {
            return Ok(*changed);
        }
        let feature = staged.document.features[index].clone();
        let edited = self.edited.contains(&index);
        let mut changed = self.moved.contains(&index);
        let Some(recipe) = feature.recipe.clone() else {
            return Ok(changed || edited);
        };
        if !self.visiting.insert(index) {
            return Err(format!("cyclic body dependency at `{}`", feature.id));
        }
        if let Some(operation) = solid_operation(&recipe) {
            let mut inputs_changed = false;
            for input in solid_inputs(&recipe)? {
                inputs_changed |= self.evaluate(staged, self.source_index(&input)?)?;
            }
            if inputs_changed && !edited {
                let mut recipe = recipe;
                let body = staged
                    .rounded_body(
                        &mut recipe,
                        feature.fillet,
                        feature.top_fillet,
                        feature.four_edge,
                        false,
                    )
                    .map_err(|e| format!("rebuild {operation} `{}`: {e}", feature.id))?;
                let body = Arc::new(body);
                staged.replace_recipe_body(index, recipe.clone(), body.clone());
                self.updates.recipes.push((index, recipe, body));
            }
            changed |= inputs_changed;
        } else if let Some(source) = source_definition(&feature, &recipe) {
            let source = self.source_index(&source)?;
            let source_changed = self.evaluate(staged, source)?;
            changed |= source_changed;
            if source_changed && !edited {
                let body = if feature.occurrence().is_some() {
                    placed_body(staged, &feature, |f| f.placement)
                        .map(|placed| placed.body.clone())
                        .ok_or_else(|| format!("projection source `{}` has no body", feature.id))?
                } else {
                    Arc::new(staged.reflected_body(&recipe)?)
                };
                staged.replace_feature_body(index, body.clone(), None);
                self.updates.bodies.push((index, body));
            }
        } else {
            let mut driven = false;
            for source in projected_sources(&recipe)? {
                driven = true;
                changed |= self.evaluate(staged, self.source_index(&source)?)?;
            }
            if changed && !edited && driven {
                let (recipe, body) =
                    staged.rebuild_projected_profile(index, recipe, feature.placement)?;
                staged.replace_recipe_body(index, recipe.clone(), body.clone());
                self.updates.recipes.push((index, recipe, body));
            }
        }
        self.visiting.remove(&index);
        self.changed.insert(index, changed || edited);
        Ok(changed || edited)
    }

    fn source_index(&self, id: &str) -> Result<usize, String> {
        self.indices
            .get(id)
            .copied()
            .ok_or_else(|| format!("dependency `{id}` is missing"))
    }
}

fn source_definition(feature: &Feature, recipe: &Recipe) -> Option<String> {
    if let Some(occurrence) = feature.occurrence() {
        Some(occurrence.definition)
    } else {
        mirror_source(recipe)
    }
}

fn mirror_source(recipe: &Recipe) -> Option<String> {
    if recipe.command == cadio_model::commands::MIRROR {
        recipe
            .params
            .get("id")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    } else {
        None
    }
}

fn solid_operation(recipe: &Recipe) -> Option<&'static str> {
    if recipe.is_boolean() {
        Some("boolean")
    } else if recipe.command == cadio_model::commands::SHELL {
        Some("shell")
    } else {
        None
    }
}

/// Deletion and regeneration must follow the same solid operands.
fn solid_inputs(recipe: &Recipe) -> Result<Vec<String>, String> {
    if recipe.is_boolean() {
        return Ok(super::boolean_params(recipe)?
            .inputs()
            .map(str::to_owned)
            .collect());
    }
    let params: cadio_model::commands::ShellParams =
        serde_json::from_value(recipe.params.clone()).map_err(|e| e.to_string())?;
    Ok(vec![params.id])
}

fn has_body_dependencies(recipe: &Recipe) -> bool {
    solid_operation(recipe).is_some() || has_projections(recipe)
}

pub(super) fn has_projections(recipe: &Recipe) -> bool {
    recipe
        .params
        .get("projections")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|projections| !projections.is_empty())
}

/// In execute_sweep a 2D path uses the workplane, and a 3D polyline
/// takes its normal. A curve or a single 3D segment has its own frame.
pub(super) fn sweep_uses_frame(params: &serde_json::Value) -> bool {
    let path = &params["path"];
    params["spine"].is_null()
        && (path.is_string() || path.as_array().is_some_and(|points| points.len() > 2))
}

/// These operations read an outline in its sketch plane. Its solid
/// extrusion and independent assembly placement are not section inputs.
fn section_profiles(recipe: &Recipe) -> impl Iterator<Item = (&str, bool)> {
    use cadio_model::commands::{EXTRUDE_TO_LIMIT, LOFT, SWEEP};
    let p = &recipe.params;
    let sections = match recipe.command.as_str() {
        LOFT => p["sections"].as_array().map_or(&[][..], Vec::as_slice),
        EXTRUDE_TO_LIMIT | SWEEP => std::slice::from_ref(p),
        _ => &[],
    };
    let frame = recipe.command != SWEEP || sweep_uses_frame(p);
    sections.iter().filter_map(move |s| {
        let source = s["feature"]
            .as_str()
            .or_else(|| s["profile"].as_str())
            .or_else(|| s["on"].as_str())?;
        Some((source, frame && s["plane"].is_null()))
    })
}

fn projected_sources(recipe: &Recipe) -> Result<impl Iterator<Item = String>, String> {
    Ok(profile_projections(recipe)?
        .into_iter()
        .filter(|projection| projection.vertices.iter().any(Option::is_some))
        .map(|projection| projection.entity))
}

pub(super) fn projected_vertex_indices(recipe: &Recipe) -> Result<Vec<usize>, String> {
    let vertices: BTreeSet<usize> = profile_projections(recipe)?
        .into_iter()
        .flat_map(|projection| projection.vertices.into_iter().flatten())
        .collect();
    Ok(vertices.into_iter().collect())
}

fn profile_projections(recipe: &Recipe) -> Result<Vec<ProfileProjection>, String> {
    recipe
        .params
        .get("projections")
        .map_or(Ok(Vec::new()), |value| {
            serde_json::from_value(value.clone()).map_err(|error| error.to_string())
        })
}

fn edge_points(body: &Body, edge: &Edge) -> Result<[Point3; 2], String> {
    let [Some(start), Some(end)] = edge.vertices.map(|id| body.vertex(id)) else {
        return Err(format!("edge {} has a missing endpoint", edge.id.value()));
    };
    Ok([start.point, end.point])
}

pub(crate) fn profile_anchors(
    points: &[cadio_model::Point2],
    links: &[ProjectedEdgeLink],
) -> Vec<ProfileProjection> {
    let mut claimed = BTreeSet::new();
    links
        .iter()
        .map(|link| {
            let mut vertex = |end: Option<&cadio_model::Point2>| {
                end.and_then(|end| points.iter().position(|point| point.distance(*end) < 1e-6))
                    .filter(|vertex| claimed.insert(*vertex))
            };
            let first = link.points.first();
            let last = link.points.last();
            let vertices = if first == last {
                [vertex(first), None]
            } else {
                [vertex(first), vertex(last)]
            };
            ProfileProjection {
                entity: link.entity.clone(),
                edge: link.edge,
                vertices,
            }
        })
        .collect()
}
