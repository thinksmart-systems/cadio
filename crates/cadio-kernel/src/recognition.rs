//! B-Rep feature recognition and defeaturing.
//!
//! Recognition reads a solid's own boundary — its faces, their carrier surfaces, their senses and
//! the edges they share — and names the features that boundary states: circular holes and bosses,
//! planar pockets and protrusions, fillets and chamfers. It never reads the profile or the history
//! a body was built from, so a boolean-rebuilt body is read the same as an extruded one.
//!
//! Defeaturing is the inverse edit: the faces a feature was recognised from are deleted and their
//! neighbours are healed by [`crate::direct::delete_faces`]. A feature whose faces do not heal back
//! into a valid solid is refused by name (`KernelError::Unsupported`) rather than replaced with an
//! approximation.
//!
//! Determinism (K0) is part of the contract: every walk is in the body's own order — shells, then
//! faces, then loops and coedges — and every collection is a `Vec`, a `BTreeMap` or a `BTreeSet`.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cadio_model::{
    Body, BodyKind, CurveDef, EntityId, Face, Point3, Sense, SurfaceDef, Tolerance, Vector3,
};

use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;

// -------------------------------------------------------------------------------------------------
// What recognition names
// -------------------------------------------------------------------------------------------------

/// The kind of a recognised feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureKind {
    Hole(CircularHoleKind),
    CircularBoss,
    Fillet(FilletKind),
    Chamfer,
    Pocket,
    Boss,
}

/// How a circular hole ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CircularHoleKind {
    /// No floor: the bore opens at both ends.
    Through,
    /// One planar floor closes one end.
    Blind,
    /// Two coaxial radii joined by one annular step, the wider at the mouth.
    Counterbore,
    /// A coaxial chain of three or more radii, or more than one step.
    Stepped,
}

/// Whether a blend removes material (a convex edge) or adds it (a concave one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilletKind {
    Concave,
    Convex,
}

/// A circular hole: one coaxial chain of cylindrical walls, with its floors and steps.
#[derive(Clone, Debug, PartialEq)]
pub struct HoleFeature {
    pub kind: CircularHoleKind,
    /// A point where the axis meets the near end of the feature.
    pub axis_origin: Point3,
    /// The axis as a unit direction, canonicalised so the same line always states the same sign.
    pub axis_dir: Vector3,
    /// The distinct cylindrical radii of the chain, ascending.
    pub radii: Vec<f64>,
    /// The axial run from the near rim to the far rim.
    pub depth: f64,
    pub side_faces: Vec<EntityId>,
    pub floor_faces: Vec<EntityId>,
    pub all_faces: Vec<EntityId>,
}

impl HoleFeature {
    /// Every distinct diameter of the chain, ascending (two per radius).
    pub fn diameters(&self) -> Vec<f64> {
        self.radii.iter().map(|radius| 2.0 * radius).collect()
    }

    /// The narrowest radius, which for a counterbore is the through bore.
    pub fn radius(&self) -> Option<f64> {
        self.radii.first().copied()
    }
}

/// A round protrusion: a convex cylindrical wall closed by a planar cap.
#[derive(Clone, Debug, PartialEq)]
pub struct CircularBossFeature {
    pub axis_origin: Point3,
    pub axis_dir: Vector3,
    pub radius: f64,
    /// How far the cap stands above the base the boss is rooted on.
    pub height: f64,
    pub side_faces: Vec<EntityId>,
    pub cap_faces: Vec<EntityId>,
    pub all_faces: Vec<EntityId>,
}

/// A rolling-ball blend between two support faces.
#[derive(Clone, Debug, PartialEq)]
pub struct FilletFeature {
    pub kind: FilletKind,
    pub radius: f64,
    /// The blend faces themselves, in body order.
    pub faces: Vec<EntityId>,
    /// The faces the blend is tangent to, in body order.
    pub support_faces: Vec<EntityId>,
}

/// A plane strip that bevels the edge between two support faces.
#[derive(Clone, Debug, PartialEq)]
pub struct ChamferFeature {
    /// The bevel angle between the chamfer plane and each support, in radians.
    pub angle_rad: f64,
    /// The strip's width across the two trim lines.
    pub width: f64,
    pub faces: Vec<EntityId>,
    pub support_faces: Vec<EntityId>,
}

/// A planar depression rooted on an internal loop of a planar support face.
#[derive(Clone, Debug, PartialEq)]
pub struct PocketFeature {
    pub floor_faces: Vec<EntityId>,
    pub wall_faces: Vec<EntityId>,
    pub all_faces: Vec<EntityId>,
    /// How far the floor stands below the support face.
    pub depth: f64,
}

/// A planar protrusion rooted on an internal loop of a planar support face.
#[derive(Clone, Debug, PartialEq)]
pub struct BossFeature {
    pub cap_faces: Vec<EntityId>,
    pub wall_faces: Vec<EntityId>,
    pub all_faces: Vec<EntityId>,
    /// How far the cap stands above the support face.
    pub height: f64,
}

/// One feature stated as a kind and the faces it owns.
#[derive(Clone, Debug, PartialEq)]
pub struct RecognizedFeature {
    pub kind: FeatureKind,
    pub faces: Vec<EntityId>,
    pub support_faces: Vec<EntityId>,
}

/// Everything recognition found in one body, ordered by the first face of each feature.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureReport {
    pub holes: Vec<HoleFeature>,
    pub circular_bosses: Vec<CircularBossFeature>,
    pub fillets: Vec<FilletFeature>,
    pub chamfers: Vec<ChamferFeature>,
    pub pockets: Vec<PocketFeature>,
    pub bosses: Vec<BossFeature>,
}

impl FeatureReport {
    /// How many features were recognised, over all kinds.
    pub fn feature_count(&self) -> usize {
        self.holes.len()
            + self.circular_bosses.len()
            + self.fillets.len()
            + self.chamfers.len()
            + self.pockets.len()
            + self.bosses.len()
    }

    /// Whether the body states no feature this module can name.
    pub fn is_empty(&self) -> bool {
        self.feature_count() == 0
    }

    /// The same features as one list, in a stable order: holes, circular bosses, fillets,
    /// chamfers, pockets, then protrusions.
    pub fn features(&self) -> Vec<RecognizedFeature> {
        let mut out = Vec::with_capacity(self.feature_count());
        for hole in &self.holes {
            out.push(RecognizedFeature {
                kind: FeatureKind::Hole(hole.kind),
                faces: hole.all_faces.clone(),
                support_faces: Vec::new(),
            });
        }
        for boss in &self.circular_bosses {
            out.push(RecognizedFeature {
                kind: FeatureKind::CircularBoss,
                faces: boss.all_faces.clone(),
                support_faces: Vec::new(),
            });
        }
        for fillet in &self.fillets {
            out.push(RecognizedFeature {
                kind: FeatureKind::Fillet(fillet.kind),
                faces: fillet.faces.clone(),
                support_faces: fillet.support_faces.clone(),
            });
        }
        for chamfer in &self.chamfers {
            out.push(RecognizedFeature {
                kind: FeatureKind::Chamfer,
                faces: chamfer.faces.clone(),
                support_faces: chamfer.support_faces.clone(),
            });
        }
        for pocket in &self.pockets {
            out.push(RecognizedFeature {
                kind: FeatureKind::Pocket,
                faces: pocket.all_faces.clone(),
                support_faces: Vec::new(),
            });
        }
        for boss in &self.bosses {
            out.push(RecognizedFeature {
                kind: FeatureKind::Boss,
                faces: boss.all_faces.clone(),
                support_faces: Vec::new(),
            });
        }
        out
    }
}

// -------------------------------------------------------------------------------------------------
// Public entry points
// -------------------------------------------------------------------------------------------------

/// Recognise the manufacturing features a solid's boundary states.
pub fn recognize_features(body: &Body, tolerance: Tolerance) -> Result<FeatureReport, KernelError> {
    if !(tolerance.linear().is_finite() && tolerance.linear() > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the recognition tolerance must be a positive finite distance",
        });
    }
    if !(tolerance.angular().is_finite() && tolerance.angular() > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the recognition tolerance must be a positive finite angle",
        });
    }
    check_solid(body)?;
    let faces: Vec<&Face> = body.shells.iter().flat_map(|shell| &shell.faces).collect();
    let users = edge_users(&faces);
    let scale = body.extent().max(1.0);
    let mut claimed: BTreeSet<usize> = BTreeSet::new();

    let (mut holes, mut circular_bosses) =
        recognize_circular(body, &faces, &users, tolerance, scale, &mut claimed);
    let mut fillets = recognize_fillets(body, &faces, &users, tolerance, scale, &claimed);
    let mut chamfers = recognize_chamfers(body, &faces, &users, tolerance, scale);
    let (mut pockets, mut bosses) =
        recognize_planar_features(body, &faces, &users, tolerance, scale);

    let anchor =
        |faces_of_feature: &[EntityId]| faces_of_feature.first().map_or(u64::MAX, |id| id.value());
    holes.sort_by_key(|feature| anchor(&feature.all_faces));
    circular_bosses.sort_by_key(|feature| anchor(&feature.all_faces));
    fillets.sort_by_key(|feature| anchor(&feature.faces));
    chamfers.sort_by_key(|feature| anchor(&feature.faces));
    pockets.sort_by_key(|feature| anchor(&feature.all_faces));
    bosses.sort_by_key(|feature| anchor(&feature.all_faces));

    Ok(FeatureReport {
        holes,
        circular_bosses,
        fillets,
        chamfers,
        pockets,
        bosses,
    })
}

/// Delete the named faces and heal the boundary their neighbours share.
///
/// The one path every feature defeature takes: [`crate::direct::delete_faces`] closes internal
/// loops and extends the surviving faces to meet again, and the result must then validate.
pub fn defeature_faces(body: &Body, faces: &[EntityId]) -> Result<Body, KernelError> {
    let healed = crate::direct::delete_faces(body, faces)?;
    crate::validate::validate(&healed).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(healed)
}

pub fn defeature_hole(body: &Body, hole: &HoleFeature) -> Result<Body, KernelError> {
    defeature_faces(body, &hole.all_faces)
}

pub fn defeature_circular_boss(
    body: &Body,
    boss: &CircularBossFeature,
) -> Result<Body, KernelError> {
    defeature_faces(body, &boss.all_faces)
}

pub fn defeature_chamfer(body: &Body, chamfer: &ChamferFeature) -> Result<Body, KernelError> {
    defeature_faces(body, &chamfer.faces)
}

pub fn defeature_pocket(body: &Body, pocket: &PocketFeature) -> Result<Body, KernelError> {
    defeature_faces(body, &pocket.all_faces)
}

pub fn defeature_boss(body: &Body, boss: &BossFeature) -> Result<Body, KernelError> {
    defeature_faces(body, &boss.all_faces)
}

/// Delete a fillet's blend faces when the two supports meet again without them.
///
/// A single tangent chain between exactly two supports is the case the direct edit heals; a
/// corner patch, a chain that meets other blends, or a boundary the supports do not close is
/// refused by name rather than replaced with a guess.
pub fn defeature_fillet(body: &Body, fillet: &FilletFeature) -> Result<Body, KernelError> {
    if fillet.faces.is_empty() {
        return Err(unsupported("a fillet states no faces"));
    }
    if fillet.support_faces.len() != 2 {
        return Err(unsupported(
            "this blend is not one tangent chain between two supports, so the supports do not \
             meet again when it is deleted",
        ));
    }
    match crate::direct::delete_faces(body, &fillet.faces) {
        Ok(healed) => {
            crate::validate::validate(&healed).map_err(|error| KernelError::InvalidTopology {
                check: error.check(),
            })?;
            Ok(healed)
        }
        Err(_) => Err(unsupported(
            "the faces beside this blend do not meet again when it is deleted",
        )),
    }
}

/// Delete every circular hole recognition finds.
pub fn defeature_holes(body: &Body, tolerance: Tolerance) -> Result<Body, KernelError> {
    let report = recognize_features(body, tolerance)?;
    let faces: BTreeSet<EntityId> = report
        .holes
        .iter()
        .flat_map(|hole| hole.all_faces.iter().copied())
        .collect();
    if faces.is_empty() {
        return Ok(body.clone());
    }
    defeature_faces(body, &faces.into_iter().collect::<Vec<_>>())
}

/// Delete every chamfer recognition finds.
///
/// One at a time: a chamfer's trim lines stand on the faces the previous one left behind, and a
/// single edit covering both would be two outer-gap closures in one request, which the direct
/// edit does not build.
pub fn defeature_chamfers(body: &Body, tolerance: Tolerance) -> Result<Body, KernelError> {
    let report = recognize_features(body, tolerance)?;
    let mut current = body.clone();
    for chamfer in &report.chamfers {
        current = defeature_chamfer(&current, chamfer)?;
    }
    Ok(current)
}

/// Delete every planar pocket recognition finds.
pub fn defeature_pockets(body: &Body, tolerance: Tolerance) -> Result<Body, KernelError> {
    let report = recognize_features(body, tolerance)?;
    let faces: BTreeSet<EntityId> = report
        .pockets
        .iter()
        .flat_map(|pocket| pocket.all_faces.iter().copied())
        .collect();
    if faces.is_empty() {
        return Ok(body.clone());
    }
    defeature_faces(body, &faces.into_iter().collect::<Vec<_>>())
}

// -------------------------------------------------------------------------------------------------
// Circular holes and bosses
// -------------------------------------------------------------------------------------------------

/// One axis line, with the point it was stated at and a unit direction.
#[derive(Clone, Copy)]
struct Axle {
    point: Point3,
    dir: Vector3,
}

/// The measure of agreement this module uses: the body's own tolerance, floored so that a
/// reconstruction's rounding does not split one surface into two.
fn linear_tolerance(tolerance: Tolerance, scale: f64) -> f64 {
    tolerance.linear().max(1e-9 * scale)
}

fn angular_tolerance(tolerance: Tolerance) -> f64 {
    tolerance.angular().max(1e-6)
}

fn unsupported(reason: &'static str) -> KernelError {
    KernelError::unsupported(Capability::Boolean(BooleanOperation::Removal), reason)
}

fn check_solid(body: &Body) -> Result<(), KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(unsupported(
            "feature recognition reads a solid body, not a sheet or a wire",
        ));
    }
    if body.shells.is_empty() || body.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "solid body has no faces",
        });
    }
    Ok(())
}

/// The faces that use each edge, in the body's own face order.
fn edge_users(faces: &[&Face]) -> BTreeMap<EntityId, Vec<usize>> {
    let mut users: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
    for (index, face) in faces.iter().enumerate() {
        for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
            let list = users.entry(coedge.edge).or_default();
            if !list.contains(&index) {
                list.push(index);
            }
        }
    }
    users
}

/// The edges a face states, in its own loop order.
fn face_edges(face: &Face) -> BTreeSet<EntityId> {
    face.loops
        .iter()
        .flat_map(|loop_| &loop_.coedges)
        .map(|coedge| coedge.edge)
        .collect()
}

/// A face's outward normal — the side the material is on — at `point`.
fn outward_normal(surface: &SurfaceDef, sense: Sense, point: Point3) -> Option<Vector3> {
    let normal = match surface {
        SurfaceDef::Plane { normal, .. } => *normal,
        SurfaceDef::Cylinder { origin, axis, .. } => {
            let axis = axis.normalized()?;
            let offset = Vector3::from(point) - Vector3::from(*origin);
            (offset - axis * offset.dot(axis)).normalized()?
        }
        SurfaceDef::Sphere { centre, .. } => {
            (Vector3::from(point) - Vector3::from(*centre)).normalized()?
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            ..
        } => {
            let axis = axis.normalized()?;
            let offset = Vector3::from(point) - Vector3::from(*centre);
            let radial = (offset - axis * offset.dot(axis)).normalized()?;
            let tube = Vector3::from(*centre) + radial * *major_radius;
            (Vector3::from(point) - tube).normalized()?
        }
        _ => return None,
    };
    let normal = normal.normalized()?;
    Some(match sense {
        Sense::Forward => normal,
        Sense::Reversed => normal * -1.0,
    })
}

fn edge_midpoint(body: &Body, edge: EntityId) -> Option<Point3> {
    let curve = body.curve(body.edge(edge)?.curve)?;
    Some(curve.point_at(0.5))
}

fn edge_direction(body: &Body, edge: EntityId) -> Option<Vector3> {
    let curve = body.curve(body.edge(edge)?.curve)?;
    (curve.point_at(0.55) - curve.point_at(0.45)).normalized()
}

/// A line's point and unit direction, from a surface that has one.
fn axle_of(surface: &SurfaceDef) -> Option<Axle> {
    let (point, direction) = match surface {
        SurfaceDef::Cylinder { origin, axis, .. } => (*origin, *axis),
        SurfaceDef::Cone { apex, axis, .. } => (*apex, *axis),
        _ => return None,
    };
    Some(Axle {
        point,
        dir: direction.normalized()?,
    })
}

/// The cylinder radius a surface states, if it states one.
fn cylinder_radius(surface: &SurfaceDef) -> Option<f64> {
    match surface {
        SurfaceDef::Cylinder { radius, .. } => Some(*radius),
        _ => None,
    }
}

/// The rolling-ball radius a blend surface states, if it states one.
fn blend_radius(surface: &SurfaceDef) -> Option<f64> {
    match surface {
        SurfaceDef::Cylinder { radius, .. } => Some(*radius),
        SurfaceDef::Torus { minor_radius, .. } => Some(*minor_radius),
        _ => None,
    }
}

/// The same direction, negated when needed so one line always states one sign.
fn canonical_direction(direction: Vector3) -> Vector3 {
    let (x, y, z) = (direction.x.abs(), direction.y.abs(), direction.z.abs());
    let flip = if x >= y && x >= z {
        direction.x < 0.0
    } else if y >= z {
        direction.y < 0.0
    } else {
        direction.z < 0.0
    };
    if flip { direction * -1.0 } else { direction }
}

/// The same axle, with its point moved to the point of the line nearest the world origin.
fn canonical_axle(axle: Axle) -> Axle {
    let dir = canonical_direction(axle.dir);
    let point = Vector3::from(axle.point);
    let nearest = point - dir * point.dot(dir);
    Axle {
        point: Point3::new(nearest.x, nearest.y, nearest.z),
        dir,
    }
}

fn on_same_line(a: Axle, b: Axle, linear: f64, angular: f64) -> bool {
    if a.dir.dot(b.dir).abs() < (angular).cos() {
        return false;
    }
    let offset = Vector3::from(b.point) - Vector3::from(a.point);
    (offset - a.dir * offset.dot(a.dir)).length() <= linear
}

fn distance_to_axle(point: Point3, axle: Axle) -> f64 {
    let offset = Vector3::from(point) - Vector3::from(axle.point);
    (offset - axle.dir * offset.dot(axle.dir)).length()
}

fn axial_position(point: Point3, axle: Axle) -> f64 {
    (Vector3::from(point) - Vector3::from(axle.point)).dot(axle.dir)
}

/// Whether a direction is parallel (either way) to the axle, within the angular tolerance.
fn parallel_to(direction: Vector3, axle: Axle, angular: f64) -> bool {
    let Some(direction) = direction.normalized() else {
        return false;
    };
    direction.dot(axle.dir).abs() >= (angular).cos()
}

/// How much of a turn one cylindrical face spans, in radians.
///
/// The stated parameter box is the first answer. A body a boolean rebuilt states none, so the rim
/// the face shares is read instead: a full circle spans a turn, and a face split into halves sums
/// with its other half to one. A face that states neither is left at zero and does not join a bore.
fn angular_coverage(body: &Body, face: &Face, axle: Axle, linear: f64, angular: f64) -> f64 {
    if let Some(domain) = face.domain
        && matches!(
            body.surface(face.surface),
            Some(SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. })
        )
    {
        let span = (domain.u1 - domain.u0).abs();
        if span.is_finite() && span > 0.0 {
            return span.min(TAU);
        }
    }
    let mut best: f64 = 0.0;
    for edge in face_edges(face) {
        let Some(reference) = body.edge(edge) else {
            continue;
        };
        let Some(CurveDef::Circle {
            centre,
            normal,
            span,
            ..
        }) = body.curve(reference.curve)
        else {
            continue;
        };
        let Some(normal) = normal.normalized() else {
            continue;
        };
        if normal.dot(axle.dir).abs() < (angular).cos() {
            continue;
        }
        if distance_to_axle(*centre, axle) > linear {
            continue;
        }
        best = best.max(span.abs().min(TAU));
    }
    best
}

/// Link coaxial faces into components: by a shared edge, or by an annular planar step the two
/// radii share. Returns face indices, each group in body order.
fn coaxial_components(
    body: &Body,
    faces: &[&Face],
    users: &BTreeMap<EntityId, Vec<usize>>,
    members: &[usize],
    axle: Axle,
    tolerance: Tolerance,
) -> Vec<Vec<usize>> {
    let angular = angular_tolerance(tolerance);
    let inside: BTreeSet<usize> = members.iter().copied().collect();
    let mut links: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &member in members {
        links.entry(member).or_default();
    }
    let mut group_edges: BTreeSet<EntityId> = BTreeSet::new();
    for &member in members {
        group_edges.extend(face_edges(faces[member]));
    }

    for edge in &group_edges {
        let Some(list) = users.get(edge) else {
            continue;
        };
        let here: Vec<usize> = list
            .iter()
            .copied()
            .filter(|index| inside.contains(index))
            .collect();
        for &one in &here {
            for &other in &here {
                if one != other {
                    links.entry(one).or_default().insert(other);
                }
            }
        }
    }

    // An annular step between two radii is planar, square to the axis, and touches both walls.
    // It is the face that makes a counterbore one feature rather than two bores in a row.
    for (index, face) in faces.iter().enumerate() {
        if inside.contains(&index) {
            continue;
        }
        let Some(SurfaceDef::Plane { normal, .. }) = body.surface(face.surface) else {
            continue;
        };
        if !parallel_to(*normal, axle, angular) {
            continue;
        }
        let mut touched: Vec<usize> = Vec::new();
        for edge in face_edges(face) {
            let Some(list) = users.get(&edge) else {
                continue;
            };
            for &other in list {
                if inside.contains(&other) && !touched.contains(&other) {
                    touched.push(other);
                }
            }
        }
        if touched.len() < 2 {
            continue;
        }
        // A cap with a bore through it touches walls on opposite sides of the material; those are
        // two features, and their senses say so.
        let sense = faces[touched[0]].sense;
        if touched.iter().any(|&other| faces[other].sense != sense) {
            continue;
        }
        for &one in &touched {
            for &other in &touched {
                if one != other {
                    links.entry(one).or_default().insert(other);
                }
            }
        }
    }

    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut components: Vec<Vec<usize>> = Vec::new();
    for &member in members {
        if !seen.insert(member) {
            continue;
        }
        let mut component = vec![member];
        let mut queue = vec![member];
        while let Some(current) = queue.pop() {
            let Some(neighbours) = links.get(&current) else {
                continue;
            };
            for &neighbour in neighbours {
                if seen.insert(neighbour) {
                    component.push(neighbour);
                    queue.push(neighbour);
                }
            }
        }
        component.sort_unstable();
        components.push(component);
    }
    components
}

fn ids_of(faces: &[&Face], indices: impl IntoIterator<Item = usize>) -> Vec<EntityId> {
    let mut ids = BTreeSet::new();
    for index in indices {
        ids.insert(faces[index].id);
    }
    ids.into_iter().collect()
}

/// Circular holes and bosses: coaxial cylindrical walls grouped into features.
fn recognize_circular(
    body: &Body,
    faces: &[&Face],
    users: &BTreeMap<EntityId, Vec<usize>>,
    tolerance: Tolerance,
    scale: f64,
    claimed: &mut BTreeSet<usize>,
) -> (Vec<HoleFeature>, Vec<CircularBossFeature>) {
    let linear = linear_tolerance(tolerance, scale);
    let angular = angular_tolerance(tolerance);

    // Group by axis line first: a full bore is often two half-cylinders that share one line. A
    // torus is not here: it is the surface a rolling ball sweeps at a rim, and the fillet pass reads
    // it, where a bore's wall is a cylinder.
    let mut groups: Vec<(Axle, Vec<usize>)> = Vec::new();
    for (index, face) in faces.iter().enumerate() {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let Some(axle) = axle_of(surface) else {
            continue;
        };
        match groups
            .iter_mut()
            .find(|(known, _)| on_same_line(*known, axle, linear, angular))
        {
            Some((_, members)) => members.push(index),
            None => groups.push((axle, vec![index])),
        }
    }

    let mut holes = Vec::new();
    let mut bosses = Vec::new();
    for (raw_axle, members) in groups {
        let axle = canonical_axle(raw_axle);
        for component in coaxial_components(body, faces, users, &members, axle, tolerance) {
            let member_set: BTreeSet<usize> = component.iter().copied().collect();

            // Radii come from the cylindrical walls; a cone contributes its place in the chain.
            // shortcut: a countersink's radius is not read off its cone, so the chain above it is
            // named by its cylinders alone; upgrade when a cone's own radii are wanted.
            let mut radii: Vec<f64> = Vec::new();
            for &member in &component {
                if let Some(radius) = body
                    .surface(faces[member].surface)
                    .and_then(cylinder_radius)
                    && !radii.iter().any(|known| (known - radius).abs() <= linear)
                {
                    radii.push(radius);
                }
            }
            if radii.is_empty() {
                continue;
            }
            radii.sort_by(f64::total_cmp);

            let sense = faces[component[0]].sense;
            if component.iter().any(|&member| faces[member].sense != sense) {
                continue;
            }

            // Every distinct radius has to cover a full turn on its own: two half-arcs of
            // different radii are two partial bores, not one stepped bore whose halves add up.
            let mut buckets: Vec<(f64, f64)> = Vec::new();
            for &member in &component {
                let Some(radius) = body
                    .surface(faces[member].surface)
                    .and_then(cylinder_radius)
                else {
                    // A cone states no single radius; its place in the chain is read, not its span.
                    continue;
                };
                let span = angular_coverage(body, faces[member], axle, linear, angular);
                match buckets
                    .iter_mut()
                    .find(|(known, _)| (*known - radius).abs() <= linear)
                {
                    Some((_, covered)) => *covered += span,
                    None => buckets.push((radius, span)),
                }
            }
            let full_turn =
                !buckets.is_empty() && buckets.iter().all(|(_, covered)| *covered >= TAU - angular);
            if !full_turn {
                // A partial arc is a blend, not a bore: the fillet pass reads it.
                continue;
            }

            let mut group_edges: BTreeSet<EntityId> = BTreeSet::new();
            for &member in &component {
                group_edges.extend(face_edges(faces[member]));
            }

            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            let mut rim_points: Vec<Point3> = Vec::new();
            for edge in &group_edges {
                let Some(reference) = body.edge(*edge) else {
                    continue;
                };
                for vertex in reference.vertices {
                    if let Some(vertex) = body.vertex(vertex) {
                        rim_points.push(vertex.point);
                    }
                }
                if let Some(curve) = body.curve(reference.curve) {
                    rim_points.push(curve.point_at(0.5));
                }
            }
            for point in rim_points {
                let height = axial_position(point, axle);
                low = low.min(height);
                high = high.max(height);
            }
            if !(low.is_finite() && high.is_finite()) || high - low <= linear {
                continue;
            }

            // The faces that close the run: every edge is an edge of the chain.
            let mut other_members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for edge in &group_edges {
                let Some(list) = users.get(edge) else {
                    continue;
                };
                let here: Vec<usize> = list
                    .iter()
                    .copied()
                    .filter(|index| member_set.contains(index))
                    .collect();
                for &other in list {
                    if member_set.contains(&other) {
                        continue;
                    }
                    let entry = other_members.entry(other).or_default();
                    for &member in &here {
                        if !entry.contains(&member) {
                            entry.push(member);
                        }
                    }
                }
            }

            let mut floors: Vec<usize> = Vec::new();
            let mut steps: Vec<usize> = Vec::new();
            for (&other, touched) in &other_members {
                let Some(SurfaceDef::Plane { normal, .. }) = body.surface(faces[other].surface)
                else {
                    continue;
                };
                if !parallel_to(*normal, axle, angular) {
                    continue;
                }
                let own = face_edges(faces[other]);
                let rim_only = !own.is_empty() && own.iter().all(|edge| group_edges.contains(edge));
                let mut touched_radii: Vec<f64> = Vec::new();
                for &member in touched {
                    if let Some(radius) = body
                        .surface(faces[member].surface)
                        .and_then(cylinder_radius)
                    {
                        touched_radii.push(radius);
                    }
                }
                touched_radii.sort_by(f64::total_cmp);
                touched_radii.dedup_by(|one, other| (*one - *other).abs() <= linear);
                let spans_radii = touched_radii.first().is_some_and(|first| {
                    touched_radii
                        .iter()
                        .any(|radius| (radius - first).abs() > linear)
                });

                if rim_only && faces[other].loops.len() == 1 {
                    floors.push(other);
                } else if rim_only || spans_radii {
                    steps.push(other);
                }
            }

            let all: BTreeSet<usize> = component
                .iter()
                .chain(floors.iter())
                .chain(steps.iter())
                .copied()
                .collect();
            let all_faces = ids_of(faces, all.iter().copied());
            let side_faces = ids_of(faces, component.iter().copied());
            let floor_faces = ids_of(faces, floors.iter().copied());

            let axis_origin = {
                let point = Vector3::from(axle.point) + axle.dir * low;
                Point3::new(point.x, point.y, point.z)
            };
            let depth = high - low;

            if sense == Sense::Reversed {
                let kind = if radii.len() >= 2 && !steps.is_empty() {
                    if radii.len() == 2 && steps.len() == 1 {
                        CircularHoleKind::Counterbore
                    } else {
                        CircularHoleKind::Stepped
                    }
                } else if floors.len() == 1 {
                    CircularHoleKind::Blind
                } else if floors.is_empty() {
                    CircularHoleKind::Through
                } else {
                    // A cavity closed at both ends is not a bore this module can remove.
                    continue;
                };
                holes.push(HoleFeature {
                    kind,
                    axis_origin,
                    axis_dir: axle.dir,
                    radii,
                    depth,
                    side_faces,
                    floor_faces,
                    all_faces,
                });
            } else if radii.len() == 1 && floors.len() == 1 {
                // One cap and one base: a boss stands on a face. A standalone cylinder is closed by
                // two caps, and calling it a boss would turn every rod into a protrusion.
                bosses.push(CircularBossFeature {
                    axis_origin,
                    axis_dir: axle.dir,
                    radius: radii[0],
                    height: depth,
                    side_faces,
                    cap_faces: floor_faces,
                    all_faces,
                });
            } else {
                continue;
            }
            claimed.extend(all);
        }
    }
    (holes, bosses)
}

// -------------------------------------------------------------------------------------------------
// Fillets
// -------------------------------------------------------------------------------------------------

/// The faces a blend is tangent to along a shared edge, in body order.
fn tangent_neighbours(
    body: &Body,
    faces: &[&Face],
    users: &BTreeMap<EntityId, Vec<usize>>,
    index: usize,
    tolerance: Tolerance,
) -> BTreeSet<usize> {
    let mut tangent = BTreeSet::new();
    let Some(surface) = body.surface(faces[index].surface) else {
        return tangent;
    };
    let threshold = angular_tolerance(tolerance).cos();
    for edge in face_edges(faces[index]) {
        let Some(point) = edge_midpoint(body, edge) else {
            continue;
        };
        let Some(normal) = outward_normal(surface, faces[index].sense, point) else {
            continue;
        };
        let Some(list) = users.get(&edge) else {
            continue;
        };
        for &other in list {
            if other == index {
                continue;
            }
            let Some(other_surface) = body.surface(faces[other].surface) else {
                continue;
            };
            let Some(other_normal) = outward_normal(other_surface, faces[other].sense, point)
            else {
                continue;
            };
            if normal.dot(other_normal) >= threshold {
                tangent.insert(other);
            }
        }
    }
    tangent
}

/// Fillets: partial-turn cylinders and tori tangent to two supports, grouped into tangent chains.
fn recognize_fillets(
    body: &Body,
    faces: &[&Face],
    users: &BTreeMap<EntityId, Vec<usize>>,
    tolerance: Tolerance,
    scale: f64,
    claimed: &BTreeSet<usize>,
) -> Vec<FilletFeature> {
    let linear = linear_tolerance(tolerance, scale);
    let candidates: Vec<usize> = (0..faces.len())
        .filter(|&index| {
            !claimed.contains(&index)
                && body
                    .surface(faces[index].surface)
                    .and_then(blend_radius)
                    .is_some()
        })
        .collect();
    let candidate_set: BTreeSet<usize> = candidates.iter().copied().collect();
    let tangent: BTreeMap<usize, BTreeSet<usize>> = candidates
        .iter()
        .map(|&index| {
            (
                index,
                tangent_neighbours(body, faces, users, index, tolerance),
            )
        })
        .collect();

    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut fillets = Vec::new();
    for &start in &candidates {
        if !seen.insert(start) {
            continue;
        }
        let mut chain: BTreeSet<usize> = BTreeSet::from([start]);
        let mut queue = vec![start];
        while let Some(current) = queue.pop() {
            let Some(neighbours) = tangent.get(&current) else {
                continue;
            };
            for &neighbour in neighbours {
                if candidate_set.contains(&neighbour)
                    && faces[neighbour].sense == faces[current].sense
                    && seen.insert(neighbour)
                {
                    chain.insert(neighbour);
                    queue.push(neighbour);
                }
            }
        }

        let mut supports: BTreeSet<usize> = BTreeSet::new();
        for &member in &chain {
            if let Some(neighbours) = tangent.get(&member) {
                for &neighbour in neighbours {
                    if !chain.contains(&neighbour) {
                        supports.insert(neighbour);
                    }
                }
            }
        }
        if supports.len() < 2 {
            continue;
        }

        let Some(&anchor) = chain.first() else {
            continue;
        };
        let Some(radius) = body.surface(faces[anchor].surface).and_then(blend_radius) else {
            continue;
        };
        let consistent = chain.iter().all(|&member| {
            body.surface(faces[member].surface)
                .and_then(blend_radius)
                .is_some_and(|found| (found - radius).abs() <= linear)
        });
        if !consistent {
            continue;
        }

        let kind = match faces[anchor].sense {
            Sense::Forward => FilletKind::Convex,
            Sense::Reversed => FilletKind::Concave,
        };
        fillets.push(FilletFeature {
            kind,
            radius,
            faces: ids_of(faces, chain.iter().copied()),
            support_faces: ids_of(faces, supports.iter().copied()),
        });
    }
    fillets
}

// -------------------------------------------------------------------------------------------------
// Chamfers
// -------------------------------------------------------------------------------------------------

/// Chamfers: plane strips beveling the edge between two non-parallel supports.
///
/// shortcut: one strip is one feature; a chain of coplanar strips on one edge is several features,
/// upgrade when a chain has to be named as one.
fn recognize_chamfers(
    body: &Body,
    faces: &[&Face],
    users: &BTreeMap<EntityId, Vec<usize>>,
    tolerance: Tolerance,
    scale: f64,
) -> Vec<ChamferFeature> {
    let linear = linear_tolerance(tolerance, scale);
    let angular = angular_tolerance(tolerance);
    let five_degrees = 5.0 * PI / 180.0;
    let eighty_five_degrees = 85.0 * PI / 180.0;
    let mut chamfers = Vec::new();

    for (index, face) in faces.iter().enumerate() {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        if !matches!(surface, SurfaceDef::Plane { .. }) {
            continue;
        }
        // One entry per neighbour: the bevel seen from this face, the edge it shares, and that
        // neighbour's outward normal there.
        let mut slanted: BTreeMap<usize, (f64, EntityId, Vector3)> = BTreeMap::new();
        for edge in face_edges(face) {
            let Some(point) = edge_midpoint(body, edge) else {
                continue;
            };
            let Some(normal) = outward_normal(surface, face.sense, point) else {
                continue;
            };
            let Some(list) = users.get(&edge) else {
                continue;
            };
            for &other in list {
                if other == index {
                    continue;
                }
                let Some(other_surface) = body.surface(faces[other].surface) else {
                    continue;
                };
                let Some(other_normal) = outward_normal(other_surface, faces[other].sense, point)
                else {
                    continue;
                };
                let angle = normal.dot(other_normal).clamp(-1.0, 1.0).acos();
                // The bevel is the acute angle between the two planes: a coplanar neighbour is no
                // bevel, and a square one is an ordinary edge, not a chamfer.
                let bevel = if angle > FRAC_PI_2 { PI - angle } else { angle };
                if bevel <= five_degrees || bevel >= eighty_five_degrees {
                    continue;
                }
                match slanted.get(&other) {
                    Some((known, _, _)) if *known <= bevel => {}
                    _ => {
                        slanted.insert(other, (bevel, edge, other_normal));
                    }
                }
            }
        }
        if slanted.len() != 2 {
            continue;
        }
        let entries: Vec<(usize, (f64, EntityId, Vector3))> = slanted
            .iter()
            .map(|(&other, &found)| (other, found))
            .collect();
        let (
            (first, (first_bevel, first_edge, first_normal)),
            (second, (second_bevel, second_edge, second_normal)),
        ) = (&entries[0], &entries[1]);
        // The two supports have to be distinct planes that actually meet at an angle.
        if first_normal.dot(*second_normal).abs() > 1.0 - angular {
            continue;
        }
        let Some(first_point) = edge_midpoint(body, *first_edge) else {
            continue;
        };
        let Some(second_point) = edge_midpoint(body, *second_edge) else {
            continue;
        };
        let Some(first_direction) = edge_direction(body, *first_edge) else {
            continue;
        };
        let offset = Vector3::from(second_point) - Vector3::from(first_point);
        let width = (offset - first_direction * offset.dot(first_direction)).length();
        if !width.is_finite() || width <= linear {
            continue;
        }
        let mut support_faces = vec![faces[*first].id, faces[*second].id];
        support_faces.sort_unstable();
        chamfers.push(ChamferFeature {
            angle_rad: (first_bevel + second_bevel) * 0.5,
            width,
            faces: vec![face.id],
            support_faces,
        });
    }
    chamfers
}

// -------------------------------------------------------------------------------------------------
// Planar pockets and protrusions
// -------------------------------------------------------------------------------------------------

/// Whether a face's carrier is a plane parallel (either way) to `normal`.
fn plane_parallel_to(body: &Body, face: &Face, normal: Vector3, angular: f64) -> bool {
    let Some(SurfaceDef::Plane { normal: own, .. }) = body.surface(face.surface) else {
        return false;
    };
    own.normalized()
        .is_some_and(|own| own.dot(normal).abs() >= (angular).cos())
}

/// Planar pockets and protrusions: the planar walls and floor or cap inside an internal loop of a
/// planar support face.
fn recognize_planar_features(
    body: &Body,
    faces: &[&Face],
    users: &BTreeMap<EntityId, Vec<usize>>,
    tolerance: Tolerance,
    scale: f64,
) -> (Vec<PocketFeature>, Vec<BossFeature>) {
    let linear = linear_tolerance(tolerance, scale);
    let angular = angular_tolerance(tolerance);
    let mut pockets = Vec::new();
    let mut bosses = Vec::new();
    let mut seen: BTreeSet<usize> = BTreeSet::new();

    for (support, face) in faces.iter().enumerate() {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let SurfaceDef::Plane { origin, .. } = surface else {
            continue;
        };
        let Some(support_normal) = outward_normal(surface, face.sense, *origin) else {
            continue;
        };
        for (loop_index, loop_) in face.loops.iter().enumerate() {
            // A face written before the flag existed states its holes by the older convention: the
            // first loop bounds it and every loop after it is a hole (`Face::states_holes`).
            let is_hole = if face.states_holes() {
                loop_.internal
            } else {
                loop_index > 0
            };
            if !is_hole {
                continue;
            }
            let mut seeds: Vec<usize> = Vec::new();
            for coedge in &loop_.coedges {
                let Some(list) = users.get(&coedge.edge) else {
                    continue;
                };
                for &other in list {
                    if other != support && !seeds.contains(&other) {
                        seeds.push(other);
                    }
                }
            }
            // A bore's rim is an internal loop too, but its wall is a cylinder: this pass takes it
            // only when every face across the rim is a plane.
            if seeds.is_empty()
                || seeds.iter().any(|&seed| {
                    !matches!(
                        body.surface(faces[seed].surface),
                        Some(SurfaceDef::Plane { .. })
                    )
                })
                || seeds.iter().any(|seed| seen.contains(seed))
            {
                continue;
            }

            let mut component: BTreeSet<usize> = BTreeSet::new();
            let mut queue = seeds.clone();
            let mut broken = false;
            while let Some(current) = queue.pop() {
                if current == support || !component.insert(current) {
                    continue;
                }
                if !matches!(
                    body.surface(faces[current].surface),
                    Some(SurfaceDef::Plane { .. })
                ) {
                    broken = true;
                    break;
                }
                for edge in face_edges(faces[current]) {
                    let Some(list) = users.get(&edge) else {
                        continue;
                    };
                    for &other in list {
                        if other != support && other != current && !component.contains(&other) {
                            queue.push(other);
                        }
                    }
                }
            }
            if broken || component.is_empty() {
                continue;
            }
            // A feature is enclosed by its own rim: every edge of its faces is used by the feature
            // or by the support. A wall that reaches another face has left the depression.
            let enclosed = component.iter().all(|&member| {
                face_edges(faces[member]).iter().all(|edge| {
                    users.get(edge).is_none_or(|list| {
                        list.iter()
                            .all(|&other| other == support || component.contains(&other))
                    })
                })
            });
            if !enclosed {
                continue;
            }

            let parallel: Vec<usize> = component
                .iter()
                .copied()
                .filter(|&member| plane_parallel_to(body, faces[member], support_normal, angular))
                .collect();
            // A pocket has one floor and a protrusion one cap; two would be a cavity open both
            // ways, which this pass does not name.
            if parallel.len() != 1 {
                continue;
            }
            let floor = parallel[0];
            let Some(SurfaceDef::Plane {
                origin: floor_origin,
                ..
            }) = body.surface(faces[floor].surface)
            else {
                continue;
            };
            let signed =
                (Vector3::from(*floor_origin) - Vector3::from(*origin)).dot(support_normal);
            if signed.abs() <= linear {
                continue;
            }

            let all_faces = ids_of(faces, component.iter().copied());
            let walls = ids_of(
                faces,
                component.iter().copied().filter(|&member| member != floor),
            );
            if signed < 0.0 {
                pockets.push(PocketFeature {
                    floor_faces: vec![faces[floor].id],
                    wall_faces: walls,
                    all_faces,
                    depth: -signed,
                });
            } else {
                bosses.push(BossFeature {
                    cap_faces: vec![faces[floor].id],
                    wall_faces: walls,
                    all_faces,
                    height: signed,
                });
            }
            seen.extend(component);
        }
    }
    (pockets, bosses)
}
