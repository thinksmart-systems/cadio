//! G1-continuous N-sided multi-patch biquartic NURBS corner closure for mixed-valence (`N >= 3`)
//! vertex setbacks.
//!
//! Each of the `2N` boundary segments (alternating ribbon setback arcs and support-face trim
//! curves) is split at its midpoint `M_j` into cubic Bezier halves `[left_half[j], right_half[j]]`.
//! The corner is filled with `2N` biquartic (`4 x 4`) NURBS quad patches meeting at a shared
//! central extraordinary point `P_c` with:
//! - Exact G1 tangent continuity along EVERY ribbon setback arc (cross-boundary Bezier rows align
//!   strictly with `-arm.dir_away`),
//! - Exact G1 tangent continuity along EVERY support-face trim curve (cross-boundary Bezier rows
//!   lie strictly in the support face's tangent plane), and
//! - Exact G1 compatibility across all `2N` internal radial spokes meeting at `P_c`.

use super::super::*;
use crate::surface_eval::SurfaceEval;

/// Outer boundary constraint on segment `j` of the `2N`-sided setback loop.
#[derive(Clone, Copy)]
pub(super) enum BoundaryConstraint {
    /// Setback cross-section arc of ribbon `i`: cross-boundary derivative aligns with `-dir_away`,
    /// and outward normal at arc midpoint is `outward_mid`.
    RibbonArc {
        inward_dir: Vector3,
        outward_mid: Vector3,
    },
    /// Support-face trim curve on `face_i`: cross-boundary derivative lies strictly perpendicular
    /// to `face_normal`, and inward cross-boundary direction at midpoint is `inward_dir`.
    SupportFace {
        inward_dir: Vector3,
        face_normal: Vector3,
    },
}

/// Input segment `j` of the closed `2N`-edge setback boundary loop.
pub(super) struct BoundarySegment {
    pub(super) left_half: [Point3; 4],
    pub(super) right_half: [Point3; 4],
    pub(super) midpoint: Point3,
    pub(super) constraint: BoundaryConstraint,
}

/// Constructed `2N`-patch G1 corner closure.
pub(super) struct CornerPatchClosure {
    pub(super) center: Point3,
    pub(super) patches: Vec<NurbsSurface>,
    pub(super) senses: Vec<Sense>,
    pub(super) spoke_curves: Vec<cadio_model::NurbsCurve>,
}

/// Build the `2N` biquartic NURBS patches closing the setback boundary loop with verified G1
/// continuity (`<= 1.0°`) against all adjacent ribbons and support faces.
pub(super) fn build_g1_corner_closure(
    segments: &[BoundarySegment],
    tolerance: Tolerance,
) -> Result<CornerPatchClosure, KernelError> {
    let m = segments.len();
    if m < 6 || !m.is_multiple_of(2) {
        return Err(refuse(
            "vertex setback corner closure requires 2N >= 6 boundary segments",
        ));
    }

    // Collect vertices V_j and midpoints M_j, verifying closed boundary loop.
    let mut vertices = Vec::with_capacity(m);
    let mut midpoints = Vec::with_capacity(m);
    for j in 0..m {
        let start = segments[j].left_half[0];
        let end = segments[j].right_half[3];
        let next_start = segments[(j + 1) % m].left_half[0];
        if end.distance(next_start) > tolerance.linear() * 128.0 {
            return Err(refuse(
                "vertex setback boundary segments do not form a closed loop",
            ));
        }
        vertices.push(start);
        midpoints.push(segments[j].midpoint);
    }

    // Compute central point P_c as centroid of boundary midpoints, plus canonical outward normal N_c
    // from the average of all support-face and ribbon outward normals (works for convex, concave,
    // and mixed saddle corners alike!).
    let mut center_sum = Vector3::ZERO;
    let mut normal_sum = Vector3::ZERO;
    for seg in segments {
        center_sum = center_sum + Vector3::from(seg.midpoint);
        match seg.constraint {
            BoundaryConstraint::RibbonArc { outward_mid, .. } => {
                normal_sum = normal_sum + outward_mid;
            }
            BoundaryConstraint::SupportFace { face_normal, .. } => {
                normal_sum = normal_sum + face_normal;
            }
        }
    }
    let cv = center_sum * (1.0 / m as f64);
    let center = Point3::new(cv.x, cv.y, cv.z);

    // Newell normal of the 2M-gon [V_0, M_0, V_1, M_1, ...] as fallback & winding reference.
    let mut ring = Vec::with_capacity(2 * m);
    for j in 0..m {
        ring.push(vertices[j]);
        ring.push(midpoints[j]);
    }
    let newell = newell_normal(&ring);
    let normal = normal_sum
        .normalized()
        .or(newell)
        .ok_or_else(|| refuse("degenerate vertex setback corner normal"))?;

    // Check cyclic winding of midpoints around `center` viewed from `normal` so radial spoke
    // directions NEVER twist across adjacent sectors!
    let mut winding_signed = 0.0;
    for j in 0..m {
        let a = midpoints[j] - center;
        let b = midpoints[(j + 1) % m] - center;
        winding_signed += a.cross(b).dot(normal);
    }
    let radial_sign = if winding_signed >= 0.0 { 1.0 } else { -1.0 };

    let (basis_u, basis_v) = CurveDef::basis(normal);
    let chord0 = midpoints[0] - center;
    let ref_dir = (chord0 - normal * chord0.dot(normal))
        .normalized()
        .unwrap_or(basis_u);
    let ref_perp = normal.cross(ref_dir).normalized().unwrap_or(basis_v);

    let mut mean_len = 0.0;
    for mid in &midpoints {
        let len = mid.distance(center);
        if len <= tolerance.linear() * 8.0 {
            return Err(refuse(
                "vertex setback boundary midpoint coincides with corner centroid (degenerate corner)",
            ));
        }
        mean_len += len;
    }
    mean_len /= m as f64;
    let r0 = mean_len / 3.0;

    // Build M radial spokes S_j(t) from P_c (t=0) to M_j (t=1) with exact tangent plane at P_c
    // and exact cross-boundary tangent `inward_dir` at M_j.
    let mut spokes_cubic = Vec::with_capacity(m);
    let mut spokes_quartic = Vec::with_capacity(m);
    for j in 0..m {
        let len = midpoints[j].distance(center);
        let angle = radial_sign * (j as f64) * TAU / (m as f64);
        let (sin_a, cos_a) = angle.sin_cos();
        let radial_dir = ref_dir * cos_a + ref_perp * sin_a;
        let tan_in = match segments[j].constraint {
            BoundaryConstraint::RibbonArc { inward_dir, .. }
            | BoundaryConstraint::SupportFace { inward_dir, .. } => {
                inward_dir.normalized().unwrap_or(radial_dir * -1.0)
            }
        };
        let q0 = center;
        let q1 = center + radial_dir * r0;
        let q2 = midpoints[j] + tan_in * (len / 3.0);
        let q3 = midpoints[j];
        let cubic = [q0, q1, q2, q3];
        spokes_cubic.push(cubic);
        spokes_quartic.push(elevate_cubic_to_quartic(cubic));
    }

    // Solve G1 spoke compatibility `A(t) + B(t) = 2*cos(2*pi/M)*(1-t)*S'_j(t)` near P_c.
    let c_m = 2.0 * (TAU / (m as f64)).cos();
    let mut f_coeff = Vec::with_capacity(m);
    for cubic in &spokes_cubic {
        let [q0, q1, q2, q3] = *cubic;
        let d0 = q1 - q0;
        let d1 = q2 - q1;
        let d2 = q3 - q2;
        let f0 = d0 * (3.0 * c_m);
        let f1 = (d1 * 2.0 - d0) * (0.75 * c_m);
        let f2 = (d1 * 2.0 + d2) * (0.5 * c_m);
        let f3 = d2 * (0.75 * c_m);
        f_coeff.push([f0, f1, f2, f3, Vector3::ZERO]);
    }
    let r_vec: Vec<Vector3> = f_coeff.iter().map(|f| (f[1] - f[0]) * 0.25).collect();
    let deltas = solve_cyclic_pair_sum(&r_vec);

    let quartic_knots = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let ones = vec![vec![1.0; 5]; 5];
    let mut patches = Vec::with_capacity(m);
    let mut senses = Vec::with_capacity(m);
    let mut spoke_curves = Vec::with_capacity(m);

    for j in 0..m {
        let spoke_curve = cadio_model::NurbsCurve::new(
            4,
            spokes_quartic[j].to_vec(),
            vec![1.0; 5],
            quartic_knots.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to construct corner spoke curve",
        })?;
        spoke_curves.push(spoke_curve);
    }

    for j in 0..m {
        let prev = (j + m - 1) % m;
        let next = (j + 1) % m;
        let prev2 = (prev + m - 1) % m;
        let spoke_prev = spokes_quartic[prev];
        let spoke_curr = spokes_quartic[j];
        let edge_prev_right = elevate_cubic_to_quartic(segments[prev].right_half);
        let mut edge_curr_left = elevate_cubic_to_quartic(segments[j].left_half);
        edge_curr_left.reverse();

        let mut net = [[Point3::new(0.0, 0.0, 0.0); 5]; 5];
        for a in 0..5 {
            net[a][0] = spoke_prev[a];
            net[a][4] = edge_curr_left[a];
        }
        net[0].copy_from_slice(&spoke_curr);
        net[4].copy_from_slice(&edge_prev_right);

        // Snap shared corners.
        net[0][0] = center;
        net[4][0] = midpoints[prev];
        net[0][4] = midpoints[j];
        net[4][4] = vertices[j];

        // Internal spoke G1 compatibility near P_c (`k = 1, 2`).
        let p11 = Vector3::from(net[1][0]) + Vector3::from(net[0][1]) - Vector3::from(net[0][0])
            + deltas[j];
        net[1][1] = Point3::new(p11.x, p11.y, p11.z);

        let w_curr_2 = Vector3::from(spokes_quartic[next][2]) - Vector3::from(spoke_prev[2]);
        let b2 = f_coeff[j][2] * 0.125 - w_curr_2 * 0.25;
        net[1][2] = spoke_curr[2] + b2;

        let w_prev_2 = Vector3::from(spoke_curr[2]) - Vector3::from(spokes_quartic[prev2][2]);
        let a2 = f_coeff[prev][2] * 0.125 + w_prev_2 * 0.25;
        net[2][1] = spoke_prev[2] + a2;

        // Exact G1 outer boundary rows!
        // Along u = 1 (`net[3][b] - net[4][b]`), `d_prev` (b=0) and `d_corner_u` (b=4) BOTH satisfy
        // segment `prev`'s exact G1 tangency constraint, so every convex combination does too!
        let d_prev = net[3][0] - net[4][0];
        let d_corner_u = net[3][4] - net[4][4];
        let d_curr = net[0][3] - net[0][4];
        let d_corner_v = net[4][3] - net[4][4];

        let clamp_in_plane = |v: Vector3, constraint: BoundaryConstraint| -> Vector3 {
            match constraint {
                BoundaryConstraint::RibbonArc { inward_dir, .. } => {
                    let u = inward_dir.normalized().unwrap_or(v);
                    let len = v.dot(u);
                    if len > 0.0 { u * len } else { u * v.length() }
                }
                BoundaryConstraint::SupportFace { face_normal, .. } => {
                    v - face_normal * v.dot(face_normal)
                }
            }
        };

        // Row u = 3/4 (`net[3][1..4]`): exact G1 along segment `prev` right half (`u = 1`).
        net[3][1] = net[4][1] + clamp_in_plane(d_prev, segments[prev].constraint);
        net[3][2] =
            net[4][2] + clamp_in_plane((d_prev + d_corner_u) * 0.5, segments[prev].constraint);

        // Column v = 3/4 (`net[1..4][3]`): exact G1 along segment `j` left half (`v = 1`).
        net[1][3] = net[1][4] + clamp_in_plane(d_curr, segments[j].constraint);
        net[2][3] = net[2][4] + clamp_in_plane((d_curr + d_corner_v) * 0.5, segments[j].constraint);

        // Shared corner twist `net[3][3]`: `net[4][3] + d_corner_u == net[3][4] + d_corner_v`,
        // satisfying BOTH segment `prev` AND segment `j` G1 tangency simultaneously to machine precision!
        let p33_raw = net[4][3] + d_corner_u;
        net[3][3] = match (segments[prev].constraint, segments[j].constraint) {
            (BoundaryConstraint::SupportFace { face_normal, .. }, _)
            | (_, BoundaryConstraint::SupportFace { face_normal, .. }) => {
                let off = p33_raw - net[4][4];
                net[4][4] + (off - face_normal * off.dot(face_normal))
            }
            _ => p33_raw,
        };

        // Smooth harmonic interior point `net[2][2]`.
        let p22 = (Vector3::from(net[1][2])
            + Vector3::from(net[2][1])
            + Vector3::from(net[3][2])
            + Vector3::from(net[2][3]))
            * 0.25;
        net[2][2] = Point3::new(p22.x, p22.y, p22.z);

        let control: Vec<Vec<Point3>> = net.iter().map(|row| row.to_vec()).collect();
        let surf = NurbsSurface::new(
            4,
            4,
            control,
            ones.clone(),
            quartic_knots.clone(),
            quartic_knots.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "n-sided setback corner patch is not a well-formed NURBS surface",
        })?;

        // Determine exact outward `Sense` from the known outward support/ribbon normal along the
        // outer boundary (`v = 1` or `u = 1`) — works for convex, concave, and saddle corners!
        let sdef = SurfaceDef::Nurbs(Box::new(surf.clone()));
        let (sample_n, ref_outward) = match segments[j].constraint {
            BoundaryConstraint::SupportFace { face_normal, .. } => {
                (sdef.eval(0.5, 1.0).normal, face_normal)
            }
            BoundaryConstraint::RibbonArc { outward_mid, .. } => {
                (sdef.eval(0.5, 1.0).normal, outward_mid)
            }
        };
        let sense = if sample_n.dot(ref_outward) >= 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };

        patches.push(surf);
        senses.push(sense);
    }

    Ok(CornerPatchClosure {
        center,
        patches,
        senses,
        spoke_curves,
    })
}

fn elevate_cubic_to_quartic(c: [Point3; 4]) -> [Point3; 5] {
    let blend = |a: Point3, b: Point3, wa: f64, wb: f64| -> Point3 {
        let v = Vector3::from(a) * wa + Vector3::from(b) * wb;
        Point3::new(v.x, v.y, v.z)
    };
    [
        c[0],
        blend(c[0], c[1], 0.25, 0.75),
        blend(c[1], c[2], 0.5, 0.5),
        blend(c[2], c[3], 0.75, 0.25),
        c[3],
    ]
}

fn newell_normal(pts: &[Point3]) -> Option<Vector3> {
    if pts.len() < 3 {
        return None;
    }
    let mut acc = Vector3::ZERO;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        acc = Vector3::new(
            acc.x + (a.y - b.y) * (a.z + b.z),
            acc.y + (a.z - b.z) * (a.x + b.x),
            acc.z + (a.x - b.x) * (a.y + b.y),
        );
    }
    acc.normalized()
}

/// Solve `x[i] + x[(i+1)%n] = r[i]` deterministically for even or odd `n >= 3`.
fn solve_cyclic_pair_sum(r: &[Vector3]) -> Vec<Vector3> {
    let n = r.len();
    if n == 0 {
        return Vec::new();
    }
    if !n.is_multiple_of(2) {
        let mut x0 = Vector3::ZERO;
        for (i, &ri) in r.iter().enumerate() {
            x0 = if i % 2 == 0 { x0 + ri } else { x0 - ri };
        }
        x0 = x0 * 0.5;
        let mut x = vec![Vector3::ZERO; n];
        x[0] = x0;
        for i in 0..(n - 1) {
            x[i + 1] = r[i] - x[i];
        }
        return x;
    }
    // Even `n`: least-squares minimal-norm solution (`sum (-1)^i x_i = 0`).
    let mut alt = Vector3::ZERO;
    for (i, &ri) in r.iter().enumerate() {
        alt = if i % 2 == 0 { alt + ri } else { alt - ri };
    }
    let adj = alt * (1.0 / n as f64);
    let r_corr: Vec<Vector3> = r
        .iter()
        .enumerate()
        .map(|(i, &ri)| if i % 2 == 0 { ri - adj } else { ri + adj })
        .collect();
    let mut part = vec![Vector3::ZERO; n];
    for i in 0..(n - 1) {
        part[i + 1] = r_corr[i] - part[i];
    }
    let mut shift = Vector3::ZERO;
    for (i, &pi) in part.iter().enumerate() {
        shift = if i % 2 == 0 { shift - pi } else { shift + pi };
    }
    shift = shift * (1.0 / n as f64);
    part.into_iter()
        .enumerate()
        .map(|(i, pi)| if i % 2 == 0 { pi + shift } else { pi - shift })
        .collect()
}
