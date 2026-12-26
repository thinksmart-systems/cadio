//! Catmull-Clark quad [`SubdCage`] -> watertight validated NURBS B-Rep [`Body`].
//!
//! - Regular quads convert via the exact uniform-to-Bézier matrix `B = M Q M^T` (`<= 1e-12`).
//! - Isolated smooth extraordinary vertices (`valence != 4`) convert to exact 5x5 biquartic
//!   Bézier patches with exact limit tangent planes and G1 compatibility (`A + B = c_n (1-t)^2 S'`),
//!   matching adjacent regular bicubic patches identically along shared edges (`C0` and `C1`).
//! - Boundary and creased quads build watertight Coons bicubic patches sharing exact boundary curves.

use std::collections::BTreeMap;

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsCurve, NurbsSurface, PCurve, Point2, Point3, Sense, Shell, SubdCage, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};

use crate::error::KernelError;
use crate::nurbs_ops::evaluate_surface_d2;
use crate::validate::validate;

use super::catmull_clark::{SubdTopology, catmull_clark_step, limit_position, limit_tangents};

/// Exact 4x4 uniform cubic B-spline to clamped cubic Bézier basis conversion matrix `M`.
const UNIFORM_TO_BEZIER: [[f64; 4]; 4] = [
    [1.0 / 6.0, 4.0 / 6.0, 1.0 / 6.0, 0.0],
    [0.0, 4.0 / 6.0, 2.0 / 6.0, 0.0],
    [0.0, 2.0 / 6.0, 4.0 / 6.0, 0.0],
    [0.0, 1.0 / 6.0, 4.0 / 6.0, 1.0 / 6.0],
];

/// Options controlling [`subd_to_nurbs_body`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubdToNurbsOptions {
    /// Explicit number of Catmull-Clark refinement steps (`0..=3`), or `None` for adaptive
    /// (`0` on all-regular smooth closed cages, `1` when extraordinary or creased vertices exist).
    pub subdivision_levels: Option<usize>,
}

/// Output of [`subd_to_nurbs_body`].
#[derive(Clone, Debug)]
pub struct SubdToNurbsReport {
    /// Validated watertight NURBS B-Rep body (`BodyKind::Solid` if closed, `BodyKind::Sheet` if open).
    pub body: Body,
    /// Number of Catmull-Clark refinement levels applied prior to patch extraction.
    pub applied_levels: usize,
    /// Total number of NURBS patches (faces) emitted.
    pub patch_count: usize,
    /// Number of exact regular bicubic patches (`<= 1e-12` to Catmull-Clark limit).
    pub regular_patch_count: usize,
    /// Number of extraordinary / boundary patches emitted.
    pub extraordinary_patch_count: usize,
    /// Maximum G1 normal angle deviation (degrees) measured across all smooth interior seams.
    pub max_seam_g1_angle_deg: f64,
    /// Maximum C0 positional gap (mm) measured across all shared seams.
    pub max_seam_c0_gap: f64,
}

/// Convert a validated quad [`SubdCage`] into a watertight NURBS [`Body`] passing
/// [`crate::validate::validate`].
pub fn subd_to_nurbs_body(
    cage: &SubdCage,
    options: SubdToNurbsOptions,
    tolerance: Tolerance,
) -> Result<SubdToNurbsReport, KernelError> {
    cage.validate().map_err(|_| KernelError::Degenerate {
        what: "invalid Sub-D cage topology or geometry",
    })?;
    if let Some(levels) = options.subdivision_levels
        && levels > 3
    {
        return Err(KernelError::Degenerate {
            what: "subd_to_nurbs supports at most 3 Catmull-Clark subdivision levels",
        });
    }

    // Ensure closed cages have positive outward winding before conversion.
    let mut work = cage.clone();
    if work.is_closed() && work.signed_volume() < 0.0 {
        for q in &mut work.quads {
            q.reverse();
        }
    }

    let initial_topo = SubdTopology::build(&work).map_err(|_| KernelError::Degenerate {
        what: "Sub-D topology construction failed",
    })?;

    // Determine adaptive refinement levels:
    // - All-regular smooth closed cage -> 0 steps (exact bicubic patches directly).
    // - Extraordinary vertices present -> at least 1 step so every quad has <= 1 extraordinary corner;
    //   use 2 steps if an even-valence >= 6 extraordinary vertex exists so asymmetric rings converge cleanly.
    let has_even_high_valence = work.is_closed()
        && (0..work.vertices.len()).any(|v| {
            let r = &initial_topo.rings[v];
            r.closed && r.valence() >= 6 && r.valence() % 2 == 0 && r.sharp_neighbors.is_empty()
        });
    let applied_levels = match options.subdivision_levels {
        Some(levels) => {
            if levels == 0 && work.is_closed() && has_adjacent_extraordinary(&work, &initial_topo) {
                1
            } else {
                levels
            }
        }
        None => {
            if initial_topo.is_all_regular(&work) {
                0
            } else if has_even_high_valence {
                2
            } else {
                1
            }
        }
    };

    for _ in 0..applied_levels {
        work = catmull_clark_step(&work).map_err(|_| KernelError::Degenerate {
            what: "Catmull-Clark subdivision step failed",
        })?;
    }

    let topo = SubdTopology::build(&work).map_err(|_| KernelError::Degenerate {
        what: "refined Sub-D topology construction failed",
    })?;

    // Compute exact limit positions for every vertex.
    let limit_pts: Vec<Point3> = (0..work.vertices.len())
        .map(|v| limit_position(&work, &topo, v))
        .collect();

    // Precompute extraordinary-vertex scaled Fourier spoke vectors `r_k` for each smooth
    // extraordinary interior vertex so incident patches share exact boundary curves & G1 twists.
    let extra_data = build_extraordinary_vertex_data(&work, &topo, &limit_pts);

    // Pass 1: Build all exact regular bicubic patches and isolated smooth extraordinary biquartic
    // patches, recording their exact degree-4 boundary curves so any adjacent boundary/creased
    // Coons patches conform identically along shared edges.
    let mut patches: Vec<Option<NurbsSurface>> = vec![None; work.quads.len()];
    let mut regular_count = 0usize;
    let mut extraordinary_count = 0usize;
    let mut known_edge_curves: BTreeMap<(usize, usize), [Point3; 5]> = BTreeMap::new();

    for q_idx in 0..work.quads.len() {
        let surface_opt = if topo.is_regular_quad(&work, q_idx) {
            regular_count += 1;
            Some(build_regular_bicubic_patch(&work, &topo, q_idx)?)
        } else {
            extraordinary_count += 1;
            let extra_corners = topo.extraordinary_corners(&work, q_idx);
            if extra_corners.len() == 1
                && let Some(ev_info) = extra_data.get(&work.quads[q_idx][extra_corners[0]])
            {
                Some(build_extraordinary_biquartic_patch(
                    &work,
                    &topo,
                    q_idx,
                    extra_corners[0],
                    ev_info,
                )?)
            } else {
                None
            }
        };
        if let Some(surface) = surface_opt {
            let quad = work.quads[q_idx];
            for k in 0..4 {
                let a = quad[k];
                let b = quad[(k + 1) % 4];
                let key = SubdCage::canonical_edge(a, b);
                known_edge_curves
                    .entry(key)
                    .or_insert_with(|| extract_patch_edge_quartic(&surface, k, a != key.0));
            }
            patches[q_idx] = Some(surface);
        }
    }

    // Pass 2: Build remaining boundary/creased quads conforming exactly to Pass-1 shared edges.
    let mut final_patches = Vec::with_capacity(work.quads.len());
    for (q_idx, slot) in patches.into_iter().enumerate() {
        match slot {
            Some(s) => final_patches.push(s),
            None => final_patches.push(build_boundary_or_crease_patch(
                &work,
                &topo,
                &limit_pts,
                &known_edge_curves,
                q_idx,
            )?),
        }
    }
    let patches = final_patches;

    // Measure C0 gap and G1 normal continuity across all smooth interior seams before stitching.
    let (max_seam_c0_gap, max_seam_g1_angle_deg) =
        measure_patch_network_seams(&work, &topo, &patches);

    // Stitch all patches into a watertight B-Rep Body sharing canonical Vertex & Edge entities.
    let body = stitch_patches_to_body(&work, &topo, &limit_pts, &patches, tolerance)?;
    validate(&body).map_err(|err| KernelError::InvalidTopology { check: err.check() })?;

    Ok(SubdToNurbsReport {
        body,
        applied_levels,
        patch_count: patches.len(),
        regular_patch_count: regular_count,
        extraordinary_patch_count: extraordinary_count,
        max_seam_g1_angle_deg,
        max_seam_c0_gap,
    })
}

fn has_adjacent_extraordinary(cage: &SubdCage, topo: &SubdTopology) -> bool {
    for q_idx in 0..cage.quads.len() {
        if topo.extraordinary_corners(cage, q_idx).len() > 1 {
            return true;
        }
    }
    false
}

/// Precomputed exact G1 spoke and twist data around one smooth extraordinary vertex `v`.
struct ExtraordinaryVertexData {
    limit_pos: Point3,
    /// Per-spoke cubic Bézier curves `[q0, q1, q2, q3]` from `v` (`q0`) to `ring.neighbors[k]` (`q3`).
    spokes_cubic: Vec<[Point3; 4]>,
    /// Degree-4 Bernstein cross-derivative compatibility coefficients `F_{k, 0..=4}` for `c_n (1-t)^2 S_k'(t)`.
    f_coeff: Vec<[Vector3; 5]>,
    /// Cyclic twist offsets `delta_k` for `P_k[1][1] = S_k[1] + S_{k+1}[1] - v_inf + delta_k`.
    deltas: Vec<Vector3>,
    /// Natural degree-elevated interior points `E_reg` for each incident quad `k`, rotated so `v` is `(0, 0)`.
    reg_elevated: Vec<[[Point3; 5]; 5]>,
}

fn build_extraordinary_vertex_data(
    cage: &SubdCage,
    topo: &SubdTopology,
    limit_pts: &[Point3],
) -> BTreeMap<usize, ExtraordinaryVertexData> {
    let mut map = BTreeMap::new();
    for v in 0..cage.vertices.len() {
        let ring = &topo.rings[v];
        if !ring.closed || !ring.sharp_neighbors.is_empty() || ring.valence() == 4 {
            continue;
        }
        // Require all 1-ring neighbors and diagonals to be smooth regular (valence 4)
        // so far boundaries match exact regular bicubic stencils.
        let neighbors_regular = ring
            .neighbors
            .iter()
            .all(|&u| topo.rings[u].is_smooth_regular())
            && ring
                .diagonals
                .iter()
                .all(|&u| topo.rings[u].is_smooth_regular());
        if !neighbors_regular {
            continue;
        }
        let Some((t1, t2, _)) = limit_tangents(cage, topo, v) else {
            continue;
        };
        let n = ring.valence();
        let nf = n as f64;
        let v_inf = limit_pts[v];

        // Raw Fourier spoke vectors r_k^raw = cos(2*pi*k/n)*t1 + sin(2*pi*k/n)*t2.
        let raw_spokes: Vec<Vector3> = (0..n)
            .map(|k| {
                let theta = std::f64::consts::TAU * (k as f64) / nf;
                t1 * theta.cos() + t2 * theta.sin()
            })
            .collect();

        // Single uniform positive scale gamma so r_{k+1} + r_{k-1} = 2*cos(2*pi/n)*r_k holds identically.
        let mut num = 0.0;
        let mut den = 0.0;
        for k in 0..n {
            let chord =
                (Vector3::from(limit_pts[ring.neighbors[k]]) - Vector3::from(v_inf)) * (1.0 / 3.0);
            num += raw_spokes[k].dot(chord);
            den += raw_spokes[k].dot(raw_spokes[k]);
        }
        if den <= 1e-24 || num <= 1e-24 {
            continue;
        }
        let gamma = num / den;

        // Build exact partial regular 4x4 grids around each incident quad k (with v at corner (1,1)).
        let mut reg_elevated = Vec::with_capacity(n);
        let mut spokes_cubic = Vec::with_capacity(n);
        for k in 0..n {
            let q_idx = ring.quads[k];
            let quad = cage.quads[q_idx];
            let Some(corner_pos) = quad.iter().position(|&id| id == v) else {
                continue;
            };
            let b_reg = partial_regular_bezier(cage, topo, q_idx, corner_pos);
            let e_reg = elevate_bicubic_to_biquartic(&b_reg);
            reg_elevated.push(e_reg);

            // Spoke S_k runs along b = 0 (v -> neighbors[k]):
            // q0 = v_inf, q1 = v_inf + gamma * r_k^raw, q2 = b_reg[2][0], q3 = b_reg[3][0].
            let q0 = v_inf;
            let q1 = v_inf + raw_spokes[k] * gamma;
            let q2 = b_reg[2][0];
            let q3 = b_reg[3][0];
            spokes_cubic.push([q0, q1, q2, q3]);
        }
        if spokes_cubic.len() != n {
            continue;
        }

        // Exact degree-4 Bernstein coefficients for c_n * (1 - t)^2 * S_k'(t):
        // F_0 = 3 c_n d_0, F_1 = (3/2) c_n d_1, F_2 = (1/2) c_n d_2, F_3 = 0, F_4 = 0.
        let c_n = 2.0 * (std::f64::consts::TAU / nf).cos();
        let mut f_coeff = Vec::with_capacity(n);
        for s in &spokes_cubic {
            let d0 = Vector3::from(s[1]) - Vector3::from(s[0]);
            let d1 = Vector3::from(s[2]) - Vector3::from(s[1]);
            let d2 = Vector3::from(s[3]) - Vector3::from(s[2]);
            f_coeff.push([
                d0 * (3.0 * c_n),
                d1 * (1.5 * c_n),
                d2 * (0.5 * c_n),
                Vector3::ZERO,
                Vector3::ZERO,
            ]);
        }

        // Solve cyclic twist system: delta_{(k+n-1)%n} + delta_k = (F_{k,1} - F_{k,0}) / 4.
        let rhs: Vec<Vector3> = f_coeff.iter().map(|f| (f[1] - f[0]) * 0.25).collect();
        let deltas = solve_cyclic_pair_sum(&rhs);

        map.insert(
            v,
            ExtraordinaryVertexData {
                limit_pos: v_inf,
                spokes_cubic,
                f_coeff,
                deltas,
                reg_elevated,
            },
        );
    }
    map
}

/// Build the exact clamped bicubic B-spline patch `B = M Q M^T` for a smooth regular quad.
fn build_regular_bicubic_patch(
    cage: &SubdCage,
    topo: &SubdTopology,
    q_idx: usize,
) -> Result<NurbsSurface, KernelError> {
    let q_grid = gather_regular_4x4(cage, topo, q_idx).ok_or(KernelError::Degenerate {
        what: "regular quad 1-ring lookup failed",
    })?;
    let bez = uniform_grid_to_bezier(&q_grid);
    let control = (0..4).map(|r| bez[r].to_vec()).collect();
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    NurbsSurface::new(3, 3, control, vec![vec![1.0; 4]; 4], knots.clone(), knots).map_err(|_| {
        KernelError::Degenerate {
            what: "regular Catmull-Clark patch failed NURBS validation",
        }
    })
}

/// Build an exact G1 5x5 biquartic patch for quad `q_idx` with a single isolated extraordinary
/// corner at `corner_pos` (`0..4`), rotated back to the quad's native `[v0, v1, v2, v3]` frame.
fn build_extraordinary_biquartic_patch(
    cage: &SubdCage,
    topo: &SubdTopology,
    q_idx: usize,
    corner_pos: usize,
    ev: &ExtraordinaryVertexData,
) -> Result<NurbsSurface, KernelError> {
    let quad = cage.quads[q_idx];
    let v_extra = quad[corner_pos];
    let ring = &topo.rings[v_extra];
    let n = ring.valence();
    let k = ring
        .quads
        .iter()
        .position(|&qid| qid == q_idx)
        .ok_or(KernelError::Degenerate {
            what: "extraordinary quad missing from vertex ring",
        })?;
    let prev_k = (k + n - 1) % n;
    let next_k = (k + 1) % n;

    // Start from the exact degree-elevated regular stencil E_reg (already exact on rows 3,4 and cols 3,4).
    let mut p = ev.reg_elevated[k];

    // Assign elevated spoke S_k along b = 0 (u = 0..1, v = 0) and S_{k+1} along a = 0 (u = 0, v = 0..1).
    let sk_q = elevate_cubic_to_quartic(ev.spokes_cubic[k]);
    let sk_next_q = elevate_cubic_to_quartic(ev.spokes_cubic[next_k]);
    for a in 0..5 {
        p[a][0] = sk_q[a];
    }
    p[0] = sk_next_q;
    p[0][0] = ev.limit_pos;

    // Corner twist P[1][1] from cyclic G1 solve.
    let p11 =
        Vector3::from(p[1][0]) + Vector3::from(p[0][1]) - Vector3::from(p[0][0]) + ev.deltas[k];
    p[1][1] = Point3::new(p11.x, p11.y, p11.z);

    // Mid-spoke G1 cross-derivatives at a = 2 along spoke S_k (P_k[2][1]) and along spoke S_{k+1} (P_k[1][2]).
    // Along spoke S_k (shared by patch prev_k on right and patch k on left):
    // B_nat = E_k[2][1] - sk_q[2], A_nat = E_{prev_k}[1][2] - sk_q[2].
    let b_nat_k = Vector3::from(ev.reg_elevated[k][2][1]) - Vector3::from(sk_q[2]);
    let a_nat_k = Vector3::from(ev.reg_elevated[prev_k][1][2]) - Vector3::from(sk_q[2]);
    let corr_k = (ev.f_coeff[k][2] * 0.25 - (a_nat_k + b_nat_k)) * 0.5;
    p[2][1] = sk_q[2] + (b_nat_k + corr_k);

    // Along spoke S_{next_k} (shared by patch k on right and patch next_k on left):
    let b_nat_next = Vector3::from(ev.reg_elevated[next_k][2][1]) - Vector3::from(sk_next_q[2]);
    let a_nat_next = Vector3::from(ev.reg_elevated[k][1][2]) - Vector3::from(sk_next_q[2]);
    let corr_next = (ev.f_coeff[next_k][2] * 0.25 - (a_nat_next + b_nat_next)) * 0.5;
    p[1][2] = sk_next_q[2] + (a_nat_next + corr_next);

    // Rotate 5x5 control net back by `corner_pos` quarter turns so `(0,0)=v0, (1,0)=v1, (1,1)=v2, (0,1)=v3`.
    let rotated = rotate_5x5_back(&p, corner_pos);
    let control = (0..5).map(|r| rotated[r].to_vec()).collect();
    let knots = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    NurbsSurface::new(4, 4, control, vec![vec![1.0; 5]; 5], knots.clone(), knots).map_err(|_| {
        KernelError::Degenerate {
            what: "extraordinary biquartic patch failed NURBS validation",
        }
    })
}

/// Build a watertight biquartic Coons patch for open-boundary or sharp-creased quads, conforming
/// identically to any adjacent regular/extraordinary patch boundary curves stored in
/// `known_edge_curves`.
fn build_boundary_or_crease_patch(
    cage: &SubdCage,
    topo: &SubdTopology,
    limit_pts: &[Point3],
    known_edge_curves: &BTreeMap<(usize, usize), [Point3; 5]>,
    q_idx: usize,
) -> Result<NurbsSurface, KernelError> {
    let quad = cage.quads[q_idx];
    let edge_quartic = |a: usize, b: usize| -> [Point3; 5] {
        let key = SubdCage::canonical_edge(a, b);
        if let Some(mut pts) = known_edge_curves.get(&key).copied() {
            if a != key.0 {
                pts.reverse();
            }
            pts
        } else {
            elevate_cubic_to_quartic(canonical_edge_cubic(cage, topo, limit_pts, a, b))
        }
    };
    let c_bot = edge_quartic(quad[0], quad[1]);
    let c_right = edge_quartic(quad[1], quad[2]);
    let c_top = edge_quartic(quad[3], quad[2]);
    let c_left = edge_quartic(quad[0], quad[3]);

    // Bilinearly blended Coons patch for the 9 interior control points (1..4, 1..4).
    let mut net = [[Point3::default(); 5]; 5];
    for i in 0..5 {
        net[i][0] = c_bot[i];
        net[i][4] = c_top[i];
        net[0][i] = c_left[i];
        net[4][i] = c_right[i];
    }
    for i in 1..4 {
        let u = i as f64 / 4.0;
        for j in 1..4 {
            let v = j as f64 / 4.0;
            let ruled_u = Vector3::from(net[0][j]) * (1.0 - u) + Vector3::from(net[4][j]) * u;
            let ruled_v = Vector3::from(net[i][0]) * (1.0 - v) + Vector3::from(net[i][4]) * v;
            let bilin = Vector3::from(net[0][0]) * ((1.0 - u) * (1.0 - v))
                + Vector3::from(net[4][0]) * (u * (1.0 - v))
                + Vector3::from(net[0][4]) * ((1.0 - u) * v)
                + Vector3::from(net[4][4]) * (u * v);
            let pt = ruled_u + ruled_v - bilin;
            net[i][j] = Point3::new(pt.x, pt.y, pt.z);
        }
    }
    let control = (0..5).map(|r| net[r].to_vec()).collect();
    let knots = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    NurbsSurface::new(4, 4, control, vec![vec![1.0; 5]; 5], knots.clone(), knots).map_err(|_| {
        KernelError::Degenerate {
            what: "boundary/crease biquartic patch failed NURBS validation",
        }
    })
}

/// Extract a patch's boundary curve along `edge_idx` (`0..4`) as exact degree-4 Bézier control points.
fn extract_patch_edge_quartic(
    surface: &NurbsSurface,
    edge_idx: usize,
    reverse: bool,
) -> [Point3; 5] {
    let nu = surface.control.len();
    let nv = surface.control[0].len();
    let mut pts: Vec<Point3> = match edge_idx {
        0 => (0..nu).map(|i| surface.control[i][0]).collect(),
        1 => surface.control[nu - 1].clone(),
        2 => (0..nu).rev().map(|i| surface.control[i][nv - 1]).collect(),
        3 => (0..nv).rev().map(|j| surface.control[0][j]).collect(),
        _ => vec![Point3::default(); 5],
    };
    if reverse {
        pts.reverse();
    }
    if pts.len() == 4 {
        elevate_cubic_to_quartic([pts[0], pts[1], pts[2], pts[3]])
    } else {
        [pts[0], pts[1], pts[2], pts[3], pts[4]]
    }
}

/// Deterministic cubic Bézier curve along directed cage edge `a -> b` depending ONLY on `(a, b)`
/// and their local rings, so adjacent patches always receive identical boundary control points.
fn canonical_edge_cubic(
    cage: &SubdCage,
    topo: &SubdTopology,
    limit_pts: &[Point3],
    a: usize,
    b: usize,
) -> [Point3; 4] {
    let pa = limit_pts[a];
    let pb = limit_pts[b];
    let ta = edge_limit_tangent(cage, topo, limit_pts, a, b);
    let tb = edge_limit_tangent(cage, topo, limit_pts, b, a);
    [pa, pa + ta * (1.0 / 3.0), pb + tb * (1.0 / 3.0), pb]
}

fn edge_limit_tangent(
    cage: &SubdCage,
    topo: &SubdTopology,
    limit_pts: &[Point3],
    from: usize,
    to: usize,
) -> Vector3 {
    let ring = &topo.rings[from];
    let chord = Vector3::from(limit_pts[to]) - Vector3::from(limit_pts[from]);
    let crease_w = cage.crease_weight(from, to);

    // If sharp crease or boundary corner, point straight along the chord.
    if crease_w >= 1.0 || ring.sharp_neighbors.len() >= 3 || (!ring.closed && ring.valence() <= 2) {
        return chord;
    }
    // Smooth boundary edge: tangent from cubic B-spline neighbor difference along boundary.
    if !ring.closed {
        let first = ring.neighbors[0];
        let last = ring.neighbors[ring.neighbors.len() - 1];
        if to == first || to == last {
            let other = if to == first { last } else { first };
            let t_bnd =
                (Vector3::from(cage.vertices[to]) - Vector3::from(cage.vertices[other])) * 0.5;
            if t_bnd.length() > 1e-12 {
                return t_bnd;
            }
        }
        return chord;
    }
    // Smooth interior vertex: project chord onto exact limit tangent plane so adjacent patches
    // meet smoothly along interior non-creased edges.
    if ring.sharp_neighbors.is_empty()
        && let Some((_, _, n_hat)) = limit_tangents(cage, topo, from)
    {
        let proj = chord - n_hat * chord.dot(n_hat);
        if proj.length() > 1e-12 {
            return proj;
        }
    }
    chord
}

/// Gather the 4x4 control grid `Q[r][c]` around regular quad `q_idx` with
/// `Q[1][1]=v0, Q[2][1]=v1, Q[2][2]=v2, Q[1][2]=v3`.
fn gather_regular_4x4(
    cage: &SubdCage,
    topo: &SubdTopology,
    q_idx: usize,
) -> Option<[[Point3; 4]; 4]> {
    let [v0, v1, v2, v3] = cage.quads[q_idx];
    let mut ids = [[0usize; 4]; 4];
    ids[1][1] = v0;
    ids[2][1] = v1;
    ids[2][2] = v2;
    ids[1][2] = v3;

    let r0 = &topo.rings[v0];
    let i0 = r0.neighbors.iter().position(|&u| u == v1)?;
    ids[0][1] = r0.neighbors[(i0 + 2) % 4];
    ids[1][0] = r0.neighbors[(i0 + 3) % 4];
    ids[0][2] = r0.diagonals[(i0 + 1) % 4];
    ids[0][0] = r0.diagonals[(i0 + 2) % 4];
    ids[2][0] = r0.diagonals[(i0 + 3) % 4];

    let r1 = &topo.rings[v1];
    let i1 = r1.neighbors.iter().position(|&u| u == v2)?;
    ids[3][1] = r1.neighbors[(i1 + 3) % 4];
    ids[3][0] = r1.diagonals[(i1 + 2) % 4];
    ids[3][2] = r1.diagonals[(i1 + 3) % 4];

    let r2 = &topo.rings[v2];
    let i2 = r2.neighbors.iter().position(|&u| u == v3)?;
    ids[2][3] = r2.neighbors[(i2 + 3) % 4];
    ids[3][3] = r2.diagonals[(i2 + 2) % 4];
    ids[1][3] = r2.diagonals[(i2 + 3) % 4];

    let r3 = &topo.rings[v3];
    let i3 = r3.neighbors.iter().position(|&u| u == v0)?;
    ids[0][3] = r3.diagonals[(i3 + 2) % 4];

    let mut pts = [[Point3::default(); 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            pts[r][c] = cage.vertices[ids[r][c]];
        }
    }
    Some(pts)
}

/// Gather the 15 well-defined regular 1-ring entries around a quad whose `corner_pos` corner is
/// extraordinary (so `Q[0][0]` does not exist) and compute `B = M Q M^T` where every entry other
/// than `B[0][0]` is exact and independent of `Q[0][0]`.
fn partial_regular_bezier(
    cage: &SubdCage,
    topo: &SubdTopology,
    q_idx: usize,
    corner_pos: usize,
) -> [[Point3; 4]; 4] {
    let raw = cage.quads[q_idx];
    let v0 = raw[corner_pos];
    let v1 = raw[(corner_pos + 1) % 4];
    let v2 = raw[(corner_pos + 2) % 4];
    let v3 = raw[(corner_pos + 3) % 4];

    let mut ids = [[v0; 4]; 4];
    ids[1][1] = v0;
    ids[2][1] = v1;
    ids[2][2] = v2;
    ids[1][2] = v3;

    // v1, v2, v3 are all valence-4 regular vertices, supplying all 15 valid entries!
    let r1 = &topo.rings[v1];
    if let Some(i1) = r1.neighbors.iter().position(|&u| u == v2) {
        ids[2][0] = r1.neighbors[(i1 + 2) % 4];
        ids[3][1] = r1.neighbors[(i1 + 3) % 4];
        ids[1][0] = r1.diagonals[(i1 + 1) % 4];
        ids[3][0] = r1.diagonals[(i1 + 2) % 4];
        ids[3][2] = r1.diagonals[(i1 + 3) % 4];
    }

    let r2 = &topo.rings[v2];
    if let Some(i2) = r2.neighbors.iter().position(|&u| u == v3) {
        ids[2][3] = r2.neighbors[(i2 + 3) % 4];
        ids[3][3] = r2.diagonals[(i2 + 2) % 4];
        ids[1][3] = r2.diagonals[(i2 + 3) % 4];
    }

    let r3 = &topo.rings[v3];
    if let Some(i3) = r3.neighbors.iter().position(|&u| u == v0) {
        ids[0][2] = r3.neighbors[(i3 + 3) % 4];
        ids[0][1] = r3.diagonals[(i3 + 3) % 4];
        ids[0][3] = r3.diagonals[(i3 + 2) % 4];
    }

    let mut q = [[Point3::default(); 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            q[r][c] = cage.vertices[ids[r][c]];
        }
    }
    uniform_grid_to_bezier(&q)
}

fn uniform_grid_to_bezier(q: &[[Point3; 4]; 4]) -> [[Point3; 4]; 4] {
    let mut temp = [[Vector3::ZERO; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            let mut acc = Vector3::ZERO;
            for k in 0..4 {
                acc = acc + Vector3::from(q[k][c]) * UNIFORM_TO_BEZIER[r][k];
            }
            temp[r][c] = acc;
        }
    }
    let mut out = [[Point3::default(); 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            let mut acc = Vector3::ZERO;
            for k in 0..4 {
                acc = acc + temp[r][k] * UNIFORM_TO_BEZIER[c][k];
            }
            out[r][c] = Point3::new(acc.x, acc.y, acc.z);
        }
    }
    out
}

fn elevate_cubic_to_quartic(c: [Point3; 4]) -> [Point3; 5] {
    let lerp = |a: Point3, b: Point3, t: f64| {
        Point3::new(
            a.x + (b.x - a.x) * t,
            a.y + (b.y - a.y) * t,
            a.z + (b.z - a.z) * t,
        )
    };
    [
        c[0],
        lerp(c[0], c[1], 0.75),
        lerp(c[1], c[2], 0.5),
        lerp(c[2], c[3], 0.25),
        c[3],
    ]
}

fn elevate_bicubic_to_biquartic(b: &[[Point3; 4]; 4]) -> [[Point3; 5]; 5] {
    let mut tmp = [[Point3::default(); 5]; 4];
    for r in 0..4 {
        tmp[r] = elevate_cubic_to_quartic(b[r]);
    }
    let mut out = [[Point3::default(); 5]; 5];
    for c in 0..5 {
        let col_cubic = [tmp[0][c], tmp[1][c], tmp[2][c], tmp[3][c]];
        let col_quart = elevate_cubic_to_quartic(col_cubic);
        for r in 0..5 {
            out[r][c] = col_quart[r];
        }
    }
    out
}

/// Rotate a 5x5 net back from local corner-0 frame to native quad corner ordering `[v0, v1, v2, v3]`.
///
/// In the local frame, local `(0,0)=raw[rot], (4,0)=raw[rot+1], (4,4)=raw[rot+2], (0,4)=raw[rot+3]`.
/// We map `(i, j)` in native coordinates to the corresponding local coordinate.
fn rotate_5x5_back(local: &[[Point3; 5]; 5], rot: usize) -> [[Point3; 5]; 5] {
    let mut out = [[Point3::default(); 5]; 5];
    for i in 0..5 {
        for j in 0..5 {
            let (li, lj) = match rot % 4 {
                0 => (i, j),
                // Native (0,0)=v0 is local (0,4); native (4,0)=v1 is local (0,0);
                // native (4,4)=v2 is local (4,0); native (0,4)=v3 is local (4,4).
                1 => (j, 4 - i),
                2 => (4 - i, 4 - j),
                3 => (4 - j, i),
                _ => (i, j),
            };
            out[i][j] = local[li][lj];
        }
    }
    out
}

/// Solve cyclic system `delta_{(k+n-1)%n} + delta_k = rhs[k]` (`0 <= k < n`).
/// Exact for all odd `n` and all alternating-sum-zero even `n`; minimum-norm least-squares otherwise.
fn solve_cyclic_pair_sum(rhs: &[Vector3]) -> Vec<Vector3> {
    let n = rhs.len();
    if n == 0 {
        return Vec::new();
    }
    if n % 2 == 1 {
        let mut alt = Vector3::ZERO;
        for k in 0..n {
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            alt = alt + rhs[(k + 1) % n] * sign;
        }
        let mut d = vec![Vector3::ZERO; n];
        d[0] = alt * 0.5;
        for k in 1..n {
            d[k] = rhs[k] - d[k - 1];
        }
        d
    } else {
        let mut e_alt = Vector3::ZERO;
        for (k, &rk) in rhs.iter().enumerate() {
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            e_alt = e_alt + rk * sign;
        }
        e_alt = e_alt * (1.0 / n as f64);
        let mut d = vec![Vector3::ZERO; n];
        for k in 1..n {
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            let rk_adj = rhs[k] - e_alt * sign;
            d[k] = rk_adj - d[k - 1];
        }
        // Remove homogeneous alternating nullspace component `(-1)^k * c` for minimum norm.
        let mut mean_alt = Vector3::ZERO;
        for (k, &dk) in d.iter().enumerate() {
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            mean_alt = mean_alt + dk * sign;
        }
        mean_alt = mean_alt * (1.0 / n as f64);
        for (k, dk) in d.iter_mut().enumerate() {
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            *dk = *dk - mean_alt * sign;
        }
        d
    }
}

/// Measure max C0 gap and max G1 normal angle deviation across all smooth interior patch seams.
fn measure_patch_network_seams(
    cage: &SubdCage,
    topo: &SubdTopology,
    patches: &[NurbsSurface],
) -> (f64, f64) {
    let mut max_gap = 0.0_f64;
    let mut max_angle_deg = 0.0_f64;

    for (&(va, vb), info) in &topo.edges {
        if info.faces.len() != 2 || info.crease > 0.0 {
            continue;
        }
        let qa = info.faces[0];
        let qb = info.faces[1];
        let side_a = find_quad_edge_index(&cage.quads[qa], va, vb);
        let side_b = find_quad_edge_index(&cage.quads[qb], va, vb);
        let (Some((ea, fwd_a)), Some((eb, fwd_b))) = (side_a, side_b) else {
            continue;
        };
        for step in 1..16 {
            let t = step as f64 / 16.0;
            let ta = if fwd_a { t } else { 1.0 - t };
            let tb = if fwd_b { t } else { 1.0 - t };
            let (ua, va_p) = edge_param(ea, ta);
            let (ub, vb_p) = edge_param(eb, tb);
            let da = evaluate_surface_d2(&patches[qa], ua, va_p);
            let db = evaluate_surface_d2(&patches[qb], ub, vb_p);
            max_gap = max_gap.max(da.point.distance(db.point));
            if da.normal.length() > 1e-10 && db.normal.length() > 1e-10 {
                let angle = da
                    .normal
                    .cross(db.normal)
                    .length()
                    .atan2(da.normal.dot(db.normal))
                    .to_degrees();
                max_angle_deg = max_angle_deg.max(angle);
            }
        }
    }
    (max_gap, max_angle_deg)
}

fn find_quad_edge_index(quad: &[usize; 4], a: usize, b: usize) -> Option<(usize, bool)> {
    for k in 0..4 {
        let u = quad[k];
        let v = quad[(k + 1) % 4];
        if u == a && v == b {
            return Some((k, true));
        }
        if u == b && v == a {
            return Some((k, false));
        }
    }
    None
}

fn edge_param(edge_idx: usize, t: f64) -> (f64, f64) {
    match edge_idx {
        0 => (t, 0.0),
        1 => (1.0, t),
        2 => (1.0 - t, 1.0),
        3 => (0.0, 1.0 - t),
        _ => (0.0, 0.0),
    }
}

/// Extract the exact 3D boundary [`NurbsCurve`] of `surface` along quad edge `edge_idx` (`0..4`),
/// oriented forward along the quad edge (`t = 0 -> 1`), or reversed if `reverse` is true.
fn extract_patch_edge_curve(
    surface: &NurbsSurface,
    edge_idx: usize,
    reverse: bool,
) -> Result<NurbsCurve, KernelError> {
    let nu = surface.control.len();
    let nv = surface.control[0].len();
    let (degree, mut control, mut weights, knots) = match edge_idx {
        0 => (
            surface.degree_u,
            (0..nu).map(|i| surface.control[i][0]).collect::<Vec<_>>(),
            (0..nu).map(|i| surface.weights[i][0]).collect::<Vec<_>>(),
            surface.knots_u.clone(),
        ),
        1 => (
            surface.degree_v,
            surface.control[nu - 1].clone(),
            surface.weights[nu - 1].clone(),
            surface.knots_v.clone(),
        ),
        2 => (
            surface.degree_u,
            (0..nu).rev().map(|i| surface.control[i][nv - 1]).collect(),
            (0..nu).rev().map(|i| surface.weights[i][nv - 1]).collect(),
            surface.knots_u.clone(),
        ),
        3 => (
            surface.degree_v,
            (0..nv).rev().map(|j| surface.control[0][j]).collect(),
            (0..nv).rev().map(|j| surface.weights[0][j]).collect(),
            surface.knots_v.clone(),
        ),
        _ => {
            return Err(KernelError::InvalidTopology {
                check: "invalid quad edge index",
            });
        }
    };
    if reverse {
        control.reverse();
        weights.reverse();
    }
    NurbsCurve::new(degree, control, weights, knots).map_err(|_| KernelError::Degenerate {
        what: "extracted Sub-D boundary curve failed NURBS validation",
    })
}

/// Stitch all NURBS patches into a single watertight B-Rep [`Body`] sharing exact vertices,
/// canonical shared edges, and `PCurve::Line2` trims.
fn stitch_patches_to_body(
    cage: &SubdCage,
    topo: &SubdTopology,
    limit_pts: &[Point3],
    patches: &[NurbsSurface],
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut builder = Builder::new();

    // 1. Create one B-Rep Vertex per used cage vertex.
    let mut vert_entity: BTreeMap<usize, EntityId> = BTreeMap::new();
    let mut vertices = Vec::with_capacity(cage.vertices.len());
    for (v_idx, &pt) in limit_pts.iter().enumerate() {
        if topo.rings[v_idx].neighbors.is_empty() {
            continue;
        }
        let id = builder.id();
        vert_entity.insert(v_idx, id);
        vertices.push(Vertex {
            id,
            point: pt,
            tolerance,
        });
    }

    // 2. Create one canonical B-Rep Edge per undirected cage edge `(min, max)`.
    let mut curves: Vec<CurveDef> = Vec::with_capacity(topo.edges.len());
    let mut edges: Vec<Edge> = Vec::with_capacity(topo.edges.len());
    let mut edge_entity: BTreeMap<(usize, usize), EntityId> = BTreeMap::new();

    for (&key, info) in &topo.edges {
        let owner_q = info.faces[0];
        let (local_idx, fwd) = find_quad_edge_index(&cage.quads[owner_q], key.0, key.1).ok_or(
            KernelError::InvalidTopology {
                check: "cage edge missing from incident quad",
            },
        )?;
        // Canonical edge runs from key.0 to key.1; reverse extracted curve if owner traverses key.1 -> key.0.
        let curve = extract_patch_edge_curve(&patches[owner_q], local_idx, !fwd)?;
        let cref = CurveRef(curves.len());
        curves.push(CurveDef::Nurbs(curve));
        let eid = builder.id();
        let v0 = vert_entity[&key.0];
        let v1 = vert_entity[&key.1];
        edges.push(Edge {
            id: eid,
            curve: cref,
            vertices: [v0, v1],
            tolerance,
        });
        edge_entity.insert(key, eid);
    }

    // 3. Create one Face per patch with CCW coedge loop and exact PCurve::Line2 trims aligned
    //    with each edge's canonical `(key.0 -> key.1)` orientation.
    let mut body_surfaces = Vec::with_capacity(patches.len());
    let mut faces = Vec::with_capacity(patches.len());
    let corner_uv = [
        Point2::new(0.0, 0.0),
        Point2::new(1.0, 0.0),
        Point2::new(1.0, 1.0),
        Point2::new(0.0, 1.0),
    ];

    for (q_idx, patch) in patches.iter().enumerate() {
        let quad = cage.quads[q_idx];
        let sref = SurfaceRef(body_surfaces.len());
        body_surfaces.push(SurfaceDef::Nurbs(Box::new(patch.clone())));

        let mut coedges = Vec::with_capacity(4);
        for k in 0..4 {
            let a = quad[k];
            let b = quad[(k + 1) % 4];
            let key = SubdCage::canonical_edge(a, b);
            let eid = edge_entity[&key];
            let uv_a = corner_uv[k];
            let uv_b = corner_uv[(k + 1) % 4];
            let (sense, pcurve) = if a == key.0 {
                (
                    Sense::Forward,
                    PCurve::Line2 {
                        from: uv_a,
                        to: uv_b,
                    },
                )
            } else {
                (
                    Sense::Reversed,
                    PCurve::Line2 {
                        from: uv_b,
                        to: uv_a,
                    },
                )
            };
            coedges.push(Coedge {
                edge: eid,
                sense,
                pcurve: Some(pcurve),
            });
        }

        faces.push(Face {
            id: builder.id(),
            surface: sref,
            sense: Sense::Forward,
            loops: vec![Loop::outer(coedges)],
            domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
            tolerance,
        });
    }

    let kind = if cage.is_closed() {
        BodyKind::Solid
    } else {
        BodyKind::Sheet
    };
    let body = Body {
        id: builder.id(),
        kind,
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces: body_surfaces,
        curves,
        tolerance,
    };
    Ok(body)
}
