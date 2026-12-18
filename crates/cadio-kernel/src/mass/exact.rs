//! Closed forms for the bodies whose second moments are their own geometry.
//!
//! A ball, a ring, a lens, a cap, a body of revolution and a prism are the shapes this kernel builds whose
//! inertia is a formula, and the formula is the only answer that does not move when the display tolerance does.
//! A body that is none of them is left to the mesh path, which says what its error is.

use super::*;
use cadio_model::EntityId;

/// The body's moments when its own geometry states them, otherwise `None`.
///
/// The order matters: a whole ring also answers to "a body of revolution", and a lens also answers to
/// nothing but a lens, so each recogniser is asked before the more general one that could also describe it.
pub fn moments(body: &Body) -> Option<crate::mass::Moments> {
    ball(body)
        .or_else(|| torus(body))
        .or_else(|| lens(body))
        .or_else(|| spherical_cap(body))
        .or_else(|| revolved(body))
        .or_else(|| prism(body))
}

/// Every edge used exactly twice, once each way: the body is a closed shell, which is the least a moment can
/// be measured on. An open patch has no enclosed volume, and answering one with a full ball's numbers is how
/// this module lied before.
fn closed(body: &Body) -> bool {
    use std::collections::BTreeMap;
    let mut uses: BTreeMap<u64, (usize, usize)> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let entry = uses.entry(coedge.edge.value()).or_default();
                    match coedge.sense {
                        Sense::Forward => entry.0 += 1,
                        Sense::Reversed => entry.1 += 1,
                    }
                }
            }
        }
    }
    !uses.is_empty()
        && uses
            .values()
            // Twice per edge is the closure a moment needs: an open patch has edges used once.
            .all(|(forward, reversed)| forward + reversed == 2)
}

/// Every face on one sphere (Forward): the body is that ball; or two concentric shells
/// (outer Forward, inner Reversed) about one centre: a hollow sphere.
fn ball(body: &Body) -> Option<crate::mass::Moments> {
    if !closed(body) {
        return None;
    }
    let mut forward: Option<(Point3, f64)> = None;
    let mut reversed: Option<(Point3, f64)> = None;
    for shell in &body.shells {
        for face in &shell.faces {
            match body.surface(face.surface)? {
                SurfaceDef::Sphere { centre, radius } => {
                    let slot = match face.sense {
                        Sense::Forward => &mut forward,
                        Sense::Reversed => &mut reversed,
                    };
                    if let Some((known, known_radius)) = *slot {
                        if known.distance(*centre) > 1e-12 || (known_radius - radius).abs() > 1e-12
                        {
                            return None;
                        }
                    } else {
                        *slot = Some((*centre, *radius));
                    }
                }
                _ => return None,
            }
        }
    }
    let (centre, outer_r) = forward?;
    let (mass, diagonal) = match reversed {
        None => {
            let mass = 4.0 / 3.0 * std::f64::consts::PI * outer_r.powi(3);
            (mass, 2.0 / 5.0 * mass * outer_r * outer_r)
        }
        Some((inner_c, inner_r)) => {
            if inner_c.distance(centre) > 1e-12 || inner_r >= outer_r || inner_r <= 0.0 {
                return None;
            }
            let factor = 4.0 / 3.0 * std::f64::consts::PI;
            let mass = factor * (outer_r.powi(3) - inner_r.powi(3));
            let diagonal = 2.0 / 5.0 * factor * (outer_r.powi(5) - inner_r.powi(5));
            (mass, diagonal)
        }
    };
    if mass <= 0.0 {
        return None;
    }
    Some(crate::mass::Moments {
        centroid: centre,
        inertia: [
            [diagonal, 0.0, 0.0],
            [0.0, diagonal, 0.0],
            [0.0, 0.0, diagonal],
        ],
    })
}

/// A swept body whose section is one circle or one ellipse: the section's own second moment, times the sweep.
/// The whole-turn circle or ellipse a cap's outer loop is, as `(centre, a, b, e1, e2)`.
///
/// A ring drawn as arcs is still a ring: the arcs must be the same circle or ellipse and their spans must add up
/// to one turn.
fn section_of(
    body: &Body,
    face: &Face,
    normal: Vector3,
) -> Option<(Point3, f64, f64, Vector3, Vector3)> {
    let outer = face.outer_loop()?;
    if face.loops.len() != 1 {
        return None;
    }
    let mut found: Option<(Point3, f64, f64, Vector3, Vector3)> = None;
    let mut turned = 0.0;
    for coedge in &outer.coedges {
        let edge = body.edge(coedge.edge)?;
        let (centre, a, b, e1, e2, span) = match body.curve(edge.curve)? {
            CurveDef::Circle {
                centre,
                radius,
                span,
                ..
            } => {
                let (u, v) = CurveDef::basis(normal);
                (*centre, *radius, *radius, u, v, *span)
            }
            CurveDef::Ellipse {
                centre,
                x_axis,
                major,
                minor,
                span,
                ..
            } => {
                let along = x_axis.normalized()?;
                (*centre, *major, *minor, along, normal.cross(along), *span)
            }
            CurveDef::Line { .. } | CurveDef::CylinderSeam { .. } | CurveDef::Nurbs(_) => {
                return None;
            }
        };
        match found {
            Some((known, known_a, known_b, _, _)) => {
                let offset = Vector3::from(centre) - Vector3::from(known);
                let across = offset - normal * offset.dot(normal);
                if across.length() > a * 1e-9
                    || (known_a - a).abs() > a * 1e-9
                    || (known_b - b).abs() > b * 1e-9
                {
                    return None;
                }
            }
            None => found = Some((centre, a, b, e1, e2)),
        }
        turned += span.abs();
    }
    if (turned - std::f64::consts::TAU).abs() > 1e-9 {
        return None;
    }
    found
}

/// A prism: **one** shell, exactly two parallel planar caps that are the same whole-turn section, and walls
/// that are that section swept.
///
/// The earlier version scanned every planar face for a whole-turn circle, which is how a plate with a bore was
/// measured as its bore, and it did not require a single shell, so two disjoint coaxial cylinders would have
/// been answered as one. A body is a prism only when all of that is true; anything else declines and takes the
/// mesh path with its error stated.
fn prism(body: &Body) -> Option<crate::mass::Moments> {
    if !closed(body) || body.shells.len() != 1 {
        return None;
    }
    let shell = &body.shells[0];
    let mut caps = Vec::new();
    let mut walls = Vec::new();
    for face in &shell.faces {
        if face.loops.is_empty() || face.loops.len() > 2 {
            return None;
        }
        if face.states_holes() || face.loops.iter().any(|loop_| loop_.internal) {
            return None;
        }
        match body.surface(face.surface)? {
            SurfaceDef::Plane { normal, .. } => caps.push((face, *normal)),
            SurfaceDef::Cylinder { .. } | SurfaceDef::Extrusion { .. } => walls.push(face),
            _ => return None,
        }
    }
    if caps.len() != 2 || walls.is_empty() {
        return None;
    }
    let normal = caps[0].1.normalized()?;
    let other = caps[1].1.normalized()?;
    if normal.cross(other).length() > 1e-9 {
        return None;
    }
    let (centre, a, b, e1, e2) = section_of(body, caps[0].0, normal)?;
    let (other_centre, other_a, other_b, _, _) = section_of(body, caps[1].0, normal)?;
    if (a - other_a).abs() > a * 1e-9 || (b - other_b).abs() > b * 1e-9 {
        return None;
    }
    let across = Vector3::from(other_centre) - Vector3::from(centre);
    if (across - normal * across.dot(normal)).length() > a * 1e-9 {
        return None;
    }
    // Every wall is the section swept: its rims are the section's own curves, and nothing else bounds it.
    for face in walls {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                let edge = body.edge(coedge.edge)?;
                let matches_section = match body.curve(edge.curve)? {
                    CurveDef::Circle {
                        centre: at, radius, ..
                    } => {
                        let offset = Vector3::from(*at) - Vector3::from(centre);
                        (offset - normal * offset.dot(normal)).length() <= a * 1e-9
                            && (radius - a).abs() <= a * 1e-9
                    }
                    CurveDef::Ellipse {
                        centre: at,
                        major,
                        minor,
                        ..
                    } => {
                        let offset = Vector3::from(*at) - Vector3::from(centre);
                        (offset - normal * offset.dot(normal)).length() <= a * 1e-9
                            && (major - a).abs() <= a * 1e-9
                            && (minor - b).abs() <= b * 1e-9
                    }
                    // A band carries a **seam** where its rim closes, and that seam is a straight line along
                    // the sweep: it bounds the wall without being part of the section.
                    CurveDef::Line { direction, .. } => direction.cross(normal).length() <= 1e-9,
                    CurveDef::CylinderSeam { .. } | CurveDef::Nurbs(_) => false,
                };
                if !matches_section {
                    return None;
                }
            }
        }
    }
    // The height is the body's own extent along the normal: the caps are its two ends.
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    for vertex in &body.vertices {
        let along = Vector3::from(vertex.point).dot(normal);
        low = low.min(along);
        high = high.max(along);
    }
    if low > high {
        return None;
    }
    let height = high - low;
    if height <= 0.0 {
        return None;
    }
    let mass = std::f64::consts::PI * a * b * height;
    let axial = mass * (a * a + b * b) / 4.0;
    let across_one = mass * (3.0 * b * b + height * height) / 12.0;
    let across_other = mass * (3.0 * a * a + height * height) / 12.0;
    let middle = (low + high) / 2.0 - Vector3::from(centre).dot(normal);
    let centroid = Point3::new(
        centre.x + normal.x * middle,
        centre.y + normal.y * middle,
        centre.z + normal.z * middle,
    );
    // `inertia[i][i]` is the moment *about* axis `i`, so the first diagonal entry belongs to `e1`.
    let axes = [e1, e2, normal];
    let diagonal = [across_one, across_other, axial];
    let mut inertia = [[0.0f64; 3]; 3];
    let components = [
        [axes[0].x, axes[1].x, axes[2].x],
        [axes[0].y, axes[1].y, axes[2].y],
        [axes[0].z, axes[1].z, axes[2].z],
    ];
    for row in 0..3 {
        for column in 0..3 {
            inertia[row][column] = (0..3)
                .map(|k| components[row][k] * diagonal[k] * components[column][k])
                .sum();
        }
    }
    Some(crate::mass::Moments { centroid, inertia })
}

/// The inertia tensor of anything with one symmetry axis: `across` about every direction perpendicular to
/// `axis` and `axial` about it, written in world components.
fn symmetric_tensor(axis: Vector3, across: f64, axial: f64) -> [[f64; 3]; 3] {
    let direction = [axis.x, axis.y, axis.z];
    let mut inertia = [[0.0f64; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            let flat = if row == column { across } else { 0.0 };
            inertia[row][column] = flat + (axial - across) * direction[row] * direction[column];
        }
    }
    inertia
}

/// A whole ring: `2 π² R r²` of material, `M (R² + 3 r²/4)` about its own axis and `M (R²/2 + 5 r²/8)`
/// about any diameter of it.
///
/// Both come from integrating `ρ` and `ρ² + z²` over the tube: `dV = ρ (R + ρ cos v) dρ dv dφ` leaves only
/// the even powers of `cos v` behind, so the answer is the closed form rather than a quadrature.
fn torus(body: &Body) -> Option<crate::mass::Moments> {
    if !closed(body) || body.shells.len() != 1 || body.shells[0].faces.len() != 1 {
        return None;
    }
    let face = &body.shells[0].faces[0];
    let surface = body.surface(face.surface)?;
    let SurfaceDef::Torus {
        centre,
        axis,
        major_radius,
        minor_radius,
    } = surface
    else {
        return None;
    };
    if !super::whole_torus(crate::tessellate::stated_domain(surface, face)) {
        return None;
    }
    // A spindle torus passes through itself and bounds no region, which `volume` refuses by name.
    if !major_radius.is_finite()
        || !minor_radius.is_finite()
        || *minor_radius <= 0.0
        || *major_radius < *minor_radius
    {
        return None;
    }
    let unit = axis.normalized()?;
    let pi = std::f64::consts::PI;
    let mass = 2.0 * pi * pi * major_radius * minor_radius * minor_radius;
    let axial = mass * (major_radius * major_radius + 3.0 * minor_radius * minor_radius / 4.0);
    let across =
        mass * (major_radius * major_radius / 2.0 + 5.0 * minor_radius * minor_radius / 8.0);
    Some(crate::mass::Moments {
        centroid: *centre,
        inertia: symmetric_tensor(unit, across, axial),
    })
}

/// The integrals a spherical cap's mass properties need, from the sphere's radius and the cap's height.
///
/// `z` is measured along the cap's own axis from the sphere's centre, and the cap stands on `z = R − h`:
///
/// - `volume = π h² (3R − h) / 3`
/// - `first = ∫ z dV = π h² (R − h/2)²`
/// - `second = ∫ z² dV`
/// - `axial = ∫ (x² + y²) dV`
///
/// Each is a polynomial in `h` after the substitution `z = R − w`: written in `R` and `δ = R − h` instead,
/// `R³ − δ³` would cancel the sphere's own terms away and a cap a thousandth of its radius high would lose
/// every digit of its answer.
struct Cap {
    volume: f64,
    first: f64,
    second: f64,
    axial: f64,
}

fn cap(radius: f64, height: f64) -> Cap {
    let (radius, height) = (radius, height);
    let pi = std::f64::consts::PI;
    let square = pi * height * height;
    Cap {
        volume: square * (3.0 * radius - height) / 3.0,
        first: square * (radius - height / 2.0).powi(2),
        second: square
            * (radius * radius * radius - 5.0 / 3.0 * radius * radius * height
                + radius * height * height
                - height * height * height / 5.0),
        axial: square
            * height
            * (2.0 * radius * radius / 3.0 - radius * height / 2.0 + height * height / 10.0),
    }
}

/// The one closed circular rim two faces share, and nothing else: the boundary a lens or a cap has.
fn shared_rim(body: &Body, faces: &[&Face]) -> Option<(Point3, Vector3, f64)> {
    let mut shared: Option<EntityId> = None;
    for face in faces {
        if face.loops.len() != 1 || face.loops[0].coedges.len() != 1 {
            return None;
        }
        let edge = face.loops[0].coedges[0].edge;
        match shared {
            Some(known) if known != edge => return None,
            _ => shared = Some(edge),
        }
    }
    let curve = body.curve(body.edge(shared?)?.curve)?;
    let CurveDef::Circle {
        centre,
        normal,
        radius,
        span,
        ..
    } = curve
    else {
        return None;
    };
    if (span.abs() - std::f64::consts::TAU).abs() > 1e-9 {
        return None;
    }
    Some((*centre, normal.normalized()?, *radius))
}

/// The direction the middle of a sphere face's stated box stands in, and the box's own latitude span.
///
/// A sphere's parameters are `(u, v)` with `v` the latitude, so the box a face states names the piece of
/// the sphere it is; a face that states none names no piece and cannot be told from its complement.
fn patch_side(face: &Face) -> Option<(Vector3, f64)> {
    let domain = face.domain?;
    let span = (domain.v1 - domain.v0).abs();
    if !(span > 0.0 && span < std::f64::consts::PI) {
        return None;
    }
    let (sin_v, cos_v) = ((domain.v1 + domain.v0) * 0.5).sin_cos();
    let (sin_u, cos_u) = ((domain.u0 + domain.u1) * 0.5).sin_cos();
    let side = Vector3::new(cos_v * cos_u, cos_v * sin_u, sin_v).normalized()?;
    Some((side, span))
}

/// Two spheres meeting at one rim: the lens is the material inside both, so each sphere contributes the cap
/// that reaches toward the other one.
fn lens(body: &Body) -> Option<crate::mass::Moments> {
    if !closed(body) || body.shells.len() != 1 || body.shells[0].faces.len() != 2 {
        return None;
    }
    let faces: Vec<&Face> = body.shells[0].faces.iter().collect();
    let mut spheres = Vec::with_capacity(2);
    let mut sides = Vec::with_capacity(2);
    for face in &faces {
        let SurfaceDef::Sphere { centre, radius } = body.surface(face.surface)? else {
            return None;
        };
        if face.sense != Sense::Forward || *radius <= 0.0 {
            return None;
        }
        spheres.push((*centre, *radius));
        sides.push(patch_side(face)?.0);
    }
    let (first, second) = (spheres[0], spheres[1]);
    let unit = (second.0 - first.0).normalized()?;
    let (rim_centre, rim_normal, rim_radius) = shared_rim(body, &faces)?;
    if rim_normal.cross(unit).length() > 1e-9 {
        return None;
    }
    // The rim has to be the circle the two spheres really meet in, or the two caps do not close.
    let on_sphere = |centre: Point3, radius: f64| {
        (rim_radius * rim_radius + centre.distance(rim_centre).powi(2) - radius * radius).abs()
            <= radius * radius * 1e-9
    };
    if !on_sphere(first.0, first.1) || !on_sphere(second.0, second.1) {
        return None;
    }
    // A lens is the material *inside both* balls, so each sphere contributes the cap reaching toward
    // the other centre — and the face's own stated box has to say so. A union of two spheres is the
    // same two surfaces and the same rim with the opposite caps, and without this question its
    // moments would be answered with the intersection's.
    for (index, side) in sides.iter().enumerate() {
        let toward = if index == 0 { unit } else { unit * -1.0 };
        if side.dot(toward) <= 0.0 {
            return None;
        }
    }
    let mut volume = 0.0;
    let mut first_moment = 0.0;
    let mut second_moment = 0.0;
    let mut axial = 0.0;
    for ((centre, radius), direction) in [(first, unit), (second, unit * -1.0)] {
        // `cap` is exact for every height in `(0, 2R)`, so a cap taller than its own radius — one
        // whose cut plane stands beyond the sphere's centre — is answered rather than refused.
        let reach = (Vector3::from(rim_centre) - Vector3::from(centre)).dot(direction);
        let height = radius - reach;
        if height <= 0.0 || height >= 2.0 * radius {
            return None;
        }
        let piece = cap(radius, height);
        let side = direction.dot(unit);
        let shift = (Vector3::from(centre) - Vector3::from(rim_centre)).dot(unit);
        volume += piece.volume;
        first_moment += side * piece.first + shift * piece.volume;
        second_moment +=
            piece.second + 2.0 * side * shift * piece.first + shift * shift * piece.volume;
        axial += piece.axial;
    }
    if volume <= 0.0 {
        return None;
    }
    let middle = first_moment / volume;
    let across = second_moment + axial / 2.0 - volume * middle * middle;
    Some(crate::mass::Moments {
        centroid: rim_centre + unit * middle,
        inertia: symmetric_tensor(unit, across, axial),
    })
}

/// A cap closed by one plane disc: the piece of a ball on one side of its rim, which is what a dome is.
///
/// The plane's outward normal says which side the material is **not** on, so the cap's axis and height both
/// follow from the rim and the plane rather than from the loop's winding.
fn spherical_cap(body: &Body) -> Option<crate::mass::Moments> {
    if !closed(body) || body.shells.len() != 1 || body.shells[0].faces.len() != 2 {
        return None;
    }
    let faces: Vec<&Face> = body.shells[0].faces.iter().collect();
    let mut sphere: Option<(Point3, f64)> = None;
    let mut outward: Option<Vector3> = None;
    for face in &faces {
        match body.surface(face.surface)? {
            SurfaceDef::Sphere { centre, radius } => {
                if face.sense != Sense::Forward || sphere.is_some() || *radius <= 0.0 {
                    return None;
                }
                sphere = Some((*centre, *radius));
            }
            SurfaceDef::Plane { normal, .. } => {
                let normal = match face.sense {
                    Sense::Forward => *normal,
                    Sense::Reversed => *normal * -1.0,
                };
                outward = Some(normal.normalized()?);
            }
            _ => return None,
        }
    }
    let (centre, radius) = sphere?;
    let (rim_centre, _, _) = shared_rim(body, &faces)?;
    // The material is opposite the plane's outward normal, so the cap stands along its negation.
    let direction = outward? * -1.0;
    // The cap's height is all that matters, and `cap` is exact for every one in `(0, 2R)`: a plane
    // standing beyond the sphere's centre is a cap taller than its radius, not a body without an answer.
    let reach = (Vector3::from(rim_centre) - Vector3::from(centre)).dot(direction);
    let height = radius - reach;
    if height <= 0.0 || height >= 2.0 * radius {
        return None;
    }
    let piece = cap(radius, height);
    let middle = piece.first / piece.volume;
    let across = piece.axial / 2.0 + piece.second - piece.volume * middle * middle;
    Some(crate::mass::Moments {
        centroid: centre + direction * middle,
        inertia: symmetric_tensor(direction, across, piece.axial),
    })
}

/// One corner of a body of revolution's profile: a circle an orbit sweeps, or the axis a disc cap or a
/// cone's apex reaches it at.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Corner {
    Rim(EntityId),
    /// Keyed by the face that reaches the axis, so two faces that touch it at different heights stay apart.
    Axis(EntityId),
}

/// A body of revolution about one axis: its moments are the profile region's four integrals, revolved.
///
/// The profile is read from the body itself — one corner per orbit circle, one segment per face — and walked
/// into the one closed contour a solid of revolution has. Every face must be a plane perpendicular to the
/// axis or a cylinder or cone about it, which is exactly the closure `revolve` builds and the reason a
/// profile made of curves is refused rather than approximated.
fn revolved(body: &Body) -> Option<crate::mass::Moments> {
    use std::collections::BTreeMap;
    if !closed(body) || body.shells.len() != 1 {
        return None;
    }
    let shell = &body.shells[0];
    if shell.faces.is_empty() || body.edges.is_empty() {
        return None;
    }
    // The axis is the first lateral face's own; every other face has to agree with it.
    let mut found: Option<(Vector3, Point3)> = None;
    for face in &shell.faces {
        match body.surface(face.surface)? {
            SurfaceDef::Cylinder { origin, axis, .. } => {
                found = Some((axis.normalized()?, *origin));
                break;
            }
            SurfaceDef::Cone { apex, axis, .. } => {
                found = Some((axis.normalized()?, *apex));
                break;
            }
            _ => {}
        }
    }
    let (unit, through) = found?;
    let slack = 1e-9 * body.extent().max(1.0);
    let on_axis = |point: Point3| {
        let offset = Vector3::from(point) - Vector3::from(through);
        (offset - unit * offset.dot(unit)).length() <= slack
    };
    for face in &shell.faces {
        match body.surface(face.surface)? {
            SurfaceDef::Plane { normal, .. } => {
                if normal.normalized()?.cross(unit).length() > 1e-9 {
                    return None;
                }
            }
            SurfaceDef::Cylinder { origin, axis, .. } => {
                if axis.normalized()?.cross(unit).length() > 1e-9 || !on_axis(*origin) {
                    return None;
                }
            }
            SurfaceDef::Cone { apex, axis, .. } => {
                if axis.normalized()?.cross(unit).length() > 1e-9 || !on_axis(*apex) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    // A profile corner is the circle an orbit sweeps, or the axis itself where a face reaches it: a
    // disc cap ends at `(0, z)` and a cone's apex at `(0, z_apex)`.
    let axial = |point: Point3| (Vector3::from(point) - Vector3::from(through)).dot(unit);
    let mut corners: BTreeMap<Corner, (f64, f64)> = BTreeMap::new();
    for edge in &body.edges {
        let CurveDef::Circle {
            centre,
            normal,
            radius,
            ..
        } = body.curve(edge.curve)?
        else {
            return None;
        };
        if normal.normalized()?.cross(unit).length() > 1e-9 || *radius <= 0.0 {
            return None;
        }
        corners.insert(Corner::Rim(edge.id), (*radius, axial(*centre)));
    }
    // One segment per face, and the two corners it joins. A face with one orbit reaches the axis: a
    // disc cap stands in the plane its orbit already names, and a cone reaches its own apex.
    let mut neighbours: BTreeMap<Corner, Vec<(Corner, EntityId)>> = BTreeMap::new();
    for face in &shell.faces {
        let surface = body.surface(face.surface)?;
        let mut ends: Vec<EntityId> = face
            .loops
            .iter()
            .flat_map(|loop_| loop_.coedges.iter().map(|coedge| coedge.edge))
            .collect();
        ends.sort_unstable();
        ends.dedup();
        let ends = match ends.len() {
            2 => [Corner::Rim(ends[0]), Corner::Rim(ends[1])],
            1 => {
                let rim = Corner::Rim(ends[0]);
                let height = match surface {
                    SurfaceDef::Plane { .. } => corners.get(&rim)?.1,
                    SurfaceDef::Cone { apex, .. } => axial(*apex),
                    _ => return None,
                };
                let axis = Corner::Axis(face.id);
                corners.insert(axis, (0.0, height));
                [rim, axis]
            }
            _ => return None,
        };
        neighbours
            .entry(ends[0])
            .or_default()
            .push((ends[1], face.id));
        neighbours
            .entry(ends[1])
            .or_default()
            .push((ends[0], face.id));
    }
    // An orbit is shared by exactly two faces and the axis by exactly one, and every corner is used.
    for (corner, ends) in &neighbours {
        let wanted = match corner {
            Corner::Rim(_) => 2,
            Corner::Axis(_) => 1,
        };
        if ends.len() != wanted {
            return None;
        }
    }
    if neighbours.len() != corners.len() {
        return None;
    }
    // Walk the contour: from an axis end when the profile closes along the axis (a solid frustum, a
    // pointed cone), otherwise round the closed chain of orbits a hollow body draws.
    let axis_ends: Vec<Corner> = corners
        .keys()
        .copied()
        .filter(|corner| matches!(corner, Corner::Axis(_)))
        .collect();
    let start = match axis_ends.len() {
        0 => *corners.keys().next()?,
        2 => axis_ends[0],
        _ => return None,
    };
    let mut profile: Vec<(f64, f64)> = Vec::new();
    let mut used: std::collections::BTreeSet<EntityId> = std::collections::BTreeSet::new();
    let mut came_along: Option<EntityId> = None;
    let mut current = start;
    loop {
        profile.push(*corners.get(&current)?);
        let ends = neighbours.get(&current)?;
        let Some((next, face)) = ends
            .iter()
            .find(|(_, face)| Some(*face) != came_along)
            .copied()
        else {
            break;
        };
        if !used.insert(face) {
            break;
        }
        came_along = Some(face);
        current = next;
        if current == start {
            break;
        }
        if used.len() > shell.faces.len() {
            return None;
        }
    }
    if used.len() != shell.faces.len() {
        return None;
    }
    let (mut radial, mut along, mut cubic, mut lifted) = profile_integrals(&profile);
    // `∬ r dA` is the profile's area weighted by its own distance from the axis, so a contour walked the
    // other way is the same region with every integral negated rather than a body this cannot state.
    if radial < 0.0 {
        radial = -radial;
        along = -along;
        cubic = -cubic;
        lifted = -lifted;
    }
    if !(radial > 0.0 && along.is_finite() && cubic.is_finite() && lifted.is_finite()) {
        return None;
    }
    let tau = std::f64::consts::TAU;
    let volume = tau * radial;
    let middle = along / radial;
    let axial = tau * cubic;
    let across = std::f64::consts::PI * cubic + tau * lifted - volume * middle * middle;
    Some(crate::mass::Moments {
        centroid: through + unit * middle,
        inertia: symmetric_tensor(unit, across, axial),
    })
}

/// Three-point Gauss-Legendre nodes and weights on `[0, 1]`: exact for a polynomial of degree five.
const PROFILE_GAUSS: [(f64, f64); 3] = [
    (0.112_701_665_379_258_3, 5.0 / 18.0),
    (0.5, 8.0 / 18.0),
    (0.887_298_334_620_741_7, 5.0 / 18.0),
];

/// `∬ r dA`, `∬ z r dA`, `∬ r³ dA` and `∬ z² r dA` over the profile polygon, signed by its own winding.
///
/// A fan of signed triangles sums to the polygon's integral for any simple polygon — concave and stepped
/// profiles included — and each triangle is integrated in the collapsed parameter square
/// `(s, u) → p₀ + s·e₁ + (1 − s)·u·e₂`. The Jacobian's `(1 − s)` leaves a polynomial of degree four in `s`
/// and three in `u`, which three Gauss nodes in each direction integrate exactly.
fn profile_integrals(profile: &[(f64, f64)]) -> (f64, f64, f64, f64) {
    let (mut radial, mut along, mut cubic, mut lifted) = (0.0, 0.0, 0.0, 0.0);
    for index in 1..profile.len().saturating_sub(1) {
        let (r0, z0) = profile[0];
        let (r1, z1) = profile[index];
        let (r2, z2) = profile[index + 1];
        let (first_r, first_z) = (r1 - r0, z1 - z0);
        let (second_r, second_z) = (r2 - r0, z2 - z0);
        let determinant = first_r * second_z - first_z * second_r;
        for (s, weight_s) in PROFILE_GAUSS {
            for (u, weight_u) in PROFILE_GAUSS {
                let scale = (1.0 - s) * weight_s * weight_u * determinant;
                let r = r0 + s * first_r + (1.0 - s) * u * second_r;
                let z = z0 + s * first_z + (1.0 - s) * u * second_z;
                radial += scale * r;
                along += scale * z * r;
                cubic += scale * r * r * r;
                lifted += scale * z * z * r;
            }
        }
    }
    (radial, along, cubic, lifted)
}
