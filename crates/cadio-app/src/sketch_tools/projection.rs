use super::clean_sketch_zero;
use crate::session::{
    Session,
    sketch_constraints::{
        ProjectedReference, project_3d_circle_to_sketch, project_3d_line_to_sketch,
    },
};
use cadio_viewer::SceneCurve;
use serde_json::{Value, json};
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProjectedEdgeRef {
    pub points: Vec<cadio_model::Point2>,
    pub arc_center: Option<(cadio_model::Point2, f64)>,
}

fn projected_segments_match(a: &[cadio_model::Point2], b: &[cadio_model::Point2]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let close = |p: cadio_model::Point2, q: cadio_model::Point2| p.distance(q) <= 1e-4;
    if a.iter().zip(b.iter()).all(|(&p, &q)| close(p, q)) {
        return true;
    }
    a.iter().zip(b.iter().rev()).all(|(&p, &q)| close(p, q))
}
pub(crate) struct Projection<'a> {
    pub session: &'a Session,
    pub plane: cadio_model::Plane,
    pub edit_id: Option<&'a str>,
    pub projected_edges: &'a mut Vec<ProjectedEdgeRef>,
    pub projected_circles: &'a mut Vec<cadio_model::Point2>,
}
impl Projection<'_> {
    /// Build the association from the requested source edge, even if another curve was projected last.
    pub(crate) fn project_link(
        &mut self,
        entity: &str,
        edge: usize,
        links: &mut Vec<cadio_model::ProjectedEdgeLink>,
    ) -> Result<Value, String> {
        let mut edges = Vec::new();
        let mut circles = Vec::new();
        Projection {
            session: self.session,
            plane: self.plane,
            edit_id: self.edit_id,
            projected_edges: &mut edges,
            projected_circles: &mut circles,
        }
        .project_reference_geometry(Some(entity), Some(edge))?;
        let pts = edges
            .first()
            .map(|r| r.points.clone())
            .filter(|q| !q.is_empty())
            .ok_or_else(|| "source edge does not project onto this plane".to_string())?;
        let segments = pts
            .windows(2)
            .filter(|p| p[0].distance(p[1]) > 1e-6)
            .map(|p| cadio_model::Segment::Line {
                from: p[0],
                to: p[1],
            })
            .collect();
        let link = cadio_model::ProjectedEdgeLink::new(
            Some(format!("{entity}:{edge}")),
            entity,
            edge,
            pts,
            segments,
        )?;
        for item in edges {
            if !self
                .projected_edges
                .iter()
                .any(|old| projected_segments_match(&old.points, &item.points))
            {
                self.projected_edges.push(item);
            }
        }
        for c in circles {
            if !self
                .projected_circles
                .iter()
                .any(|old| old.distance(c) <= 1e-4)
            {
                self.projected_circles.push(c);
            }
        }
        if !links
            .iter()
            .any(|old| old.entity == link.entity && old.edge == link.edge)
        {
            links.push(link.clone());
        }
        Ok(
            json!({"entity":entity,"edge":edge,"projected":self.projected_edges.len(),"circles":self.projected_circles.len(),"link":link}),
        )
    }
    pub(crate) fn project_scene_edges(
        &mut self,
        entity_filter: Option<&str>,
    ) -> Result<usize, String> {
        let plane = self.plane;
        let edit_id = self.edit_id.map(str::to_owned);
        let scene = self.session.scene();
        let mut new_refs: Vec<ProjectedEdgeRef> = Vec::new();
        let mut new_circles: Vec<cadio_model::Point2> = Vec::new();

        for entity in &scene {
            let id = entity.id.to_string();
            if !entity.visible || id == crate::session::PENDING_ID {
                continue;
            }
            if let Some(target) = entity_filter {
                if id != target {
                    continue;
                }
            } else if edit_id.as_deref() == Some(id.as_str()) {
                continue;
            }
            for curve in &entity.edges {
                let sampled = curve.sampled_between();
                let mut pts2d: Vec<cadio_model::Point2> = sampled
                    .into_iter()
                    .map(|p| {
                        let p2 = plane.to_2d(cadio_model::Point3::new(
                            f64::from(p.x),
                            f64::from(p.y),
                            f64::from(p.z),
                        ));
                        cadio_model::Point2::new(clean_sketch_zero(p2.x), clean_sketch_zero(p2.y))
                    })
                    .collect();
                pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                let arc_center = if let SceneCurve::Arc {
                    centre,
                    normal,
                    radius,
                    ..
                } = *curve
                {
                    let py = plane.y_axis();
                    match project_3d_circle_to_sketch(
                        [plane.origin.x, plane.origin.y, plane.origin.z],
                        [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z],
                        [py.x, py.y, py.z],
                        [
                            f64::from(centre.x),
                            f64::from(centre.y),
                            f64::from(centre.z),
                        ],
                        [
                            f64::from(normal.x),
                            f64::from(normal.y),
                            f64::from(normal.z),
                        ],
                        f64::from(radius),
                    ) {
                        Some(ProjectedReference::ProjectedCircle { center, radius }) => {
                            Some((center, radius))
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some((center, _)) = arc_center
                    && !new_circles.iter().any(|c| c.distance(center) <= 1e-4)
                {
                    new_circles.push(center);
                }
                let span_ok = pts2d.len() >= 2
                    && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() >= 1e-4;
                if !span_ok {
                    continue;
                }
                if !new_refs
                    .iter()
                    .any(|existing| projected_segments_match(&existing.points, &pts2d))
                {
                    new_refs.push(ProjectedEdgeRef {
                        points: pts2d,
                        arc_center,
                    });
                }
            }
        }

        for edge in new_refs {
            if !self
                .projected_edges
                .iter()
                .any(|existing| projected_segments_match(&existing.points, &edge.points))
            {
                self.projected_edges.push(edge);
            }
        }
        for center in new_circles {
            if !self
                .projected_circles
                .iter()
                .any(|existing| existing.distance(center) <= 1e-4)
            {
                self.projected_circles.push(center);
            }
        }
        Ok(self.projected_edges.len())
    }
    pub(crate) fn project_reference_geometry(
        &mut self,
        entity_filter: Option<&str>,
        edge_filter: Option<usize>,
    ) -> Result<Value, String> {
        let plane = self.plane;
        let edit_id = self.edit_id.map(str::to_owned);
        let origin = [plane.origin.x, plane.origin.y, plane.origin.z];
        let u_axis = [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z];
        let py = plane.y_axis();
        let v_axis = [py.x, py.y, py.z];

        let scene = self.session.scene();
        let mut new_refs: Vec<ProjectedEdgeRef> = Vec::new();
        let mut new_circles: Vec<cadio_model::Point2> = Vec::new();
        let mut references: Vec<ProjectedReference> = Vec::new();

        for entity in &scene {
            let id = entity.id.to_string();
            if !entity.visible || id == crate::session::PENDING_ID {
                continue;
            }
            if let Some(target) = entity_filter {
                if id != target {
                    continue;
                }
            } else if edit_id.as_deref() == Some(id.as_str()) {
                continue;
            }
            for (idx, curve) in entity.edges.iter().enumerate() {
                if edge_filter.is_some_and(|wanted| wanted != idx) {
                    continue;
                }
                match *curve {
                    SceneCurve::Line { from, to } => {
                        let projected = project_3d_line_to_sketch(
                            origin,
                            u_axis,
                            v_axis,
                            [f64::from(from.x), f64::from(from.y), f64::from(from.z)],
                            [f64::from(to.x), f64::from(to.y), f64::from(to.z)],
                        );
                        if let ProjectedReference::ProjectedSegment { a, b } = projected
                            && a.distance(b) >= 1e-4
                        {
                            let pts2d = vec![a, b];
                            if !new_refs
                                .iter()
                                .any(|existing| projected_segments_match(&existing.points, &pts2d))
                            {
                                new_refs.push(ProjectedEdgeRef {
                                    points: pts2d,
                                    arc_center: None,
                                });
                            }
                            references.push(projected);
                        }
                    }
                    SceneCurve::Arc {
                        centre,
                        normal,
                        radius,
                        ..
                    } => {
                        let arc_ref = project_3d_circle_to_sketch(
                            origin,
                            u_axis,
                            v_axis,
                            [
                                f64::from(centre.x),
                                f64::from(centre.y),
                                f64::from(centre.z),
                            ],
                            [
                                f64::from(normal.x),
                                f64::from(normal.y),
                                f64::from(normal.z),
                            ],
                            f64::from(radius),
                        );
                        let mut pts2d: Vec<cadio_model::Point2> = curve
                            .sampled_between()
                            .into_iter()
                            .map(|p| {
                                let p2 = plane.to_2d(cadio_model::Point3::new(
                                    f64::from(p.x),
                                    f64::from(p.y),
                                    f64::from(p.z),
                                ));
                                cadio_model::Point2::new(
                                    clean_sketch_zero(p2.x),
                                    clean_sketch_zero(p2.y),
                                )
                            })
                            .collect();
                        pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                        let arc_center = match arc_ref {
                            Some(ProjectedReference::ProjectedCircle { center, radius }) => {
                                if !new_circles.iter().any(|c| c.distance(center) <= 1e-4) {
                                    new_circles.push(center);
                                }
                                references
                                    .push(ProjectedReference::ProjectedCircle { center, radius });
                                Some((center, radius))
                            }
                            _ => None,
                        };
                        let span_ok = pts2d.len() >= 2
                            && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() >= 1e-4;
                        if span_ok
                            && !new_refs
                                .iter()
                                .any(|existing| projected_segments_match(&existing.points, &pts2d))
                        {
                            new_refs.push(ProjectedEdgeRef {
                                points: pts2d,
                                arc_center,
                            });
                        }
                    }
                    SceneCurve::Ellipse { .. } => {
                        let mut pts2d: Vec<cadio_model::Point2> = curve
                            .sampled_between()
                            .into_iter()
                            .map(|p| {
                                let p2 = plane.to_2d(cadio_model::Point3::new(
                                    f64::from(p.x),
                                    f64::from(p.y),
                                    f64::from(p.z),
                                ));
                                cadio_model::Point2::new(
                                    clean_sketch_zero(p2.x),
                                    clean_sketch_zero(p2.y),
                                )
                            })
                            .collect();
                        pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                        let span_ok = pts2d.len() >= 2
                            && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() >= 1e-4;
                        if span_ok
                            && !new_refs
                                .iter()
                                .any(|existing| projected_segments_match(&existing.points, &pts2d))
                        {
                            new_refs.push(ProjectedEdgeRef {
                                points: pts2d,
                                arc_center: None,
                            });
                        }
                    }
                }
            }
        }

        for edge in new_refs {
            if !self
                .projected_edges
                .iter()
                .any(|existing| projected_segments_match(&existing.points, &edge.points))
            {
                self.projected_edges.push(edge);
            }
        }
        for center in new_circles {
            if !self
                .projected_circles
                .iter()
                .any(|existing| existing.distance(center) <= 1e-4)
            {
                self.projected_circles.push(center);
            }
        }
        Ok(json!({
            "entity": entity_filter,
            "edge": edge_filter,
            "projected": self.projected_edges.len(),
            "circles": self.projected_circles.len(),
            "references": references,
        }))
    }
    pub(crate) fn project_picked_geometry(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchProjectPickedParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid project_picked params: {e}"))?;
        if parsed.face.is_some() && parsed.edge.is_some() {
            return Err("specify either `face` or `edge`, not both".to_owned());
        }
        if (parsed.face.is_some() || parsed.edge.is_some()) && parsed.entity.is_none() {
            return Err("specify `entity` when projecting a specific `face` or `edge`".to_owned());
        }
        let plane = self.plane;
        let edit_id = self.edit_id.map(str::to_owned);

        enum PickTarget {
            Face(String, usize),
            Edge(String, usize),
            Entity(String),
        }

        let target = if let Some(entity) = parsed.entity.clone() {
            if let Some(face) = parsed.face {
                PickTarget::Face(entity, face)
            } else if let Some(edge) = parsed.edge {
                PickTarget::Edge(entity, edge)
            } else {
                PickTarget::Entity(entity)
            }
        } else {
            let pick = self
                .session
                .view()
                .selection()
                .picks()
                .iter()
                .rev()
                .find(|p| {
                    let ent = p.entity.to_string();
                    edit_id.as_deref() != Some(ent.as_str())
                        && matches!(
                            p.kind,
                            cadio_viewer::PickKind::Face | cadio_viewer::PickKind::Edge
                        )
                })
                .cloned()
                .ok_or_else(|| {
                    "pick a 3D body face or edge first, or specify `entity` and `face`/`edge`"
                        .to_owned()
                })?;
            match pick.kind {
                cadio_viewer::PickKind::Face => {
                    PickTarget::Face(pick.entity.to_string(), pick.index)
                }
                cadio_viewer::PickKind::Edge => {
                    PickTarget::Edge(pick.entity.to_string(), pick.index)
                }
            }
        };

        let origin = [plane.origin.x, plane.origin.y, plane.origin.z];
        let u_axis = [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z];
        let py = plane.y_axis();
        let v_axis = [py.x, py.y, py.z];

        let mut new_refs: Vec<ProjectedEdgeRef> = Vec::new();
        let mut new_circles: Vec<cadio_model::Point2> = Vec::new();
        let mut references: Vec<ProjectedReference> = Vec::new();

        let (out_entity, out_face, out_edge) = match target {
            PickTarget::Face(entity_id, face_idx) => {
                let curves = crate::session::measure::face_boundary_curves_world(
                    self.session,
                    &entity_id,
                    face_idx,
                )?;
                for curve in curves {
                    match curve {
                        crate::session::measure::FaceBoundaryCurve::Line { from, to } => {
                            let projected = project_3d_line_to_sketch(
                                origin,
                                u_axis,
                                v_axis,
                                [from.x, from.y, from.z],
                                [to.x, to.y, to.z],
                            );
                            if let ProjectedReference::ProjectedSegment { a, b } = projected
                                && a.distance(b) >= 1e-4
                            {
                                let pts2d = vec![a, b];
                                if !new_refs.iter().any(|existing| {
                                    projected_segments_match(&existing.points, &pts2d)
                                }) {
                                    new_refs.push(ProjectedEdgeRef {
                                        points: pts2d,
                                        arc_center: None,
                                    });
                                }
                                references.push(projected);
                            }
                        }
                        crate::session::measure::FaceBoundaryCurve::Circle {
                            centre,
                            normal,
                            radius,
                            samples,
                        } => {
                            let arc_ref = project_3d_circle_to_sketch(
                                origin,
                                u_axis,
                                v_axis,
                                [centre.x, centre.y, centre.z],
                                [normal.x, normal.y, normal.z],
                                radius,
                            );
                            let mut pts2d: Vec<cadio_model::Point2> = samples
                                .into_iter()
                                .map(|p| {
                                    let p2 = plane.to_2d(p);
                                    cadio_model::Point2::new(
                                        clean_sketch_zero(p2.x),
                                        clean_sketch_zero(p2.y),
                                    )
                                })
                                .collect();
                            pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                            let arc_center = match arc_ref {
                                Some(ProjectedReference::ProjectedCircle { center, radius }) => {
                                    if !new_circles.iter().any(|c| c.distance(center) <= 1e-4) {
                                        new_circles.push(center);
                                    }
                                    references.push(ProjectedReference::ProjectedCircle {
                                        center,
                                        radius,
                                    });
                                    Some((center, radius))
                                }
                                _ => None,
                            };
                            let span_ok = pts2d.len() >= 2
                                && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>()
                                    >= 1e-4;
                            if span_ok
                                && !new_refs.iter().any(|existing| {
                                    projected_segments_match(&existing.points, &pts2d)
                                })
                            {
                                new_refs.push(ProjectedEdgeRef {
                                    points: pts2d,
                                    arc_center,
                                });
                            }
                        }
                        crate::session::measure::FaceBoundaryCurve::Sampled { samples } => {
                            let mut pts2d: Vec<cadio_model::Point2> = samples
                                .into_iter()
                                .map(|p| {
                                    let p2 = plane.to_2d(p);
                                    cadio_model::Point2::new(
                                        clean_sketch_zero(p2.x),
                                        clean_sketch_zero(p2.y),
                                    )
                                })
                                .collect();
                            pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                            let span_ok = pts2d.len() >= 2
                                && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>()
                                    >= 1e-4;
                            if span_ok
                                && !new_refs.iter().any(|existing| {
                                    projected_segments_match(&existing.points, &pts2d)
                                })
                            {
                                new_refs.push(ProjectedEdgeRef {
                                    points: pts2d,
                                    arc_center: None,
                                });
                            }
                        }
                    }
                }
                if new_refs.is_empty() && new_circles.is_empty() {
                    return Err(format!(
                        "face {face_idx} on `{entity_id}` projects to zero-length geometry on the active sketch plane"
                    ));
                }
                (Some(entity_id), Some(face_idx), None::<usize>)
            }
            PickTarget::Edge(entity_id, edge_idx) => {
                let out = self.project_reference_geometry(Some(&entity_id), Some(edge_idx))?;
                return Ok(json!({
                    "entity": entity_id,
                    "face": serde_json::Value::Null,
                    "edge": edge_idx,
                    "projected": out["projected"],
                    "circles": out["circles"],
                    "references": out["references"],
                }));
            }
            PickTarget::Entity(entity_id) => {
                let out = self.project_reference_geometry(Some(&entity_id), None)?;
                return Ok(json!({
                    "entity": entity_id,
                    "face": serde_json::Value::Null,
                    "edge": serde_json::Value::Null,
                    "projected": out["projected"],
                    "circles": out["circles"],
                    "references": out["references"],
                }));
            }
        };

        for edge in new_refs {
            if !self
                .projected_edges
                .iter()
                .any(|existing| projected_segments_match(&existing.points, &edge.points))
            {
                self.projected_edges.push(edge);
            }
        }
        for center in new_circles {
            if !self
                .projected_circles
                .iter()
                .any(|existing| existing.distance(center) <= 1e-4)
            {
                self.projected_circles.push(center);
            }
        }
        Ok(json!({
            "entity": out_entity,
            "face": out_face,
            "edge": out_edge,
            "projected": self.projected_edges.len(),
            "circles": self.projected_circles.len(),
            "references": references,
        }))
    }
}
