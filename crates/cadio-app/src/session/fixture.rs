//! Display geometry for a fixture document.
//!
//! Each fixture body is a unit cube placed beside the previous one. It is
//! labelled as a fixture everywhere it is observable: this is the shape a body
//! will have once the kernel produces one, and it exists so the viewport, the
//! frame and the picking surface can be built and measured before any modelling
//! exists. Nothing here is engineering geometry.

use cadio_viewer::{Emphasis, SceneEntity, Vec3};

use super::Feature;

/// How many facets a round fixture body is drawn with. Enough that a shade
/// gradient reads as a curve instead of as a polygon.
const SEGMENTS: usize = 48;

/// Inner radius as a share of the outer one: a body with a hole shows shading
/// from both sides, which a solid block never does.
const INNER: f32 = 0.55;

/// The spacing between adjacent fixture bodies, so two are never coincident.
const SPACING: f32 = 1.4;

/// Half the distance between the first and last body, in body widths.
fn half_span(count: usize) -> f32 {
    count.saturating_sub(1) as f32 * 0.5
}

/// One ring per feature, centred as a group on the world origin.
///
/// `slots` is how many bodies the group has to make room for, which is one more
/// than `features` while a feature is being previewed: otherwise the preview
/// would land on top of the last committed body and everything would jump when
/// it was committed.
pub fn bodies(features: &[Feature], slots: usize) -> Vec<SceneEntity> {
    let count = slots.max(features.len());
    features
        .iter()
        .enumerate()
        .map(|(index, feature)| {
            let mut entity = body(
                index,
                count,
                feature.size,
                &cadio_viewer::EntityId::new(&feature.id),
            );
            entity.visible = !feature.suppressed;
            entity
        })
        .collect()
}

fn body(index: usize, count: usize, size: f32, id: &cadio_viewer::EntityId) -> SceneEntity {
    let centre = Vec3::new(
        (index as f32 - half_span(count.max(index + 1))) * SPACING,
        0.0,
        0.0,
    );
    let outer = size * 0.5;
    let inner = outer * INNER;
    let top = size * 0.5;
    let bottom = -top;

    // A point on a circle at `radius`, at height `y`, `step` facets round.
    let at = |radius: f32, y: f32, step: usize| {
        let angle = std::f32::consts::TAU * step as f32 / SEGMENTS as f32;
        Vec3::new(
            centre.x + radius * angle.cos(),
            y,
            centre.z + radius * angle.sin(),
        )
    };

    let mut faces: Vec<Vec<Vec3>> = Vec::with_capacity(SEGMENTS * 3);
    let mut edges: Vec<cadio_viewer::SceneCurve> = Vec::with_capacity(4);
    let ring = |radius: f32, y: f32| -> Vec<Vec3> {
        (0..SEGMENTS).map(|step| at(radius, y, step)).collect()
    };

    let outer_top = ring(outer, top);
    let outer_bottom = ring(outer, bottom);
    let inner_top = ring(inner, top);
    let inner_bottom = ring(inner, bottom);

    // The outside wall is a curved surface, so it is carried as a band: one face, shaded
    // across the turn. Drawing it as 48 quads made a cylinder look like a prism and made a
    // pick land on one plate of it.
    let mut bands = Vec::new();
    let mut band_owners = Vec::new();
    let mut face_owners = Vec::new();
    let mut face_normals = Vec::new();
    for step in 0..SEGMENTS {
        let next = (step + 1) % SEGMENTS;
        // Inside wall, then the annulus at each end. Each is one face: a pointer that lands on
        // any of its pieces has landed on the face.
        // The inside wall's material lies outside it, toward the axis; the annuli face up and down.
        let inward = Vec3::new(
            centre.x - inner_top[step].x,
            0.0,
            centre.z - inner_top[step].z,
        );
        faces.push(cadio_viewer::wound_outward(
            vec![
                inner_bottom[next],
                inner_bottom[step],
                inner_top[step],
                inner_top[next],
            ],
            Vec3::new(-inward.x, 0.0, -inward.z),
        ));
        face_owners.push(1);
        face_normals.push(Vec3::new(0.0, 1.0, 0.0));
        faces.push(cadio_viewer::wound_outward(
            vec![
                outer_top[step],
                outer_top[next],
                inner_top[next],
                inner_top[step],
            ],
            Vec3::new(0.0, 1.0, 0.0),
        ));
        face_owners.push(2);
        face_normals.push(Vec3::new(0.0, -1.0, 0.0));
        faces.push(cadio_viewer::wound_outward(
            vec![
                inner_bottom[step],
                inner_bottom[next],
                outer_bottom[next],
                outer_bottom[step],
            ],
            Vec3::new(0.0, -1.0, 0.0),
        ));
        face_owners.push(3);
    }
    bands.push(cadio_viewer::SceneBand {
        low: Vec3::new(centre.x, bottom, centre.z),
        low_radius: outer,
        high: Vec3::new(centre.x, top, centre.z),
        high_radius: outer,
        normal: Vec3::new(0.0, 1.0, 0.0),
        start: 0.0,
        span: std::f32::consts::TAU,
        outward: true,
    });
    band_owners.push(0);

    // The fixture's rings are circles about y — the axis the faces are built on — and each
    // is a full turn. Drawing them about z put four circles in a plane the body does not
    // occupy: the rims floated beside it, which is what a person saw first.
    for ring in [outer_top, outer_bottom, inner_top, inner_bottom] {
        let centre = ring
            .iter()
            .fold(cadio_viewer::Vec3::ZERO, |sum, p| sum + *p)
            * (1.0 / ring.len() as f32);
        let radius = ring
            .iter()
            .map(|p| (*p - centre).length())
            .fold(0.0f32, f32::max);
        edges.push(cadio_viewer::SceneCurve::arc(
            centre,
            cadio_viewer::Vec3::new(0.0, 1.0, 0.0),
            radius,
            0.0,
            std::f32::consts::TAU,
        ));
    }

    SceneEntity {
        id: id.clone(),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces,
        face_owners,
        face_normals,
        // A fixture body is cubes; its one curved wall is a band, not a ring.
        face_axes: Vec::new(),
        edges,
        bands,
        band_owners,
        edge_owners: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feature(id: &str) -> Feature {
        Feature {
            id: id.to_owned(),
            name: format!("Fixture body {id}"),
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: 1.0,
            body: None,
            recipe: None,
            placement: crate::session::Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        }
    }

    #[test]
    fn a_suppressed_feature_is_not_visible() {
        let mut suppressed = feature("f2");
        suppressed.suppressed = true;
        let bodies = bodies(&[feature("f1"), suppressed], 2);
        assert!(!bodies[1].visible, "a suppressed body is hidden, not muted");
    }

    #[test]
    fn bodies_never_share_a_place() {
        let bodies = bodies(&[feature("f1"), feature("f2"), feature("f3")], 3);
        let centres: Vec<Vec3> = bodies
            .iter()
            .map(|body| {
                body.edges
                    .iter()
                    .flat_map(|edge| edge.sampled_between())
                    .fold(Vec3::ZERO, |sum, point| sum + point)
                    * (1.0 / (4 * 64) as f32)
            })
            .collect();
        for (index, centre) in centres.iter().enumerate() {
            for other in &centres[index + 1..] {
                let gap = (*centre - *other).length();
                assert!(gap > 1.0, "two bodies sit {gap} apart");
            }
        }
    }
}
