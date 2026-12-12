//! Build a sketch in its plane using the current bodies of its sources.
use super::*;
impl Part {
    /// A body from a drawn outline: its points, the segments that bulge, and the holes inside it.
    pub(super) fn extrude_outline(
        &self,
        feature: &Feature,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
        built: &BTreeMap<String, (Body, u64)>,
    ) -> Result<Body, crate::rules::Refusal> {
        let params: CreateProfileParams =
            serde_json::from_value(feature.params.clone()).map_err(|error| {
                self.refusal(
                    "params",
                    feature,
                    format!("`{}`: {error}", feature.id.qualified()),
                )
            })?;
        let plane = resolve_plane_word(datum_planes, params.plane.as_deref(), &self.name)
            .map_err(|reason| self.refusal("plane", feature, reason))?;
        if !params.projections.is_empty() && (params.width > 0. || params.height > 0.) {
            return Err(self.refusal(
                "outline",
                feature,
                "projected outlines take their size from their points".to_owned(),
            ));
        }
        let points =
            cadio_model::sketch::projected_points(params.points, &params.projections, |link| {
                let body = built
                    .get(&self.resolve(&link.entity))
                    .map(|(body, _)| body)
                    .ok_or_else(|| {
                        format!(
                            "projection source `{}` must precede its sketch",
                            link.entity
                        )
                    })?;
                let edge = body
                    .edge(cadio_model::EntityId::new(link.edge))
                    .ok_or_else(|| {
                        format!(
                            "projected edge {} on `{}` is missing",
                            link.edge, link.entity
                        )
                    })?;
                let [Some(a), Some(b)] = edge.vertices.map(|id| body.vertex(id)) else {
                    return Err(format!("edge {} has a missing endpoint", link.edge));
                };
                Ok([a, b].map(|v| plane.to_2d(v.point)))
            })
            .map_err(|e| self.refusal("outline", feature, e))?;
        let profile = build_profile_from_outline(&points, &params.arcs, &params.holes)
            .map_err(|reason| self.refusal("outline", feature, reason))?;
        // The plane's height along its own normal: a tool written `at` a face's height cuts
        // there rather than through the origin.
        let plane = cadio_model::Plane {
            origin: plane.origin + plane.normal * params.at,
            ..plane
        };
        cadio_kernel::extrude_on(
            &profile,
            plane,
            cadio_kernel::Limit::offset(params.below),
            cadio_kernel::Limit::offset(params.above),
            Tolerance::default(),
        )
        .map_err(|error| self.refusal("extrude", feature, error.to_string()))
    }
}
