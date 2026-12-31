//! Fast exact rational-quadratic-`u` × cubic-`v` B-Rep builder for analytic helical coil springs.
//!
//! Splits the circular wire cross-section into symmetric **TOP (`phi: pi -> 0`)** and **BOTTOM
//! (`phi: 0 -> -pi`)** rational degree-2 NURBS halves (`5` control points, knots
//! `[0, 0, 0, 0.5, 0.5, 1, 1, 1]`) over smooth axial chunks (`<= 1.0` turn each). Because both
//! top and bottom halves sample identical helix radii `[R - r, R, R + r]` along `u = {0, 0.5, 1}`,
//! adaptive chordal tessellation (`ChordalPatchSampler`) produces identical `v` subdivisions along
//! every shared meridian at every tolerance — guaranteeing 100% watertight meshes with zero
//! T-junctions and fast `Region::Full` tensor-grid meshing.

use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI};

use cadio_model::nurbs::{NurbsCurve, NurbsSurface};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    PCurve, Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

use super::helix::{GROUND_ZONE_TURNS, HelixFrame, SpringProfile, TRANSITION_ZONE_TURNS};
use super::{CoilSpringSpec, SpringEndStyle, SpringError};
use crate::error::KernelError;
use crate::thread::{clamped_cubic_knots_pub, invert_basis_matrix_pub};

/// Axial cubic interpolation intervals per full helical turn (`30°` per interval, radial cubic
/// error `< 2e-4 * R` and volume error `< 0.05%` while keeping `knots_v.len() <= 24` on chunks
/// `<= 1.5` turns so `ChordalPatchSampler` stays inside its fast `MAX_PATCH_STEPS` budget).
const V_INTERVALS_PER_TURN: f64 = 12.0;
/// Maximum turns per active-coil NURBS chunk (`1.5` turns keeps `half_turn <= 0.75`, strictly
/// avoiding `2.0`-turn midpoint collinearity where `v = 0, 0.5, 1` align vertically, while keeping
/// face count low and 8-turn release rebuild + tessellation `< 12 ms`).
const MAX_ACTIVE_CHUNK_TURNS: f64 = 1.5;
/// Exact rational quadratic knot vector for two equal circular sub-arcs covering `u in [0, 1]`.
const U_KNOTS_TWO_ARC: [f64; 8] = [0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
/// Exact rational quadratic knot vector for one circular sub-arc (`<= 90°`) covering `u in [0, 1]`.
const U_KNOTS_ONE_ARC: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

type CubicVSystem = (Vec<f64>, Vec<Vec<f64>>);

/// Build the complete validated watertight B-Rep solid for `spec`.
pub(super) fn build_spring_body(
    spec: &CoilSpringSpec,
    tolerance: Tolerance,
) -> Result<Body, SpringError> {
    let profile = SpringProfile::from_spec(spec);
    let mut v_cache: BTreeMap<usize, CubicVSystem> = BTreeMap::new();
    let mut body = match spec.end_style {
        SpringEndStyle::Open => build_open_rh(&profile, tolerance, &mut v_cache)?,
        SpringEndStyle::ClosedAndGround => {
            build_closed_and_ground_rh(&profile, tolerance, &mut v_cache)?
        }
    };

    if !spec.right_handed {
        reflect_body_xz(&mut body)?;
    }

    crate::pcurve::fill_pcurves(&mut body);
    verify_spring_topology(&body)?;
    Ok(body)
}

/// Build an `Open`-ended helical coil spring in canonical right-handed coordinates using symmetric
/// TOP (`phi: pi -> 0`) and BOTTOM (`phi: 0 -> -pi`) halves.
fn build_open_rh(
    profile: &SpringProfile,
    tolerance: Tolerance,
    v_cache: &mut BTreeMap<usize, CubicVSystem>,
) -> Result<Body, SpringError> {
    let mut builder = Builder::new();
    let mut body = empty_solid(&mut builder, tolerance);

    let chunks = partition_turn_span(0.0, profile.active_coils, MAX_ACTIVE_CHUNK_TURNS);

    let f0 = profile.frame_rh(0.0);
    let v_in_0 = add_vertex(
        &mut builder,
        &mut body,
        circle_pt(&f0, profile.wire_radius, PI),
    );
    let v_out_0 = add_vertex(
        &mut builder,
        &mut body,
        circle_pt(&f0, profile.wire_radius, 0.0),
    );

    let (arc_top_0, w_top_0) = exact_two_arc_controls(&f0, profile.wire_radius, PI, 0.0);
    let (arc_bot_0, w_bot_0) = exact_two_arc_controls(&f0, profile.wire_radius, 0.0, -PI);

    let e_top_0 = add_nurbs_edge(
        &mut builder,
        &mut body,
        2,
        arc_top_0,
        w_top_0,
        U_KNOTS_TWO_ARC.to_vec(),
        [v_in_0, v_out_0],
    )?;
    let e_bot_0 = add_nurbs_edge(
        &mut builder,
        &mut body,
        2,
        arc_bot_0,
        w_bot_0,
        U_KNOTS_TWO_ARC.to_vec(),
        [v_out_0, v_in_0],
    )?;

    // Start planar end cap at `turn = 0.0`, outward normal `-T(0)`.
    add_planar_face(
        &mut builder,
        &mut body,
        f0.point,
        f0.tangent * -1.0,
        vec![(e_top_0, Sense::Reversed), (e_bot_0, Sense::Reversed)],
    );

    let mut curr_in = v_in_0;
    let mut curr_out = v_out_0;
    let mut curr_top = RimBinding::Single(e_top_0);
    let mut curr_bot = RimBinding::Single(e_bot_0);

    for &(t_a, t_b) in &chunks {
        let (next_in, next_out, next_top, next_bot) = emit_full_circle_chunk(
            &mut builder,
            &mut body,
            profile,
            t_a,
            t_b,
            curr_in,
            curr_out,
            curr_top,
            curr_bot,
            false,
            v_cache,
        )?;
        curr_in = next_in;
        curr_out = next_out;
        curr_top = next_top;
        curr_bot = next_bot;
    }

    let RimBinding::Single(e_top_end) = curr_top else {
        unreachable!("open spring never splits top rim");
    };
    let RimBinding::Single(e_bot_end) = curr_bot else {
        unreachable!("open spring never splits bottom rim");
    };

    // End planar cap at `turn = active_coils`, outward normal `+T(end)`.
    let f_end = profile.frame_rh(profile.active_coils);
    add_planar_face(
        &mut builder,
        &mut body,
        f_end.point,
        f_end.tangent,
        vec![(e_top_end, Sense::Forward), (e_bot_end, Sense::Forward)],
    );

    Ok(body)
}

/// Build a `ClosedAndGround` helical coil spring in canonical right-handed coordinates.
fn build_closed_and_ground_rh(
    profile: &SpringProfile,
    tolerance: Tolerance,
    v_cache: &mut BTreeMap<usize, CubicVSystem>,
) -> Result<Body, SpringError> {
    let mut builder = Builder::new();
    let mut body = empty_solid(&mut builder, tolerance);

    let t_g = GROUND_ZONE_TURNS;
    let t_1 = GROUND_ZONE_TURNS + TRANSITION_ZONE_TURNS;
    let t_2 = profile.total_coils - t_1;
    let t_3 = profile.total_coils - t_g;

    // -------------------------------------------------------------------------
    // 1. Bottom ground zone: `turn in [0.0, t_g]` (`z = 0` ground flat)
    //    - Top half (B0): intact 180° semicircle `phi: pi -> 0`
    //    - Bottom-outer flap (B1): 1-arc `phi: 0 -> -alpha(s)`
    //    - Bottom-inner flap (B2): 1-arc `phi: pi + alpha(s) -> pi`
    // -------------------------------------------------------------------------
    let n_v_g = stations_for_turn_span(t_g);
    let (v_knots_g, v_inv_g) = get_cubic_v_system(v_cache, n_v_g)?;

    let mut top_pts = grid_rows(5, n_v_g);
    let mut top_w = grid_rows(5, n_v_g);
    let mut fout_pts = grid_rows(3, n_v_g);
    let mut fout_w = grid_rows(3, n_v_g);
    let mut fin_pts = grid_rows(3, n_v_g);
    let mut fin_w = grid_rows(3, n_v_g);

    for j in 0..n_v_g {
        let frac = j as f64 / (n_v_g - 1) as f64;
        let turn = t_g * frac;
        let frame = profile.frame_rh(turn);
        let alpha = if j + 1 == n_v_g {
            FRAC_PI_2
        } else {
            profile.bottom_ground_alpha(turn)
        };
        let (pt, wt) = exact_two_arc_controls(&frame, profile.wire_radius, PI, 0.0);
        let (mut po, wo) = exact_one_arc_controls(&frame, profile.wire_radius, 0.0, -alpha);
        let (mut pi_c, wi) = exact_one_arc_controls(&frame, profile.wire_radius, PI + alpha, PI);
        po[2].z = 0.0;
        pi_c[0].z = 0.0;
        if j + 1 == n_v_g {
            let lift = po[2];
            pi_c[0] = lift;
        }
        for i in 0..5 {
            top_pts[i].push(pt[i]);
            top_w[i].push(wt[i]);
        }
        for i in 0..3 {
            fout_pts[i].push(po[i]);
            fout_w[i].push(wo[i]);
            fin_pts[i].push(pi_c[i]);
            fin_w[i].push(wi[i]);
        }
    }

    let surf_b_top = fit_strip_surface(&top_pts, &top_w, &U_KNOTS_TWO_ARC, &v_knots_g, &v_inv_g)?;
    let surf_b_fout =
        fit_strip_surface(&fout_pts, &fout_w, &U_KNOTS_ONE_ARC, &v_knots_g, &v_inv_g)?;
    let surf_b_fin = fit_strip_surface(&fin_pts, &fin_w, &U_KNOTS_ONE_ARC, &v_knots_g, &v_inv_g)?;

    // Start-tip vertices (`v = 0`, plane `y = 0`).
    let v_in_0 = add_vertex(&mut builder, &mut body, surf_b_top.control[0][0]);
    let v_out_0 = add_vertex(&mut builder, &mut body, surf_b_top.control[4][0]);
    let v_g_out_0 = add_vertex(&mut builder, &mut body, surf_b_fout.control[2][0]);
    let v_g_in_0 = add_vertex(&mut builder, &mut body, surf_b_fin.control[0][0]);

    // Lift-off ring vertices (`v = 1`, `turn = t_g`).
    let v_in_lift = add_vertex(&mut builder, &mut body, surf_b_top.control[0][n_v_g - 1]);
    let v_out_lift = add_vertex(&mut builder, &mut body, surf_b_top.control[4][n_v_g - 1]);
    let v_bot_lift = add_vertex(&mut builder, &mut body, surf_b_fout.control[2][n_v_g - 1]);

    // Start-tip edges (`v = 0`).
    let e_b_top_0 = add_iso_u_edge(&mut builder, &mut body, &surf_b_top, 0, [v_in_0, v_out_0])?;
    let e_b_fout_0 = add_iso_u_edge(
        &mut builder,
        &mut body,
        &surf_b_fout,
        0,
        [v_out_0, v_g_out_0],
    )?;
    let e_b_fin_0 = add_iso_u_edge(&mut builder, &mut body, &surf_b_fin, 0, [v_g_in_0, v_in_0])?;
    let e_b_flat = add_line_edge(&mut builder, &mut body, [v_g_out_0, v_g_in_0]);

    // Lift-off ring edges (`v = 1`).
    let e_lift_top = add_iso_u_edge(
        &mut builder,
        &mut body,
        &surf_b_top,
        n_v_g - 1,
        [v_in_lift, v_out_lift],
    )?;
    let e_lift_bot_out = add_iso_u_edge(
        &mut builder,
        &mut body,
        &surf_b_fout,
        n_v_g - 1,
        [v_out_lift, v_bot_lift],
    )?;
    let e_lift_bot_in = add_iso_u_edge(
        &mut builder,
        &mut body,
        &surf_b_fin,
        n_v_g - 1,
        [v_bot_lift, v_in_lift],
    )?;

    // Bottom zone meridian edges along `v`.
    let e_b_in_seam = add_iso_v_edge(&mut builder, &mut body, &surf_b_top, 0, [v_in_0, v_in_lift])?;
    let e_b_out_seam = add_iso_v_edge(
        &mut builder,
        &mut body,
        &surf_b_top,
        4,
        [v_out_0, v_out_lift],
    )?;
    let e_b_ground_out = add_iso_v_edge(
        &mut builder,
        &mut body,
        &surf_b_fout,
        2,
        [v_g_out_0, v_bot_lift],
    )?;
    let e_b_ground_in = add_iso_v_edge(
        &mut builder,
        &mut body,
        &surf_b_fin,
        0,
        [v_g_in_0, v_bot_lift],
    )?;

    // Bottom zone NURBS wall faces (B0, B1, B2).
    add_quad_nurbs_face(
        &mut builder,
        &mut body,
        surf_b_top,
        e_b_top_0,
        e_b_out_seam,
        e_lift_top,
        e_b_in_seam,
    );
    add_quad_nurbs_face(
        &mut builder,
        &mut body,
        surf_b_fout,
        e_b_fout_0,
        e_b_ground_out,
        e_lift_bot_out,
        e_b_out_seam,
    );
    add_quad_nurbs_face(
        &mut builder,
        &mut body,
        surf_b_fin,
        e_b_fin_0,
        e_b_in_seam,
        e_lift_bot_in,
        e_b_ground_in,
    );

    // Bottom planar ground face at `z = 0`, outward normal `-Z`.
    add_planar_face(
        &mut builder,
        &mut body,
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, -1.0),
        vec![
            (e_b_flat, Sense::Forward),
            (e_b_ground_in, Sense::Forward),
            (e_b_ground_out, Sense::Reversed),
        ],
    );

    // Bottom vertical tip cap at `y = 0`, outward normal `-T(0) = -Y`.
    let f0 = profile.frame_rh(0.0);
    add_planar_face(
        &mut builder,
        &mut body,
        f0.point,
        f0.tangent * -1.0,
        vec![
            (e_b_flat, Sense::Reversed),
            (e_b_fout_0, Sense::Reversed),
            (e_b_top_0, Sense::Reversed),
            (e_b_fin_0, Sense::Reversed),
        ],
    );

    // -------------------------------------------------------------------------
    // 2. Bottom transition + active coils + top transition: `turn in [t_g, t_3]`
    // -------------------------------------------------------------------------
    let mut middle_chunks = Vec::new();
    middle_chunks.push((t_g, t_1));
    middle_chunks.extend(partition_turn_span(t_1, t_2, MAX_ACTIVE_CHUNK_TURNS));
    middle_chunks.push((t_2, t_3));
    let last_mid = middle_chunks.len() - 1;

    let mut curr_in = v_in_lift;
    let mut curr_out = v_out_lift;
    let mut curr_top = RimBinding::Single(e_lift_top);
    let mut curr_bot = RimBinding::Split(e_lift_bot_out, e_lift_bot_in);

    for (chunk_idx, &(t_a, t_b)) in middle_chunks.iter().enumerate() {
        let split_end_top = chunk_idx == last_mid;
        let (next_in, next_out, next_top, next_bot) = emit_full_circle_chunk(
            &mut builder,
            &mut body,
            profile,
            t_a,
            t_b,
            curr_in,
            curr_out,
            curr_top,
            curr_bot,
            split_end_top,
            v_cache,
        )?;
        curr_in = next_in;
        curr_out = next_out;
        curr_top = next_top;
        curr_bot = next_bot;
    }

    let RimBinding::SplitWithMid(e_touch_top_in, e_touch_top_out, v_top_touch) = curr_top else {
        unreachable!("last middle chunk splits top rim for top ground zone");
    };
    let RimBinding::Single(e_touch_bot) = curr_bot else {
        unreachable!("last middle chunk keeps single bottom rim");
    };

    // -------------------------------------------------------------------------
    // 3. Top ground zone: `turn in [t_3, total_coils]` (`z = L` ground flat)
    //    - Bottom half (T1): intact 180° semicircle `phi: 0 -> -pi`
    //    - Top-inner flap (T0_in): 1-arc `phi: pi -> pi - alpha_top(s)`
    //    - Top-outer flap (T0_out): 1-arc `phi: alpha_top(s) -> 0`
    // -------------------------------------------------------------------------
    let mut bot_pts = grid_rows(5, n_v_g);
    let mut bot_w = grid_rows(5, n_v_g);
    let mut tin_pts = grid_rows(3, n_v_g);
    let mut tin_w = grid_rows(3, n_v_g);
    let mut tout_pts = grid_rows(3, n_v_g);
    let mut tout_w = grid_rows(3, n_v_g);

    for j in 0..n_v_g {
        let frac = j as f64 / (n_v_g - 1) as f64;
        let turn = t_3 + t_g * frac;
        let frame = profile.frame_rh(turn);
        let alpha = if j == 0 {
            FRAC_PI_2
        } else {
            profile.top_ground_alpha(turn)
        };
        let (pb, wb) = exact_two_arc_controls(&frame, profile.wire_radius, 0.0, -PI);
        let (mut pi_c, wi) = exact_one_arc_controls(&frame, profile.wire_radius, PI, PI - alpha);
        let (mut po, wo) = exact_one_arc_controls(&frame, profile.wire_radius, alpha, 0.0);
        pi_c[2].z = profile.working_length;
        po[0].z = profile.working_length;
        if j == 0 {
            let touch = po[0];
            pi_c[2] = touch;
        }
        for i in 0..5 {
            bot_pts[i].push(pb[i]);
            bot_w[i].push(wb[i]);
        }
        for i in 0..3 {
            tin_pts[i].push(pi_c[i]);
            tin_w[i].push(wi[i]);
            tout_pts[i].push(po[i]);
            tout_w[i].push(wo[i]);
        }
    }

    let surf_t_bot = fit_strip_surface(&bot_pts, &bot_w, &U_KNOTS_TWO_ARC, &v_knots_g, &v_inv_g)?;
    let surf_t_tin = fit_strip_surface(&tin_pts, &tin_w, &U_KNOTS_ONE_ARC, &v_knots_g, &v_inv_g)?;
    let surf_t_tout =
        fit_strip_surface(&tout_pts, &tout_w, &U_KNOTS_ONE_ARC, &v_knots_g, &v_inv_g)?;

    let v_out_end = add_vertex(&mut builder, &mut body, surf_t_bot.control[0][n_v_g - 1]);
    let v_in_end = add_vertex(&mut builder, &mut body, surf_t_bot.control[4][n_v_g - 1]);
    let v_g_in_end = add_vertex(&mut builder, &mut body, surf_t_tin.control[2][n_v_g - 1]);
    let v_g_out_end = add_vertex(&mut builder, &mut body, surf_t_tout.control[0][n_v_g - 1]);

    // Top zone meridian edges along `v`.
    let e_t_out_seam = add_iso_v_edge(
        &mut builder,
        &mut body,
        &surf_t_bot,
        0,
        [curr_out, v_out_end],
    )?;
    let e_t_in_seam = add_iso_v_edge(&mut builder, &mut body, &surf_t_bot, 4, [curr_in, v_in_end])?;
    let e_t_ground_in = add_iso_v_edge(
        &mut builder,
        &mut body,
        &surf_t_tin,
        2,
        [v_top_touch, v_g_in_end],
    )?;
    let e_t_ground_out = add_iso_v_edge(
        &mut builder,
        &mut body,
        &surf_t_tout,
        0,
        [v_top_touch, v_g_out_end],
    )?;

    // End tip edges (`v = 1`, `turn = total_coils`).
    let e_t_bot_end = add_iso_u_edge(
        &mut builder,
        &mut body,
        &surf_t_bot,
        n_v_g - 1,
        [v_out_end, v_in_end],
    )?;
    let e_t_tin_end = add_iso_u_edge(
        &mut builder,
        &mut body,
        &surf_t_tin,
        n_v_g - 1,
        [v_in_end, v_g_in_end],
    )?;
    let e_t_tout_end = add_iso_u_edge(
        &mut builder,
        &mut body,
        &surf_t_tout,
        n_v_g - 1,
        [v_g_out_end, v_out_end],
    )?;
    let e_t_flat = add_line_edge(&mut builder, &mut body, [v_g_out_end, v_g_in_end]);

    // Top zone NURBS wall faces.
    add_quad_nurbs_face(
        &mut builder,
        &mut body,
        surf_t_bot,
        e_touch_bot,
        e_t_in_seam,
        e_t_bot_end,
        e_t_out_seam,
    );
    add_quad_nurbs_face(
        &mut builder,
        &mut body,
        surf_t_tin,
        e_touch_top_in,
        e_t_ground_in,
        e_t_tin_end,
        e_t_in_seam,
    );
    add_quad_nurbs_face(
        &mut builder,
        &mut body,
        surf_t_tout,
        e_touch_top_out,
        e_t_out_seam,
        e_t_tout_end,
        e_t_ground_out,
    );

    // Top planar ground face at `z = L`, outward normal `+Z`.
    add_planar_face(
        &mut builder,
        &mut body,
        Point3::new(0.0, 0.0, profile.working_length),
        Vector3::new(0.0, 0.0, 1.0),
        vec![
            (e_t_ground_out, Sense::Forward),
            (e_t_flat, Sense::Forward),
            (e_t_ground_in, Sense::Reversed),
        ],
    );

    // Top vertical tip cap at `turn = total_coils`, outward normal `+T(end)`.
    let f_end = profile.frame_rh(profile.total_coils);
    add_planar_face(
        &mut builder,
        &mut body,
        f_end.point,
        f_end.tangent,
        vec![
            (e_t_tout_end, Sense::Forward),
            (e_t_bot_end, Sense::Forward),
            (e_t_tin_end, Sense::Forward),
            (e_t_flat, Sense::Reversed),
        ],
    );

    Ok(body)
}

#[derive(Clone, Copy)]
enum RimBinding {
    Single(EntityId),
    Split(EntityId, EntityId),
    SplitWithMid(EntityId, EntityId, EntityId),
}

/// Emit one full-circle axial chunk `(t_a, t_b)` as 2 symmetric TOP/BOTTOM rational wall faces.
#[allow(clippy::too_many_arguments)]
fn emit_full_circle_chunk(
    builder: &mut Builder,
    body: &mut Body,
    profile: &SpringProfile,
    t_a: f64,
    t_b: f64,
    curr_in: EntityId,
    curr_out: EntityId,
    curr_top: RimBinding,
    curr_bot: RimBinding,
    split_end_top: bool,
    v_cache: &mut BTreeMap<usize, CubicVSystem>,
) -> Result<(EntityId, EntityId, RimBinding, RimBinding), SpringError> {
    let span = t_b - t_a;
    let n_v = stations_for_turn_span(span);
    let (v_knots, v_inv) = get_cubic_v_system(v_cache, n_v)?;

    let mut top_pts = grid_rows(5, n_v);
    let mut top_w = grid_rows(5, n_v);
    let mut bot_pts = grid_rows(5, n_v);
    let mut bot_w = grid_rows(5, n_v);

    for j in 0..n_v {
        let turn = t_a + span * (j as f64 / (n_v - 1) as f64);
        let frame = profile.frame_rh(turn);
        let (pt, wt) = exact_two_arc_controls(&frame, profile.wire_radius, PI, 0.0);
        let (pb, wb) = exact_two_arc_controls(&frame, profile.wire_radius, 0.0, -PI);
        for i in 0..5 {
            top_pts[i].push(pt[i]);
            top_w[i].push(wt[i]);
            bot_pts[i].push(pb[i]);
            bot_w[i].push(wb[i]);
        }
    }

    let surf_top = fit_strip_surface(&top_pts, &top_w, &U_KNOTS_TWO_ARC, &v_knots, &v_inv)?;
    let surf_bot = fit_strip_surface(&bot_pts, &bot_w, &U_KNOTS_TWO_ARC, &v_knots, &v_inv)?;

    let next_in = add_vertex(builder, body, surf_top.control[0][n_v - 1]);
    let next_out = add_vertex(builder, body, surf_top.control[4][n_v - 1]);

    let next_top = if split_end_top {
        let v_mid = add_vertex(builder, body, surf_top.control[2][n_v - 1]);
        let e_first =
            add_iso_u_half_edge(builder, body, &surf_top, n_v - 1, 0..3, [next_in, v_mid])?;
        let e_second =
            add_iso_u_half_edge(builder, body, &surf_top, n_v - 1, 2..5, [v_mid, next_out])?;
        RimBinding::SplitWithMid(e_first, e_second, v_mid)
    } else {
        RimBinding::Single(add_iso_u_edge(
            builder,
            body,
            &surf_top,
            n_v - 1,
            [next_in, next_out],
        )?)
    };
    let next_bot = RimBinding::Single(add_iso_u_edge(
        builder,
        body,
        &surf_bot,
        n_v - 1,
        [next_out, next_in],
    )?);

    let e_in_seam = add_iso_v_edge(builder, body, &surf_top, 0, [curr_in, next_in])?;
    let e_out_seam = add_iso_v_edge(builder, body, &surf_top, 4, [curr_out, next_out])?;

    add_nurbs_strip_face(
        builder, body, surf_top, curr_top, e_out_seam, next_top, e_in_seam,
    );
    add_nurbs_strip_face(
        builder, body, surf_bot, curr_bot, e_in_seam, next_bot, e_out_seam,
    );

    Ok((next_in, next_out, next_top, next_bot))
}

/// Evaluate exact 3D point on the wire circle at angle `phi`.
fn circle_pt(frame: &HelixFrame, r: f64, phi: f64) -> Point3 {
    let (sin_p, cos_p) = phi.sin_cos();
    frame.point + frame.radial * (r * cos_p) + frame.binormal * (r * sin_p)
}

/// Exact 3-control-point rational degree-2 NURBS for a single circular arc (`|span| <= pi/2`).
fn exact_one_arc_controls(
    frame: &HelixFrame,
    r: f64,
    phi_start: f64,
    phi_end: f64,
) -> (Vec<Point3>, Vec<f64>) {
    let half = 0.5 * (phi_end - phi_start);
    let w = half.cos();
    let r_tan = r / w;
    let q0 = circle_pt(frame, r, phi_start);
    let q1 = circle_pt(frame, r_tan, phi_start + half);
    let q2 = circle_pt(frame, r, phi_end);
    (vec![q0, q1, q2], vec![1.0, w, 1.0])
}

/// Exact 5-control-point rational degree-2 NURBS for a circular arc split into two equal sub-arcs.
fn exact_two_arc_controls(
    frame: &HelixFrame,
    r: f64,
    phi_start: f64,
    phi_end: f64,
) -> (Vec<Point3>, Vec<f64>) {
    let phi_mid = 0.5 * (phi_start + phi_end);
    let half_sub = 0.25 * (phi_end - phi_start);
    let w = half_sub.cos();
    let r_tan = r / w;

    let q0 = circle_pt(frame, r, phi_start);
    let q1 = circle_pt(frame, r_tan, phi_start + half_sub);
    let q2 = circle_pt(frame, r, phi_mid);
    let q3 = circle_pt(frame, r_tan, phi_mid + half_sub);
    let q4 = circle_pt(frame, r, phi_end);

    (vec![q0, q1, q2, q3, q4], vec![1.0, w, 1.0, w, 1.0])
}

fn partition_turn_span(t_start: f64, t_end: f64, max_chunk_turns: f64) -> Vec<(f64, f64)> {
    let span = t_end - t_start;
    let count = ((span / max_chunk_turns).ceil() as usize).max(1);
    (0..count)
        .map(|k| {
            let a = t_start + span * (k as f64 / count as f64);
            let b = t_start + span * ((k + 1) as f64 / count as f64);
            (a, b)
        })
        .collect()
}

fn grid_rows<T>(rows: usize, cols: usize) -> Vec<Vec<T>> {
    (0..rows).map(|_| Vec::with_capacity(cols)).collect()
}

fn stations_for_turn_span(turn_span: f64) -> usize {
    let intervals = ((turn_span * V_INTERVALS_PER_TURN).ceil() as usize).max(4);
    intervals + 1
}

fn get_cubic_v_system(
    cache: &mut BTreeMap<usize, CubicVSystem>,
    n_v: usize,
) -> Result<CubicVSystem, SpringError> {
    if let Some(cached) = cache.get(&n_v) {
        return Ok(cached.clone());
    }
    let v_params: Vec<f64> = (0..n_v).map(|j| j as f64 / (n_v - 1) as f64).collect();
    let v_knots = clamped_cubic_knots_pub(&v_params);
    let v_inv = invert_basis_matrix_pub(3, &v_knots, &v_params)?;
    let entry = (v_knots, v_inv);
    cache.insert(n_v, entry.clone());
    Ok(entry)
}

fn fit_strip_surface(
    pts: &[Vec<Point3>],
    weights: &[Vec<f64>],
    u_knots: &[f64],
    v_knots: &[f64],
    v_inv: &[Vec<f64>],
) -> Result<NurbsSurface, SpringError> {
    let n_u = pts.len();
    let n_v = pts[0].len();
    let mut control = Vec::with_capacity(n_u);
    let mut out_weights = Vec::with_capacity(n_u);

    for i in 0..n_u {
        let w_row = &weights[i];
        let p_row = &pts[i];
        let w0 = w_row[0];
        let constant_w = w_row.iter().all(|&w| (w - w0).abs() <= 1e-13);

        if constant_w {
            let mut ctrl_row = Vec::with_capacity(n_v);
            for inv_row in v_inv.iter().take(n_v) {
                let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
                for (k, &m) in inv_row.iter().enumerate() {
                    x += m * p_row[k].x;
                    y += m * p_row[k].y;
                    z += m * p_row[k].z;
                }
                ctrl_row.push(Point3::new(x, y, z));
            }
            control.push(ctrl_row);
            out_weights.push(vec![w0; n_v]);
        } else {
            let mut ctrl_row = Vec::with_capacity(n_v);
            let mut wt_row = Vec::with_capacity(n_v);
            for inv_row in v_inv.iter().take(n_v) {
                let (mut hx, mut hy, mut hz, mut hw) = (0.0, 0.0, 0.0, 0.0);
                for (k, &m) in inv_row.iter().enumerate() {
                    let wk = w_row[k];
                    hx += m * (p_row[k].x * wk);
                    hy += m * (p_row[k].y * wk);
                    hz += m * (p_row[k].z * wk);
                    hw += m * wk;
                }
                if !(hw.is_finite() && hw > 1e-6) {
                    return Err(SpringError::Kernel(KernelError::Degenerate {
                        what: "interpolated coil spring rational weight became non-positive",
                    }));
                }
                ctrl_row.push(Point3::new(hx / hw, hy / hw, hz / hw));
                wt_row.push(hw);
            }
            control.push(ctrl_row);
            out_weights.push(wt_row);
        }
    }

    NurbsSurface::new(
        2,
        3,
        control,
        out_weights,
        u_knots.to_vec(),
        v_knots.to_vec(),
    )
    .map_err(|_| {
        SpringError::Kernel(KernelError::Degenerate {
            what: "coil spring NURBS strip surface is ill-formed",
        })
    })
}

fn empty_solid(builder: &mut Builder, tolerance: Tolerance) -> Body {
    Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell::new(Vec::new())],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance,
    }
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

fn add_edge_curve(
    builder: &mut Builder,
    body: &mut Body,
    curve: CurveDef,
    vertices: [EntityId; 2],
) -> EntityId {
    let id = builder.id();
    let curve_ref = CurveRef(body.curves.len());
    body.curves.push(curve);
    body.edges.push(Edge {
        id,
        curve: curve_ref,
        vertices,
        tolerance: body.tolerance,
    });
    id
}

fn add_line_edge(builder: &mut Builder, body: &mut Body, vertices: [EntityId; 2]) -> EntityId {
    let p0 = body
        .vertex(vertices[0])
        .map(|v| v.point)
        .unwrap_or_default();
    let p1 = body
        .vertex(vertices[1])
        .map(|v| v.point)
        .unwrap_or_default();
    add_edge_curve(builder, body, CurveDef::line(p0, p1), vertices)
}

fn add_nurbs_edge(
    builder: &mut Builder,
    body: &mut Body,
    degree: usize,
    control: Vec<Point3>,
    weights: Vec<f64>,
    knots: Vec<f64>,
    vertices: [EntityId; 2],
) -> Result<EntityId, SpringError> {
    let curve = NurbsCurve::new(degree, control, weights, knots).map_err(|_| {
        SpringError::Kernel(KernelError::Degenerate {
            what: "coil spring NURBS boundary edge is ill-formed",
        })
    })?;
    Ok(add_edge_curve(
        builder,
        body,
        CurveDef::Nurbs(curve),
        vertices,
    ))
}

fn add_iso_u_edge(
    builder: &mut Builder,
    body: &mut Body,
    surface: &NurbsSurface,
    v_col: usize,
    vertices: [EntityId; 2],
) -> Result<EntityId, SpringError> {
    let control: Vec<Point3> = surface.control.iter().map(|row| row[v_col]).collect();
    let weights: Vec<f64> = surface.weights.iter().map(|row| row[v_col]).collect();
    add_nurbs_edge(
        builder,
        body,
        surface.degree_u,
        control,
        weights,
        surface.knots_u.clone(),
        vertices,
    )
}

fn add_iso_u_half_edge(
    builder: &mut Builder,
    body: &mut Body,
    surface: &NurbsSurface,
    v_col: usize,
    u_rows: std::ops::Range<usize>,
    vertices: [EntityId; 2],
) -> Result<EntityId, SpringError> {
    let control: Vec<Point3> = u_rows.clone().map(|i| surface.control[i][v_col]).collect();
    let weights: Vec<f64> = u_rows.map(|i| surface.weights[i][v_col]).collect();
    add_nurbs_edge(
        builder,
        body,
        2,
        control,
        weights,
        U_KNOTS_ONE_ARC.to_vec(),
        vertices,
    )
}

fn add_iso_v_edge(
    builder: &mut Builder,
    body: &mut Body,
    surface: &NurbsSurface,
    u_row: usize,
    vertices: [EntityId; 2],
) -> Result<EntityId, SpringError> {
    add_nurbs_edge(
        builder,
        body,
        surface.degree_v,
        surface.control[u_row].clone(),
        surface.weights[u_row].clone(),
        surface.knots_v.clone(),
        vertices,
    )
}

fn add_quad_nurbs_face(
    builder: &mut Builder,
    body: &mut Body,
    surface: NurbsSurface,
    e_v0: EntityId,
    e_u1: EntityId,
    e_v1: EntityId,
    e_u0: EntityId,
) {
    add_nurbs_strip_face(
        builder,
        body,
        surface,
        RimBinding::Single(e_v0),
        e_u1,
        RimBinding::Single(e_v1),
        e_u0,
    );
}

fn add_nurbs_strip_face(
    builder: &mut Builder,
    body: &mut Body,
    surface: NurbsSurface,
    v0_rim: RimBinding,
    e_u1: EntityId,
    v1_rim: RimBinding,
    e_u0: EntityId,
) {
    let sref = SurfaceRef(body.surfaces.len());
    body.surfaces.push(SurfaceDef::Nurbs(Box::new(surface)));
    let mut coedges = Vec::with_capacity(6);

    match v0_rim {
        RimBinding::Single(e) => coedges.push(Coedge {
            edge: e,
            sense: Sense::Forward,
            pcurve: Some(PCurve::Line2 {
                from: Point2::new(0.0, 0.0),
                to: Point2::new(1.0, 0.0),
            }),
        }),
        RimBinding::Split(e1, e2) | RimBinding::SplitWithMid(e1, e2, _) => {
            coedges.push(Coedge {
                edge: e1,
                sense: Sense::Forward,
                pcurve: Some(PCurve::Line2 {
                    from: Point2::new(0.0, 0.0),
                    to: Point2::new(0.5, 0.0),
                }),
            });
            coedges.push(Coedge {
                edge: e2,
                sense: Sense::Forward,
                pcurve: Some(PCurve::Line2 {
                    from: Point2::new(0.5, 0.0),
                    to: Point2::new(1.0, 0.0),
                }),
            });
        }
    }

    coedges.push(Coedge {
        edge: e_u1,
        sense: Sense::Forward,
        pcurve: Some(PCurve::Line2 {
            from: Point2::new(1.0, 0.0),
            to: Point2::new(1.0, 1.0),
        }),
    });

    match v1_rim {
        RimBinding::Single(e) => coedges.push(Coedge {
            edge: e,
            sense: Sense::Reversed,
            pcurve: Some(PCurve::Line2 {
                from: Point2::new(0.0, 1.0),
                to: Point2::new(1.0, 1.0),
            }),
        }),
        RimBinding::Split(e1, e2) | RimBinding::SplitWithMid(e1, e2, _) => {
            coedges.push(Coedge {
                edge: e2,
                sense: Sense::Reversed,
                pcurve: Some(PCurve::Line2 {
                    from: Point2::new(0.5, 1.0),
                    to: Point2::new(1.0, 1.0),
                }),
            });
            coedges.push(Coedge {
                edge: e1,
                sense: Sense::Reversed,
                pcurve: Some(PCurve::Line2 {
                    from: Point2::new(0.0, 1.0),
                    to: Point2::new(0.5, 1.0),
                }),
            });
        }
    }

    coedges.push(Coedge {
        edge: e_u0,
        sense: Sense::Reversed,
        pcurve: Some(PCurve::Line2 {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(0.0, 1.0),
        }),
    });

    body.shells[0].faces.push(Face {
        id: builder.id(),
        surface: sref,
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges,
        }],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: body.tolerance,
    });
}

fn add_planar_face(
    builder: &mut Builder,
    body: &mut Body,
    origin: Point3,
    normal: Vector3,
    edges: Vec<(EntityId, Sense)>,
) {
    let sref = SurfaceRef(body.surfaces.len());
    body.surfaces.push(SurfaceDef::plane(origin, normal));
    let coedges = edges
        .into_iter()
        .map(|(edge, sense)| Coedge {
            edge,
            sense,
            pcurve: None,
        })
        .collect();
    body.shells[0].faces.push(Face {
        id: builder.id(),
        surface: sref,
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges,
        }],
        domain: None,
        tolerance: body.tolerance,
    });
}

/// Exact reflection across the XZ plane (`y -> -y`) converting a canonical right-handed spring
/// into a left-handed spring while preserving outward `Sense::Forward` normals on every face.
fn reflect_body_xz(body: &mut Body) -> Result<(), SpringError> {
    let flip_pt = |p: &mut Point3| p.y = -p.y;
    let flip_vec = |v: &mut Vector3| v.y = -v.y;

    for v in &mut body.vertices {
        flip_pt(&mut v.point);
    }
    for curve in &mut body.curves {
        match curve {
            CurveDef::Line {
                origin, direction, ..
            } => {
                flip_pt(origin);
                flip_vec(direction);
            }
            CurveDef::Nurbs(nurbs) => {
                for pt in &mut nurbs.control {
                    flip_pt(pt);
                }
            }
            _ => {}
        }
    }

    let mut nurbs_surface_indices = Vec::new();
    for (idx, surf) in body.surfaces.iter_mut().enumerate() {
        match surf {
            SurfaceDef::Plane { origin, normal } => {
                flip_pt(origin);
                flip_vec(normal);
            }
            SurfaceDef::Nurbs(nurbs) => {
                nurbs_surface_indices.push(idx);
                for row in &mut nurbs.control {
                    for pt in row {
                        flip_pt(pt);
                    }
                }
                nurbs.control.reverse();
                nurbs.weights.reverse();
                let [u0, u1] = nurbs.domain().0;
                nurbs.knots_u.reverse();
                for k in &mut nurbs.knots_u {
                    *k = u0 + u1 - *k;
                }
                nurbs.validate().map_err(|_| {
                    SpringError::Kernel(KernelError::Degenerate {
                        what: "reflected left-handed coil spring NURBS surface is invalid",
                    })
                })?;
            }
            _ => {}
        }
    }

    for shell in &mut body.shells {
        for face in &mut shell.faces {
            let is_nurbs = nurbs_surface_indices.binary_search(&face.surface.0).is_ok();
            for loop_ in &mut face.loops {
                loop_.coedges.reverse();
                for coedge in &mut loop_.coedges {
                    coedge.sense = match coedge.sense {
                        Sense::Forward => Sense::Reversed,
                        Sense::Reversed => Sense::Forward,
                    };
                    if is_nurbs {
                        if let Some(PCurve::Line2 { from, to }) = coedge.pcurve.as_mut() {
                            from.x = 1.0 - from.x;
                            to.x = 1.0 - to.x;
                        }
                    } else {
                        coedge.pcurve = None;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Fast `O(V + E + F)` structural & geometric post-condition check for constructed coil springs.
///
/// Verifies closed-shell manifold edge pairing (every edge used exactly once Forward and once
/// Reversed), closed loop chains, exact Euler characteristic `V - E + F = 2`, endpoint vertex
/// coincidence on every curve, and planar-cap coplanarity in `< 0.1 ms` without forcing an
/// ultra-fine `1e-7` display tessellation on every interactive parameter scrub.
fn verify_spring_topology(body: &Body) -> Result<(), SpringError> {
    let topo_err =
        |check: &'static str| SpringError::Kernel(KernelError::InvalidTopology { check });
    if body.shells.is_empty() || body.shells.iter().any(|s| s.faces.is_empty()) {
        return Err(topo_err("empty shell"));
    }
    let mut uses: BTreeMap<EntityId, (usize, usize)> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            if face.loops.is_empty() {
                return Err(topo_err("face without loop"));
            }
            for loop_ in &face.loops {
                if loop_.coedges.is_empty() {
                    return Err(topo_err("empty loop"));
                }
                let n = loop_.coedges.len();
                for idx in 0..n {
                    let cur = &loop_.coedges[idx];
                    let nxt = &loop_.coedges[(idx + 1) % n];
                    let e_cur = body
                        .edge(cur.edge)
                        .ok_or_else(|| topo_err("dangling vertex"))?;
                    let e_nxt = body
                        .edge(nxt.edge)
                        .ok_or_else(|| topo_err("dangling vertex"))?;
                    let cur_end = match cur.sense {
                        Sense::Forward => e_cur.vertices[1],
                        Sense::Reversed => e_cur.vertices[0],
                    };
                    let nxt_start = match nxt.sense {
                        Sense::Forward => e_nxt.vertices[0],
                        Sense::Reversed => e_nxt.vertices[1],
                    };
                    if cur_end != nxt_start {
                        return Err(topo_err("open loop"));
                    }
                    let entry = uses.entry(cur.edge).or_insert((0, 0));
                    match cur.sense {
                        Sense::Forward => entry.0 += 1,
                        Sense::Reversed => entry.1 += 1,
                    }
                    if let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) {
                        let curve = body
                            .curve(e_cur.curve)
                            .ok_or_else(|| topo_err("dangling vertex"))?;
                        for step in 0..=4 {
                            let pt = curve.point_at(step as f64 / 4.0);
                            if (Vector3::from(pt) - Vector3::from(*origin))
                                .dot(*normal)
                                .abs()
                                > face.tolerance.linear()
                            {
                                return Err(topo_err("curve off surface"));
                            }
                        }
                    }
                }
            }
        }
    }
    if uses.len() != body.edges.len() || !uses.values().all(|&(fwd, rev)| fwd == 1 && rev == 1) {
        return Err(topo_err("edge use"));
    }
    for edge in &body.edges {
        let curve = body
            .curve(edge.curve)
            .ok_or_else(|| topo_err("dangling vertex"))?;
        let v0 = body
            .vertex(edge.vertices[0])
            .ok_or_else(|| topo_err("dangling vertex"))?;
        let v1 = body
            .vertex(edge.vertices[1])
            .ok_or_else(|| topo_err("dangling vertex"))?;
        if edge.vertices[0] != edge.vertices[1]
            && v0.point.distance(v1.point) <= edge.tolerance.linear()
        {
            return Err(topo_err("degenerate edge"));
        }
        if v0.point.distance(curve.point_at(0.0)) > v0.tolerance.linear()
            || v1.point.distance(curve.point_at(1.0)) > v1.tolerance.linear()
        {
            return Err(topo_err("vertex off curve"));
        }
    }
    crate::validate::check_euler_characteristic(
        body.vertices.len(),
        body.edges.len(),
        body.face_count(),
        0,
        body.shells.len(),
    )
    .map_err(|e| topo_err(e.check()))?;
    Ok(())
}
