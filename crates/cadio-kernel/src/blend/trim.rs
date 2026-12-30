use super::*;

impl<'a> Cutter<'a> {
    /// One face's new boundary: every coedge kept (perhaps shortened), replaced by the trim its
    /// face states, or joined to the next by the cross-section a blend ends on.
    pub(super) fn rebuilt(
        &mut self,
        frame: Frame,
        face: EntityId,
        limit: &Loop,
    ) -> Result<Loop, KernelError> {
        let count = limit.coedges.len();
        let mut coedges: Vec<Coedge> = Vec::with_capacity(count + 2);
        for step in 0..count {
            let (this, this_sense) = (limit.coedges[step].edge, limit.coedges[step].sense);
            let (next, next_sense) = (
                limit.coedges[(step + 1) % count].edge,
                limit.coedges[(step + 1) % count].sense,
            );
            let Some(edge) = self.body.edge(this) else {
                return Err(KernelError::Degenerate {
                    what: "a face's loop names an edge the body does not have",
                });
            };
            let (start, end) = directed(edge, this_sense);
            let new_start = self.endpoint(frame, face, this, start)?;
            let new_end = self.endpoint(frame, face, this, end)?;
            if self.plan_of_edge.contains_key(&this.value()) {
                if new_start != new_end {
                    let side = self.plans[self.plan_of_edge[&this.value()]]
                        .side_of(face)
                        .ok_or_else(|| {
                            refuse("a selected edge is used by a face that is not beside it")
                        })?;
                    let key = Piece::Trim {
                        plan: self.plan_of_edge[&this.value()] as u64,
                        side: side as u8,
                    };
                    let (edge, sense) = self.use_piece(key, new_start, new_end)?;
                    coedges.push(Coedge {
                        edge,
                        sense,
                        pcurve: None,
                    });
                }
            } else if (start == end && new_start == start && new_end == end) || new_start != new_end
            {
                if new_start != start || new_end != end {
                    self.shorten(edge, this_sense, new_start, new_end)?;
                }
                coedges.push(Coedge {
                    edge: this,
                    sense: this_sense,
                    pcurve: None,
                });
            }
            let Some(next_edge) = self.body.edge(next) else {
                return Err(KernelError::Degenerate {
                    what: "a face's loop names an edge the body does not have",
                });
            };
            let (next_start, _) = directed(next_edge, next_sense);
            let next_new_start = self.endpoint(frame, face, next, next_start)?;
            if new_end != next_new_start {
                let key = if matches!(
                    self.model.knots.get(&end),
                    Some(&Knot::MidFaceCap | &Knot::TangentCap)
                ) {
                    let plan_idx = self.crossing(end)?;
                    let side = self.plans[plan_idx]
                        .side_of(face)
                        .ok_or_else(|| refuse("mid-face cap leg on non-side face"))?;
                    Piece::CapLeg {
                        vertex: end.value(),
                        side: side as u8,
                    }
                } else {
                    Piece::Cross {
                        vertex: end.value(),
                    }
                };
                self.piece(key)?;
                let (edge, sense) = self.use_piece(key, new_end, next_new_start)?;
                coedges.push(Coedge {
                    edge,
                    sense,
                    pcurve: None,
                });
            }
        }
        Ok(Loop {
            coedges,
            split: limit.split,
            internal: limit.internal,
        })
    }

    /// One kept edge, moved at `from` and `to`: the same identity, a shorter run.
    fn shorten(
        &mut self,
        edge: &Edge,
        sense: Sense,
        from: EntityId,
        to: EntityId,
    ) -> Result<(), KernelError> {
        let (head, tail) = match sense {
            Sense::Forward => (from, to),
            Sense::Reversed => (to, from),
        };
        let (Some(head_point), Some(tail_point)) =
            (self.sink.point_of(head), self.sink.point_of(tail))
        else {
            return Err(KernelError::Degenerate {
                what: "a trim moved an edge to a corner the body does not have",
            });
        };
        // Both ends can move. Test their order against the original edge,
        // even on the second visit from its other face.
        let [a, b] = edge.vertices;
        let original = self.point_of(b)? - self.point_of(a)?;
        if (tail_point - head_point).dot(original) <= 0. {
            return Err(refuse("the blend setbacks cross on a shared boundary"));
        }
        let reference = CurveRef(self.sink.curves.len());
        self.sink.curves.push(line_between(head_point, tail_point));
        let found = self
            .sink
            .edges
            .iter_mut()
            .find(|found| found.id == edge.id)
            .ok_or(KernelError::Degenerate {
                what: "a face names an edge the body does not have",
            })?;
        let is_straight = self
            .sink
            .curves
            .get(found.curve.0)
            .is_some_and(|curve| curve_is_straight(curve, self.sink.tolerance));
        if !is_straight {
            return Err(refuse(
                "an edge beside the blend is not a straight line, so this build cannot shorten it",
            ));
        }
        found.vertices = [head, tail];
        found.curve = reference;
        Ok(())
    }

    /// Where a face's boundary vertex moves to.
    pub(super) fn endpoint(
        &mut self,
        frame: Frame,
        face: EntityId,
        edge: EntityId,
        vertex: EntityId,
    ) -> Result<EntityId, KernelError> {
        let Some(&knot) = self.model.knots.get(&vertex) else {
            return Ok(vertex);
        };
        if knot == Knot::MidFaceCap && !self.plan_of_edge.contains_key(&edge.value()) {
            return Ok(vertex);
        }
        if let Some(cap) = self.model.tangent_caps.get(&vertex)
            && !self.plan_of_edge.contains_key(&edge.value())
            && edge != cap.seam_edge
        {
            return Ok(vertex);
        }
        let point = self.endpoint_point(frame, face, edge, vertex)?;
        Ok(self.sink.vertex_at(point))
    }

    fn endpoint_point(
        &self,
        frame: Frame,
        face: EntityId,
        edge: EntityId,
        vertex: EntityId,
    ) -> Result<Point3, KernelError> {
        let carrier = if self.plan_of_edge.contains_key(&edge.value())
            || self
                .model
                .anchors
                .contains_key(&(face.value(), vertex.value()))
        {
            face
        } else {
            let faces = self.index.faces_of_edge(edge);
            let other = faces
                .iter()
                .copied()
                .find(|found| *found != face)
                .ok_or_else(|| refuse("an edge of a solid is bounded by two faces"))?;
            // The point this face's boundary moves to is the one the *other* face states: the vertex
            // walks along the edge the two share, and the trim is measured on the face beside it.
            let point = *self
                .model
                .anchors
                .get(&(other.value(), vertex.value()))
                .ok_or_else(|| {
                    refuse(
                        "a blend ends at a corner whose faces do not state where its boundary goes",
                    )
                })?;
            let Some(found) = self.body.edge(edge) else {
                return Err(KernelError::Degenerate {
                    what: "a face's loop names an edge the body does not have",
                });
            };
            let Some(curve) = self.body.curve(found.curve) else {
                return Err(KernelError::Degenerate {
                    what: "an edge states no curve",
                });
            };
            let slack = self.sink.tolerance.linear() * 8.0;
            if frame.height(point).abs() > slack {
                return Err(refuse(
                    "a face beside the blend is not square to the edge it ends on, so the trim \
                     would land off it",
                ));
            }
            if crate::validate::distance_to_curve(curve, point) > slack {
                // A concave blend grows the transverse end face it meets, extending a straight
                // boundary edge collinearly across the adjacent support face (`other`) whenever
                // the extension stays strictly inside `other`.
                let concave_collinear_extend = self.model.knots.get(&vertex)
                    == Some(&Knot::Terminal)
                    && self
                        .crossing(vertex)
                        .ok()
                        .is_some_and(|pos| !self.plans[pos].convex)
                    && match curve {
                        CurveDef::Line {
                            origin,
                            direction,
                            length,
                        } => direction.normalized().is_some_and(|dir| {
                            let span = Vector3::from(point) - Vector3::from(*origin);
                            let off_line = (span - dir * span.dot(dir)).length();
                            off_line <= slack
                                && self.point_of(vertex).ok().is_some_and(|v_pt| {
                                    let t_v = (v_pt - *origin).dot(dir);
                                    let t_p = (point - *origin).dot(dir);
                                    let extends_outward = (t_v <= 0.5 * *length && t_p < t_v)
                                        || (t_v >= 0.5 * *length && t_p > t_v);
                                    extends_outward
                                        && self
                                            .model
                                            .frames
                                            .get(&other.value())
                                            .copied()
                                            .is_some_and(|other_frame| {
                                                let seg_slack = self.sink.tolerance.linear() * 16.0;
                                                [0.25_f64, 0.5, 0.75, 1.0].iter().all(|&s| {
                                                    let sample = v_pt + (point - v_pt) * s;
                                                    inside_face(
                                                        self.body,
                                                        other,
                                                        other_frame,
                                                        sample,
                                                        seg_slack,
                                                    )
                                                })
                                            })
                                })
                        }),
                        _ => false,
                    };
                if !concave_collinear_extend {
                    return Err(refuse(
                        "a face beside the blend is not square to the edge it ends on, so the trim \
                         would land off it",
                    ));
                }
            }
            return Ok(point);
        };
        self.model
            .anchors
            .get(&(carrier.value(), vertex.value()))
            .copied()
            .ok_or_else(|| {
                refuse("a blend ends at a corner whose faces do not state where its boundary goes")
            })
    }

    /// A piece, minted once and shared by the faces that carry it.
    pub(super) fn piece(&mut self, key: Piece) -> Result<PieceUse, KernelError> {
        if let Some(found) = self.pieces.get(&key) {
            return Ok(found.clone());
        }
        let (from, to, curve) = self.piece_geometry(key)?;
        let ends = [self.sink.vertex_at(from), self.sink.vertex_at(to)];
        let edge = self.sink.push_edge(curve, ends);
        let used = PieceUse {
            edge,
            ends,
            used: None,
        };
        self.pieces.insert(key, used.clone());
        Ok(used)
    }

    /// Run `key` from `from` to `to`, recording the sense this face states.
    pub(super) fn use_piece(
        &mut self,
        key: Piece,
        from: EntityId,
        to: EntityId,
    ) -> Result<(EntityId, Sense), KernelError> {
        let found = self.piece(key)?;
        let sense = if found.ends[0] == from && found.ends[1] == to {
            Sense::Forward
        } else if found.ends[0] == to && found.ends[1] == from {
            Sense::Reversed
        } else {
            return Err(refuse(
                "a blend's trim does not run between the corners its faces state",
            ));
        };
        self.record(key, sense)?;
        Ok((found.edge, sense))
    }

    pub(super) fn record(&mut self, key: Piece, sense: Sense) -> Result<(), KernelError> {
        match self.pieces.get(&key).and_then(|found| found.used) {
            None => {
                if let Some(entry) = self.pieces.get_mut(&key) {
                    entry.used = Some(sense);
                }
            }
            Some(already) => {
                if already == sense {
                    // An edge of a closed solid is used once each way; the construction that put
                    // both uses on one side is a defect, not a shape.
                    return Err(KernelError::InvalidTopology { check: "edge use" });
                }
            }
        }
        Ok(())
    }

    fn piece_geometry(&self, key: Piece) -> Result<(Point3, Point3, CurveDef), KernelError> {
        match key {
            Piece::Trim { plan, side } => {
                let plan = &self.plans[plan as usize];
                let face = plan.sides[side as usize].face;
                let from = self.anchor(face, plan.ends[0])?;
                let to = self.anchor(face, plan.ends[1])?;
                Ok((from, to, line_between(from, to)))
            }
            Piece::Cross { vertex } => {
                let vertex = EntityId::new(vertex);
                let position = self.crossing(vertex)?;
                let plan = &self.plans[position];
                let from = self.anchor(plan.sides[0].face, vertex)?;
                let to = self.anchor(plan.sides[1].face, vertex)?;
                let curve = match self.shape {
                    Shape::Chamfer(_)
                    | Shape::ChamferAsymmetric { .. }
                    | Shape::ChamferDistanceAngle { .. } => line_between(from, to),
                    Shape::Fillet(radius) => {
                        let centre = plan.centre_at(self.point_of(vertex)?).ok_or(
                            KernelError::Degenerate {
                                what: "a fillet states no centre line",
                            },
                        )?;
                        let mid = from.midpoint(to);
                        let is_square = if self.model.knots.get(&vertex) == Some(&Knot::Terminal) {
                            let mut found_far: Option<bool> = None;
                            for shell in &self.body.shells {
                                for face in &shell.faces {
                                    if plan.side_of(face.id).is_some() {
                                        continue;
                                    }
                                    let touches = face.loops.iter().any(|l| {
                                        l.coedges.iter().any(|c| {
                                            self.body
                                                .edge(c.edge)
                                                .is_some_and(|e| e.vertices.contains(&vertex))
                                        })
                                    });
                                    if touches
                                        && let Some(SurfaceDef::Plane { normal, .. }) =
                                            self.body.surface(face.surface)
                                        && let Some(n) = normal.normalized()
                                    {
                                        found_far = Some(n.cross(plan.direction).length() <= 1e-6);
                                        break;
                                    }
                                }
                                if found_far.is_some() {
                                    break;
                                }
                            }
                            found_far.unwrap_or_else(|| {
                                (from - mid).dot(plan.direction).abs()
                                    <= self.sink.tolerance.linear() * 16.0
                                    && (to - mid).dot(plan.direction).abs()
                                        <= self.sink.tolerance.linear() * 16.0
                            })
                        } else {
                            (from - mid).dot(plan.direction).abs()
                                <= self.sink.tolerance.linear() * 16.0
                                && (to - mid).dot(plan.direction).abs()
                                    <= self.sink.tolerance.linear() * 16.0
                        };
                        if is_square {
                            arc_between(centre, plan.direction, radius, from, to).ok_or_else(
                                || refuse("the cross-section a fillet ends on is not an arc"),
                            )?
                        } else {
                            // Transverse non-square planar end face: exact ellipse intersection of
                            // Cylinder(centre, plan.direction, radius) with the plane through
                            // (from, to) containing the cylinder's shifted cross-section.
                            ellipse_cross_between(
                                self.body,
                                plan,
                                vertex,
                                centre,
                                radius,
                                from,
                                to,
                            )
                            .ok_or_else(|| {
                                refuse("the oblique cross-section a fillet ends on is not an ellipse")
                            })?
                        }
                    }
                };
                Ok((from, to, curve))
            }
            Piece::CapLeg { vertex, side } => {
                let vertex = EntityId::new(vertex);
                let position = self.crossing(vertex)?;
                let plan = &self.plans[position];
                let v_pt = self.point_of(vertex)?;
                let anchor = self.anchor(plan.sides[side as usize].face, vertex)?;
                Ok((v_pt, anchor, line_between(v_pt, anchor)))
            }
            Piece::CornerArc { plan, vertex } => {
                let vertex = EntityId::new(vertex);
                let plan = &self.plans[plan as usize];
                let (centre, radius, _) = self
                    .model
                    .corners
                    .get(&vertex)
                    .and_then(|corner| corner.sphere)
                    .ok_or(KernelError::Degenerate {
                        what: "a fillet corner states no sphere",
                    })?;
                let from = self.anchor(plan.sides[0].face, vertex)?;
                let to = self.anchor(plan.sides[1].face, vertex)?;
                let curve = arc_between(centre, plan.direction, radius, from, to)
                    .ok_or_else(|| refuse("the arc a corner states is not on its own sphere"))?;
                Ok((from, to, curve))
            }
            Piece::MixedCornerCurve { plan, vertex } => {
                let vertex = EntityId::new(vertex);
                let plan = &self.plans[plan as usize];
                let Shape::Fillet(radius) = self.shape else {
                    return Err(KernelError::Degenerate {
                        what: "mixed corner curve requires a fillet",
                    });
                };
                let from = self.anchor(plan.sides[0].face, vertex)?;
                let to = self.anchor(plan.sides[1].face, vertex)?;
                let v_pt = self.point_of(vertex)?;
                let centre = plan.centre_at(v_pt).ok_or(KernelError::Degenerate {
                    what: "a fillet states no centre line",
                })?;
                let curve = cylinder_curve_between(
                    centre,
                    plan.direction,
                    radius,
                    from,
                    to,
                    self.sink.tolerance,
                )?;
                Ok((from, to, curve))
            }
            Piece::MixedCornerHalf { plan, vertex, half } => {
                let vertex = EntityId::new(vertex);
                let plan = &self.plans[plan as usize];
                let Shape::Fillet(radius) = self.shape else {
                    return Err(KernelError::Degenerate {
                        what: "mixed corner curve requires a fillet",
                    });
                };
                let from = self.anchor(plan.sides[0].face, vertex)?;
                let to = self.anchor(plan.sides[1].face, vertex)?;
                let v_pt = self.point_of(vertex)?;
                let centre = plan.centre_at(v_pt).ok_or(KernelError::Degenerate {
                    what: "a fillet states no centre line",
                })?;
                let full = cylinder_curve_between(
                    centre,
                    plan.direction,
                    radius,
                    from,
                    to,
                    self.sink.tolerance,
                )?;
                let mid = full.point_at(0.5);
                let (h_from, h_to) = if half == 0 { (from, mid) } else { (mid, to) };
                let sub = cylinder_curve_between(
                    centre,
                    plan.direction,
                    radius,
                    h_from,
                    h_to,
                    self.sink.tolerance,
                )?;
                Ok((h_from, h_to, sub))
            }
            Piece::Ray { vertex, face } => {
                let vertex = EntityId::new(vertex);
                let face = EntityId::new(face);
                let from = self.anchor(face, vertex)?;
                let apex = self
                    .model
                    .corners
                    .get(&vertex)
                    .and_then(|corner| corner.apex)
                    .ok_or(KernelError::Degenerate {
                        what: "a chamfer corner states no apex",
                    })?;
                Ok((from, apex, line_between(from, apex)))
            }
        }
    }

    pub(super) fn anchor(&self, face: EntityId, vertex: EntityId) -> Result<Point3, KernelError> {
        self.model
            .anchors
            .get(&(face.value(), vertex.value()))
            .copied()
            .ok_or_else(|| refuse("a blend's trim names a corner its faces do not state"))
    }

    pub(super) fn point_of(&self, vertex: EntityId) -> Result<Point3, KernelError> {
        self.body
            .vertex(vertex)
            .map(|found| found.point)
            .ok_or(KernelError::Degenerate {
                what: "a blend names a corner this body does not have",
            })
    }

    /// The plan whose cross-section a chain vertex shares: the first one that ends there.
    pub(super) fn crossing(&self, vertex: EntityId) -> Result<usize, KernelError> {
        let mut found: Option<usize> = None;
        for (position, plan) in self.plans.iter().enumerate() {
            if plan.ends.contains(&vertex) {
                found = Some(found.map_or(position, |current| current.min(position)));
            }
        }
        found.ok_or(KernelError::Degenerate {
            what: "a blend's cross-section names a corner no selected edge ends at",
        })
    }

    /// One blend strip: the plane or cylinder that replaces the selected edge.
    pub(super) fn strip(&mut self, position: usize, plan: &Plan) -> Result<Face, KernelError> {
        let (one, two) = (
            Piece::Trim {
                plan: position as u64,
                side: 0,
            },
            Piece::Trim {
                plan: position as u64,
                side: 1,
            },
        );
        let mut loose: Vec<Loose> = Vec::with_capacity(4);
        for key in [one, two] {
            self.piece(key)?;
            loose.push(self.loose(key)?);
        }
        for end in plan.ends {
            loose.extend(self.end_pieces(position, plan, end)?);
        }
        let loop_ = self.assemble(&loose, "a blend strip does not close on itself")?;
        let has_non_circle_end = loop_.coedges.len() != 4
            || loop_.coedges.iter().any(|c| {
                let Some(e) = self.sink.edges.iter().find(|e| e.id == c.edge) else {
                    return false;
                };
                matches!(
                    self.sink.curves.get(e.curve.0),
                    Some(CurveDef::Ellipse { .. } | CurveDef::Nurbs(_))
                )
            });
        let (surface, sense, domain) = match self.shape {
            Shape::Chamfer(_)
            | Shape::ChamferAsymmetric { .. }
            | Shape::ChamferDistanceAngle { .. } => {
                let from = self.anchor(plan.sides[0].face, plan.ends[0])?;
                let to = self.anchor(plan.sides[1].face, plan.ends[0])?;
                let Some(along) = (to - from).cross(plan.direction).normalized() else {
                    return Err(refuse("a chamfer states no plane to stand on"));
                };
                let middle = plan.points[0].midpoint(plan.points[1]);
                let toward = if (middle - from).dot(along) >= 0.0 {
                    along
                } else {
                    along * -1.0
                };
                // A convex edge loses material, so the material stands away from the edge and the
                // outward normal points at it; a concave one gains material, so the normal points
                // away.
                let outward = if plan.convex { toward } else { toward * -1.0 };
                (
                    self.sink.push_surface(SurfaceDef::plane(from, outward)),
                    Sense::Forward,
                    None,
                )
            }
            Shape::Fillet(radius) if has_non_circle_end => {
                let centre = plan.centre.ok_or(KernelError::Degenerate {
                    what: "a fillet states no centre line",
                })?;
                let (nurbs, dom, surf_def) =
                    exact_cylinder_nurbs_patch(centre, plan.direction, radius, &loop_, &self.sink)?;
                let _ = nurbs;
                let patch_normal = {
                    use crate::surface_eval::SurfaceEval;
                    surf_def
                        .eval(0.5 * (dom.u0 + dom.u1), 0.5 * (dom.v0 + dom.v1))
                        .normal
                };
                let mid_pt = {
                    use crate::surface_eval::SurfaceEval;
                    surf_def
                        .eval(0.5 * (dom.u0 + dom.u1), 0.5 * (dom.v0 + dom.v1))
                        .point
                };
                let d = plan.direction;
                let radial = (mid_pt - centre) - d * (mid_pt - centre).dot(d);
                let desired = if plan.convex { radial } else { radial * -1.0 };
                let sense = if patch_normal.dot(desired) >= 0.0 {
                    Sense::Forward
                } else {
                    Sense::Reversed
                };
                (self.sink.push_surface(surf_def), sense, Some(dom))
            }
            Shape::Fillet(radius) => {
                let centre = plan.centre.ok_or(KernelError::Degenerate {
                    what: "a fillet states no centre line",
                })?;
                let sense = if plan.convex {
                    Sense::Forward
                } else {
                    Sense::Reversed
                };
                (
                    self.sink
                        .push_surface(SurfaceDef::cylinder(centre, plan.direction, radius)),
                    sense,
                    None,
                )
            }
        };
        let id = self.sink.builder.id();
        Ok(Face {
            id,
            surface,
            sense,
            loops: vec![loop_],
            domain,
            tolerance: self.sink.tolerance,
        })
    }

    /// The pieces a blend strip ends on at `end`.
    fn end_pieces(
        &mut self,
        position: usize,
        plan: &Plan,
        end: EntityId,
    ) -> Result<Vec<Loose>, KernelError> {
        let knot = *self.model.knots.get(&end).ok_or(KernelError::Degenerate {
            what: "a blend ends at a corner no selected edge ends at",
        })?;
        match knot {
            Knot::Terminal | Knot::MidFaceCap | Knot::TangentCap | Knot::Chain => {
                let key = Piece::Cross {
                    vertex: end.value(),
                };
                self.piece(key)?;
                Ok(vec![self.loose(key)?])
            }
            Knot::Corner => {
                let corner =
                    self.model
                        .corners
                        .get(&end)
                        .cloned()
                        .ok_or(KernelError::Degenerate {
                            what: "a blend ends at a corner the model does not know",
                        })?;
                if let Some((centre, radius, _)) = corner.sphere {
                    let key = Piece::CornerArc {
                        plan: position as u64,
                        vertex: end.value(),
                    };
                    // Checked before it is used: the arc's ends are the trim points the corner faces
                    // state, and its centre is the corner's own ball.
                    let (from, to, _) = self.piece_geometry(key)?;
                    let slack = self.sink.tolerance.linear() * 8.0;
                    if (from.distance(centre) - radius).abs() > slack
                        || (to.distance(centre) - radius).abs() > slack
                    {
                        return Err(refuse(
                            "a corner's trims do not stand on the ball that rolls into them",
                        ));
                    }
                    self.piece(key)?;
                    Ok(vec![self.loose(key)?])
                } else if corner.mixed || corner.n_sided {
                    let split_pos = self.mixed_split_plan(end);
                    if corner.n_sided || position == split_pos {
                        let k0 = Piece::MixedCornerHalf {
                            plan: position as u64,
                            vertex: end.value(),
                            half: 0,
                        };
                        let k1 = Piece::MixedCornerHalf {
                            plan: position as u64,
                            vertex: end.value(),
                            half: 1,
                        };
                        self.piece(k0)?;
                        self.piece(k1)?;
                        Ok(vec![self.loose(k0)?, self.loose(k1)?])
                    } else {
                        let key = Piece::MixedCornerCurve {
                            plan: position as u64,
                            vertex: end.value(),
                        };
                        self.piece(key)?;
                        Ok(vec![self.loose(key)?])
                    }
                } else {
                    let mut out = Vec::with_capacity(2);
                    for side in plan.sides {
                        let key = Piece::Ray {
                            vertex: end.value(),
                            face: side.face.value(),
                        };
                        self.piece(key)?;
                        out.push(self.loose(key)?);
                    }
                    Ok(out)
                }
            }
        }
    }

    /// A piece as a free segment: how it runs when no face has fixed its sense yet.
    pub(super) fn loose(&self, key: Piece) -> Result<Loose, KernelError> {
        let found = self.pieces.get(&key).ok_or(KernelError::Degenerate {
            what: "a blend names a piece it has not minted",
        })?;
        let forced = found.used.map(|sense| match sense {
            // The faces that already carry this piece run it one way, so the next runs it the other:
            // an edge of a closed solid is used once each way.
            Sense::Forward => [found.ends[1], found.ends[0]],
            Sense::Reversed => [found.ends[0], found.ends[1]],
        });
        Ok(Loose {
            key,
            edge: found.edge,
            ends: found.ends,
            forced,
        })
    }

    /// The cyclic run of pieces that closes `loose`, honouring the senses already fixed.
    fn assemble(&mut self, loose: &[Loose], why: &'static str) -> Result<Loop, KernelError> {
        let Some(coedges) = cyclic(loose) else {
            return Err(refuse(why));
        };
        for (key, _, sense) in &coedges {
            self.record(*key, *sense)?;
        }
        Ok(Loop {
            coedges: coedges
                .into_iter()
                .map(|(_, edge, sense)| Coedge {
                    edge,
                    sense,
                    pcurve: None,
                })
                .collect(),
            split: None,
            internal: false,
        })
    }

    fn mixed_split_plan(&self, vertex: EntityId) -> usize {
        let mut candidates: Vec<usize> = self
            .plans
            .iter()
            .enumerate()
            .filter(|(_, p)| p.ends.contains(&vertex))
            .map(|(i, _)| i)
            .collect();
        let convex_n = candidates.iter().filter(|&&i| self.plans[i].convex).count();
        let want_convex = convex_n == 1;
        candidates
            .iter()
            .copied()
            .find(|&i| self.plans[i].convex == want_convex)
            .unwrap_or_else(|| candidates.pop().unwrap_or(0))
    }

    /// One three-edge fillet corner: the octant of the ball or a mixed Coons NURBS setback patch.
    pub(super) fn patches(
        &mut self,
        vertex: EntityId,
        corner: &Corner,
    ) -> Result<Vec<Face>, KernelError> {
        if corner.n_sided {
            return self.n_sided_g1_patches(vertex);
        }
        Ok(self.patch(vertex, corner)?.into_iter().collect())
    }

    /// Construct a self-contained `G^1`-continuous `N >= 4`-sided NURBS corner fill at `vertex`
    /// by splitting each of the `N` ribbon end-curves at `0.5` and subdividing into `N` quad
    /// Hermite Coons patches meeting at a central point `P_c` with common normal `N_c`.
    fn n_sided_g1_patches(&mut self, vertex: EntityId) -> Result<Vec<Face>, KernelError> {
        let mut loose: Vec<Loose> = Vec::new();
        let mut plan_positions: Vec<usize> = Vec::new();
        for (position, plan) in self.plans.iter().enumerate() {
            if !plan.ends.contains(&vertex) {
                continue;
            }
            plan_positions.push(position);
            for half in [0u8, 1u8] {
                let key = Piece::MixedCornerHalf {
                    plan: position as u64,
                    vertex: vertex.value(),
                    half,
                };
                self.piece(key)?;
                loose.push(self.loose(key)?);
            }
        }
        let n_sides = plan_positions.len();
        if n_sides < 4 || loose.len() != 2 * n_sides {
            return Err(refuse(
                "an N-sided corner patch needs at least four ribbon end-curves",
            ));
        }
        let mut loop_ =
            self.assemble(&loose, "an N-sided corner patch does not close on itself")?;

        // Identify the midpoint vertex `M_p` for each incident plan (shared between half 0 and half 1)
        // and the inward cross-boundary tangent `T_p` pointing from the ribbon into the corner.
        let v_pt = self.point_of(vertex)?;
        let mut mid_vertex_to_plan: BTreeMap<u64, usize> = BTreeMap::new();
        let mut plan_tangent: BTreeMap<usize, Vector3> = BTreeMap::new();
        let mut plan_outward: BTreeMap<usize, Vector3> = BTreeMap::new();
        for &pos in &plan_positions {
            let k0 = Piece::MixedCornerHalf {
                plan: pos as u64,
                vertex: vertex.value(),
                half: 0,
            };
            let (_, mid_pt, _) = self.piece_geometry(k0)?;
            let l0 = self.loose(k0)?;
            let mid_vid = l0.ends[1];
            mid_vertex_to_plan.insert(mid_vid.value(), pos);
            let plan = &self.plans[pos];
            // Tangent pointing from the ribbon into the corner patch
            let t_in = if plan.ends[1] == vertex {
                plan.direction
            } else {
                plan.direction * -1.0
            };
            plan_tangent.insert(pos, t_in);
            let n_out = if let Some(c) = plan.centre_at(v_pt) {
                let r = (mid_pt - c) - plan.direction * (mid_pt - c).dot(plan.direction);
                let unit = r
                    .normalized()
                    .unwrap_or_else(|| plan.sides[0].outward + plan.sides[1].outward);
                if plan.convex { unit } else { unit * -1.0 }
            } else {
                (plan.sides[0].outward + plan.sides[1].outward)
                    .normalized()
                    .unwrap_or(Vector3::new(0.0, 0.0, 1.0))
            };
            plan_outward.insert(pos, n_out);
        }

        // Rotate `loop_.coedges` so index 0 starts at a midpoint vertex `M_0`.
        let start_idx = loop_
            .coedges
            .iter()
            .position(|c| {
                let Some(e) = self.sink.edges.iter().find(|e| e.id == c.edge) else {
                    return false;
                };
                let start_v = match c.sense {
                    Sense::Forward => e.vertices[0],
                    Sense::Reversed => e.vertices[1],
                };
                mid_vertex_to_plan.contains_key(&start_v.value())
            })
            .ok_or_else(|| refuse("N-sided corner loop has no midpoint vertex"))?;
        loop_.coedges.rotate_left(start_idx);

        // Extract the `N` midpoint vertices `M_i`, tangents `T_i`, and average normal `N_c`.
        let mut mid_vids: Vec<EntityId> = Vec::with_capacity(n_sides);
        let mut mid_pts: Vec<Point3> = Vec::with_capacity(n_sides);
        let mut tangents_in: Vec<Vector3> = Vec::with_capacity(n_sides);
        let mut n_sum = Vector3::new(0.0, 0.0, 0.0);
        for i in 0..n_sides {
            let c = &loop_.coedges[2 * i];
            let edge =
                self.sink
                    .edges
                    .iter()
                    .find(|e| e.id == c.edge)
                    .ok_or(KernelError::Degenerate {
                        what: "missing half-edge in N-sided corner",
                    })?;
            let m_vid = match c.sense {
                Sense::Forward => edge.vertices[0],
                Sense::Reversed => edge.vertices[1],
            };
            let m_pt = self.sink.point_of(m_vid).ok_or(KernelError::Degenerate {
                what: "missing midpoint vertex in N-sided corner",
            })?;
            let pos = *mid_vertex_to_plan.get(&m_vid.value()).ok_or_else(|| {
                refuse("N-sided corner half-edge does not start at a ribbon midpoint")
            })?;
            mid_vids.push(m_vid);
            mid_pts.push(m_pt);
            tangents_in.push(plan_tangent[&pos]);
            n_sum = n_sum + plan_outward[&pos];
        }
        let n_c = n_sum
            .normalized()
            .unwrap_or_else(|| Vector3::new(0.0, 0.0, 1.0));
        let mut p_avg = Vector3::new(0.0, 0.0, 0.0);
        for &m in &mid_pts {
            p_avg = p_avg + Vector3::from(m);
        }
        p_avg = p_avg * (1.0 / n_sides as f64);
        let p_avg_pt = Point3::new(p_avg.x, p_avg.y, p_avg.z);
        let mut height_sum = 0.0;
        for (i, &m) in mid_pts.iter().enumerate() {
            let chord = m.distance(p_avg_pt);
            height_sum += tangents_in[i].dot(n_c) * chord * 0.25;
        }
        let p_c = p_avg_pt + n_c * (height_sum / n_sides as f64);
        let pc_vid = self.sink.builder.id();
        self.sink.vertices.push(Vertex {
            id: pc_vid,
            point: p_c,
            tolerance: self.sink.tolerance,
        });

        // Build `N` G^1 radial spoke curves `S_i: M_i -> P_c` with start tangent along `T_i`
        // and end tangent in the tangent plane `⊥ N_c` at `P_c`.
        let mut spoke_edges: Vec<EntityId> = Vec::with_capacity(n_sides);
        let mut spoke_curves: Vec<CurveDef> = Vec::with_capacity(n_sides);
        for i in 0..n_sides {
            let m = mid_pts[i];
            let l_i = m.distance(p_c).max(self.sink.tolerance.linear() * 16.0);
            let t_start = tangents_in[i];
            let raw_end = Vector3::from(p_c) - Vector3::from(m);
            let proj_end = raw_end - n_c * raw_end.dot(n_c);
            let t_end = proj_end.normalized().unwrap_or(t_start);
            let c0 = m;
            let c1 = m + t_start * (l_i / 3.0);
            let c2 = p_c + t_end * (-l_i / 3.0);
            let c3 = p_c;
            let nc = cadio_model::NurbsCurve::new(
                3,
                vec![c0, c1, c2, c3],
                vec![1.0; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .map_err(|_| KernelError::Degenerate {
                what: "N-sided corner spoke curve construction failed",
            })?;
            let curve = CurveDef::Nurbs(nc);
            let eid = self.sink.push_edge(curve.clone(), [mid_vids[i], pc_vid]);
            spoke_edges.push(eid);
            spoke_curves.push(curve);
        }

        // Build `N` G^1-continuous bicubic NURBS quad patches around `P_c`.
        let mut faces_out = Vec::with_capacity(n_sides);
        for i in 0..n_sides {
            let next = (i + 1) % n_sides;
            let c_u0 = &loop_.coedges[2 * i];
            let c_v1 = &loop_.coedges[2 * i + 1];
            let e_u0 = self.sink.edges.iter().find(|e| e.id == c_u0.edge).ok_or(
                KernelError::Degenerate {
                    what: "missing corner patch u0 edge",
                },
            )?;
            let e_v1 = self.sink.edges.iter().find(|e| e.id == c_v1.edge).ok_or(
                KernelError::Degenerate {
                    what: "missing corner patch v1 edge",
                },
            )?;
            let curve_u0 = self.sink.curves[e_u0.curve.0].clone();
            let curve_v1 = self.sink.curves[e_v1.curve.0].clone();
            let quad_curves = [
                (curve_u0, c_u0.sense),
                (curve_v1, c_v1.sense),
                (spoke_curves[next].clone(), Sense::Reversed),
                (spoke_curves[i].clone(), Sense::Reversed),
            ];
            let mut nurbs = g1_hermite_coons_patch(
                &quad_curves,
                tangents_in[i],
                tangents_in[next],
                n_c,
                self.sink.tolerance,
            )?;
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(&nurbs, side, 0.05) {
                    nurbs = ext;
                }
            }
            use crate::surface_eval::SurfaceEval;
            let (du, dv) = nurbs.domain();
            let surf_dom = Domain::new(du[0], du[1], dv[0], dv[1]);
            let surf_def = SurfaceDef::Nurbs(Box::new(nurbs));
            let patch_normal = surf_def
                .eval(0.5 * (du[0] + du[1]), 0.5 * (dv[0] + dv[1]))
                .normal;
            let sense = if patch_normal.dot(n_c) >= 0.0 {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let corners_uv = [
                Point2::new(0.0, 0.0),
                Point2::new(1.0, 0.0),
                Point2::new(1.0, 1.0),
                Point2::new(0.0, 1.0),
            ];
            let mut quad_loop = Loop {
                coedges: vec![
                    Coedge {
                        edge: c_u0.edge,
                        sense: c_u0.sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: c_v1.edge,
                        sense: c_v1.sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: spoke_edges[next],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: spoke_edges[i],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
                split: None,
                internal: false,
            };
            let pcurves = [
                (corners_uv[0], corners_uv[1]),
                (corners_uv[1], corners_uv[2]),
                (corners_uv[2], corners_uv[3]),
                (corners_uv[3], corners_uv[0]),
            ];
            for (coedge, (a, b)) in quad_loop.coedges.iter_mut().zip(pcurves) {
                let (p0, p1) = match coedge.sense {
                    Sense::Forward => (a, b),
                    Sense::Reversed => (b, a),
                };
                coedge.pcurve = Some(cadio_model::PCurve::Line2 { from: p0, to: p1 });
            }
            let surface = self.sink.push_surface(surf_def);
            let id = self.sink.builder.id();
            faces_out.push(Face {
                id,
                surface,
                sense,
                loops: vec![quad_loop],
                domain: Some(surf_dom),
                tolerance: self.sink.tolerance,
            });
        }
        Ok(faces_out)
    }

    pub(super) fn patch(
        &mut self,
        vertex: EntityId,
        corner: &Corner,
    ) -> Result<Option<Face>, KernelError> {
        if corner.mixed {
            let split_pos = self.mixed_split_plan(vertex);
            let mut loose: Vec<Loose> = Vec::with_capacity(4);
            for (position, plan) in self.plans.iter().enumerate() {
                if !plan.ends.contains(&vertex) {
                    continue;
                }
                if position == split_pos {
                    for half in [0u8, 1u8] {
                        let key = Piece::MixedCornerHalf {
                            plan: position as u64,
                            vertex: vertex.value(),
                            half,
                        };
                        self.piece(key)?;
                        loose.push(self.loose(key)?);
                    }
                } else {
                    let key = Piece::MixedCornerCurve {
                        plan: position as u64,
                        vertex: vertex.value(),
                    };
                    self.piece(key)?;
                    loose.push(self.loose(key)?);
                }
            }
            if loose.len() != 4 {
                return Err(refuse(
                    "a mixed corner patch needs four boundary segments from the three strips",
                ));
            }
            let mut loop_ =
                self.assemble(&loose, "a mixed corner patch does not close on itself")?;
            let curves: Vec<(CurveDef, Sense)> = loop_
                .coedges
                .iter()
                .map(|c| {
                    let edge = self.sink.edges.iter().find(|e| e.id == c.edge).ok_or(
                        KernelError::Degenerate {
                            what: "missing minted corner patch edge",
                        },
                    )?;
                    Ok((self.sink.curves[edge.curve.0].clone(), c.sense))
                })
                .collect::<Result<Vec<_>, KernelError>>()?;
            let mut nurbs = coons_patch_surface_4(&curves, self.sink.tolerance)?;
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(&nurbs, side, 0.05) {
                    nurbs = ext;
                }
            }
            use crate::surface_eval::SurfaceEval;
            let (du, dv) = nurbs.domain();
            let surf_dom = Domain::new(du[0], du[1], dv[0], dv[1]);
            let surf_def = SurfaceDef::Nurbs(Box::new(nurbs));
            let u_mid = 0.5 * (du[0] + du[1]);
            let v_mid = 0.5 * (dv[0] + dv[1]);
            let patch_normal = surf_def.eval(u_mid, v_mid).normal;
            let split_plan = &self.plans[split_pos];
            let v_pt = self.point_of(vertex)?;
            let a0 = self.anchor(split_plan.sides[0].face, vertex)?;
            let a1 = self.anchor(split_plan.sides[1].face, vertex)?;
            let mid_pt = Point3::new(
                0.5 * (a0.x + a1.x),
                0.5 * (a0.y + a1.y),
                0.5 * (a0.z + a1.z),
            );
            let strip_outward = if let Some(c) = split_plan.centre_at(v_pt) {
                let d = split_plan.direction;
                let radial = (mid_pt - c) - d * (mid_pt - c).dot(d);
                let unit = radial.normalized().unwrap_or(patch_normal);
                if split_plan.convex { unit } else { unit * -1.0 }
            } else {
                patch_normal
            };
            let sense = if patch_normal.dot(strip_outward) >= 0.0 {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let corners_3d = [
                eval_oriented_curve(&curves[0].0, curves[0].1, 0.0),
                eval_oriented_curve(&curves[0].0, curves[0].1, 1.0),
                eval_oriented_curve(&curves[1].0, curves[1].1, 1.0),
                eval_oriented_curve(&curves[3].0, curves[3].1, 0.0),
            ];
            let corners_uv: Vec<Point2> = corners_3d
                .iter()
                .map(|&p| {
                    surf_def
                        .closest_point(p, Some(surf_dom), self.sink.tolerance.linear())
                        .map_or(Point2::new(0.0, 0.0), |pr| Point2::new(pr.u, pr.v))
                })
                .collect();
            let pcurves = [
                (corners_uv[0], corners_uv[1]),
                (corners_uv[1], corners_uv[2]),
                (corners_uv[2], corners_uv[3]),
                (corners_uv[3], corners_uv[0]),
            ];
            for (coedge, (a, b)) in loop_.coedges.iter_mut().zip(pcurves) {
                let (p0, p1) = match coedge.sense {
                    Sense::Forward => (a, b),
                    Sense::Reversed => (b, a),
                };
                coedge.pcurve = Some(cadio_model::PCurve::Line2 { from: p0, to: p1 });
            }
            let surface = self.sink.push_surface(surf_def);
            let id = self.sink.builder.id();
            return Ok(Some(Face {
                id,
                surface,
                sense,
                loops: vec![loop_],
                domain: Some(surf_dom),
                tolerance: self.sink.tolerance,
            }));
        }
        let Some((centre, radius, sense)) = corner.sphere else {
            // A chamfer corner is closed by the rays its strips already carry: nothing to add.
            return Ok(None);
        };
        let mut loose: Vec<Loose> = Vec::with_capacity(3);
        for (position, plan) in self.plans.iter().enumerate() {
            if !plan.ends.contains(&vertex) {
                continue;
            }
            let key = Piece::CornerArc {
                plan: position as u64,
                vertex: vertex.value(),
            };
            self.piece(key)?;
            loose.push(self.loose(key)?);
        }
        if loose.len() != 3 {
            return Err(refuse(
                "a corner patch needs the three arcs of the three edges that meet there",
            ));
        }
        let loop_ = self.assemble(&loose, "a corner patch does not close on itself")?;
        let surface = self.sink.push_surface(SurfaceDef::sphere(centre, radius));
        let id = self.sink.builder.id();
        Ok(Some(Face {
            id,
            surface,
            // The ball's own interior is the material a convex corner keeps (`Sense::Forward`),
            // and for an all-concave notch corner the material stands outside the ball
            // (`Sense::Reversed`).
            sense,
            loops: vec![loop_],
            domain: None,
            tolerance: self.sink.tolerance,
        }))
    }

    /// Planar setback end-cap closing an open fillet/chamfer at a mid-face termination vertex.
    pub(super) fn mid_face_cap(&mut self, vertex: EntityId) -> Result<Face, KernelError> {
        let position = self.crossing(vertex)?;
        let plan = &self.plans[position];
        let v_pt = self.point_of(vertex)?;
        let leg0 = Piece::CapLeg {
            vertex: vertex.value(),
            side: 0,
        };
        let leg1 = Piece::CapLeg {
            vertex: vertex.value(),
            side: 1,
        };
        let cross = Piece::Cross {
            vertex: vertex.value(),
        };
        self.piece(leg0)?;
        self.piece(leg1)?;
        self.piece(cross)?;
        let loose = [self.loose(leg0)?, self.loose(cross)?, self.loose(leg1)?];
        let loop_ = self.assemble(&loose, "a mid-face setback cap does not close on itself")?;
        // Outward normal along `plan.direction` pointing away from the solid into the notch:
        // if `vertex == plan.ends[0]`, the solid is on `+plan.direction` so outward is `+plan.direction`
        // for a convex fillet (or `-plan.direction` for concave).
        let away = if vertex == plan.ends[0] {
            plan.direction
        } else {
            plan.direction * -1.0
        };
        let normal = if plan.convex { away } else { away * -1.0 };
        let frame = Frame::of(v_pt, normal).ok_or(KernelError::Degenerate {
            what: "mid-face cap has degenerate frame",
        })?;
        let domain = loop_domain(frame, std::slice::from_ref(&loop_), &self.sink);
        let surface = self.sink.push_surface(SurfaceDef::plane(v_pt, normal));
        let id = self.sink.builder.id();
        Ok(Face {
            id,
            surface,
            sense: Sense::Forward,
            loops: vec![loop_],
            domain,
            tolerance: self.sink.tolerance,
        })
    }
}
