//! A blend whose radius varies along a straight edge: the canal surface a rolling ball sweeps, the
//! volume it takes off the corner, and the laws it refuses.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use cadio_kernel::KernelError;
use cadio_kernel::fillet_variable::{VariableBlend, removed_volume, variable_blend};
use cadio_kernel::nurbs::evaluate;
use cadio_model::{Point3, Vector3};

/// The corners the surface is held on: the law that grows, the steep one, the one that shrinks, a
/// corner in negative coordinates, and an edge that is not along an axis.
fn corners() -> Vec<Corner> {
    let [x, y] = [Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)];
    let up = |r0: f64, r1: f64| {
        Corner::new(
            Point3::new(20.0, 10.0, 0.0),
            Point3::new(20.0, 10.0, 10.0),
            [x, y],
            r0,
            r1,
        )
    };
    // An edge along `(1, 1, 1)` with two unit normals square to it and to each other.
    let edge = Vector3::new(1.0, 1.0, 1.0)
        .normalized()
        .expect("a direction");
    let start = Point3::new(-3.0, 2.5, -1.0);
    let tilted = Corner::new(
        start,
        place(Vector3::from(start) + edge * 8.0),
        [Vector3::new(1.0, -1.0, 0.0), Vector3::new(1.0, 1.0, -2.0)],
        0.75,
        2.0,
    );
    vec![
        up(1.0, 3.0),
        up(1.0, 4.0),
        up(4.0, 1.0),
        Corner::new(
            Point3::new(-20.0, -10.0, -5.0),
            Point3::new(-20.0, -10.0, 5.0),
            [x, y],
            1.5,
            0.5,
        ),
        tilted,
    ]
}

#[test]
fn the_blend_touches_both_faces_where_the_ball_rolls() {
    for corner in corners() {
        let blend = corner.blend();
        for step in 0..=8 {
            let u = step as f64 / 8.0;
            let radius = corner.radius(u);
            let centre = Vector3::from(corner.spine(u));
            for (face, face_normal) in corner.faces.iter().enumerate() {
                let (point, _, _) = evaluate(&blend.surface, u, face as f64);
                let offset = Vector3::from(point) - centre;
                assert!(
                    (offset.length() - radius).abs() <= 1e-9 * radius.max(1.0),
                    "at {u}: {} from the centre, radius {radius}",
                    offset.length()
                );
                // On the face's own plane, as far inside it as the law says.
                assert!(
                    (offset.normalized().expect("a radius") - *face_normal).length() <= 1e-9,
                    "the ball touches face {face} along its own normal: {offset:?}"
                );
                // And the patch is tangent there: its normal runs along that face's normal.
                let (_, du, dv) = evaluate(&blend.surface, u, face as f64);
                let normal = (du.cross(dv)).normalized().expect("a patch normal");
                assert!(
                    normal.dot(*face_normal).abs() >= 1.0 - 1e-9,
                    "the patch is tangent to face {face}: {normal:?}"
                );
            }
        }
        // The contact lines are the ones the patch draws, and both run the edge's own span.
        for (face, (start, end)) in blend.tangents.iter().enumerate() {
            for (point, u) in [(*start, 0.0), (*end, 1.0)] {
                let expected = corner.contact(u, face);
                assert!(
                    (Vector3::from(point) - Vector3::from(expected)).length() <= 1e-9,
                    "tangent {face} at {u} is {point:?}, and the ball says {expected:?}"
                );
            }
        }
    }
}

/// The whole patch — every interior point, not only the two contact lines — is the envelope of the
/// balls of the law.
///
/// Each point stands exactly `r(u)` from the centre the law puts at `u`, lies in the characteristic
/// plane `(X − c(u)) · c'(u) = −r(u) r'(u)`, and has its normal along the ball's own radius there.
/// That is the envelope condition held pointwise, which is what a *canal* surface is and what the
/// ruled patch this module used to build was not (it read `−r r' (cos θ + sin θ)` in between).
#[test]
fn the_surface_is_the_rolling_balls_canal() {
    for corner in corners() {
        let blend = corner.blend();
        let dc = corner.tangent();
        let dr = corner.dr();
        let steps = 12;
        for step in 0..=steps {
            let u = step as f64 / steps as f64;
            let radius = corner.radius(u);
            let centre = Vector3::from(corner.spine(u));
            for across in 0..=steps {
                let v = across as f64 / steps as f64;
                let (point, du, dv) = evaluate(&blend.surface, u, v);
                let offset = Vector3::from(point) - centre;
                // The point is on the ball the law puts there.
                assert!(
                    (offset.length() - radius).abs() <= 1e-11 * radius,
                    "at ({u}, {v}): {} from the centre, radius {radius}",
                    offset.length()
                );
                // And in the characteristic plane of that ball.
                let residual = offset.dot(dc) + radius * dr;
                assert!(
                    residual.abs() <= 1e-11 * dc.length() * radius,
                    "at ({u}, {v}) the envelope condition reads {residual}"
                );
                // The patch's own normal is the ball's radius, all across the arc. The patch's own
                // parametrization runs its normal into the corner, so alignment is read unsigned.
                if across > 0 && across < steps {
                    let surface_normal = (du.cross(dv)).normalized().expect("a patch normal");
                    let radial = offset * (1.0 / radius);
                    assert!(
                        surface_normal.dot(radial).abs() >= 1.0 - 1e-11,
                        "at ({u}, {v}) the normal {surface_normal:?} is not the radius {radial:?}"
                    );
                }
            }
        }
    }
}

/// The same corner shrunk to a millimetre and stretched to ten metres is the same canal surface:
/// the law is linear, so every residual is the drawn one times the scale it carries.
#[test]
fn the_canal_surface_holds_its_law_at_every_scale() {
    let base = corners().remove(0);
    for scale in [1e-3, 1e-2, 1.0, 1e2, 1e4] {
        let corner = base.scaled(scale);
        let blend = corner.blend();
        let dc = corner.tangent();
        let dr = corner.dr();
        for step in 0..=8 {
            let u = step as f64 / 8.0;
            let radius = corner.radius(u);
            let centre = Vector3::from(corner.spine(u));
            for across in 0..=8 {
                let v = across as f64 / 8.0;
                let (point, du, dv) = evaluate(&blend.surface, u, v);
                let offset = Vector3::from(point) - centre;
                assert!(
                    (offset.length() - radius).abs() <= 1e-11 * radius,
                    "at scale {scale}, ({u}, {v}): {} against radius {radius}",
                    offset.length()
                );
                assert!(
                    (offset.dot(dc) + radius * dr).abs() <= 1e-11 * dc.length() * radius,
                    "at scale {scale}, ({u}, {v}) the envelope condition is off"
                );
                if across > 0 && across < 8 {
                    let surface_normal = (du.cross(dv)).normalized().expect("a patch normal");
                    let radial = offset * (1.0 / radius);
                    assert!(
                        surface_normal.dot(radial).abs() >= 1.0 - 1e-11,
                        "at scale {scale}, ({u}, {v}) the normal is off"
                    );
                }
            }
        }
    }
}

/// A constant law is the equal-radius blend again: `L r² (1 − π/4)`, here and at the four top edges.
#[test]
fn a_constant_law_is_the_equal_radius_case() {
    let constant = removed_volume(10.0, 2.0, 2.0);
    let single = 2f64 * 2.0 * (1.0 - std::f64::consts::FRAC_PI_4) * 10.0;
    assert!(
        (constant - single).abs() <= 1e-12,
        "{constant} against the equal-radius {single}"
    );
    let four = cadio_kernel::fillet_four::four_top_edges_volume(20.0, 10.0, 10.0, 2.0);
    assert!(
        (four - 1951.563410).abs() < 1e-6,
        "the four-edge body still reads {four}"
    );
}

/// The removed volume, judged by the divergence theorem over the region's own boundary.
///
/// `V = (1/3) ∮ X · n dA` over the two face strips, the canal surface and the two *tilted* end caps —
/// the characteristic planes at `u = 0` and `u = 1`. Nothing here reads `removed_volume`'s closed
/// form: the patch comes from `evaluate`, the spine from the balls' centres, and the caps from the
/// apex where each characteristic plane crosses the edge.
#[test]
fn the_removed_volume_is_the_divergence_theorem_integral() {
    for corner in corners() {
        let stated = corner.blend().removed;
        let judged = divergence_volume(&corner, 8);
        assert!(
            (stated - judged).abs() <= 1e-6 * stated.abs().max(judged.abs()),
            "the blend removes {stated} and the divergence theorem says {judged}"
        );
    }
    // And the same at every scale: the volume is a cube of it.
    let base = corners().remove(0);
    for scale in [1e-3, 1e-2, 1e2, 1e4] {
        let corner = base.scaled(scale);
        let stated = corner.blend().removed;
        let judged = divergence_volume(&corner, 8);
        assert!(
            (stated - judged).abs() <= 1e-6 * stated.abs().max(judged.abs()),
            "at scale {scale} the blend removes {stated} and the divergence theorem says {judged}"
        );
    }
}

#[test]
fn a_law_whose_radius_is_not_a_positive_distance_is_refused() {
    for (r0, r1) in [
        (0.0, 1.0),
        (1.0, 0.0),
        (-1.0, 2.0),
        (f64::NAN, 1.0),
        (1.0, f64::INFINITY),
    ] {
        match variable_blend(
            Point3::new(20.0, 10.0, 0.0),
            Point3::new(20.0, 10.0, 10.0),
            [Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)],
            r0,
            r1,
        ) {
            Err(KernelError::Unsupported { reason, .. }) => {
                assert!(reason.contains("positive distance"), "{reason}");
            }
            other => panic!("expected the radius refusal for ({r0}, {r1}), got {other:?}"),
        }
    }
}

#[test]
fn an_edge_without_length_is_refused() {
    match variable_blend(
        Point3::new(20.0, 10.0, 4.0),
        Point3::new(20.0, 10.0, 4.0),
        [Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)],
        1.0,
        2.0,
    ) {
        Err(KernelError::Unsupported { reason, .. }) => {
            assert!(reason.contains("no length"), "{reason}");
        }
        other => panic!("expected the length refusal, got {other:?}"),
    }
}

#[test]
fn a_corner_that_is_not_square_is_refused() {
    let edge = [Point3::new(20.0, 10.0, 0.0), Point3::new(20.0, 10.0, 10.0)];
    let cases = [
        // Faces at 45° to each other.
        [Vector3::new(1.0, 0.0, 0.0), Vector3::new(1.0, 1.0, 0.0)],
        // A face the edge does not stand square to.
        [Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 1.0)],
        // A face without a normal.
        [Vector3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)],
    ];
    for faces in cases {
        match variable_blend(edge[0], edge[1], faces, 1.0, 2.0) {
            Err(KernelError::Unsupported { reason, .. }) => {
                assert!(
                    reason.contains("perpendicular") || reason.contains("no normal"),
                    "{reason}"
                );
            }
            other => panic!("expected a refusal of {faces:?}, got {other:?}"),
        }
    }
}

/// The canal cone's own guard: `|r'| < |c'|`, which on a square corner reads `|c'|² = L² + 2 r'²` and
/// can never be reached — the guard stays as the mathematical proof that `ρ(u) > 0`, and a steep law
/// on a short edge is built rather than refused.
#[test]
fn the_canal_cone_condition_cannot_break_on_a_square_corner() {
    for length in [1e-3f64, 1.0, 10.0, 1e3] {
        for dr in [0.0f64, 1.0, 10.0, 1e3, length, 10.0 * length] {
            let dc_len = (length * length + 2.0 * dr * dr).sqrt();
            assert!(dr.abs() < dc_len, "L = {length}, r' = {dr}");
            assert!(1.0 - (dr / dc_len) * (dr / dc_len) >= 0.5);
            let blend = variable_blend(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 0.0, length),
                [Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)],
                1.0,
                1.0 + dr,
            );
            assert!(blend.is_ok(), "L = {length}, r' = {dr}: {blend:?}");
        }
    }
}

/// The volume the removed region encloses, by `V = (1/3) ∮ X · n dA`. Every piece's outward normal is
/// known from the geometry — the faces' own normals, the ball's own radius on the canal surface, and
/// the characteristic planes' normal on the caps — so the sum depends on the patch's *shape* alone.
fn divergence_volume(corner: &Corner, panels: usize) -> f64 {
    let blend = corner.blend();
    let (u, wu) = gauss(panels, 8);
    let (v, wv) = gauss(panels, 8);
    let mut total = 0.0;

    // The canal surface: outward from the removed corner is into the ball.
    for (i, &a) in u.iter().enumerate() {
        let centre = Vector3::from(corner.spine(a));
        for (j, &b) in v.iter().enumerate() {
            let (point, du, dv) = evaluate(&blend.surface, a, b);
            let radial = (Vector3::from(point) - centre) * (1.0 / corner.radius(a));
            let area = du.cross(dv).length();
            total -= Vector3::from(point).dot(radial) * area * wu[i] * wv[j];
        }
    }

    // The two face strips: the ruled sheet from the edge's apex curve to the contact line.
    for face in 0..2 {
        let normal = corner.faces[face];
        let across_derivative = corner.tangent() + normal * corner.dr() - corner.apex_derivative();
        for (i, &a) in u.iter().enumerate() {
            let apex = Vector3::from(corner.apex(a));
            let spoke = Vector3::from(corner.contact(a, face)) - apex;
            for (k, &mu) in v.iter().enumerate() {
                let point = apex + spoke * mu;
                let along_derivative = corner.apex_derivative() + across_derivative * mu;
                let area = along_derivative.cross(spoke).length();
                total += point.dot(normal) * area * wu[i] * wv[k];
            }
        }
    }

    // The two end caps: the cross-section each characteristic plane cuts, tilted by the law.
    let characteristic = corner.normal();
    for (end, side) in [(0.0, -1.0), (1.0, 1.0)] {
        let apex = Vector3::from(corner.apex(end));
        let outward = characteristic * side;
        for (j, &b) in v.iter().enumerate() {
            let (point, _, dv) = evaluate(&blend.surface, end, b);
            let spoke = Vector3::from(point) - apex;
            for (k, &mu) in v.iter().enumerate() {
                let place = apex + spoke * mu;
                let area = (dv * mu).cross(spoke).length();
                total += place.dot(outward) * area * wv[j] * wv[k];
            }
        }
    }
    total / 3.0
}

/// Gauss–Legendre's rule on `[0, 1]`: `panels` pieces of `order` nodes each, built from the roots of
/// the Legendre polynomial by Newton's method.
fn gauss(panels: usize, order: usize) -> (Vec<f64>, Vec<f64>) {
    let mut nodes = Vec::with_capacity(order);
    let mut weights = Vec::with_capacity(order);
    for root in 0..order {
        let mut x = (std::f64::consts::PI * (root as f64 + 0.75) / (order as f64 + 0.5)).cos();
        for _ in 0..100 {
            let (value, slope) = legendre(order, x);
            let step = value / slope;
            x -= step;
            if step.abs() <= 1e-16 {
                break;
            }
        }
        let (_, slope) = legendre(order, x);
        nodes.push(x);
        weights.push(2.0 / ((1.0 - x * x) * slope * slope));
    }
    let mut at = Vec::with_capacity(panels * order);
    let mut weight = Vec::with_capacity(panels * order);
    for panel in 0..panels {
        let (low, high) = (
            panel as f64 / panels as f64,
            (panel + 1) as f64 / panels as f64,
        );
        let half = (high - low) * 0.5;
        let middle = (high + low) * 0.5;
        for (node, share) in nodes.iter().zip(&weights) {
            at.push(middle + half * node);
            weight.push(half * share);
        }
    }
    (at, weight)
}

/// The Legendre polynomial of `order` at `x` and its derivative.
fn legendre(order: usize, x: f64) -> (f64, f64) {
    let (mut before, mut value) = (1.0, x);
    for k in 2..=order {
        let next = ((2.0 * k as f64 - 1.0) * x * value - (k as f64 - 1.0) * before) / k as f64;
        before = value;
        value = next;
    }
    let slope = order as f64 * (x * value - before) / (x * x - 1.0);
    (value, slope)
}

/// The corner under test: its edge, its two outward face normals and its radius law. Everything a
/// judge needs beyond `variable_blend` is derived here from the definitions.
struct Corner {
    from: Point3,
    to: Point3,
    faces: [Vector3; 2],
    r0: f64,
    r1: f64,
}

impl Corner {
    fn new(from: Point3, to: Point3, faces: [Vector3; 2], r0: f64, r1: f64) -> Self {
        let unit = |face: Vector3| face.normalized().expect("a face has a normal");
        Self {
            from,
            to,
            faces: [unit(faces[0]), unit(faces[1])],
            r0,
            r1,
        }
    }

    fn scaled(&self, scale: f64) -> Self {
        let at = |point: Point3| place(Vector3::from(point) * scale);
        Self::new(
            at(self.from),
            at(self.to),
            self.faces,
            self.r0 * scale,
            self.r1 * scale,
        )
    }

    fn blend(&self) -> VariableBlend {
        variable_blend(self.from, self.to, self.faces, self.r0, self.r1)
            .expect("a canal surface on a square corner")
    }

    fn along(&self) -> Vector3 {
        Vector3::from(self.to) - Vector3::from(self.from)
    }

    fn length(&self) -> f64 {
        self.along().length()
    }

    fn dr(&self) -> f64 {
        self.r1 - self.r0
    }

    fn radius(&self, u: f64) -> f64 {
        self.r0 + self.dr() * u
    }

    /// The spine: the ball's centre, a radius inside each face.
    fn spine(&self, u: f64) -> Point3 {
        place(
            Vector3::from(self.from) + self.along() * u
                - (self.faces[0] + self.faces[1]) * self.radius(u),
        )
    }

    /// `c'(u)`: the spine's own derivative, the edge tilted by the law.
    fn tangent(&self) -> Vector3 {
        self.along() - (self.faces[0] + self.faces[1]) * self.dr()
    }

    /// The characteristic planes' normal, `c'(u) / |c'(u)|`.
    fn normal(&self) -> Vector3 {
        self.tangent()
            .normalized()
            .expect("the spine has a direction")
    }

    /// Where the characteristic plane at `u` crosses the edge: the apex of the removed cross-section.
    /// `(X − c(u)) · c'(u) = −r r'` on the edge line gives the parameter `t = u + r(u) r' / L²`.
    fn apex(&self, u: f64) -> Point3 {
        let length = self.length();
        let t = u + self.radius(u) * self.dr() / (length * length);
        place(Vector3::from(self.from) + self.along() * t)
    }

    fn apex_derivative(&self) -> Vector3 {
        let length = self.length();
        self.along() * (1.0 + self.dr() * self.dr() / (length * length))
    }

    fn contact(&self, u: f64, face: usize) -> Point3 {
        place(Vector3::from(self.spine(u)) + self.faces[face] * self.radius(u))
    }
}

fn place(point: Vector3) -> Point3 {
    Point3::new(point.x, point.y, point.z)
}

// ============================================================================
// M4.1 Solid B-Rep Variable-Radius Rolling-Ball Edge Fillet Tests
// ============================================================================

fn polygon_prism(points: &[(f64, f64)], height: f64) -> cadio_model::Body {
    let pts: Vec<cadio_model::Point2> = points
        .iter()
        .map(|&(x, y)| cadio_model::Point2::new(x, y))
        .collect();
    let profile = cadio_model::Profile::polyline(&pts).expect("polyline profile");
    cadio_kernel::extrude(
        &profile,
        cadio_kernel::Limit::offset(height * 0.5),
        cadio_kernel::Limit::offset(height * 0.5),
        cadio_model::Tolerance::default(),
    )
    .expect("extrude prism")
}

fn find_vertical_edge(body: &cadio_model::Body, x: f64, y: f64) -> cadio_model::EntityId {
    for edge in &body.edges {
        let va = body.vertex(edge.vertices[0]).unwrap().point;
        let vb = body.vertex(edge.vertices[1]).unwrap().point;
        if (va.x - x).abs() < 1e-6
            && (va.y - y).abs() < 1e-6
            && (vb.x - x).abs() < 1e-6
            && (vb.y - y).abs() < 1e-6
            && (va.z - vb.z).abs() > 1e-3
        {
            return edge.id;
        }
    }
    panic!("vertical edge at ({x}, {y}) not found");
}

fn verify_solid_fillet_invariants(
    body: &cadio_model::Body,
    r0: f64,
    r1: f64,
    p0: Point3,
    p1: Point3,
    side_normals: [Vector3; 2],
    convex: bool,
) {
    assert_eq!(cadio_kernel::validate::validate(body), Ok(()));
    assert!(body.sweep.is_none());

    let tol = cadio_model::Tolerance::default();
    let mesh = cadio_kernel::tessellate(body, tol).expect("tessellate filleted solid");
    assert!(
        cadio_kernel::is_closed(&mesh),
        "filleted solid mesh must be watertight"
    );

    // Find the NURBS canal face.
    let canal_face = body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|f| {
            matches!(
                body.surface(f.surface),
                Some(cadio_model::SurfaceDef::Nurbs(_))
            )
        })
        .expect("filleted body must have a NURBS canal face");

    let cadio_model::SurfaceDef::Nurbs(nurbs_surf) = body.surface(canal_face.surface).unwrap()
    else {
        unreachable!();
    };

    // Verify interior rolling-ball envelope residual and G1 tangency across the canal face.
    let along = p1 - p0;
    let edge_dir = along.normalized().unwrap();
    let one = side_normals[0].normalized().unwrap();
    let two = side_normals[1].normalized().unwrap();
    let sign = if convex { -1.0 } else { 1.0 };

    // Solve offset_unit: offset_unit . one = sign, offset_unit . two = sign, offset_unit . edge_dir = 0.
    let u_vec = edge_dir.cross(one).normalized().unwrap();
    let v_vec = edge_dir.cross(u_vec);
    let det = one.dot(u_vec) * two.dot(v_vec) - one.dot(v_vec) * two.dot(u_vec);
    let alpha = (sign * two.dot(v_vec) - one.dot(v_vec) * sign) / det;
    let beta = (one.dot(u_vec) * sign - sign * two.dot(u_vec)) / det;
    let offset_unit = u_vec * alpha + v_vec * beta;

    let dr = r1 - r0;
    let dc = along + offset_unit * dr;
    let ([u_min, u_max], _) = nurbs_surf.domain();
    assert!(
        u_min < 0.0 && u_max > 1.0,
        "canal surface must be extended past [0, 1]"
    );

    for i in 0..=8 {
        let u = i as f64 / 8.0;
        let r_u = r0 + dr * u;
        let c_u = Vector3::from(p0) + along * u + offset_unit * r_u;
        for j in 0..=8 {
            let v = j as f64 / 8.0;
            let (pt, du, dv) = evaluate(nurbs_surf, u, v);
            let offset = Vector3::from(pt) - c_u;
            assert!(
                (offset.length() - r_u).abs() <= 1e-11 * r_u.max(1.0),
                "envelope sphere distance residual at ({u}, {v}): {} vs {r_u}",
                offset.length()
            );
            let env_res = offset.dot(dc) + r_u * dr;
            assert!(
                env_res.abs() <= 1e-11 * dc.length() * r_u.max(1.0),
                "envelope plane residual at ({u}, {v}): {env_res}"
            );
            let surf_n = du.cross(dv).normalized().unwrap();
            let radial = offset * (1.0 / r_u);
            assert!(
                surf_n.dot(radial).abs() >= 1.0 - 1e-11,
                "canal normal vs radial at ({u}, {v}): dot = {}",
                surf_n.dot(radial)
            );
            if j == 0 || j == 8 {
                let matches_either =
                    surf_n.dot(one).abs() >= 1.0 - 1e-11 || surf_n.dot(two).abs() >= 1.0 - 1e-11;
                assert!(
                    matches_either,
                    "G1 tangency at v={} failed: surf_n={surf_n:?}, one={one:?}, two={two:?}",
                    j as f64 / 8.0
                );
            }
        }
    }
}

#[test]
fn solid_box_variable_and_constant_fillet_validates_and_matches_volume() {
    let box_body = polygon_prism(&[(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)], 10.0);
    let edge = find_vertical_edge(&box_body, 20.0, 10.0);
    let tol = cadio_model::Tolerance::default();

    // Constant radius case: r0 == r1 == 2.0
    let res_const =
        cadio_kernel::fillet_variable::fillet_edge_variable(&box_body, edge, 2.0, 2.0, tol)
            .expect("constant radius variable fillet on box");
    verify_solid_fillet_invariants(
        &res_const.body,
        2.0,
        2.0,
        Point3::new(20.0, 10.0, -5.0),
        Point3::new(20.0, 10.0, 5.0),
        [Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)],
        true,
    );
    let mesh_const = cadio_kernel::tessellate(&res_const.body, tol).unwrap();
    let vol_const = cadio_kernel::mesh_volume(&mesh_const);
    let expected_const = 20.0 * 10.0 * 10.0 - removed_volume(10.0, 2.0, 2.0);
    assert!(
        vol_const < 2000.0 && (vol_const - expected_const).abs() < 5.0,
        "constant fillet mesh volume {vol_const} vs {expected_const}"
    );
    // Verify exact B-Rep volume by Gauss-Legendre quadrature over the canal face + planar faces.
    let exact_const = solid_brep_volume(&res_const.body);
    assert!(
        (exact_const - expected_const).abs() < 1e-5,
        "exact B-Rep constant fillet volume {exact_const} vs {expected_const}"
    );

    // Variable radius case: r0 = 1.0, r1 = 3.0
    let res_var =
        cadio_kernel::fillet_variable::fillet_edge_variable(&box_body, edge, 1.0, 3.0, tol)
            .expect("variable radius fillet on box");
    verify_solid_fillet_invariants(
        &res_var.body,
        1.0,
        3.0,
        Point3::new(20.0, 10.0, -5.0),
        Point3::new(20.0, 10.0, 5.0),
        [Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)],
        true,
    );
    let fine_tol =
        cadio_model::Tolerance::stated(1e-4, 1e-3, cadio_model::Tolerance::default().resolution())
            .expect("valid fine_tol");
    let mesh_var = cadio_kernel::tessellate(&res_var.body, fine_tol).unwrap();
    let vol_var = cadio_kernel::mesh_volume(&mesh_var);
    let expected_var = 20.0 * 10.0 * 10.0 - removed_volume(10.0, 1.0, 3.0);
    assert!(
        vol_var < 2000.0 && (vol_var - expected_var).abs() < 5.0,
        "variable fillet mesh volume {vol_var} vs ~{expected_var}"
    );
    let exact_var = solid_brep_volume(&res_var.body);
    assert!(
        exact_var < 2000.0 && exact_var > 1980.0,
        "exact B-Rep variable fillet volume {exact_var} out of expected range"
    );
    assert!(!res_var.journal.is_empty());
}

/// Exact divergence-theorem volume of a filleted B-Rep solid whose faces are Planes and one
/// degree-(1, 2) NurbsSurface canal patch.
fn solid_brep_volume(body: &cadio_model::Body) -> f64 {
    let (nodes, weights) = gauss(8, 8);
    let mut total = 0.0;
    for face in body.shells.iter().flat_map(|s| s.faces.iter()) {
        match body.surface(face.surface).unwrap() {
            cadio_model::SurfaceDef::Plane { origin, normal } => {
                let n = match face.sense {
                    cadio_model::Sense::Forward => *normal,
                    cadio_model::Sense::Reversed => *normal * -1.0,
                }
                .normalized()
                .unwrap();
                let (u_ax, v_ax) = cadio_model::CurveDef::basis(n);
                let mut area_2d = 0.0;
                let eps = 1e-7;
                for c in &face.outer_loop().unwrap().coedges {
                    for (idx, &t) in nodes.iter().enumerate() {
                        let p = c.pcurve_at(t).unwrap();
                        let t0 = (t - eps).max(0.0);
                        let t1 = (t + eps).min(1.0);
                        let p0 = c.pcurve_at(t0).unwrap();
                        let p1 = c.pcurve_at(t1).unwrap();
                        let dx = (p1.x - p0.x) / (t1 - t0);
                        let dy = (p1.y - p0.y) / (t1 - t0);
                        area_2d += (p.x * dy - p.y * dx) * weights[idx];
                    }
                }
                let signed_area = 0.5 * area_2d.abs();
                let _ = (u_ax, v_ax);
                total += Vector3::from(*origin).dot(n) * signed_area;
            }
            cadio_model::SurfaceDef::Nurbs(surf) => {
                // Parameterize the trimmed canal face by (s in [0, 1], v in [0, 1]) where
                // u(s, v) = (1 - s) * u_0(v) + s * u_1(v).
                let coedges = &face.outer_loop().unwrap().coedges;
                let mut pcurves = Vec::new();
                for c in coedges {
                    if let Some(cadio_model::PCurve::Nurbs2(nc)) = &c.pcurve {
                        pcurves.push((nc, c.sense));
                    }
                }
                // Sort the two end-cap pcurves by u at v=0.5 so p0 is at u_0 and p1 is at u_1.
                let eval_u = |nc: &cadio_model::NurbsCurve2, t: f64| nc.point_at(t).x;
                if eval_u(pcurves[1].0, 0.5) < eval_u(pcurves[0].0, 0.5) {
                    pcurves.swap(0, 1);
                }
                let (p0, _) = pcurves[0];
                let (p1, _) = pcurves[1];
                let sign = match face.sense {
                    cadio_model::Sense::Forward => 1.0,
                    cadio_model::Sense::Reversed => -1.0,
                };
                for (i, &s) in nodes.iter().enumerate() {
                    for (j, &v) in nodes.iter().enumerate() {
                        let u0 = p0.point_at(v).x;
                        let u1 = p1.point_at(v).x;
                        let u = (1.0 - s) * u0 + s * u1;
                        let du_ds = u1 - u0;
                        let (pt, du, dv) = evaluate(surf, u, v);
                        // Partial wrt (s, v): dP/ds = du * du_ds, dP/dv = dv + du * du_dv.
                        let eps = 1e-6;
                        let u0p = p0.point_at((v + eps).min(1.0)).x;
                        let u0m = p0.point_at((v - eps).max(0.0)).x;
                        let u1p = p1.point_at((v + eps).min(1.0)).x;
                        let u1m = p1.point_at((v - eps).max(0.0)).x;
                        let dv_span = (v + eps).min(1.0) - (v - eps).max(0.0);
                        let du_dv = ((1.0 - s) * (u0p - u0m) + s * (u1p - u1m)) / dv_span;
                        let dp_ds = du * du_ds;
                        let dp_dv = dv + du * du_dv;
                        let n_da = dp_ds.cross(dp_dv) * sign;
                        total += Vector3::from(pt).dot(n_da) * weights[i] * weights[j];
                    }
                }
            }
            _ => unreachable!(),
        }
    }
    total / 3.0
}

#[test]
fn solid_non_orthogonal_wedge_variable_fillet() {
    // A 60-degree wedge / trapezoid: bottom edge (0,0)-(20,0), right slanted edge (20,0)-(10, 17.320508).
    let h = 10.0 * 3.0_f64.sqrt();
    let wedge = polygon_prism(&[(0.0, 0.0), (20.0, 0.0), (10.0, h), (0.0, h)], 12.0);
    let edge = find_vertical_edge(&wedge, 20.0, 0.0);
    let tol = cadio_model::Tolerance::default();

    let res = cadio_kernel::fillet_variable::fillet_edge_variable(&wedge, edge, 1.0, 2.5, tol)
        .expect("variable fillet on 60-degree wedge corner");

    // Outward normals: bottom face y=0 has (0, -1, 0); slanted face (20,0)->(10,h) has (sqrt(3)/2, 0.5, 0).
    let n0 = Vector3::new(0.0, -1.0, 0.0);
    let n1 = Vector3::new(3.0_f64.sqrt() * 0.5, 0.5, 0.0);
    verify_solid_fillet_invariants(
        &res.body,
        1.0,
        2.5,
        Point3::new(20.0, 0.0, -6.0),
        Point3::new(20.0, 0.0, 6.0),
        [n0, n1],
        true,
    );

    // Also test obtuse 120-degree corner at (10, h).
    let obtuse_edge = find_vertical_edge(&wedge, 10.0, h);
    let res_obt =
        cadio_kernel::fillet_variable::fillet_edge_variable(&wedge, obtuse_edge, 1.2, 2.4, tol)
            .expect("variable fillet on 120-degree wedge corner");
    verify_solid_fillet_invariants(
        &res_obt.body,
        1.2,
        2.4,
        Point3::new(10.0, h, -6.0),
        Point3::new(10.0, h, 6.0),
        [n1, Vector3::new(0.0, 1.0, 0.0)],
        true,
    );
}

#[test]
fn solid_concave_l_block_variable_fillet() {
    // L-block with inner concave corner at (10, 10).
    let l_block = polygon_prism(
        &[
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 10.0),
            (10.0, 10.0),
            (10.0, 20.0),
            (0.0, 20.0),
        ],
        10.0,
    );
    let inner_edge = find_vertical_edge(&l_block, 10.0, 10.0);
    let tol = cadio_model::Tolerance::default();

    let res =
        cadio_kernel::fillet_variable::fillet_edge_variable(&l_block, inner_edge, 1.0, 2.5, tol)
            .expect("variable fillet on concave L-block inner edge");

    verify_solid_fillet_invariants(
        &res.body,
        1.0,
        2.5,
        Point3::new(10.0, 10.0, -5.0),
        Point3::new(10.0, 10.0, 5.0),
        [Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)],
        false,
    );

    // Concave fillet ADDS material to the L-block (base volume = 300 * 10 = 3000).
    let mesh = cadio_kernel::tessellate(&res.body, tol).unwrap();
    let vol = cadio_kernel::mesh_volume(&mesh);
    assert!(
        vol > 3000.0 && vol < 3100.0,
        "concave fillet must add material: vol = {vol}"
    );
}

#[test]
fn solid_variable_fillet_is_k0_deterministic() {
    let box_body = polygon_prism(&[(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)], 10.0);
    let edge = find_vertical_edge(&box_body, 20.0, 10.0);
    let tol = cadio_model::Tolerance::default();

    let a = cadio_kernel::fillet_variable::fillet_edge_variable(&box_body, edge, 1.0, 3.0, tol)
        .expect("first build");
    let b = cadio_kernel::fillet_variable::fillet_edge_variable(&box_body, edge, 1.0, 3.0, tol)
        .expect("second build");
    assert_eq!(a.body, b.body);
    assert_eq!(a.journal, b.journal);
}

#[test]
fn solid_variable_fillet_refuses_invalid_inputs() {
    let box_body = polygon_prism(&[(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)], 10.0);
    let edge = find_vertical_edge(&box_body, 20.0, 10.0);
    let tol = cadio_model::Tolerance::default();

    // Non-positive radii
    assert!(matches!(
        cadio_kernel::fillet_variable::fillet_edge_variable(&box_body, edge, 0.0, 2.0, tol),
        Err(KernelError::Unsupported { .. })
    ));
    assert!(matches!(
        cadio_kernel::fillet_variable::fillet_edge_variable(&box_body, edge, 1.0, -0.5, tol),
        Err(KernelError::Unsupported { .. })
    ));

    // Radius exceeding adjacent face width (width is 10.0)
    assert!(matches!(
        cadio_kernel::fillet_variable::fillet_edge_variable(&box_body, edge, 1.0, 12.0, tol),
        Err(KernelError::Unsupported { .. })
    ));

    // Non-existent edge
    assert!(matches!(
        cadio_kernel::fillet_variable::fillet_edge_variable(
            &box_body,
            cadio_model::EntityId::new(999_999),
            1.0,
            2.0,
            tol,
        ),
        Err(KernelError::Degenerate { .. })
    ));

    // Non-planar adjacent face (cylinder)
    let cyl = cadio_kernel::extrude(
        &cadio_model::Profile::circle(5.0),
        cadio_kernel::Limit::offset(5.0),
        cadio_kernel::Limit::offset(5.0),
        tol,
    )
    .unwrap();
    let cyl_edge = cyl.edges[0].id;
    assert!(matches!(
        cadio_kernel::fillet_variable::fillet_edge_variable(&cyl, cyl_edge, 1.0, 2.0, tol),
        Err(KernelError::Unsupported { .. })
    ));
}

#[test]
fn solid_large_scale_variable_fillet_passes_sync3d2d() {
    let big_box = polygon_prism(
        &[(0.0, 0.0), (500.0, 0.0), (500.0, 200.0), (0.0, 200.0)],
        500.0,
    );
    let edge = find_vertical_edge(&big_box, 500.0, 200.0);
    let tol = cadio_model::Tolerance::default()
        .with_linear(1e-6)
        .expect("valid tol");
    let res = cadio_kernel::fillet_variable::fillet_edge_variable(&big_box, edge, 10.0, 30.0, tol)
        .expect("large-scale variable fillet must pass Sync3d2d");
    verify_solid_fillet_invariants(
        &res.body,
        10.0,
        30.0,
        Point3::new(500.0, 200.0, -250.0),
        Point3::new(500.0, 200.0, 250.0),
        [Vector3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 0.0)],
        true,
    );
}

#[test]
fn solid_slanted_end_cap_variable_fillet() {
    let box_body = polygon_prism(&[(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)], 10.0);
    let tol = cadio_model::Tolerance::default();
    // Find the top face (z = 5.0) and tilt it via replace_face so the end-cap is oblique.
    let top_face = box_body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|f| {
            matches!(
                box_body.surface(f.surface),
                Some(cadio_model::SurfaceDef::Plane { origin, normal })
                    if (origin.z - 5.0).abs() < 1e-6 && normal.z.abs() > 0.9
            )
        })
        .expect("top face")
        .id;
    let tilted_normal = Vector3::new(0.2, 0.1, 1.0).normalized().unwrap();
    let tilted = cadio_kernel::direct::replace_face(
        &box_body,
        top_face,
        cadio_model::SurfaceDef::plane(Point3::new(10.0, 5.0, 5.0), tilted_normal),
        cadio_model::Sense::Forward,
    )
    .expect("tilt top face");
    let edge = find_vertical_edge(&tilted, 20.0, 10.0);
    let res = cadio_kernel::fillet_variable::fillet_edge_variable(&tilted, edge, 1.0, 2.5, tol)
        .expect("variable fillet with slanted end-cap plane");
    assert_eq!(cadio_kernel::validate::validate(&res.body), Ok(()));
    let mesh = cadio_kernel::tessellate(&res.body, tol).unwrap();
    assert!(cadio_kernel::is_closed(&mesh));
}

#[test]
fn solid_variable_fillet_closes_when_rotated_or_without_pcurves() {
    let box_body = polygon_prism(&[(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)], 10.05);
    let edge = find_vertical_edge(&box_body, 20.0, 20.0);
    let tol = cadio_model::Tolerance::default();
    let res = cadio_kernel::fillet_variable::fillet_edge_variable(&box_body, edge, 1.0, 2.5, tol)
        .expect("variable fillet builds");

    // Rotating preserves NURBS pcurves and still produces a closed mesh.
    let rotated = res.body.rotated_about(cadio_model::Axis::Z, 30.0);
    assert_eq!(cadio_kernel::validate::validate(&rotated), Ok(()));
    let rot_mesh = cadio_kernel::tessellate(&rotated, tol).expect("tessellate rotated");
    assert!(cadio_kernel::is_closed(&rot_mesh));

    // Even when pcurves are stripped, loop_coverage uses body tolerance and keeps the patch trimmed.
    let mut no_pcurves = res.body;
    for shell in &mut no_pcurves.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    coedge.pcurve = None;
                }
            }
        }
    }
    let stripped_mesh = cadio_kernel::tessellate(&no_pcurves, tol).expect("tessellate stripped");
    assert!(cadio_kernel::is_closed(&stripped_mesh));
}
