use super::*;

#[derive(Default)]
struct SketchDofSummary {
    constraint_status: Option<String>,
    dof: Option<usize>,
    rank: Option<usize>,
    conflicting_constraints: Vec<usize>,
    redundant_constraints: Vec<usize>,
}

impl Session {
    /// Extract profile geometry and plane parameters for editing a `doc.create_profile` feature.
    pub fn sketch_edit_data(&self, id: &str) -> Result<SketchEditData, String> {
        let feature = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = feature.recipe.as_ref().ok_or_else(|| {
            format!("`{id}` is fixture geometry and cannot be edited as a sketch")
        })?;
        if recipe.command != cadio_model::commands::CREATE_PROFILE {
            return Err(format!(
                "`{id}` was created by `{}` (not `{}`), so it cannot be edited as a sketch",
                recipe.command,
                cadio_model::commands::CREATE_PROFILE
            ));
        }
        let profile = Self::profile_from_recipe(recipe)?;
        let outer = profile
            .loops()
            .first()
            .ok_or_else(|| format!("`{id}` has no outer profile loop"))?;
        let mut points = Vec::with_capacity(outer.len());
        let mut arcs = Vec::new();
        for (index, segment) in outer.iter().enumerate() {
            let start = segment.start();
            points.push([start.x, start.y]);
            if let cadio_model::Segment::Arc {
                centre,
                radius,
                from,
                ..
            } = *segment
            {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let mid = a0 + 0.5 * segment.sweep();
                arcs.push(SketchArc {
                    after: index,
                    through: [centre.x + radius * mid.cos(), centre.y + radius * mid.sin()],
                });
            }
        }
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let plane = recipe
            .params
            .get("plane")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("xy")
            .to_owned();
        let at = value("at", 0.0);
        let depth = value("below", 1.0) + value("above", 1.0);
        Ok(SketchEditData {
            id: feature.id.clone(),
            plane,
            at,
            depth,
            points,
            arcs,
        })
    }

    /// Build a body from an outline a person drew, point by point.
    ///
    /// The points are in the document's unit and in order; the loop closes itself, and a
    /// loop that is not a region is refused with the profile's own words.
    /// The outline a `doc.create_profile` recipe means: its points, its holes, and the size
    /// its rows say, which may differ from what the points span.
    ///
    /// One function for the body and for the outline a boolean reads, so a size edit cannot
    /// scale the body a person sees and leave the boolean working from the old points.
    /// Make one segment of a drawn outline an arc through a third point.
    ///
    /// The segment is named by its own endpoints, which is how a person points at it on
    /// screen, and the profile's own check still decides whether the bulged loop is a
    /// region — a bulge that crosses the outline is refused in the profile's words.
    pub fn set_arc(
        &mut self,
        id: &str,
        from: [f64; 2],
        through: [f64; 2],
        to: [f64; 2],
    ) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to rebuild"))?;
        if recipe.command != cadio_model::commands::CREATE_PROFILE {
            return Err(format!(
                "`{id}` is not a drawn outline, so it has no segment to arc"
            ));
        }
        let points: Vec<[f64; 2]> = Self::pairs_of(recipe.params.get("points"));
        let start = cadio_model::sketch::outline_segment(&points, from, to).ok_or_else(|| {
            format!(
                "`{id}` has no segment from {},{} to {},{}",
                from[0], from[1], to[0], to[1]
            )
        })?;
        let mut arcs: Vec<(usize, [f64; 2])> = Self::arcs_of(recipe.params.get("arcs"))
            .into_iter()
            .filter(|(after, _)| *after != start)
            .collect();
        arcs.push((start, through));
        let params = serde_json::json!({
            "arcs": arcs
                .iter()
                .map(|(after, through)| serde_json::json!({
                    "after": after,
                    "through": [through[0], through[1]],
                }))
                .collect::<Vec<_>>(),
        });
        self.set_feature_params(id, params)
    }

    /// Every drawn outline in the document, as data: its points, the segments that bulge,
    /// the dimensions it is pulled to, and the area it bounds.
    ///
    /// Read-only, and computed from the same recipe the body is built from, so a report can
    /// never describe an outline the model does not have.
    pub fn sketches(&self) -> Vec<SketchReport> {
        self.computed_features()
            .iter()
            .filter_map(|feature| {
                let recipe = feature.recipe.as_ref()?;
                if recipe.command != cadio_model::commands::CREATE_PROFILE {
                    return None;
                }
                let points = Self::pairs_of(recipe.params.get("points"));
                let arcs = Self::arcs_of(recipe.params.get("arcs"))
                    .into_iter()
                    .map(|(after, through)| SketchArc {
                        after,
                        through: [through[0], through[1]],
                    })
                    .collect();
                let dimensions = Self::outline_dimensions(recipe).ok()?;
                let dof_summary =
                    Self::sketch_dof_summary(recipe, &feature.sketch_constraints, &dimensions);
                Some(SketchReport {
                    id: feature.id.clone(),
                    name: feature.name.clone(),
                    points: points.len(),
                    arcs,
                    dimensions,
                    area: Self::profile_from_recipe(recipe)
                        .map(|profile| profile.area())
                        .unwrap_or(f64::NAN),
                    constraint_status: dof_summary.constraint_status,
                    dof: dof_summary.dof,
                    rank: dof_summary.rank,
                    conflicting_constraints: dof_summary.conflicting_constraints,
                    redundant_constraints: dof_summary.redundant_constraints,
                })
            })
            .collect()
    }

    /// Pull one segment of a drawn outline to a dimension.
    ///
    /// A single decoupled length moves the segment's end along the segment's own direction, and a
    /// single decoupled radius moves both ends of a half-turn arc away from its centre. Whenever a
    /// dimension shares a vertex with an existing dimension or the outline already carries
    /// geometric constraints, all active dimensions and constraints are solved simultaneously via
    /// the 2D geometric constraint solver.
    pub fn set_dimension(
        &mut self,
        id: &str,
        segment: usize,
        kind: &str,
        value: f64,
    ) -> Result<Feature, String> {
        // The model owns the range and the sentence for a dimension's value and kind.
        cadio_model::commands::validate_record(
            cadio_model::commands::DIMENSION,
            &serde_json::json!({ "id": id, "segment": segment, "kind": kind, "value": value }),
        )?;
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to rebuild"))?;
        if recipe.command != cadio_model::commands::CREATE_PROFILE {
            return Err(format!(
                "`{id}` is not a drawn outline, so it has no segment to dimension"
            ));
        }
        let mut points: Vec<[f64; 2]> = Self::pairs_of(recipe.params.get("points"));
        let mut arcs: Vec<(usize, [f64; 2])> = Self::arcs_of(recipe.params.get("arcs"));
        let count = points.len();
        if count < 3 {
            return Err(format!("`{id}` has no loop to dimension"));
        }
        if segment >= count {
            return Err(format!(
                "`{id}` has {count} segments, so there is no segment {segment}"
            ));
        }
        let bulges = arcs.iter().any(|(after, _)| *after == segment);
        let kind = match kind {
            "" => {
                if bulges {
                    "radius"
                } else {
                    "length"
                }
            }
            other => other,
        };
        match (kind, bulges) {
            ("length", true) => {
                return Err(format!(
                    "segment {segment} of `{id}` is an arc: its dimension is a radius"
                ));
            }
            ("radius", false) => {
                return Err(format!(
                    "segment {segment} of `{id}` is a straight segment: its dimension is a length"
                ));
            }
            ("length" | "radius", _) => {}
            (other, _) => {
                cadio_model::commands::dimension_kind(other)?;
            }
        }
        if value <= 0.0 || !value.is_finite() {
            return Err(format!(
                "a {} is a positive number, not {value}",
                if kind == "length" { "length" } else { "radius" }
            ));
        }

        let mut dimensions = Self::outline_dimensions(&recipe)?;
        let existing_constraints = self.document.features[index].sketch_constraints.clone();
        let touched_by = |seg: usize| -> [usize; 2] { [seg, (seg + 1) % count] };
        let new_touched = touched_by(segment);
        let shares_vertex = dimensions.iter().any(|dimension| {
            let existing = touched_by(dimension.segment);
            new_touched.iter().any(|v| existing.contains(v))
        });
        let use_solver = shares_vertex || !existing_constraints.is_empty();

        if use_solver {
            use super::sketch_constraints::{
                self, ConstraintKind, ConstraintStatus, SketchConstraint,
            };

            let mut solved_points: Vec<cadio_model::Point2> = points
                .iter()
                .map(|&[x, y]| cadio_model::Point2::new(x, y))
                .collect();
            let mut solved_arcs: Vec<(usize, cadio_model::Point2)> = arcs
                .iter()
                .map(|&(after, [x, y])| (after, cadio_model::Point2::new(x, y)))
                .collect();

            let mut active_constraints = existing_constraints;
            for dim in &dimensions {
                let a = dim.segment;
                let b = (a + 1) % count;
                let c_kind = if dim.kind == "length" {
                    ConstraintKind::Distance {
                        a,
                        b,
                        value: dim.value,
                    }
                } else {
                    ConstraintKind::Radius {
                        arc: a,
                        value: dim.value,
                    }
                };
                active_constraints.push(SketchConstraint::new(c_kind));
            }
            let incoming_kind = if kind == "length" {
                ConstraintKind::Distance {
                    a: segment,
                    b: (segment + 1) % count,
                    value,
                }
            } else {
                ConstraintKind::Radius {
                    arc: segment,
                    value,
                }
            };
            active_constraints.push(SketchConstraint::new(incoming_kind));

            for constraint in &active_constraints {
                sketch_constraints::validate_persisted_constraint(
                    constraint.kind,
                    &solved_points,
                    &solved_arcs,
                )?;
            }

            let projected_anchors = projection::projected_vertex_indices(&recipe)?;
            if !projected_anchors.is_empty() {
                let moved = if kind == "length" {
                    [Some((segment + 1) % count), None]
                } else {
                    [Some(segment), Some((segment + 1) % count)]
                };
                if let Some(vertex) = moved
                    .into_iter()
                    .flatten()
                    .find(|v| projected_anchors.contains(v))
                {
                    return Err(format!("a dimension cannot move projected vertex {vertex}"));
                }
            }
            let report = sketch_constraints::solve_constraints(
                &mut solved_points,
                &mut solved_arcs,
                &active_constraints,
                &projected_anchors,
                None,
            );
            match report.status {
                ConstraintStatus::Inconsistent => {
                    let conflicts = if !report.conflict_sources.is_empty() {
                        &report.conflict_sources
                    } else {
                        &report.conflicting_constraints
                    };
                    if conflicts.is_empty() {
                        return Err(format!(
                            "dimensions on `{id}` are inconsistent (residual {:.3e})",
                            report.residual
                        ));
                    }
                    return Err(format!(
                        "dimensions on `{id}` are inconsistent at constraints {conflicts:?} (residual {:.3e})",
                        report.residual
                    ));
                }
                ConstraintStatus::OverConstrained => {
                    if report.redundant_constraints.is_empty() {
                        return Err(format!(
                            "dimensions on `{id}` are over-constrained (residual {:.3e})",
                            report.residual
                        ));
                    }
                    return Err(format!(
                        "dimensions on `{id}` are over-constrained with redundant constraints {:?} (residual {:.3e})",
                        report.redundant_constraints, report.residual
                    ));
                }
                _ => {}
            }

            points = solved_points.iter().map(|p| [p.x, p.y]).collect();
            arcs = solved_arcs
                .iter()
                .map(|&(after, p)| (after, [p.x, p.y]))
                .collect();
        } else if kind == "length" {
            let from = points[segment];
            let to = points[(segment + 1) % count];
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let reach = (dx * dx + dy * dy).sqrt();
            if reach <= 0.0 {
                return Err("the segment has no direction to be measured along".to_owned());
            }
            let (ux, uy) = (dx / reach, dy / reach);
            points[(segment + 1) % count] = [from[0] + ux * value, from[1] + uy * value];
        } else {
            let through = arcs
                .iter()
                .find(|(after, _)| *after == segment)
                .map(|(_, through)| *through)
                .ok_or_else(|| format!("segment {segment} of `{id}` has no arc"))?;
            let from = points[segment];
            let to = points[(segment + 1) % count];
            let arc = cadio_model::Segment::arc_through(
                cadio_model::Point2::new(from[0], from[1]),
                cadio_model::Point2::new(through[0], through[1]),
                cadio_model::Point2::new(to[0], to[1]),
            )
            .map_err(|problem| problem.words().to_owned())?;
            let half_turn = std::f64::consts::PI;
            if (arc.sweep().abs() - half_turn).abs() > 1e-9 {
                return Err(format!(
                    "a radius drives a half-turn arc, and segment {segment} of `{id}` turns \
                     {:.1} degrees",
                    arc.sweep().to_degrees()
                ));
            }
            // The chord runs through the centre of a half-turn arc, so the ends are the centre
            // plus or minus the radius along it, and the bulge is the radius across it.
            let centre = [(from[0] + to[0]) * 0.5, (from[1] + to[1]) * 0.5];
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let reach = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = (dx / reach, dy / reach);
            let across = (-uy, ux);
            let side = ((through[0] - centre[0]) * across.0 + (through[1] - centre[1]) * across.1)
                .signum();
            points[segment] = [centre[0] - ux * value, centre[1] - uy * value];
            points[(segment + 1) % count] = [centre[0] + ux * value, centre[1] + uy * value];
            for (after, through) in arcs.iter_mut() {
                if *after == segment {
                    *through = [
                        centre[0] + across.0 * value * side,
                        centre[1] + across.1 * value * side,
                    ];
                }
            }
        }

        dimensions.push(SketchDimension {
            segment,
            kind: kind.to_owned(),
            value,
        });
        let mut params = serde_json::json!({
            "points": points,
            "arcs": arcs
                .iter()
                .map(|(after, through)| {
                    serde_json::json!({ "after": after, "through": through })
                })
                .collect::<Vec<_>>(),
            "dimensions": dimensions,
        });
        // Explicit size scales the outline. Only free outlines carry that scale.
        if !projection::has_projections(&recipe) {
            let (across, up) = Self::span_of(
                &points
                    .iter()
                    .map(|point| cadio_model::Point2::new(point[0], point[1]))
                    .collect::<Vec<_>>(),
            );
            params["width"] = serde_json::json!(across);
            params["height"] = serde_json::json!(up);
        }
        self.set_feature_params(id, params)
    }

    pub(super) fn outline_dimensions(recipe: &Recipe) -> Result<Vec<SketchDimension>, String> {
        recipe
            .params
            .get("dimensions")
            .map_or(Ok(Vec::new()), |value| {
                serde_json::from_value(value.clone()).map_err(|error| error.to_string())
            })
    }

    /// Evaluate read-only constraint/DOF diagnostics for a persisted profile feature.
    fn sketch_dof_summary(
        recipe: &Recipe,
        constraints: &[super::sketch_constraints::SketchConstraint],
        dimensions: &[SketchDimension],
    ) -> SketchDofSummary {
        use super::sketch_constraints::{self, ConstraintKind, SketchConstraint};

        let (mut points, mut arcs) = Self::recipe_profile_geometry(recipe);
        if points.is_empty() {
            return SketchDofSummary::default();
        }
        let mut active = constraints.to_vec();
        let count = points.len();
        for dim in dimensions {
            if dim.segment >= count {
                continue;
            }
            let kind = if dim.kind == "length" {
                ConstraintKind::Distance {
                    a: dim.segment,
                    b: (dim.segment + 1) % count,
                    value: dim.value,
                }
            } else {
                ConstraintKind::Radius {
                    arc: dim.segment,
                    value: dim.value,
                }
            };
            active.push(SketchConstraint::new(kind));
        }
        let projected_anchors = projection::projected_vertex_indices(recipe).unwrap_or_default();
        let report = sketch_constraints::solve_constraints(
            &mut points,
            &mut arcs,
            &active,
            &projected_anchors,
            None,
        );
        SketchDofSummary {
            constraint_status: Some(
                sketch_constraints::constraint_status_label(report.status).to_owned(),
            ),
            dof: Some(report.dof),
            rank: Some(report.rank),
            conflicting_constraints: report.conflicting_constraints,
            redundant_constraints: report.redundant_constraints,
        }
    }

    /// The points a `doc.create_profile` recipe names, in the document's unit.
    pub(super) fn pairs_of(value: Option<&serde_json::Value>) -> Vec<[f64; 2]> {
        value
            .and_then(serde_json::Value::as_array)
            .map(|points| {
                points
                    .iter()
                    .filter_map(|point| {
                        let pair = point.as_array()?;
                        Some([pair.first()?.as_f64()?, pair.get(1)?.as_f64()?])
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The segments an outline's points and arcs describe: a line for every gap, an arc where
    /// a point pair names one.
    ///
    /// One place builds them, so a body, the outline a boolean reads and the size a width row
    /// starts from cannot read the same drawing three different ways.
    /// Extract `(points, arcs)` from a `doc.create_profile` recipe.
    pub(super) fn recipe_profile_geometry(
        recipe: &Recipe,
    ) -> (Vec<cadio_model::Point2>, Vec<(usize, cadio_model::Point2)>) {
        let points = Self::pairs_of(recipe.params.get("points"))
            .into_iter()
            .map(|[x, y]| cadio_model::Point2::new(x, y))
            .collect();
        let arcs = Self::arcs_of(recipe.params.get("arcs"))
            .into_iter()
            .map(|(after, [x, y])| (after, cadio_model::Point2::new(x, y)))
            .collect();
        (points, arcs)
    }

    pub(super) fn segments_of(
        points: &[cadio_model::Point2],
        arcs: &[(usize, cadio_model::Point2)],
    ) -> Result<Vec<cadio_model::Segment>, String> {
        let count = points.len();
        for (after, _) in arcs {
            if *after >= count {
                return Err(format!(
                    "an arc starts at point {after}, and the outline has {count} points"
                ));
            }
        }
        let mut segments = Vec::with_capacity(count);
        for index in 0..count {
            let from = points[index];
            let to = points[(index + 1) % count];
            let through = arcs
                .iter()
                .find(|(after, _)| *after == index)
                .map(|(_, through)| *through);
            segments.push(match through {
                Some(through) => cadio_model::Segment::arc_through(from, through, to)
                    .map_err(|problem| problem.words().to_owned())?,
                None => cadio_model::Segment::Line { from, to },
            });
        }
        Ok(segments)
    }

    /// The arcs a `doc.create_profile` recipe names: `[{"after": 2, "through": [x, y]}]`.
    fn arcs_of(value: Option<&serde_json::Value>) -> Vec<(usize, [f64; 2])> {
        value
            .and_then(serde_json::Value::as_array)
            .map(|arcs| {
                arcs.iter()
                    .filter_map(|arc| {
                        let after = arc.get("after")?.as_u64()? as usize;
                        let through = arc.get("through")?.as_array()?;
                        Some((
                            after,
                            [through.first()?.as_f64()?, through.get(1)?.as_f64()?],
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Carry the outline of `on` along a path, and keep the swept body in its place.
    ///
    /// The record keeps the outline's *recipe*, not its id, so a sweep rebuilts from the document
    /// alone — the same reason a cut carries both of its operands. The outline is suppressed rather
    /// than deleted: a sweep is one body, not an outline and a body.
    pub fn sweep(
        &mut self,
        on: Option<String>,
        path: &str,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let params = cadio_model::commands::SweepParams {
            on,
            path: Some(cadio_model::commands::SweepPath::Text(path.to_owned())),
            name,
            ..Default::default()
        };
        self.sweep_with_params(&params)
    }

    pub(super) fn profile_from_recipe(recipe: &Recipe) -> Result<cadio_model::Profile, String> {
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let pairs = |value: &serde_json::Value| -> Vec<cadio_model::Point2> {
            value
                .as_array()
                .map(|points| {
                    points
                        .iter()
                        .filter_map(|point| {
                            let pair = point.as_array()?;
                            Some(cadio_model::Point2::new(
                                pair.first()?.as_f64()?,
                                pair.get(1)?.as_f64()?,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let (points, arcs) = Self::recipe_profile_geometry(recipe);
        let mut profile = cadio_model::Profile::from_segments(Self::segments_of(&points, &arcs)?);
        profile
            .check()
            .map_err(|problem| problem.words().to_owned())?;
        let holes: Vec<Vec<cadio_model::Segment>> = recipe
            .params
            .get("holes")
            .and_then(serde_json::Value::as_array)
            .map(|loops| {
                loops
                    .iter()
                    .filter_map(|hole| {
                        let points = pairs(hole);
                        if points.len() < 3 {
                            return None;
                        }
                        // A hole is written clockwise, so it is not a profile on its own;
                        // the segments are taken as given and the orientation is checked
                        // with the rest of the outline.
                        Some(
                            (0..points.len())
                                .map(|index| cadio_model::Segment::Line {
                                    from: points[index],
                                    to: points[(index + 1) % points.len()],
                                })
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !holes.is_empty() {
            profile = profile.with_holes(holes);
            profile
                .check()
                .map_err(|problem| problem.words().to_owned())?;
        }
        let (natural_width, natural_height) = Self::span_of(&points);
        let chosen_width = value("width", natural_width);
        let chosen_height = value("height", natural_height);
        // Zero is how a document says "the size the points span".
        let want_width = if chosen_width > 0.0 {
            chosen_width
        } else {
            natural_width
        };
        let want_height = if chosen_height > 0.0 {
            chosen_height
        } else {
            natural_height
        };
        if (want_width - natural_width).abs() > 1e-9 || (want_height - natural_height).abs() > 1e-9
        {
            let across = want_width / natural_width;
            let up = want_height / natural_height;
            // A rectangle stretched unevenly is still a region; an arc stretched unevenly is
            // an ellipse, which a profile of lines and arcs cannot carry. The row is refused
            // rather than silently turning the arc into something no longer circular.
            let has_arc = profile
                .loops()
                .iter()
                .flatten()
                .any(|segment| matches!(segment, cadio_model::Segment::Arc { .. }));
            if has_arc && (across - up).abs() > 1e-9 {
                const STRETCH_WORDS: &str = "an outline with an arc cannot be stretched unevenly: the arc would stop being a circular arc";
                return Err(STRETCH_WORDS.to_owned());
            }
            profile = Self::scaled(&profile, across, up);
            profile
                .check()
                .map_err(|problem| problem.words().to_owned())?;
        }
        Ok(profile)
    }

    /// A profile scaled about its own centre, which is what a width or height row means
    /// for an outline that was drawn rather than dimensioned.
    pub(super) fn scaled(
        profile: &cadio_model::Profile,
        across: f64,
        up: f64,
    ) -> cadio_model::Profile {
        let extent = profile.bounds();
        let centre = [
            (extent.0[0] + extent.1[0]) * 0.5,
            (extent.0[1] + extent.1[1]) * 0.5,
        ];
        let map = |point: cadio_model::Point2| {
            cadio_model::Point2::new(
                centre[0] + (point.x - centre[0]) * across,
                centre[1] + (point.y - centre[1]) * up,
            )
        };
        let loops = profile
            .loops()
            .iter()
            .map(|loop_| {
                loop_
                    .iter()
                    .map(|segment| match *segment {
                        cadio_model::Segment::Line { from, to } => cadio_model::Segment::Line {
                            from: map(from),
                            to: map(to),
                        },
                        cadio_model::Segment::Arc {
                            centre,
                            radius,
                            from,
                            to,
                            turn,
                        } => cadio_model::Segment::Arc {
                            centre: map(centre),
                            // A scale that is not uniform turns an arc into an ellipse,
                            // which this profile cannot carry: the caller refuses instead.
                            radius: radius * across,
                            from: map(from),
                            to: map(to),
                            turn,
                        },
                    })
                    .collect()
            })
            .collect();
        cadio_model::Profile::from_loops(loops)
    }

    /// The width and height a set of points spans.
    ///
    /// The points, not the outline's bounds: an arc's own circle reaches beyond the points a
    /// person clicked, and using that would make adding an arc silently rescale the body.
    pub(super) fn span_of(points: &[cadio_model::Point2]) -> (f64, f64) {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for point in points {
            low[0] = low[0].min(point.x);
            low[1] = low[1].min(point.y);
            high[0] = high[0].max(point.x);
            high[1] = high[1].max(point.y);
        }
        if low[0].is_finite() && high[0].is_finite() {
            ((high[0] - low[0]).max(0.1), (high[1] - low[1]).max(0.1))
        } else {
            (1.0, 1.0)
        }
    }
}
