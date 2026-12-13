use super::*;

impl Session {
    /// Round one convex top edge of a drawn prism.
    ///
    /// The edge is named by the profile segment it belongs to, and the whole change is one
    /// undo step; a refused radius leaves the body as it was and says why.
    pub fn fillet_top(&mut self, id: &str, segment: usize, radius: f64) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let feature = &self.document.features[index];
        let mut recipe = feature
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to round"))?;
        if feature.top_fillet.is_some() || feature.four_edge.is_some() {
            return Err("the body already carries a top round".into());
        }
        let top = Some(TopFillet { segment, radius });
        let candidate = self.rounded_body(&mut recipe, feature.fillet.clone(), top, None, true)?;
        let updated = self.commit_body_edit(index, candidate, None, |feature| {
            feature.top_fillet = top;
            feature.recipe = Some(recipe);
        })?;
        self.revision += 1;
        Ok(updated)
    }

    /// Round all four top edges of a drawn box.
    ///
    /// The corner of this fillet is where two equal-radius cylinders meet, so the body is the one
    /// `fillet_four_body` builds — eighteen faces with a quartic seam at each corner — and it is
    /// only defined for a box: a profile with an arc has no straight top edge to round.
    pub fn fillet_four(&mut self, id: &str, radius: f64) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to round"))?;
        if recipe.command != cadio_model::commands::CREATE_BODY {
            return Err(format!(
                "`{id}` was not drawn as a box: a four-edge fillet rounds the four straight top \
                 edges of one"
            ));
        }
        if !recipe.direct_edits.is_empty() {
            return Err("a four-edge round cannot retain displaced plate sides".into());
        }
        if self.document.features[index].top_fillet.is_some()
            || self.document.features[index].fillet.is_some()
        {
            return Err(format!(
                "`{id}` already carries a fillet: rounding these four edges too would leave a \
                 filleted edge meeting an unfilleted one at a vertex, which is outside this \
                 closure — undo the other blend first"
            ));
        }
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let (width, depth) = (value("width", 20.0), value("height", 10.0));
        let height = value("below", 5.0) + value("above", 5.0);
        // Three separate limits, each refused by the edge it constrains: a blend needs half its
        // diameter of the edge it rounds, and each of the box's directions is an edge length. The
        // refusal names which one is short, because "does not fit" alone leaves a person guessing.
        for (name, length, unit) in [
            ("the four top edges are", width, "long"),
            ("the box is", depth, "deep"),
            ("the box is", height, "tall"),
        ] {
            if radius * 2.0 > length {
                return Err(format!(
                    "a radius of {radius} does not fit: {name} {length} {unit}, and a blend that \
                     rounds an edge needs both of its sides inside half of it — an edge shorter \
                     than the blend needs cannot take it"
                ));
            }
        }
        let Some(body) = cadio_kernel::fillet_four_body::body(width, depth, height, radius) else {
            return Err(format!(
                "a radius of {radius} does not fit the box {width} x {depth} x {height}: the four \
                 top edges and the box's own depth all have to be longer than its diameter"
            ));
        };
        let updated = self.commit_body_edit(index, body, None, |feature| {
            feature.four_edge = Some(radius);
        })?;
        self.revision += 1;
        Ok(updated)
    }

    /// The body with all four top edges rounded, when the feature has that.
    pub(super) fn with_four_edge(
        base: Result<cadio_model::Body, String>,
        recipe: &Recipe,
        radius: Option<f64>,
    ) -> Result<cadio_model::Body, String> {
        let body = base?;
        let Some(radius) = radius else {
            return Ok(body);
        };
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let (width, depth) = (value("width", 20.0), value("height", 10.0));
        let height = value("below", 5.0) + value("above", 5.0);
        cadio_kernel::fillet_four_body::body(width, depth, height, radius).ok_or_else(|| {
            format!(
                "a radius of {radius} does not fit: it must be under half of {width} and of \
                 {depth}, and under the {height} the box is deep"
            )
        })
    }

    /// The body with the feature's top-edge fillet applied, when it has one, after the
    /// vertical fillet. Two blends on one body are refused: their meeting needs vertex
    /// geometry this closure does not have.
    pub(super) fn with_top_fillet(
        base: Result<cadio_model::Body, String>,
        fillet: Option<Fillet>,
        top: Option<TopFillet>,
    ) -> Result<cadio_model::Body, String> {
        let body = Self::with_fillet(base, fillet.clone())?;
        let Some(top) = top else {
            return Ok(body);
        };
        if fillet.is_some() {
            return Err(
                "a body carries one fillet in this closure: a vertical one and a \
                        top-edge one would meet at a corner, which needs vertex geometry"
                    .to_owned(),
            );
        }
        cadio_kernel::fillet_top::fillet_top_edge(
            &body,
            top.segment,
            top.radius,
            cadio_model::Tolerance::for_scale(body.tolerance.linear.max(1e-6)),
        )
        .map_err(|error| error.to_string())
    }

    pub(super) fn with_fillet(
        base: Result<cadio_model::Body, String>,
        fillet: Option<Fillet>,
    ) -> Result<cadio_model::Body, String> {
        let body = base?;
        let Some(fillet) = fillet else {
            return Ok(body);
        };
        // No edges named means "round the body": that is its convex vertical edges. A
        // concave corner is a notch, and filling one in is a different operation, so it is
        // left sharp here. Naming an index addresses *every* vertical edge, so picking a
        // concave one is the refusal the kernel states rather than a silent skip.
        let all = cadio_kernel::fillet::vertical_edges(&body);
        let chosen: Vec<cadio_model::EntityId> = match &fillet.edges {
            None => cadio_kernel::fillet::convex_vertical_edges(&body),
            Some(indices) => {
                let mut picked = Vec::with_capacity(indices.len());
                for index in indices {
                    let edge = all.get(*index).ok_or_else(|| {
                        format!(
                            "this body has no edge {index} to fillet any more: the shape changed"
                        )
                    })?;
                    picked.push(*edge);
                }
                picked
            }
        };
        cadio_kernel::fillet::fillet_vertical_edges(&body, &chosen, fillet.radius)
            .map_err(|error| error.to_string())
    }

    /// Put a fillet on a feature, or take it off with `None`, and rebuild it.
    ///
    /// One undo step, and a refused radius leaves the body as it was with the reason in
    /// words — the same rule every parameter edit follows.
    pub fn fillet_feature(
        &mut self,
        id: &str,
        edges: Option<Vec<usize>>,
        radius: f64,
    ) -> Result<Feature, String> {
        // The model owns the range and the sentence; zero is inside it and still means "no
        // fillet" to this command.
        cadio_model::commands::validate_record(
            cadio_model::commands::FILLET,
            &serde_json::json!({ "id": id, "edges": edges, "radius": radius }),
        )?;
        let radius = if radius > 0.0 { Some(radius) } else { None };
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let mut recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to fillet"))?;
        let fillet = radius.map(|radius| Fillet {
            radius,
            edges: edges.clone(),
        });
        let top = self.document.features[index].top_fillet;
        let four = self.document.features[index].four_edge;
        let body = self.rounded_body(&mut recipe, fillet.clone(), top, four, true)?;
        let updated = self.commit_body_edit(index, body, None, |feature| {
            feature.fillet = fillet;
            feature.recipe = Some(recipe);
        })?;
        self.revision += 1;
        self.dirty = true;
        Ok(updated)
    }
}
