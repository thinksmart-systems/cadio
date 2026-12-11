//! Interaction over the session's persistent sketch projections.
use serde_json::{Value, json};

use super::{ProjectedEdgeRef, Sketch};
use crate::Shell;

impl Sketch {
    // Bind before solving or dragging. An explicit contour edit can replace points,
    // but the numerical solver must never turn an anchored point into a free one.
    pub(in crate::shell) fn projected_vertices(&self) -> Vec<usize> {
        crate::session::projection::profile_anchors(&self.points, &self.projected_edge_links)
            .into_iter()
            .flat_map(|reference| reference.vertices.into_iter().flatten())
            .collect()
    }

    pub(super) fn add_projection_link(&mut self, link: cadio_model::ProjectedEdgeLink) {
        let points = link.points.clone();
        if self.remember_projection_link(link) {
            self.projected_edges.push(ProjectedEdgeRef {
                points,
                arc_center: None,
            });
        }
    }

    pub(super) fn remember_projection_link(
        &mut self,
        link: cadio_model::ProjectedEdgeLink,
    ) -> bool {
        if link.segments.is_empty()
            || self
                .projected_edge_links
                .iter()
                .any(|reference| reference.entity == link.entity && reference.edge == link.edge)
        {
            return false;
        }
        self.projected_edge_links.push(link);
        true
    }
}

impl Shell {
    /// Project a specific 3D `(entity, edge)` onto the active sketch plane as an associative dashed reference link.
    pub(in crate::shell) fn project_sketch_edge(
        &mut self,
        params: &Value,
    ) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchProjectEdgeParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid sketch.project_edge params: {e}"))?;
        let sketch = self
            .sketch
            .as_mut()
            .ok_or_else(|| "no active sketch".to_owned())?;
        if sketch
            .edit_target
            .as_ref()
            .is_some_and(|target| target.id == parsed.entity)
        {
            return Err("a sketch cannot project its own body".to_owned());
        }
        let link = self
            .session
            .project_edge(&parsed.entity, parsed.edge, sketch.plane)?;
        sketch.add_projection_link(link.clone());
        Ok(json!({
            "entity": parsed.entity,
            "edge": parsed.edge,
            "projected": sketch.projected_edges.len(),
            "circles": sketch.projected_circles.len(),
            "link": link,
        }))
    }
}
