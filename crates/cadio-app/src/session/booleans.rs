use super::*;
use cadio_model::commands::recipe::{CUT_HOLE, UNION_ROD, apply_recipe_edit};

impl Session {
    /// Combine current bodies in document coordinates and retain their input identities.
    pub fn boolean(&mut self, a: &str, b: &str, operation: &str) -> Result<&Feature, String> {
        self.boolean_with(a, b, operation, None, &[])
    }

    pub fn boolean_with(
        &mut self,
        a: &str,
        b: &str,
        operation: &str,
        fuzzy_tolerance: Option<f64>,
        tools: &[String],
    ) -> Result<&Feature, String> {
        let operation = cadio_model::commands::boolean_word(operation)?;
        let params = cadio_model::commands::BooleanParams {
            a: self.resolve_feature_alias(a).to_owned(),
            b: self.resolve_feature_alias(b).to_owned(),
            operation: operation.to_owned(),
            fuzzy_tolerance,
            tools: tools
                .iter()
                .map(|id| self.resolve_feature_alias(id).to_owned())
                .collect(),
        };
        self.combine_features(
            cadio_model::commands::BOOLEAN,
            &params,
            format!("{a} {operation} {b}"),
        )
    }

    fn combine_features(
        &mut self,
        command: &'static str,
        params: &cadio_model::commands::BooleanParams,
        name: String,
    ) -> Result<&Feature, String> {
        let recipe = Recipe::new(
            command,
            serde_json::to_value(params).map_err(|e| e.to_string())?,
        );
        cadio_model::commands::validate_record(cadio_model::commands::BOOLEAN, &recipe.params)?;
        let operands = self.boolean_operands(params)?;
        let (body, journal) = Self::evaluate_boolean(command, &operands, params)?;
        let first = operands[0].as_ref();
        self.checkpoint();
        let id = self.push_feature(recipe, body, Some(name));
        let Some(made_body) = self
            .document
            .features
            .last()
            .and_then(|made| made.body.as_deref())
        else {
            return Err("pushed boolean result missing body".to_owned());
        };
        self.brep_scope
            .link_derived_feature(&params.a, &id, first, made_body, Some(&journal));
        // Derive faces introduced by every tool operand (`params.b` plus `params.tools`) by
        // comparing analytic carrier surfaces against each tool (excluding surfaces already on
        // `first`), so sequential and multi-tool booleans keep distinct per-tool lineage while
        // attributing their combined faces to the boolean feature itself.
        let mut combined_tool_faces: std::collections::BTreeSet<cadio_model::EntityId> =
            std::collections::BTreeSet::new();
        let allow_per_tool_fallback = params.tools.is_empty();
        for (tool_id, tool) in params.inputs().zip(&operands).skip(1) {
            self.brep_scope
                .propagate_tool_lineage(&id, tool_id, first, tool, made_body);
            let tool_face_ids = detect_boolean_tool_faces(
                first,
                tool,
                made_body,
                &journal,
                allow_per_tool_fallback,
            );
            combined_tool_faces.extend(tool_face_ids.iter().copied());
            self.brep_scope
                .set_feature_faces(&id, tool_id, tool_face_ids);
        }
        if combined_tool_faces.is_empty() && !allow_per_tool_fallback {
            combined_tool_faces.extend(non_parent_boolean_faces(first, made_body, &journal));
        }
        self.brep_scope
            .set_feature_faces(&id, &id, combined_tool_faces);
        for feature in &mut self.document.features {
            if params.inputs().any(|input| input == feature.id) {
                feature.suppressed = true;
            }
        }
        self.document
            .features
            .last()
            .ok_or_else(|| "pushed boolean result missing".to_owned())
    }

    pub(super) fn boolean_operands(
        &self,
        params: &cadio_model::commands::BooleanParams,
    ) -> Result<Vec<std::sync::Arc<cadio_model::Body>>, String> {
        params.inputs().map(|id| self.operand(id)).collect()
    }

    pub(super) fn evaluate_boolean(
        command: &str,
        operands: &[std::sync::Arc<cadio_model::Body>],
        params: &cadio_model::commands::BooleanParams,
    ) -> Result<(cadio_model::Body, cadio_model::TopologyJournal), String> {
        if command == CUT {
            return cadio_kernel::boolean::cut_journalled(&operands[0], &operands[1])
                .map_err(|error| error.to_string());
        }
        let bodies = operands
            .iter()
            .map(std::sync::Arc::as_ref)
            .collect::<Vec<_>>();
        cadio_kernel::fuse::combine(params, &bodies, cadio_model::Tolerance::default())
            .map(|result| (result.body, result.journal))
            .map_err(|error| error.to_string())
    }

    /// Read an operand's evaluated solid in document coordinates.
    pub(super) fn operand(&self, id: &str) -> Result<std::sync::Arc<cadio_model::Body>, String> {
        let feature = self
            .document_feature(self.resolve_feature_alias(id))
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let body = feature
            .body
            .as_ref()
            .ok_or_else(|| format!("`{id}` has no body to combine"))?;
        Ok(match feature.placement.apply_body(body) {
            std::borrow::Cow::Borrowed(_) => body.clone(),
            std::borrow::Cow::Owned(placed) => std::sync::Arc::new(placed),
        })
    }

    /// Union, subtract, or intersect the named solid features.
    pub fn combine_bodies(&mut self, a: &str, b: &str, operation: &str) -> Result<Feature, String> {
        self.boolean(a, b, operation).cloned()
    }

    /// Subtract a tool in its document frame and keep both input identities for rebuild.
    pub fn cut_with(&mut self, target: &str, tool: &str) -> Result<Feature, String> {
        let target = self.resolve_feature_alias(target);
        let tool = self.resolve_feature_alias(tool);
        if target == tool {
            return Err("a body cannot be cut out of itself".to_owned());
        }
        for id in [target, tool] {
            let feature = self
                .document_feature(id)
                .ok_or_else(|| format!("no feature `{id}`"))?;
            if feature.recipe.is_none() {
                return Err(format!("`{id}` is fixture geometry and has nothing to cut"));
            }
            if feature.occurrence().is_some() {
                return Err(format!(
                    "`{id}` is a part seen in a position, not the part: cut the definition"
                ));
            }
        }
        let params = cadio_model::commands::BooleanParams {
            a: target.to_owned(),
            b: tool.to_owned(),
            operation: "removal".to_owned(),
            fuzzy_tolerance: None,
            tools: Vec::new(),
        };
        self.combine_features(CUT, &params, format!("{target} cut by {tool}"))
            .cloned()
    }

    pub fn cut_hole(&mut self, id: &str, radius: f64) -> Result<Feature, String> {
        self.cut_hole_at(id, radius, 0.0, 0.0)
    }

    pub fn cut_hole_at(
        &mut self,
        id: &str,
        radius: f64,
        hole_x: f64,
        hole_y: f64,
    ) -> Result<Feature, String> {
        if !hole_x.is_finite() || !hole_y.is_finite() {
            return Err("the hole centre coordinates must be finite".to_owned());
        }
        let resolved_id = self.resolve_feature_alias(id).to_owned();
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == resolved_id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let mut recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and cannot be cut"))?;
        if recipe.command == "doc.cut_hole" {
            return Err(format!("`{id}` already has a hole"));
        }
        if recipe.command != cadio_model::commands::CREATE_BODY {
            return Err(format!(
                "a hole can only be cut through a box, not through `{}`",
                recipe.command
            ));
        }

        apply_recipe_edit(
            CUT_HOLE,
            &mut recipe.params,
            &serde_json::json!({"radius":radius,"hole_x":hole_x,"hole_y":hole_y}),
        )?;
        self.finish_plate(index, recipe, CUT_HOLE)
    }

    /// Merge a rod through a box feature.
    ///
    /// A union, in the one closure the kernel states: a z-parallel rod that passes
    /// entirely through the box with both ends outside it. The recipe becomes the
    /// union, so the rod rebuilds with its parameters.
    pub fn union_rod(&mut self, id: &str, radius: f64, reach: f64) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let mut recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and cannot be merged with"))?;
        if recipe.command != cadio_model::commands::CREATE_BODY {
            return Err(format!(
                "a rod can only be merged with a box, not with `{}`",
                recipe.command
            ));
        }

        apply_recipe_edit(
            UNION_ROD,
            &mut recipe.params,
            &serde_json::json!({"radius":radius,"reach":reach}),
        )?;
        self.finish_plate(index, recipe, UNION_ROD)
    }
}

/// Identify faces in `result` introduced by `tool` (and not already carried by `parent`).
fn detect_boolean_tool_faces(
    parent: &cadio_model::Body,
    tool_body: &cadio_model::Body,
    result: &cadio_model::Body,
    journal: &cadio_model::TopologyJournal,
    allow_fallback: bool,
) -> Vec<cadio_model::EntityId> {
    let tol = result.tolerance.linear().max(1e-4);
    let parent_surfaces: Vec<&cadio_model::SurfaceDef> = parent
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .filter_map(|f| parent.surface(f.surface))
        .collect();

    let tool_surfaces: Vec<&cadio_model::SurfaceDef> = tool_body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .filter_map(|f| tool_body.surface(f.surface))
        .collect();
    let matched: Vec<cadio_model::EntityId> = result
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .filter(|face| {
            let Some(surf) = result.surface(face.surface) else {
                return false;
            };
            let on_tool = tool_surfaces
                .iter()
                .any(|t| surfaces_coincide(surf, t, tol));
            let on_parent = parent_surfaces
                .iter()
                .any(|p| surfaces_coincide(surf, p, tol));
            on_tool && !on_parent
        })
        .map(|face| face.id)
        .collect();
    if !matched.is_empty() || !allow_fallback {
        return matched;
    }
    non_parent_boolean_faces(parent, result, journal)
}

fn non_parent_boolean_faces(
    parent: &cadio_model::Body,
    result: &cadio_model::Body,
    journal: &cadio_model::TopologyJournal,
) -> Vec<cadio_model::EntityId> {
    // Fallback: faces in `result` not present in `parent` and not descended from `parent` in `journal`.
    let mut parent_descendants: std::collections::BTreeSet<cadio_model::EntityId> = parent
        .shells
        .iter()
        .flat_map(|s| s.faces.iter().map(|f| f.id))
        .collect();
    for change in journal.changes() {
        match change {
            cadio_model::TopologyChange::Split { from, into }
                if parent_descendants.contains(from) =>
            {
                parent_descendants.extend(into.iter().copied());
            }
            cadio_model::TopologyChange::Merged { from, into }
                if from.iter().any(|id| parent_descendants.contains(id)) =>
            {
                parent_descendants.insert(*into);
            }
            _ => {}
        }
    }
    result
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .filter(|face| !parent_descendants.contains(&face.id))
        .map(|face| face.id)
        .collect()
}

fn surfaces_coincide(a: &cadio_model::SurfaceDef, b: &cadio_model::SurfaceDef, tol: f64) -> bool {
    use cadio_model::SurfaceDef;
    match (a, b) {
        (
            SurfaceDef::Cylinder {
                origin: oa,
                axis: aa,
                radius: ra,
            },
            SurfaceDef::Cylinder {
                origin: ob,
                axis: ab,
                radius: rb,
            },
        ) => {
            if (ra - rb).abs() > tol {
                return false;
            }
            let (Some(na), Some(nb)) = (aa.normalized(), ab.normalized()) else {
                return false;
            };
            if na.dot(nb).abs() < 1.0 - 1e-4 {
                return false;
            }
            let delta = *ob - *oa;
            let perp = delta - na * delta.dot(na);
            perp.length() <= tol
        }
        (
            SurfaceDef::Plane {
                origin: oa,
                normal: na,
            },
            SurfaceDef::Plane {
                origin: ob,
                normal: nb,
            },
        ) => {
            let (Some(ua), Some(ub)) = (na.normalized(), nb.normalized()) else {
                return false;
            };
            ua.dot(ub).abs() >= 1.0 - 1e-4 && ((*ob - *oa).dot(ua)).abs() <= tol
        }
        (
            SurfaceDef::Sphere {
                centre: ca,
                radius: ra,
            },
            SurfaceDef::Sphere {
                centre: cb,
                radius: rb,
            },
        ) => (ra - rb).abs() <= tol && ca.distance(*cb) <= tol,
        (
            SurfaceDef::Cone {
                apex: aa,
                axis: da,
                slope: sa,
            },
            SurfaceDef::Cone {
                apex: ab,
                axis: db,
                slope: sb,
            },
        ) => {
            let (Some(ua), Some(ub)) = (da.normalized(), db.normalized()) else {
                return false;
            };
            (sa.abs() - sb.abs()).abs() <= 1e-4
                && ua.dot(ub).abs() >= 1.0 - 1e-4
                && aa.distance(*ab) <= tol
        }
        (
            SurfaceDef::Torus {
                centre: ca,
                axis: da,
                major_radius: mja,
                minor_radius: mna,
            },
            SurfaceDef::Torus {
                centre: cb,
                axis: db,
                major_radius: mjb,
                minor_radius: mnb,
            },
        ) => {
            let (Some(ua), Some(ub)) = (da.normalized(), db.normalized()) else {
                return false;
            };
            (mja - mjb).abs() <= tol
                && (mna - mnb).abs() <= tol
                && ua.dot(ub).abs() >= 1.0 - 1e-4
                && ca.distance(*cb) <= tol
        }
        (SurfaceDef::Nurbs(na), SurfaceDef::Nurbs(nb)) => {
            if na.degree_u != nb.degree_u
                || na.degree_v != nb.degree_v
                || na.control.len() != nb.control.len()
                || na.knots_u.len() != nb.knots_u.len()
                || na.knots_v.len() != nb.knots_v.len()
            {
                return false;
            }
            let knots_match = na
                .knots_u
                .iter()
                .zip(&nb.knots_u)
                .all(|(x, y)| (x - y).abs() <= tol)
                && na
                    .knots_v
                    .iter()
                    .zip(&nb.knots_v)
                    .all(|(x, y)| (x - y).abs() <= tol);
            if !knots_match {
                return false;
            }
            na.control.iter().zip(&nb.control).all(|(ra, rb)| {
                ra.len() == rb.len() && ra.iter().zip(rb).all(|(pa, pb)| pa.distance(*pb) <= tol)
            }) && na.weights.iter().zip(&nb.weights).all(|(ra, rb)| {
                ra.len() == rb.len() && ra.iter().zip(rb).all(|(wa, wb)| (wa - wb).abs() <= tol)
            })
        }
        _ => false,
    }
}
