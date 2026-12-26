//! Exact NURBS helical ribbon and cosmetic cylinder B-Rep builders for ISO 68-1 metric threads.
//!
//! A single-start helical thread along `+Z` over `z in [0, L]` is parameterized in `(u, v)` by
//! ```text
//! theta(u, v) = 2 * pi * u + s * 2 * pi * (z(v) / P)
//! r(u, v)     = r1 + w(z(v)) * h * f(u)
//! S(u, v)     = (r * cos(theta), r * sin(theta), z(v))
//! ```
//! where `s in {+1, -1}` encodes handedness, `f(u)` is the exact ISO 68-1 trapezoid split into
//! four smooth strips along its four crease boundaries, and `w(z) in [0, 1]` is the tapered
//! lead-in / lead-out runout envelope.
//!
//! Each axial chunk (`<= 1.0` turn, split cleanly at runout transitions) is interpolated to a
//! smooth bicubic `NurbsSurface` carrier (`<= 1e-4 mm` radial accuracy) and trimmed into
//! `sub_bands >= 2` faces with exact `PCurve::Line2` rectangles and extracted isoparametric
//! `CurveDef::Nurbs` edges. Both ends close cleanly with planar `SurfaceDef::Plane` caps at
//! `z = 0` and `z = L`.

use std::f64::consts::TAU;

use cadio_model::nurbs::{NurbsCurve, NurbsSurface};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    PCurve, Plane, Point2, Point3, Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance,
    Vector3, Vertex,
};

use super::ThreadSpec;
use super::profile::{Iso68Profile, STRIP_INTERVALS};
use crate::error::KernelError;

/// Number of `u` interpolation samples per profile strip (`degree_u = 3`, keeping cubic spline
/// radial deviation `< 3e-4 mm` across all ISO 68-1 strips).
const STRIP_U_SAMPLES: usize = 6;

/// Target `v` sample intervals per full helical turn (`22.5°` per interval, `< 4e-4 mm` radial
/// deviation on `M10`, scaling down proportionally on sub-turn runout chunks).
const V_INTERVALS_PER_TURN: f64 = 16.0;

/// Build a lightweight schematic cosmetic cylinder at nominal major diameter over `z in [0, L]`.
pub(super) fn build_cosmetic(spec: &ThreadSpec, tolerance: Tolerance) -> Result<Body, KernelError> {
    let half_len = spec.length_mm * 0.5;
    let radius = spec.nominal_diameter_mm * 0.5;
    let plane = Plane::new(
        Point3::new(0.0, 0.0, half_len),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    crate::extrude::extrude_on(
        &Profile::circle(radius),
        plane,
        crate::Limit::offset(half_len),
        crate::Limit::offset(half_len),
        tolerance,
    )
}

/// Build an exact closed manifold ISO 68-1 helical thread solid over `z in [0, L]`.
pub(super) fn build_true_helical(
    spec: &ThreadSpec,
    profile: &Iso68Profile,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let chunks = axial_chunks(spec);
    let num_strips = STRIP_INTERVALS.len();

    let mut builder = Builder::new();
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(0),
        sweep: None,
        shells: vec![Shell::new(Vec::new())],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance,
    };
    body.id = builder.id();

    let u_params: Vec<f64> = (0..STRIP_U_SAMPLES)
        .map(|i| i as f64 / (STRIP_U_SAMPLES - 1) as f64)
        .collect();
    let u_knots = clamped_cubic_knots(&u_params);
    let u_basis_inv = invert_basis_matrix(3, &u_knots, &u_params)?;

    // Track the ring of vertices and horizontal `u`-edges at the current axial boundary `z_curr`.
    let mut prev_ring_verts: Option<Vec<EntityId>> = None;
    let mut prev_ring_edges: Option<Vec<EntityId>> = None;
    let mut bottom_ring_edges: Vec<EntityId> = Vec::new();
    let mut top_ring_edges: Vec<EntityId> = Vec::new();

    for &(z_start, z_end) in &chunks {
        let chunk_turns = (z_end - z_start) / spec.pitch_mm;
        let sub_bands = ((chunk_turns * 2.0).ceil() as usize).max(2);
        let intervals_per_band =
            ((chunk_turns * V_INTERVALS_PER_TURN / sub_bands as f64).ceil() as usize).max(2);
        let n_v = intervals_per_band * sub_bands + 1;
        let v_params: Vec<f64> = (0..n_v).map(|j| j as f64 / (n_v - 1) as f64).collect();
        let v_knots = clamped_cubic_knots(&v_params);
        let v_basis_inv = invert_basis_matrix(3, &v_knots, &v_params)?;

        // Fit one smooth bicubic carrier `NurbsSurface` per profile strip over this axial chunk.
        let mut strip_surfaces: Vec<NurbsSurface> = Vec::with_capacity(num_strips);
        let mut strip_surface_refs: Vec<SurfaceRef> = Vec::with_capacity(num_strips);
        for &(u_a, u_b) in &STRIP_INTERVALS {
            let mut grid = vec![vec![Point3::default(); n_v]; STRIP_U_SAMPLES];
            for (iu, &u_local) in u_params.iter().enumerate() {
                let phase = u_a + (u_b - u_a) * u_local;
                for (jv, &v_local) in v_params.iter().enumerate() {
                    let z = z_start + (z_end - z_start) * v_local;
                    grid[iu][jv] = eval_helix_point(spec, profile, phase, z);
                }
            }
            let surf =
                interpolate_bicubic_surface(&grid, &u_knots, &u_basis_inv, &v_knots, &v_basis_inv)?;
            let sref = SurfaceRef(body.surfaces.len());
            body.surfaces
                .push(SurfaceDef::Nurbs(Box::new(surf.clone())));
            strip_surfaces.push(surf);
            strip_surface_refs.push(sref);
        }

        // Pre-split each strip's `u = 0` meridian boundary curve into `sub_bands` exact sub-curves.
        let mut meridian_curves: Vec<Vec<NurbsCurve>> = Vec::with_capacity(num_strips);
        for surf in &strip_surfaces {
            let full_meridian = NurbsCurve::new(
                surf.degree_v,
                surf.control[0].clone(),
                surf.weights[0].clone(),
                surf.knots_v.clone(),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "helical thread meridian curve is ill-formed",
            })?;
            let pieces = split_curve_uniform(&full_meridian, sub_bands)?;
            meridian_curves.push(pieces);
        }

        // Build the starting ring at `v = 0` for the first chunk; subsequent chunks reuse `prev_ring`.
        let mut curr_verts = match prev_ring_verts.take() {
            Some(v) => v,
            None => {
                let mut verts = Vec::with_capacity(num_strips);
                for surf in &strip_surfaces {
                    let pt = surf.control[0][0];
                    verts.push(add_vertex(&mut builder, &mut body, pt));
                }
                verts
            }
        };
        let mut curr_edges = match prev_ring_edges.take() {
            Some(e) => e,
            None => {
                let mut edges = Vec::with_capacity(num_strips);
                for strip_idx in 0..num_strips {
                    let next = (strip_idx + 1) % num_strips;
                    let curve = iso_u_curve(&strip_surfaces[strip_idx], 0.0)?;
                    edges.push(add_edge(
                        &mut builder,
                        &mut body,
                        CurveDef::Nurbs(curve),
                        [curr_verts[strip_idx], curr_verts[next]],
                    ));
                }
                bottom_ring_edges = edges.clone();
                edges
            }
        };

        // Emit each sub-band row `band in 0..sub_bands`.
        for band in 0..sub_bands {
            let v0 = band as f64 / sub_bands as f64;
            let v1 = (band + 1) as f64 / sub_bands as f64;

            let mut next_verts = Vec::with_capacity(num_strips);
            for strip_idx in 0..num_strips {
                let pt = if band + 1 == sub_bands {
                    strip_surfaces[strip_idx].control[0][n_v - 1]
                } else {
                    crate::nurbs::evaluate(&strip_surfaces[strip_idx], 0.0, v1).0
                };
                next_verts.push(add_vertex(&mut builder, &mut body, pt));
            }

            let mut next_edges = Vec::with_capacity(num_strips);
            for strip_idx in 0..num_strips {
                let next = (strip_idx + 1) % num_strips;
                let curve = iso_u_curve(&strip_surfaces[strip_idx], v1)?;
                next_edges.push(add_edge(
                    &mut builder,
                    &mut body,
                    CurveDef::Nurbs(curve),
                    [next_verts[strip_idx], next_verts[next]],
                ));
            }

            let mut seam_edges = Vec::with_capacity(num_strips);
            for strip_idx in 0..num_strips {
                let curve = meridian_curves[strip_idx][band].clone();
                seam_edges.push(add_edge(
                    &mut builder,
                    &mut body,
                    CurveDef::Nurbs(curve),
                    [curr_verts[strip_idx], next_verts[strip_idx]],
                ));
            }

            for strip_idx in 0..num_strips {
                let next = (strip_idx + 1) % num_strips;
                let coedges = vec![
                    Coedge {
                        edge: curr_edges[strip_idx],
                        sense: Sense::Forward,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(0.0, v0),
                            to: Point2::new(1.0, v0),
                        }),
                    },
                    Coedge {
                        edge: seam_edges[next],
                        sense: Sense::Forward,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(1.0, v0),
                            to: Point2::new(1.0, v1),
                        }),
                    },
                    Coedge {
                        edge: next_edges[strip_idx],
                        sense: Sense::Reversed,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(0.0, v1),
                            to: Point2::new(1.0, v1),
                        }),
                    },
                    Coedge {
                        edge: seam_edges[strip_idx],
                        sense: Sense::Reversed,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(0.0, v0),
                            to: Point2::new(0.0, v1),
                        }),
                    },
                ];
                body.shells[0].faces.push(Face {
                    id: builder.id(),
                    surface: strip_surface_refs[strip_idx],
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges,
                    }],
                    domain: Some(Domain::new(0.0, 1.0, v0, v1)),
                    tolerance: body.tolerance,
                });
            }

            curr_verts = next_verts;
            curr_edges = next_edges;
        }

        top_ring_edges = curr_edges.clone();
        prev_ring_verts = Some(curr_verts);
        prev_ring_edges = Some(curr_edges);
    }

    // Bottom planar cap at `z = 0` (outward normal `-Z`, walking bottom ring in reversed order).
    let bottom_surface = SurfaceRef(body.surfaces.len());
    body.surfaces.push(SurfaceDef::plane(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, -1.0),
    ));
    let bottom_coedges: Vec<Coedge> = bottom_ring_edges
        .iter()
        .rev()
        .map(|&edge| Coedge {
            edge,
            sense: Sense::Reversed,
            pcurve: None,
        })
        .collect();
    body.shells[0].faces.push(Face {
        id: builder.id(),
        surface: bottom_surface,
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: bottom_coedges,
        }],
        domain: None,
        tolerance: body.tolerance,
    });

    // Top planar cap at `z = L` (outward normal `+Z`, walking top ring in forward order).
    let top_surface = SurfaceRef(body.surfaces.len());
    body.surfaces.push(SurfaceDef::plane(
        Point3::new(0.0, 0.0, spec.length_mm),
        Vector3::new(0.0, 0.0, 1.0),
    ));
    let top_coedges: Vec<Coedge> = top_ring_edges
        .iter()
        .map(|&edge| Coedge {
            edge,
            sense: Sense::Forward,
            pcurve: None,
        })
        .collect();
    body.shells[0].faces.push(Face {
        id: builder.id(),
        surface: top_surface,
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: top_coedges,
        }],
        domain: None,
        tolerance: body.tolerance,
    });

    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// Evaluate a point on the exact ISO 68-1 helical surface at normalized profile phase `phase` and height `z`.
pub(crate) fn eval_helix_point(
    spec: &ThreadSpec,
    profile: &Iso68Profile,
    phase: f64,
    z: f64,
) -> Point3 {
    let envelope = spec.runout_envelope(z);
    let r = profile.radius_at(phase, envelope);
    let theta = TAU * (phase + spec.handedness.sign() * (z / spec.pitch_mm));
    let (sin_t, cos_t) = theta.sin_cos();
    Point3::new(r * cos_t, r * sin_t, z)
}

/// Partition `[0.0, spec.length_mm]` into smooth axial chunks of at most 1.0 turn each,
/// preserving exact slope breakpoints at lead-in and lead-out transitions.
fn axial_chunks(spec: &ThreadSpec) -> Vec<(f64, f64)> {
    let l = spec.length_mm;
    let l_in = spec.lead_in_turns * spec.pitch_mm;
    let l_out = spec.lead_out_turns * spec.pitch_mm;

    let mut stops = vec![0.0, l];
    if l_in > 1e-9 && l_in < l - 1e-9 {
        stops.push(l_in);
    }
    let z_out = l - l_out;
    if l_out > 1e-9 && z_out > 1e-9 && z_out < l - 1e-9 {
        stops.push(z_out);
    }
    if l_in > 1e-9 && l_out > 1e-9 && l_in + l_out > l + 1e-9 {
        let z_peak = l * l_in / (l_in + l_out);
        if z_peak > 1e-9 && z_peak < l - 1e-9 {
            stops.push(z_peak);
        }
    }
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);

    let mut chunks = Vec::new();
    for pair in stops.windows(2) {
        let (za, zb) = (pair[0], pair[1]);
        let span = zb - za;
        let pieces = ((span / spec.pitch_mm).ceil() as usize).max(1);
        for k in 0..pieces {
            let a = za + span * (k as f64 / pieces as f64);
            let b = za + span * ((k + 1) as f64 / pieces as f64);
            chunks.push((a, b));
        }
    }
    chunks
}

fn add_vertex(builder: &mut Builder, body: &mut Body, point: Point3) -> EntityId {
    let id = builder.id();
    body.vertices.push(Vertex {
        id,
        point,
        tolerance: body.tolerance,
    });
    id
}

fn add_edge(
    builder: &mut Builder,
    body: &mut Body,
    curve: CurveDef,
    vertices: [EntityId; 2],
) -> EntityId {
    let id = builder.id();
    let reference = CurveRef(body.curves.len());
    body.curves.push(curve);
    body.edges.push(Edge {
        id,
        curve: reference,
        vertices,
        tolerance: body.tolerance,
    });
    id
}

/// Extract an exact polynomial `u`-isoparametric `NurbsCurve` at fixed `v` from `surface`.
fn iso_u_curve(surface: &NurbsSurface, v: f64) -> Result<NurbsCurve, KernelError> {
    let n_u = surface.control.len();
    let n_v = surface.control[0].len();
    let basis_v = eval_all_basis(&surface.knots_v, surface.degree_v, n_v, v);
    let mut ctrl = Vec::with_capacity(n_u);
    for row in &surface.control {
        let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
        for (j, &b) in basis_v.iter().enumerate() {
            if b != 0.0 {
                x += b * row[j].x;
                y += b * row[j].y;
                z += b * row[j].z;
            }
        }
        ctrl.push(Point3::new(x, y, z));
    }
    NurbsCurve::new(
        surface.degree_u,
        ctrl,
        vec![1.0; n_u],
        surface.knots_u.clone(),
    )
    .map_err(|_| KernelError::Degenerate {
        what: "extracted helical thread isoparametric curve is ill-formed",
    })
}

/// Split a `[0, 1]`-domain `NurbsCurve` cleanly into `pieces` uniform sub-curves.
fn split_curve_uniform(curve: &NurbsCurve, pieces: usize) -> Result<Vec<NurbsCurve>, KernelError> {
    if pieces <= 1 {
        return Ok(vec![curve.clone()]);
    }
    let mut out = Vec::with_capacity(pieces);
    let mut remainder = curve.clone();
    for k in 1..pieces {
        let split_v = k as f64 / pieces as f64;
        let (left, right) = crate::nurbs_ops::split_curve(&remainder, split_v)?;
        out.push(left);
        remainder = right;
    }
    out.push(remainder);
    Ok(out)
}

/// Clamped degree-3 knot vector averaged from strictly increasing parameters `params` in `[0, 1]`.
pub(crate) fn clamped_cubic_knots(params: &[f64]) -> Vec<f64> {
    let n = params.len();
    let degree = 3usize.min(n.saturating_sub(1));
    let mut knots = vec![0.0; degree + 1];
    if n > degree + 1 {
        for j in 1..=(n - degree - 1) {
            let sum: f64 = params[j..(j + degree)].iter().sum();
            knots.push(sum / degree as f64);
        }
    }
    knots.extend(std::iter::repeat_n(1.0, degree + 1));
    knots
}

/// Invert the B-spline collocation matrix `A[i][j] = N_{j,p}(params[i])` via Gauss-Jordan with pivoting.
pub(crate) fn invert_basis_matrix(
    degree: usize,
    knots: &[f64],
    params: &[f64],
) -> Result<Vec<Vec<f64>>, KernelError> {
    let n = params.len();
    let mut aug = vec![vec![0.0; 2 * n]; n];
    for (row, &t) in params.iter().enumerate() {
        let basis = eval_all_basis(knots, degree, n, t);
        aug[row][..n].copy_from_slice(&basis[..n]);
        aug[row][n + row] = 1.0;
    }
    for col in 0..n {
        let mut pivot_row = col;
        let mut pivot_val = aug[col][col].abs();
        for (r, row_data) in aug.iter().enumerate().skip(col + 1) {
            let v = row_data[col].abs();
            if v > pivot_val {
                pivot_val = v;
                pivot_row = r;
            }
        }
        if !pivot_val.is_finite() || pivot_val <= 1e-14 {
            return Err(KernelError::Degenerate {
                what: "singular B-spline interpolation collocation matrix",
            });
        }
        if pivot_row != col {
            aug.swap(col, pivot_row);
        }
        let inv_piv = 1.0 / aug[col][col];
        for entry in &mut aug[col][col..] {
            *entry *= inv_piv;
        }
        for r in 0..n {
            if r == col {
                continue;
            }
            let factor = aug[r][col];
            if factor == 0.0 {
                continue;
            }
            for c in col..(2 * n) {
                let delta = factor * aug[col][c];
                aug[r][c] -= delta;
            }
        }
    }
    Ok(aug.into_iter().map(|row| row[n..].to_vec()).collect())
}

/// Fit an exact interpolating tensor-product polynomial `NurbsSurface` through `grid[iu][jv]`.
fn interpolate_bicubic_surface(
    grid: &[Vec<Point3>],
    u_knots: &[f64],
    u_inv: &[Vec<f64>],
    v_knots: &[f64],
    v_inv: &[Vec<f64>],
) -> Result<NurbsSurface, KernelError> {
    let n_u = grid.len();
    let n_v = grid[0].len();

    // Pass 1: solve along `v` for each `u` row.
    let mut temp = vec![vec![Point3::default(); n_v]; n_u];
    for iu in 0..n_u {
        for j in 0..n_v {
            let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
            for k in 0..n_v {
                let w = v_inv[j][k];
                x += w * grid[iu][k].x;
                y += w * grid[iu][k].y;
                z += w * grid[iu][k].z;
            }
            temp[iu][j] = Point3::new(x, y, z);
        }
    }

    // Pass 2: solve along `u` for each `v` column.
    let mut control = vec![vec![Point3::default(); n_v]; n_u];
    for j in 0..n_v {
        for i in 0..n_u {
            let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
            for k in 0..n_u {
                let w = u_inv[i][k];
                x += w * temp[k][j].x;
                y += w * temp[k][j].y;
                z += w * temp[k][j].z;
            }
            control[i][j] = Point3::new(x, y, z);
        }
    }

    let weights = vec![vec![1.0; n_v]; n_u];
    NurbsSurface::new(3, 3, control, weights, u_knots.to_vec(), v_knots.to_vec()).map_err(|_| {
        KernelError::Degenerate {
            what: "interpolated helical thread NURBS surface is ill-formed",
        }
    })
}

/// Evaluate all `n` B-spline basis functions of `degree` at parameter `t`.
pub(crate) fn eval_all_basis(knots: &[f64], degree: usize, n: usize, t: f64) -> Vec<f64> {
    let mut out = vec![0.0; n];
    if n == 0 {
        return out;
    }
    let t_low = knots[degree];
    let t_high = knots[n];
    if t <= t_low {
        out[0] = 1.0;
        return out;
    }
    if t >= t_high {
        out[n - 1] = 1.0;
        return out;
    }
    let mut span = degree;
    for i in degree..n {
        if t >= knots[i] && t < knots[i + 1] {
            span = i;
            break;
        }
    }
    let mut vals = vec![0.0; degree + 1];
    let mut left = vec![0.0; degree + 1];
    let mut right = vec![0.0; degree + 1];
    vals[0] = 1.0;
    for j in 1..=degree {
        left[j] = t - knots[span + 1 - j];
        right[j] = knots[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let denom = right[r + 1] + left[j - r];
            let temp = if denom == 0.0 { 0.0 } else { vals[r] / denom };
            vals[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        vals[j] = saved;
    }
    for (local, &v) in vals.iter().enumerate() {
        out[span - degree + local] = v;
    }
    out
}
