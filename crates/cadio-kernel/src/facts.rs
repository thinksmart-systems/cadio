//! Deterministic exact B-Rep geometric fact compiler.
//!
//! Compiles compact, exact analytic facts from a [`Body`] without mesh heuristics:
//! - `planes`: coplanar `SurfaceDef::Plane` faces merged by normal and offset, sorted by area desc.
//! - `cylinders`: coaxial `SurfaceDef::Cylinder` faces classified by `face.sense` into `bore` or
//!   `boss`, reporting exact diameter, axis, center, height, and angular span.
//! - `symmetry`: X/Y/Z mirror-symmetry flags checked against exact bounds and compiled features.
//! - `wall_thickness`: exact `min`, `p01`, and `median` wall thickness via `cadio_kernel::wall`.

use std::f64::consts::TAU;

use cadio_model::{Body, CurveDef, Face, Point3, Sense, SurfaceDef, Tolerance, Vector3};
use serde::{Deserialize, Serialize};

use crate::mass::try_face_area;
use crate::spatial::Aabb3;
use crate::wall::{include_interval, parameter_box, rim_points, wall_distribution};

/// Compact deterministic geometric fact sheet for one exact B-Rep [`Body`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BodyFacts {
    /// Axis-aligned world bounding box `[min, max]`.
    pub bounds: [[f64; 3]; 2],
    /// Merged coplanar planar faces, sorted by area descending.
    pub planes: Vec<PlaneFact>,
    /// Edge-connected coaxial cylindrical faces (`bore` or `boss`), sorted by diameter descending.
    pub cylinders: Vec<CylinderFact>,
    /// Mirror-symmetry flags about the body's bounding-box midplanes (`None` when the body
    /// contains surface types outside the analytic plane/cylinder/sphere symmetry checker).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symmetry: Option<SymmetryFacts>,
    /// Exact wall-thickness distribution summary, when measurable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wall_thickness: Option<WallThicknessSummary>,
}

/// Merged coplanar planar feature extracted from exact `SurfaceDef::Plane` faces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaneFact {
    /// Cardinal orientation (`+x`, `-x`, `+y`, `-y`, `+z`, `-z`) or `oblique`.
    pub orientation: String,
    /// Outward unit normal vector.
    pub normal: [f64; 3],
    /// Signed plane offset `dot(origin, normal)`.
    pub offset: f64,
    /// Total exact surface area of merged coplanar faces.
    pub area: f64,
    /// Area-weighted centroid on the plane.
    pub centroid: [f64; 3],
    /// Extent `[u_span, v_span]` along the plane's local orthonormal basis.
    pub span: [f64; 2],
    /// Number of B-Rep faces merged into this plane fact.
    pub face_count: usize,
}

/// Whether a cylindrical face bounds an internal void (`bore`) or external solid (`boss`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CylinderKind {
    Bore,
    Boss,
}

/// One edge-connected cylindrical wall extracted from exact `SurfaceDef::Cylinder` faces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CylinderFact {
    pub kind: CylinderKind,
    /// Exact diameter (`2 * radius`).
    pub diameter: f64,
    /// Exact radius.
    pub radius: f64,
    /// Canonicalized unit cylinder axis.
    pub axis: [f64; 3],
    /// Midpoint along the cylinder axis between its axial bounds.
    pub center: [f64; 3],
    /// Axial height between minimum and maximum projection along `axis`.
    pub height: f64,
    /// Total angular sweep in radians (clamped to `<= 2*pi`).
    pub angular_span: f64,
    /// Total trimmed wall area, unavailable if any patch could not be measured.
    pub area: Option<f64>,
    /// Number of B-Rep faces merged into this cylinder fact.
    pub face_count: usize,
}

/// Mirror-symmetry flags about the body's bounding-box midplanes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymmetryFacts {
    pub x: bool,
    pub y: bool,
    pub z: bool,
}

/// Exact wall-thickness percentiles.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WallThicknessSummary {
    pub min: f64,
    pub p01: f64,
    pub median: f64,
}

/// Compile exact geometric facts from `body`.
pub fn compile_body_facts(body: &Body, tolerance: Tolerance) -> BodyFacts {
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    let bounds = compute_tight_body_bounds(body, &faces, tolerance)
        .map(|b| {
            [
                [
                    clean_scalar(b.min.x),
                    clean_scalar(b.min.y),
                    clean_scalar(b.min.z),
                ],
                [
                    clean_scalar(b.max.x),
                    clean_scalar(b.max.y),
                    clean_scalar(b.max.z),
                ],
            ]
        })
        .unwrap_or([[0.0; 3], [0.0; 3]]);

    let planes = compile_planes(body, &faces, tolerance);
    let cylinders = compile_cylinders(body, &faces, tolerance);
    let symmetry = compute_symmetry(body, &bounds, &planes, &cylinders, tolerance);
    let wall_thickness = compute_wall_summary(body, tolerance);

    BodyFacts {
        bounds,
        planes,
        cylinders,
        symmetry,
        wall_thickness,
    }
}

/// Tight geometric bounding box for fact reporting (no broad-phase inflation).
pub(crate) fn compute_tight_body_bounds(
    body: &Body,
    faces: &[&Face],
    tolerance: Tolerance,
) -> Option<Aabb3> {
    use crate::surface_eval::SurfaceEval;

    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut any = false;
    let mut push = |p: Point3| {
        if p.x.is_finite() && p.y.is_finite() && p.z.is_finite() {
            any = true;
            min[0] = min[0].min(p.x);
            min[1] = min[1].min(p.y);
            min[2] = min[2].min(p.z);
            max[0] = max[0].max(p.x);
            max[1] = max[1].max(p.y);
            max[2] = max[2].max(p.z);
        }
    };

    for face in faces {
        if let Some(cap) = crate::classify::Cap::of(body, face) {
            for [x, y, z] in cap.bounds() {
                push(Point3::new(x, y, z));
            }
            continue;
        }
        for p in rim_points(body, face, 32) {
            push(p);
        }
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        match surface {
            SurfaceDef::Plane { .. } => {}
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => {
                // If this cylindrical face covers a full 2*pi revolution, include exact analytic
                // cardinal extrema along X/Y/Z at both axial endpoints.
                let ((u0, u1), _) = parameter_box(body, face, surface, tolerance);
                if (u1 - u0).abs() >= TAU - 1e-4
                    && let Some(unit_axis) = axis.normalized()
                {
                    let pts = rim_points(body, face, 16);
                    let mut z_min = f64::INFINITY;
                    let mut z_max = f64::NEG_INFINITY;
                    for p in &pts {
                        let z = dot(Vector3::from(*p) - Vector3::from(*origin), unit_axis);
                        z_min = z_min.min(z);
                        z_max = z_max.max(z);
                    }
                    if z_min.is_finite() && z_max.is_finite() {
                        let rx = radius * (1.0 - unit_axis.x * unit_axis.x).max(0.0).sqrt();
                        let ry = radius * (1.0 - unit_axis.y * unit_axis.y).max(0.0).sqrt();
                        let rz = radius * (1.0 - unit_axis.z * unit_axis.z).max(0.0).sqrt();
                        for z in [z_min, z_max] {
                            let c = Vector3::from(*origin) + unit_axis * z;
                            push(Point3::new(c.x - rx, c.y - ry, c.z - rz));
                            push(Point3::new(c.x + rx, c.y + ry, c.z + rz));
                        }
                    }
                }
            }
            SurfaceDef::Sphere { centre, radius } => {
                // Include every cardinal sphere extremum that lies inside the trimmed face so
                // full spheres and hemispheres with equatorial rims get exact analytic bounds.
                let cardinals = [
                    Point3::new(centre.x + radius, centre.y, centre.z),
                    Point3::new(centre.x - radius, centre.y, centre.z),
                    Point3::new(centre.x, centre.y + radius, centre.z),
                    Point3::new(centre.x, centre.y - radius, centre.z),
                    Point3::new(centre.x, centre.y, centre.z + radius),
                    Point3::new(centre.x, centre.y, centre.z - radius),
                ];
                for p in cardinals {
                    if let Some((u, v)) = surface.invert(p, face.domain, tolerance.linear())
                        && crate::wall::in_face(body, face, (u, v), tolerance)
                    {
                        push(p);
                    }
                }
            }
            _ => {
                // A cut can leave the support's full domain on a much smaller face.
                // Its rims above and only the retained interior contribute to the box.
                let range @ ((u0, u1), (v0, v1)) = parameter_box(body, face, surface, tolerance);
                let full = crate::wall::is_seam_full_face(body, face, surface, range);
                let trim = crate::classify::PreparedFaceTrim::new(body, face, tolerance);
                const GRID: usize = 12;
                for iu in 0..=GRID {
                    let u = u0 + (u1 - u0) * (iu as f64) / (GRID as f64);
                    for iv in 0..=GRID {
                        let v = v0 + (v1 - v0) * (iv as f64) / (GRID as f64);
                        if full || trim.as_ref().is_some_and(|t| t.contains_uv((u, v))) {
                            push(surface.eval(u, v).point);
                        }
                    }
                }
            }
        }
    }

    any.then_some(Aabb3::new(
        Point3::new(min[0], min[1], min[2]),
        Point3::new(max[0], max[1], max[2]),
    ))
}

struct PlaneAccum {
    normal: Vector3,
    offset: f64,
    area: f64,
    centroid_sum: Vector3,
    points: Vec<Point3>,
    face_count: usize,
}

fn compile_planes(body: &Body, faces: &[&Face], tolerance: Tolerance) -> Vec<PlaneFact> {
    let linear_tol = tolerance.linear().max(1e-6);
    let angular_tol = 1e-6;
    let mut groups: Vec<PlaneAccum> = Vec::new();

    for face in faces {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let SurfaceDef::Plane { origin, normal } = surface else {
            continue;
        };
        let Some(unit) = normal.normalized() else {
            continue;
        };
        let outward = match face.sense {
            Sense::Forward => unit,
            Sense::Reversed => Vector3::new(-unit.x, -unit.y, -unit.z),
        };
        let offset = dot(Vector3::from(*origin), outward);
        let Ok(area) = try_face_area(body, face, surface) else {
            continue;
        };
        let area = area.max(0.);
        let pts = rim_points(body, face, 8);
        let centroid = planar_face_area_centroid(body, face, *origin, outward)
            .unwrap_or_else(|| average_point(&pts).unwrap_or(*origin));

        if let Some(group) = groups.iter_mut().find(|g| {
            dot(g.normal, outward) > 1.0 - angular_tol && (g.offset - offset).abs() <= linear_tol
        }) {
            group.area += area;
            group.centroid_sum = group.centroid_sum + Vector3::from(centroid) * area;
            group.points.extend(pts);
            group.face_count += 1;
        } else {
            groups.push(PlaneAccum {
                normal: outward,
                offset,
                area,
                centroid_sum: Vector3::from(centroid) * area,
                points: pts,
                face_count: 1,
            });
        }
    }

    let mut out: Vec<PlaneFact> = groups
        .into_iter()
        .map(|g| {
            let centroid_v = if g.area > 0.0 {
                g.centroid_sum * (1.0 / g.area)
            } else {
                average_point(&g.points)
                    .map(Vector3::from)
                    .unwrap_or(Vector3::new(0.0, 0.0, 0.0))
            };
            let (u, v) = ortho_basis(g.normal);
            let span = planar_span(&g.points, u, v);
            PlaneFact {
                orientation: classify_orientation(g.normal),
                normal: clean_vec(g.normal),
                offset: clean_scalar(g.offset),
                area: clean_scalar(g.area),
                centroid: clean_vec(centroid_v),
                span: [clean_scalar(span[0]), clean_scalar(span[1])],
                face_count: g.face_count,
            }
        })
        .collect();

    // Deterministic ordering: area descending, then orientation, then offset.
    out.sort_by(|a, b| {
        b.area
            .total_cmp(&a.area)
            .then_with(|| a.orientation.cmp(&b.orientation))
            .then_with(|| a.offset.total_cmp(&b.offset))
    });
    out
}

struct CylinderAccum {
    kind: CylinderKind,
    radius: f64,
    axis: Vector3,
    anchor: Point3,
    z_min: f64,
    z_max: f64,
    angles: (f64, f64),
    area: Option<f64>,
    face_count: usize,
}

fn compile_cylinders(body: &Body, faces: &[&Face], tolerance: Tolerance) -> Vec<CylinderFact> {
    let linear_tol = tolerance.linear().max(1e-6);
    let angular_tol = 1e-6;
    let mut walls = Vec::new();
    let mut patches = Vec::new();

    for face in faces {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } = surface
        else {
            continue;
        };
        let Some(unit_axis) = axis.normalized() else {
            continue;
        };
        let canon_axis = canonicalize_axis(unit_axis);
        let kind = match face.sense {
            Sense::Reversed => CylinderKind::Bore,
            Sense::Forward => CylinderKind::Boss,
        };
        // Anchor point is the projection of `origin` onto the plane through world origin
        // perpendicular to `canon_axis`, making coaxiality checks exact and order-independent.
        let origin_v = Vector3::from(*origin);
        let anchor_v = origin_v - canon_axis * dot(origin_v, canon_axis);
        let anchor = Point3::new(anchor_v.x, anchor_v.y, anchor_v.z);

        let pts = rim_points(body, face, 16);
        let (mut z_min, mut z_max) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &pts {
            let z = dot(Vector3::from(*p), canon_axis);
            z_min = z_min.min(z);
            z_max = z_max.max(z);
        }
        if !z_min.is_finite() || !z_max.is_finite() {
            let z0 = dot(origin_v, canon_axis);
            z_min = z0;
            z_max = z0;
        }
        let ((u0, u1), _) = parameter_box(body, face, surface, tolerance);
        // CurveDef::basis negates the first radial direction and retains
        // the second when the cylinder axis flips. Use one angular chart.
        let angles = if (u1 - u0).abs() <= 1e-9 {
            (0., TAU)
        } else if dot(unit_axis, canon_axis) < 0. {
            (std::f64::consts::PI - u1, std::f64::consts::PI - u0)
        } else {
            (u0, u1)
        };
        walls.push(*face);
        patches.push(Some(CylinderAccum {
            kind,
            radius: *radius,
            axis: canon_axis,
            anchor,
            z_min,
            z_max,
            angles,
            area: try_face_area(body, face, surface)
                .ok()
                .filter(|a| a.is_finite() && *a > 0.0),
            face_count: 1,
        }));
    }

    // Equal supporting cylinders can belong to opposite blind holes or to
    // lands separated by a groove. Only cross an edge shared by both walls.
    let users = crate::dfm::edge_users(&walls);
    let mut out = Vec::new();
    for seed in 0..walls.len() {
        let Some(mut group) = patches[seed].take() else {
            continue;
        };
        let mut pending = vec![seed];
        while let Some(index) = pending.pop() {
            let neighbours = walls[index]
                .loops
                .iter()
                .flat_map(|rim| &rim.coedges)
                .flat_map(|edge| &users[&edge.edge]);
            for &(next, _) in neighbours {
                let Some(patch) = patches[next].take_if(|p| {
                    p.kind == group.kind
                        && (p.radius - group.radius).abs() <= linear_tol
                        && dot(p.axis, group.axis).abs() > 1.0 - angular_tol
                        && distance(p.anchor, group.anchor) <= linear_tol
                }) else {
                    continue;
                };
                group.z_min = group.z_min.min(patch.z_min);
                group.z_max = group.z_max.max(patch.z_max);
                // Axial splits cover the same arc. Circumferential splits
                // extend it, including when they meet at the periodic seam.
                include_interval(&mut group.angles, patch.angles, Some(TAU));
                group.area = group.area.zip(patch.area).map(|(a, b)| a + b);
                group.face_count += 1;
                pending.push(next);
            }
        }
        let z_mid = 0.5 * (group.z_min + group.z_max);
        let center = Vector3::from(group.anchor) + group.axis * z_mid;
        out.push(CylinderFact {
            kind: group.kind,
            diameter: clean_scalar(2.0 * group.radius),
            radius: clean_scalar(group.radius),
            axis: clean_vec(group.axis),
            center: clean_vec(center),
            height: clean_scalar((group.z_max - group.z_min).max(0.0)),
            angular_span: clean_scalar((group.angles.1 - group.angles.0).min(TAU)),
            area: group.area.filter(|a| a.is_finite()).map(clean_scalar),
            face_count: group.face_count,
        });
    }

    out.sort_by(|a, b| {
        b.diameter
            .total_cmp(&a.diameter)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.center[0].total_cmp(&b.center[0]))
            .then_with(|| a.center[1].total_cmp(&b.center[1]))
            .then_with(|| a.center[2].total_cmp(&b.center[2]))
    });
    out
}

fn compute_symmetry(
    body: &Body,
    bounds: &[[f64; 3]; 2],
    planes: &[PlaneFact],
    cylinders: &[CylinderFact],
    tolerance: Tolerance,
) -> Option<SymmetryFacts> {
    let mut has_faces = false;
    let mut spheres: Vec<([f64; 3], f64)> = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            has_faces = true;
            let surface = body.surface(face.surface)?;
            match surface {
                SurfaceDef::Plane { .. } | SurfaceDef::Cylinder { .. } => {}
                SurfaceDef::Sphere { centre, radius } => {
                    spheres.push(([centre.x, centre.y, centre.z], *radius));
                }
                _ => return None,
            }
        }
    }
    if !has_faces {
        return None;
    }
    let mid = [
        0.5 * (bounds[0][0] + bounds[1][0]),
        0.5 * (bounds[0][1] + bounds[1][1]),
        0.5 * (bounds[0][2] + bounds[1][2]),
    ];
    let scale = ((bounds[1][0] - bounds[0][0]).abs())
        .max((bounds[1][1] - bounds[0][1]).abs())
        .max((bounds[1][2] - bounds[0][2]).abs())
        .max(1.0);
    let tol = (tolerance.linear() * 10.0).max(scale * 1e-4);

    Some(SymmetryFacts {
        x: is_mirror_symmetric(body, 0, mid[0], planes, cylinders, &spheres, tol),
        y: is_mirror_symmetric(body, 1, mid[1], planes, cylinders, &spheres, tol),
        z: is_mirror_symmetric(body, 2, mid[2], planes, cylinders, &spheres, tol),
    })
}

fn is_mirror_symmetric(
    body: &Body,
    axis_idx: usize,
    mid: f64,
    planes: &[PlaneFact],
    cylinders: &[CylinderFact],
    spheres: &[([f64; 3], f64)],
    tol: f64,
) -> bool {
    let mirror_pt = |p: [f64; 3]| -> [f64; 3] {
        let mut out = p;
        out[axis_idx] = 2.0 * mid - out[axis_idx];
        out
    };
    let mirror_dir = |d: [f64; 3]| -> [f64; 3] {
        let mut out = d;
        out[axis_idx] = -out[axis_idx];
        out
    };

    for p in planes {
        let mn = mirror_dir(p.normal);
        let mc = mirror_pt(p.centroid);
        let mirrored_offset = p.offset - 2.0 * p.normal[axis_idx] * mid;
        let area_tol = (p.area * 1e-3).max(tol * tol);
        let matched = planes.iter().any(|q| {
            (q.area - p.area).abs() <= area_tol
                && (q.normal[0] - mn[0]).abs() <= 1e-4
                && (q.normal[1] - mn[1]).abs() <= 1e-4
                && (q.normal[2] - mn[2]).abs() <= 1e-4
                && (q.offset - mirrored_offset).abs() <= tol * 10.0
                && dist3(q.centroid, mc) <= tol * 10.0
        });
        if !matched {
            return false;
        }
    }

    for c in cylinders {
        let mc = mirror_pt(c.center);
        let ma = mirror_dir(c.axis);
        let matched = cylinders.iter().any(|q| {
            q.kind == c.kind
                && (q.radius - c.radius).abs() <= tol
                && (q.height - c.height).abs() <= tol * 10.0
                && dist3(q.center, mc) <= tol * 10.0
                && (dot3(q.axis, ma).abs() > 1.0 - 1e-4)
        });
        if !matched {
            return false;
        }
    }

    for (centre, radius) in spheres {
        let mc = mirror_pt(*centre);
        let matched = spheres
            .iter()
            .any(|(qc, qr)| (qr - radius).abs() <= tol && dist3(*qc, mc) <= tol * 10.0);
        if !matched {
            return false;
        }
    }

    // Verify reflected B-Rep vertices (excluding pure seam edges that appear twice in a face
    // loop and closed full-circle rims) match existing vertices so sheared/Z-shaped trimmed
    // regions cannot pass as symmetric while symmetric cylinders are not penalized by seam placement.
    let mut non_seam_vertices: Vec<[f64; 3]> = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            let mut edge_counts: std::collections::BTreeMap<cadio_model::EntityId, usize> =
                std::collections::BTreeMap::new();
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    *edge_counts.entry(coedge.edge).or_insert(0) += 1;
                }
            }
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if edge_counts.get(&coedge.edge).copied().unwrap_or(0) > 1 {
                        continue;
                    }
                    let Some(edge) = body.edge(coedge.edge) else {
                        continue;
                    };
                    if let Some(CurveDef::Circle { span, .. }) = body.curve(edge.curve)
                        && (span.abs() - TAU).abs() <= 1e-4
                    {
                        continue;
                    }
                    for vid in edge.vertices {
                        if let Some(v) = body.vertex(vid) {
                            non_seam_vertices.push([v.point.x, v.point.y, v.point.z]);
                        }
                    }
                }
            }
        }
    }
    for v in &non_seam_vertices {
        let mv = mirror_pt(*v);
        if !non_seam_vertices
            .iter()
            .any(|q| dist3(*q, mv) <= tol * 10.0)
        {
            return false;
        }
    }

    true
}

fn compute_wall_summary(body: &Body, tolerance: Tolerance) -> Option<WallThicknessSummary> {
    let (min_val, p01, median) = wall_distribution(body, tolerance).ok()?;
    if !min_val.is_finite() || min_val <= 0.0 {
        return None;
    }
    Some(WallThicknessSummary {
        min: clean_scalar(min_val),
        p01: clean_scalar(p01),
        median: clean_scalar(median),
    })
}

fn classify_orientation(n: Vector3) -> String {
    const EPS: f64 = 1e-6;
    if n.x > 1.0 - EPS {
        "+x".to_owned()
    } else if n.x < -1.0 + EPS {
        "-x".to_owned()
    } else if n.y > 1.0 - EPS {
        "+y".to_owned()
    } else if n.y < -1.0 + EPS {
        "-y".to_owned()
    } else if n.z > 1.0 - EPS {
        "+z".to_owned()
    } else if n.z < -1.0 + EPS {
        "-z".to_owned()
    } else {
        "oblique".to_owned()
    }
}

fn canonicalize_axis(a: Vector3) -> Vector3 {
    const EPS: f64 = 1e-9;
    let flip = if a.x.abs() > EPS {
        a.x < 0.0
    } else if a.y.abs() > EPS {
        a.y < 0.0
    } else {
        a.z < 0.0
    };
    if flip {
        Vector3::new(-a.x, -a.y, -a.z)
    } else {
        a
    }
}

fn ortho_basis(n: Vector3) -> (Vector3, Vector3) {
    let helper = if n.z.abs() < 0.9 {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let u = cross(helper, n)
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    let v = cross(n, u)
        .normalized()
        .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
    (u, v)
}

fn planar_span(points: &[Point3], u: Vector3, v: Vector3) -> [f64; 2] {
    if points.is_empty() {
        return [0.0, 0.0];
    }
    let (mut u_min, mut u_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut v_min, mut v_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in points {
        let pv = Vector3::from(*p);
        let pu = dot(pv, u);
        let pv_coord = dot(pv, v);
        u_min = u_min.min(pu);
        u_max = u_max.max(pu);
        v_min = v_min.min(pv_coord);
        v_max = v_max.max(pv_coord);
    }
    [(u_max - u_min).max(0.0), (v_max - v_min).max(0.0)]
}

fn average_point(points: &[Point3]) -> Option<Point3> {
    if points.is_empty() {
        return None;
    }
    let mut sum = [0.0f64; 3];
    for p in points {
        sum[0] += p.x;
        sum[1] += p.y;
        sum[2] += p.z;
    }
    let inv = 1.0 / (points.len() as f64);
    Some(Point3::new(sum[0] * inv, sum[1] * inv, sum[2] * inv))
}

/// Exact Green's-theorem area centroid for a planar face (outer loop minus inner hole loops).
fn planar_face_area_centroid(
    body: &Body,
    face: &Face,
    origin: Point3,
    outward: Vector3,
) -> Option<Point3> {
    let (u, v) = ortho_basis(outward);
    let origin_v = Vector3::from(origin);
    let mut total_area = 0.0f64;
    let mut total_mu = 0.0f64;
    let mut total_mv = 0.0f64;

    for (loop_idx, loop_) in face.loops.iter().enumerate() {
        let mut ring: Vec<[f64; 2]> = Vec::new();
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let steps = match curve {
                CurveDef::Line { .. } => 1usize,
                _ => 64usize,
            };
            for step in 0..steps {
                let t = step as f64 / steps as f64;
                let t = if coedge.sense == Sense::Reversed {
                    1.0 - t
                } else {
                    t
                };
                let d = Vector3::from(curve.point_at(t)) - origin_v;
                ring.push([dot(d, u), dot(d, v)]);
            }
        }
        if ring.len() < 3 {
            continue;
        }
        let mut a2 = 0.0f64;
        let mut mu6 = 0.0f64;
        let mut mv6 = 0.0f64;
        for i in 0..ring.len() {
            let p0 = ring[i];
            let p1 = ring[(i + 1) % ring.len()];
            let cross_term = p0[0] * p1[1] - p1[0] * p0[1];
            a2 += cross_term;
            mu6 += (p0[0] + p1[0]) * cross_term;
            mv6 += (p0[1] + p1[1]) * cross_term;
        }
        if a2.abs() <= 1e-18 {
            continue;
        }
        let orient = if a2 >= 0.0 { 1.0 } else { -1.0 };
        let loop_sign = if loop_idx == 0 { 1.0 } else { -1.0 };
        total_area += loop_sign * (0.5 * a2.abs());
        total_mu += loop_sign * orient * (mu6 / 6.0);
        total_mv += loop_sign * orient * (mv6 / 6.0);
    }

    if total_area.abs() <= 1e-12 {
        return None;
    }
    let uc = total_mu / total_area;
    let vc = total_mv / total_area;
    let c = origin_v + u * uc + v * vc;
    Some(Point3::new(c.x, c.y, c.z))
}

fn clean_scalar(v: f64) -> f64 {
    if v.abs() < 1e-12 { 0.0 } else { v }
}

fn clean_vec(v: Vector3) -> [f64; 3] {
    [clean_scalar(v.x), clean_scalar(v.y), clean_scalar(v.z)]
}

fn dot(a: Vector3, b: Vector3) -> f64 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vector3, b: Vector3) -> Vector3 {
    Vector3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

fn distance(a: Point3, b: Point3) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boolean::{Hole, cut_through_hole};
    use crate::capability::Limit;
    use crate::extrude::extrude;
    use cadio_model::Profile;

    #[test]
    fn bored_plate_reports_exact_planes_and_bore_diameter() {
        let tol = Tolerance::default();
        let plate = extrude(
            &Profile::rectangle(20.0, 10.0),
            Limit::offset(2.0),
            Limit::offset(2.0),
            tol,
        )
        .expect("extrude plate")
        .translated([0.0, 0.0, 2.0]);
        let bored = cut_through_hole(
            &plate,
            Hole {
                centre_x: 0.0,
                centre_y: 0.0,
                radius: 3.0,
            },
        )
        .expect("cut through bore");

        let facts = compile_body_facts(&bored, tol);
        assert!(
            facts
                .planes
                .iter()
                .any(|p| p.orientation == "+z" && (p.offset - 4.0).abs() < 1e-9),
            "expected +z plane at offset 4.0, got {:?}",
            facts.planes
        );
        assert!(
            facts
                .planes
                .iter()
                .any(|p| p.orientation == "-z" && p.offset.abs() < 1e-9),
            "expected -z plane at offset 0.0, got {:?}",
            facts.planes
        );
        assert_eq!(facts.cylinders.len(), 1, "expected 1 merged bore cylinder");
        let bore = &facts.cylinders[0];
        assert_eq!(bore.kind, CylinderKind::Bore);
        assert!((bore.diameter - 6.0).abs() < 1e-9);
        assert_eq!(bore.axis, [0.0, 0.0, 1.0]);
        assert!((bore.height - 4.0).abs() < 1e-9);
        assert!((bore.area.expect("bore area") - TAU * 3.0 * 4.0).abs() < 1e-9);
        let sym = facts.symmetry.expect("symmetry facts");
        assert!(sym.x && sym.y && sym.z);
        let wall = facts.wall_thickness.expect("wall thickness summary");
        assert!(
            (wall.min - 2.0).abs() < 1e-6,
            "min wall around r=3 bore in 10mm plate is 2.0, got {}",
            wall.min
        );
        // Verify area-weighted median wall thickness on a 20x10x4 solid plate is 4.0 (not 7.0).
        let plate_facts = compile_body_facts(&plate, tol);
        let plate_wall = plate_facts.wall_thickness.expect("plate wall");
        assert!((plate_wall.min - 4.0).abs() < 1e-6);
        assert!((plate_wall.median - 4.0).abs() < 1e-6);
    }

    #[test]
    fn off_center_bore_breaks_x_symmetry() {
        let tol = Tolerance::default();
        let plate = extrude(
            &Profile::rectangle(20.0, 10.0),
            Limit::offset(2.0),
            Limit::offset(2.0),
            tol,
        )
        .expect("extrude plate")
        .translated([0.0, 0.0, 2.0]);
        let bored = cut_through_hole(
            &plate,
            Hole {
                centre_x: 3.0,
                centre_y: 0.0,
                radius: 2.0,
            },
        )
        .expect("cut off-center bore");

        let facts = compile_body_facts(&bored, tol);
        let sym = facts.symmetry.expect("symmetry facts");
        assert!(!sym.x, "off-center bore must break X symmetry");
        assert!(sym.y, "bore centered in Y preserves Y symmetry");
        assert!(sym.z, "through-bore preserves Z symmetry");
        // Off-center bore at x=3, r=2 shifts top +z face area centroid to negative X:
        // (0 * 200 - 3 * pi * 4) / (200 - pi * 4).
        let top = facts
            .planes
            .iter()
            .find(|p| p.orientation == "+z")
            .expect("+z plane");
        let hole_area = std::f64::consts::PI * 4.0;
        let expected_x = (-3.0 * hole_area) / (200.0 - hole_area);
        assert!(
            (top.centroid[0] - expected_x).abs() < 1e-3,
            "expected off-center bored cap centroid x={expected_x}, got {}",
            top.centroid[0]
        );
    }

    #[test]
    fn trapezoid_planar_face_reports_exact_area_centroid() {
        let tol = Tolerance::default();
        let profile = Profile::polyline(&[
            cadio_model::Point2::new(0.0, 0.0),
            cadio_model::Point2::new(4.0, 0.0),
            cadio_model::Point2::new(2.0, 2.0),
            cadio_model::Point2::new(0.0, 2.0),
        ])
        .expect("trapezoid polyline");
        let prism = extrude(&profile, Limit::offset(1.0), Limit::offset(1.0), tol)
            .expect("extrude trapezoid");
        let facts = compile_body_facts(&prism, tol);
        let top = facts
            .planes
            .iter()
            .find(|p| p.orientation == "+z")
            .expect("+z cap");
        assert!(
            (top.centroid[0] - 14.0 / 9.0).abs() < 1e-9
                && (top.centroid[1] - 8.0 / 9.0).abs() < 1e-9,
            "expected trapezoid area centroid (14/9, 8/9), got {:?}",
            top.centroid
        );
    }

    #[test]
    fn z_shaped_extrusion_is_not_mirror_symmetric_in_x_or_y() {
        let tol = Tolerance::default();
        let profile = Profile::polyline(&[
            cadio_model::Point2::new(0.0, 0.0),
            cadio_model::Point2::new(2.0, 0.0),
            cadio_model::Point2::new(2.0, 1.0),
            cadio_model::Point2::new(3.0, 1.0),
            cadio_model::Point2::new(3.0, 2.0),
            cadio_model::Point2::new(1.0, 2.0),
            cadio_model::Point2::new(1.0, 1.0),
            cadio_model::Point2::new(0.0, 1.0),
        ])
        .expect("z-shape polyline");
        let prism = extrude(&profile, Limit::offset(1.0), Limit::offset(1.0), tol)
            .expect("extrude z-shape");
        let facts = compile_body_facts(&prism, tol);
        let sym = facts.symmetry.expect("symmetry facts");
        assert!(!sym.x, "Z-shape is not X mirror symmetric");
        assert!(!sym.y, "Z-shape is not Y mirror symmetric");
        assert!(sym.z, "Z-shape extrusion is Z mirror symmetric");
    }

    #[test]
    fn cylinder_facts_report_tight_unpadded_bounds() {
        let tol = Tolerance::default();
        let cyl = extrude(
            &Profile::circle(1.0),
            Limit::offset(1.0),
            Limit::offset(1.0),
            tol,
        )
        .expect("extrude unit cylinder");
        let facts = compile_body_facts(&cyl, tol);
        assert!(
            (facts.bounds[0][0] - (-1.0)).abs() < 1e-9
                && (facts.bounds[0][1] - (-1.0)).abs() < 1e-9
                && (facts.bounds[0][2] - (-1.0)).abs() < 1e-9
                && (facts.bounds[1][0] - 1.0).abs() < 1e-9
                && (facts.bounds[1][1] - 1.0).abs() < 1e-9
                && (facts.bounds[1][2] - 1.0).abs() < 1e-9,
            "cylinder bounds must be tight [[-1,-1,-1],[1,1,1]], got {:?}",
            facts.bounds
        );
        let sym = facts.symmetry.expect("symmetry facts");
        assert!(
            sym.x && sym.y && sym.z,
            "centered cylinder must be symmetric on all axes despite axial seam, got {:?}",
            sym
        );
    }
}
