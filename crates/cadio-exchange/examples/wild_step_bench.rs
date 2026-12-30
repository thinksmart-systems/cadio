//! Single-case 4-stage Wild STEP benchmark evaluator invoked by `scripts/wild_step_bench.py`.
//!
//! Runs four independent, non-panicking stages on one STEP fixture:
//!   Stage 1 — STEP import (into mm), optional industrial heal, structural validation,
//!             watertight tessellation, and ground-truth volume parity.
//!   Stage 2 — Local edits (`cut_through_hole`, `fillet_edges`, `shell`), each verified for
//!             structural validity and watertightness.
//!   Stage 3 — HLR 4-view orthographic drawing generation (`front`/`top`/`right`/`iso`) + SVG.
//!   Stage 4a — STEP re-export (single solid or assembly) for independent OCCT 7.9 readback.
//!
//! Emits one structured JSON object to stdout. Zero extra crate dependencies.

use std::collections::BTreeMap;
use std::env;
use std::f64::consts::TAU;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process;
use std::time::Instant;

use cadio_exchange::step::{
    Assembly, StepError, StepExportAssembly, StepImportReport, StepPartSpec,
    read_assembly_with_report_as, read_step_with_report_as, write_step, write_step_assembly,
};
use cadio_exchange::svg::svg_sheet;
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::heal::{HealOptions, heal_body};
use cadio_kernel::hlr::{
    DrawingProjection, ProjectedCurve2D, ProjectedEdgeKind, orthographic_sheet,
};
use cadio_kernel::shell::shell;
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::validate::validate;
use cadio_kernel::{Hole, cut_through_hole, is_closed, mass, tessellate_faces};
use cadio_model::commands::ShellParams;
use cadio_model::{
    Axis, Body, BodyKind, CurveDef, EntityId, OccurrencePlacement, Point3, Sense, SolidBoundary,
    SurfaceDef, Unit, Vector3,
};

struct Args {
    step_path: PathBuf,
    case_id: String,
    expected_solids: usize,
    expected_volume_mm3: f64,
    reexport_path: PathBuf,
    reexport_edited_path: Option<PathBuf>,
    trace: bool,
}

struct ImportedScene {
    is_assembly: bool,
    bodies: Vec<Body>,
    /// For assemblies: `(product_id, name, placement)` per entry in `bodies`.
    instance_meta: Vec<(String, String, OccurrencePlacement)>,
    report: StepImportReport,
}

fn parse_args() -> Result<Args, String> {
    let mut step_path = None;
    let mut case_id = None;
    let mut expected_solids = None;
    let mut expected_volume_mm3 = None;
    let mut reexport_path = None;
    let mut reexport_edited_path = None;
    let mut trace = false;

    let mut it = env::args().skip(1);
    while let Some(flag) = it.next() {
        let next = |name: &str, iter: &mut std::iter::Skip<env::Args>| -> Result<String, String> {
            iter.next()
                .ok_or_else(|| format!("{name} requires a value"))
        };
        match flag.as_str() {
            "--step" => step_path = Some(PathBuf::from(next("--step", &mut it)?)),
            "--id" => case_id = Some(next("--id", &mut it)?),
            "--expected-solids" => {
                let raw = next("--expected-solids", &mut it)?;
                expected_solids = Some(
                    raw.parse::<usize>()
                        .map_err(|_| format!("invalid --expected-solids: {raw}"))?,
                );
            }
            "--expected-vol" => {
                let raw = next("--expected-vol", &mut it)?;
                expected_volume_mm3 = Some(
                    raw.parse::<f64>()
                        .map_err(|_| format!("invalid --expected-vol: {raw}"))?,
                );
            }
            "--reexport" => reexport_path = Some(PathBuf::from(next("--reexport", &mut it)?)),
            "--reexport-edited" => {
                reexport_edited_path = Some(PathBuf::from(next("--reexport-edited", &mut it)?))
            }
            "--trace" => trace = true,
            other => return Err(format!("unknown flag: {other}")),
        }
    }

    Ok(Args {
        step_path: step_path.ok_or("--step is required")?,
        case_id: case_id.ok_or("--id is required")?,
        expected_solids: expected_solids.ok_or("--expected-solids is required")?,
        expected_volume_mm3: expected_volume_mm3.ok_or("--expected-vol is required")?,
        reexport_path: reexport_path.ok_or("--reexport is required")?,
        reexport_edited_path,
        trace,
    })
}

fn panic_str(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_owned()
    }
}

fn kind_name(kind: BodyKind) -> &'static str {
    match kind {
        BodyKind::Solid => "Solid",
        BodyKind::Sheet => "Sheet",
        BodyKind::Wire => "Wire",
        BodyKind::NonManifold => "NonManifold",
    }
}

fn place_body(body: &Body, p: OccurrencePlacement) -> Body {
    let mut b = body.clone();
    if p.spin.abs() > 1e-12 {
        b = b.rotated_about(Axis::Z, p.spin);
    }
    if p.tilt.abs() > 1e-12 {
        b = b.rotated_about(Axis::X, p.tilt);
    }
    if p.roll.abs() > 1e-12 {
        b = b.rotated_about(Axis::Y, p.roll);
    }
    if p.x.abs() > 1e-12 || p.y.abs() > 1e-12 || p.z.abs() > 1e-12 {
        b = b.translated([p.x, p.y, p.z]);
    }
    b
}

fn body_bounds(body: &Body) -> Option<(Point3, Point3)> {
    let mut lo = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut hi = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for edge in &body.edges {
        let [emin, emax] = mass::edge_bbox(body, edge);
        if emin[0].is_finite() && emax[0].is_finite() {
            lo.x = lo.x.min(emin[0]);
            lo.y = lo.y.min(emin[1]);
            lo.z = lo.z.min(emin[2]);
            hi.x = hi.x.max(emax[0]);
            hi.y = hi.y.max(emax[1]);
            hi.z = hi.z.max(emax[2]);
        }
    }
    for v in &body.vertices {
        lo.x = lo.x.min(v.point.x);
        lo.y = lo.y.min(v.point.y);
        lo.z = lo.z.min(v.point.z);
        hi.x = hi.x.max(v.point.x);
        hi.y = hi.y.max(v.point.y);
        hi.z = hi.z.max(v.point.z);
    }
    lo.x.is_finite().then_some((lo, hi))
}

fn scene_diagonal(bodies: &[Body]) -> f64 {
    let mut lo = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut hi = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for b in bodies {
        if let Some((b_lo, b_hi)) = body_bounds(b) {
            lo.x = lo.x.min(b_lo.x);
            lo.y = lo.y.min(b_lo.y);
            lo.z = lo.z.min(b_lo.z);
            hi.x = hi.x.max(b_hi.x);
            hi.y = hi.y.max(b_hi.y);
            hi.z = hi.z.max(b_hi.z);
        }
    }
    if !lo.x.is_finite() {
        return 1.0;
    }
    let dx = hi.x - lo.x;
    let dy = hi.y - lo.y;
    let dz = hi.z - lo.z;
    (dx * dx + dy * dy + dz * dz).sqrt().max(1e-3)
}

fn edge_approx_length(body: &Body, edge: &cadio_model::Edge) -> Option<f64> {
    if let Some(curve) = body.curve(edge.curve) {
        match curve {
            CurveDef::Line { length, .. } => return Some(*length),
            CurveDef::Circle { radius, .. } => return Some(TAU * *radius),
            _ => {}
        }
    }
    let v0 = body.vertex(edge.vertices[0])?.point;
    let v1 = body.vertex(edge.vertices[1])?.point;
    Some(v0.distance(v1))
}

fn import_scene(path: &Path) -> Result<ImportedScene, String> {
    match catch_unwind(AssertUnwindSafe(|| {
        read_assembly_with_report_as(path, Unit::Millimetre)
    })) {
        Ok(Ok((asm, report))) => {
            let Assembly { instances, .. } = asm;
            let mut bodies = Vec::with_capacity(instances.len());
            let mut meta = Vec::with_capacity(instances.len());
            for inst in instances {
                meta.push((inst.product_id, inst.name, inst.placement));
                bodies.push(inst.body);
            }
            Ok(ImportedScene {
                is_assembly: true,
                bodies,
                instance_meta: meta,
                report,
            })
        }
        Ok(Err(StepError::NoAssembly)) => match catch_unwind(AssertUnwindSafe(|| {
            read_step_with_report_as(path, Unit::Millimetre)
        })) {
            Ok(Ok((body, report))) => Ok(ImportedScene {
                is_assembly: false,
                bodies: vec![body],
                instance_meta: Vec::new(),
                report,
            }),
            Ok(Err(err)) => Err(err.to_string()),
            Err(payload) => Err(format!("panic: {}", panic_str(payload))),
        },
        Ok(Err(err)) => Err(err.to_string()),
        Err(payload) => Err(format!("panic: {}", panic_str(payload))),
    }
}

fn body_solid_count(body: &Body) -> usize {
    body.shells
        .iter()
        .filter(|s| !matches!(s.boundary, Some(SolidBoundary::Void(_))))
        .count()
}

fn verify_watertight_solid(body: &Body) -> Result<usize, String> {
    verify_watertight_solid_with_validate(body, true)
}

fn verify_watertight_solid_with_validate(body: &Body, run_validate: bool) -> Result<usize, String> {
    if body.kind != BodyKind::Solid {
        return Err(format!("non-solid body ({})", kind_name(body.kind)));
    }
    if run_validate {
        match catch_unwind(AssertUnwindSafe(|| validate(body))) {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return Err(format!("validate: {}", err.check())),
            Err(payload) => return Err(format!("validate panic: {}", panic_str(payload))),
        }
    }
    match catch_unwind(AssertUnwindSafe(|| tessellate_faces(body, body.tolerance))) {
        Ok(Ok(face_meshes)) => {
            let mut total = 0usize;
            let mut offset = 0usize;
            for (shell_idx, shell) in body.shells.iter().enumerate() {
                let end = offset + shell.faces.len();
                let Some(slice) = face_meshes.get(offset..end) else {
                    return Err(format!(
                        "tessellate: shell[{shell_idx}] face count mismatch"
                    ));
                };
                offset = end;
                let shell_tris: Vec<_> = slice
                    .iter()
                    .flat_map(|(_, tris)| tris.iter().copied())
                    .collect();
                if shell_tris.is_empty() {
                    return Err(format!("tessellate: empty shell[{shell_idx}] mesh"));
                }
                if !is_closed(&shell_tris) {
                    return Err("watertight: mesh_not_closed".to_owned());
                }
                total += shell_tris.len();
            }
            if total == 0 {
                return Err("tessellate: empty triangle mesh".to_owned());
            }
            Ok(total)
        }
        Ok(Err(err)) => Err(format!("tessellate: {err}")),
        Err(payload) => Err(format!("tessellate panic: {}", panic_str(payload))),
    }
}

fn probe_through_bore(body: &Body) -> Result<Body, String> {
    let Some((lo, hi)) = body_bounds(body) else {
        return Err("no vertices for through-bore".to_owned());
    };
    let sx = hi.x - lo.x;
    let sy = hi.y - lo.y;
    let min_xy = sx.min(sy);
    if min_xy <= body.tolerance.linear() * 20.0 {
        return Err("degenerate XY span for through-bore".to_owned());
    }
    let cx = 0.5 * (lo.x + hi.x);
    let cy = 0.5 * (lo.y + hi.y);
    let r = (min_xy * 0.05).clamp(0.5, 2.0);
    let vol_before = mass::volume(body);
    let candidates = [
        (cx, cy),
        (cx + 0.25 * sx, cy),
        (cx - 0.25 * sx, cy),
        (cx, cy + 0.25 * sy),
        (cx, cy - 0.25 * sy),
        (cx + 0.20 * sx, cy + 0.20 * sy),
    ];
    let mut first_err = None;
    for (hx, hy) in candidates {
        let hole = Hole {
            centre_x: hx,
            centre_y: hy,
            radius: r,
        };
        match catch_unwind(AssertUnwindSafe(|| cut_through_hole(body, hole))) {
            Ok(Ok(cut_body)) => {
                if let Err(err) = verify_watertight_solid(&cut_body) {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                    continue;
                }
                let vol_after = mass::volume(&cut_body);
                if vol_after.is_finite() && vol_after < vol_before - 1e-3 {
                    return Ok(cut_body);
                }
                if first_err.is_none() {
                    first_err = Some("through-bore left volume unchanged".to_owned());
                }
            }
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err.to_string());
                }
            }
            Err(payload) => {
                if first_err.is_none() {
                    first_err = Some(format!("panic: {}", panic_str(payload)));
                }
            }
        }
    }
    Err(first_err.unwrap_or_else(|| "no valid through-bore candidate".to_owned()))
}

fn outward_normal_at_point(
    body: &Body,
    surface_idx: usize,
    sense: Sense,
    point: Point3,
) -> Option<Vector3> {
    let surf = body.surfaces.get(surface_idx)?;
    if let SurfaceDef::Plane { normal, .. } = surf {
        return Some(normal.normalized()? * sense.sign());
    }
    let cp = SurfaceEval::closest_point(surf, point, None, body.tolerance.linear().max(1e-4))?;
    let normal = SurfaceEval::eval(surf, cp.u, cp.v).normal.normalized()?;
    Some(normal * sense.sign())
}

fn ranked_fillet_candidates(body: &Body, limit: usize) -> Vec<(EntityId, f64)> {
    // `(face_flat_idx, face.sense, face.surface.0, face.loops.len())`
    let mut incident: BTreeMap<EntityId, Vec<(usize, Sense, usize, usize)>> = BTreeMap::new();
    let mut face_idx = 0usize;
    for shell in &body.shells {
        for face in &shell.faces {
            let n_loops = face.loops.len();
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let slot = incident.entry(coedge.edge).or_default();
                    if !slot.iter().any(|(fid, _, _, _)| *fid == face_idx) {
                        slot.push((face_idx, face.sense, face.surface.0, n_loops));
                    }
                }
            }
            face_idx += 1;
        }
    }

    let mut ranked: Vec<(u8, usize, EntityId, f64)> = Vec::new();
    for (idx, edge) in body.edges.iter().enumerate() {
        let len = edge_approx_length(body, edge).unwrap_or(1.0);
        if !len.is_finite() || len <= body.tolerance.linear() * 10.0 {
            continue;
        }
        let Some(faces) = incident.get(&edge.id) else {
            continue;
        };
        if faces.len() != 2 {
            // Skip periodic seam edges (1 face) and non-manifold edges (>2 faces).
            continue;
        }
        let curve = body.curve(edge.curve);
        let analytic_curve = matches!(curve, Some(CurveDef::Line { .. } | CurveDef::Circle { .. }));
        let max_loops = faces[0].3.max(faces[1].3);
        let low_loop_faces = max_loops <= 16;
        let sharpness = curve
            .map(|c| c.point_at(0.5))
            .and_then(|mid| {
                let n0 = outward_normal_at_point(body, faces[0].2, faces[0].1, mid)?;
                let n1 = outward_normal_at_point(body, faces[1].2, faces[1].1, mid)?;
                Some(n0.cross(n1).length())
            })
            .unwrap_or(0.0);
        let sharp = sharpness > 0.15;
        let tier = match (sharp, low_loop_faces, analytic_curve) {
            (true, true, true) => 0,
            (true, true, false) => 1,
            (true, false, _) => 2,
            (false, _, _) => 3,
        };
        ranked.push((tier, idx, edge.id, len));
    }

    ranked.sort_by_key(|&(tier, idx, _, _)| (tier, idx));
    if ranked.is_empty() {
        return body
            .edges
            .iter()
            .take(limit)
            .filter_map(|e| {
                let len = edge_approx_length(body, e).unwrap_or(1.0);
                (len.is_finite() && len > body.tolerance.linear() * 10.0).then_some((e.id, len))
            })
            .collect();
    }
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, _, id, len)| (id, len))
        .collect()
}

fn probe_edge_fillet(body: &Body) -> Result<Body, String> {
    let mut first_err = None;
    for (edge_id, len) in ranked_fillet_candidates(body, 32) {
        let radius = (len * 0.05).clamp(0.05, 1.0);
        match catch_unwind(AssertUnwindSafe(|| {
            fillet_edges(body, &[edge_id], radius, body.tolerance)
        })) {
            Ok(Ok(res)) => match verify_watertight_solid(&res.body) {
                Ok(_) => return Ok(res.body),
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            },
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err.to_string());
                }
            }
            Err(payload) => {
                if first_err.is_none() {
                    first_err = Some(format!("panic: {}", panic_str(payload)));
                }
            }
        }
    }
    Err(first_err.unwrap_or_else(|| "no valid edge fillet candidate".to_owned()))
}

fn probe_shell(body: &Body) -> Result<Body, String> {
    let min_span = body_bounds(body)
        .map(|(lo, hi)| (hi.x - lo.x).min(hi.y - lo.y).min(hi.z - lo.z))
        .unwrap_or(1.0);
    let wall = (min_span * 0.05).clamp(0.05, 1.0);
    let mut first_err = None;
    for open in [Some("top".to_owned()), None] {
        let params = ShellParams::new("wild_shell", wall, open);
        match catch_unwind(AssertUnwindSafe(|| shell(body, &params, body.tolerance))) {
            Ok(Ok(shelled)) => match verify_watertight_solid(&shelled) {
                Ok(_) => return Ok(shelled),
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            },
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err.to_string());
                }
            }
            Err(payload) => {
                if first_err.is_none() {
                    first_err = Some(format!("panic: {}", panic_str(payload)));
                }
            }
        }
    }
    Err(first_err.unwrap_or_else(|| "shell probe failed".to_owned()))
}

fn check_projection_view(
    name: &str,
    proj: &DrawingProjection,
    max_extent: f64,
) -> Result<(usize, usize, usize), String> {
    if proj.segments.is_empty() {
        return Err(format!("view {name} produced zero segments"));
    }
    let mut vis = 0usize;
    let mut hid = 0usize;
    let mut sil = 0usize;
    for seg in &proj.segments {
        match seg.kind {
            ProjectedEdgeKind::Visible => vis += 1,
            ProjectedEdgeKind::Hidden => hid += 1,
            ProjectedEdgeKind::Silhouette => sil += 1,
            _ => {}
        }
        let finite = match seg.curve {
            ProjectedCurve2D::Line { start, end } => {
                start.iter().all(|v| v.is_finite()) && end.iter().all(|v| v.is_finite())
            }
            ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                ..
            } => {
                center.iter().all(|v| v.is_finite())
                    && radius.is_finite()
                    && radius > 0.0
                    && start_angle.is_finite()
                    && end_angle.is_finite()
            }
            ProjectedCurve2D::Circle { center, radius } => {
                center.iter().all(|v| v.is_finite()) && radius.is_finite() && radius > 0.0
            }
        };
        if !finite {
            return Err(format!(
                "view {name} emitted non-finite or zero-radius curve"
            ));
        }
    }
    if vis + sil == 0 {
        return Err(format!("view {name} has zero visible/silhouette segments"));
    }
    let size = proj.bounds_size();
    if !size[0].is_finite() || !size[1].is_finite() || (size[0] <= 1e-4 && size[1] <= 1e-4) {
        return Err(format!("view {name} has degenerate bounds {:?}", size));
    }
    if size[0] > max_extent || size[1] > max_extent {
        return Err(format!(
            "view {name} bounds {:?} exceed 3x model diagonal ({max_extent:.2})",
            size
        ));
    }
    Ok((vis, hid, sil))
}

fn export_scene_step(scene: &ImportedScene, out_path: &Path) -> Result<(), String> {
    if !scene.is_assembly && scene.bodies.len() == 1 {
        return match catch_unwind(AssertUnwindSafe(|| {
            write_step(out_path, &scene.bodies[0], Unit::Millimetre)
        })) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => Err(err.to_string()),
            Err(payload) => Err(format!("panic: {}", panic_str(payload))),
        };
    }

    // Group assembly instances by product_id to preserve instancing cleanly on re-export.
    let mut grouped: BTreeMap<String, (String, Body, Vec<OccurrencePlacement>)> = BTreeMap::new();
    for (idx, body) in scene.bodies.iter().enumerate() {
        let (pid, name, placement) = scene.instance_meta.get(idx).cloned().unwrap_or_else(|| {
            (
                format!("part_{idx}"),
                format!("part_{idx}"),
                OccurrencePlacement::at_origin(),
            )
        });
        grouped
            .entry(pid)
            .and_modify(|entry| entry.2.push(placement))
            .or_insert_with(|| (name, body.clone(), vec![placement]));
    }
    let parts = grouped
        .into_values()
        .map(|(name, body, placements)| StepPartSpec {
            name,
            body,
            color_rgb: None,
            placements,
        })
        .collect();
    let asm = StepExportAssembly {
        name: "wild_step_reexport".to_owned(),
        unit: Unit::Millimetre,
        parts,
    };
    match catch_unwind(AssertUnwindSafe(|| write_step_assembly(out_path, &asm))) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(err.to_string()),
        Err(payload) => Err(format!("panic: {}", panic_str(payload))),
    }
}

fn json_esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_opt_str(v: &Option<String>) -> String {
    match v {
        Some(s) => json_esc(s),
        None => "null".to_owned(),
    }
}

fn json_opt_f64(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x:.8e}"),
        _ => "null".to_owned(),
    }
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("error: {msg}");
            process::exit(2);
        }
    };

    let t_total = Instant::now();

    // ----- Stage 1: STEP Import & Validation -----
    let t1 = Instant::now();
    let mut raw_import_ok = false;
    let mut raw_open_edges = 0usize;
    let mut raw_validate_ok = false;
    let mut healed = false;
    let mut body_count = 0usize;
    let mut solid_count = 0usize;
    let mut total_faces = 0usize;
    let mut total_triangles = 0usize;
    let mut measured_vol: Option<f64> = None;
    let mut rel_vol_err: Option<f64> = None;
    let mut stage1_ok = false;
    let mut stage1_err: Option<String> = None;
    let mut scene_opt: Option<ImportedScene> = None;

    match import_scene(&args.step_path) {
        Err(err) => {
            stage1_err = Some(format!("import: {err}"));
        }
        Ok(mut scene) => {
            if args.trace {
                eprintln!(
                    "[trace {}] imported in {:.1}ms (bodies={}, open_edges={})",
                    args.case_id,
                    t1.elapsed().as_secs_f64() * 1000.0,
                    scene.bodies.len(),
                    scene.report.diagnostic.open_edges
                );
            }
            raw_import_ok = true;
            raw_open_edges = scene.report.diagnostic.open_edges;
            raw_validate_ok = !scene.bodies.is_empty()
                && scene.report.diagnostic.closed
                && scene.bodies.iter().all(|b| {
                    b.kind == BodyKind::Solid
                        && matches!(catch_unwind(AssertUnwindSafe(|| validate(b))), Ok(Ok(())))
                });
            if args.trace {
                eprintln!(
                    "[trace {}] raw_validate_ok={} at {:.1}ms",
                    args.case_id,
                    raw_validate_ok,
                    t1.elapsed().as_secs_f64() * 1000.0
                );
            }

            let mut heal_err = None;
            if !raw_validate_ok && !scene.bodies.is_empty() {
                healed = true;
                for (idx, body) in scene.bodies.iter_mut().enumerate() {
                    if body.kind == BodyKind::Wire {
                        continue;
                    }
                    match catch_unwind(AssertUnwindSafe(|| {
                        heal_body(body, HealOptions::industrial())
                    })) {
                        Ok(Ok((hbody, _))) => *body = hbody,
                        Ok(Err(err)) => {
                            if heal_err.is_none() {
                                heal_err = Some(format!("heal body[{idx}]: {err}"));
                            }
                        }
                        Err(payload) => {
                            if heal_err.is_none() {
                                heal_err =
                                    Some(format!("heal body[{idx}] panic: {}", panic_str(payload)));
                            }
                        }
                    }
                }
            }

            body_count = scene.bodies.len();
            solid_count = scene.bodies.iter().map(body_solid_count).sum();
            total_faces = scene.bodies.iter().map(Body::face_count).sum();

            if solid_count != args.expected_solids {
                stage1_err = Some(format!(
                    "solid_count_mismatch: got {solid_count}, expected {}",
                    args.expected_solids
                ));
            } else {
                let mut check_err = heal_err;
                let mut vol_sum = 0.0;
                for (idx, body) in scene.bodies.iter().enumerate() {
                    if args.trace {
                        eprintln!(
                            "[trace {}] verify_watertight_solid[{idx}] start at {:.1}ms",
                            args.case_id,
                            t1.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    match verify_watertight_solid_with_validate(body, !raw_validate_ok) {
                        Ok(tris) => total_triangles += tris,
                        Err(err) => {
                            if check_err.is_none() {
                                check_err = Some(format!("body[{idx}] {err}"));
                            }
                        }
                    }
                    if args.trace {
                        eprintln!(
                            "[trace {}] mass::volume[{idx}] start at {:.1}ms",
                            args.case_id,
                            t1.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    match catch_unwind(AssertUnwindSafe(|| mass::volume(body))) {
                        Ok(v) if v.is_finite() => vol_sum += v,
                        Ok(v) => {
                            if check_err.is_none() {
                                check_err = Some(format!("body[{idx}] non-finite volume {v}"));
                            }
                        }
                        Err(payload) => {
                            if check_err.is_none() {
                                check_err = Some(format!(
                                    "body[{idx}] mass::volume panic: {}",
                                    panic_str(payload)
                                ));
                            }
                        }
                    }
                }
                if vol_sum.is_finite() {
                    measured_vol = Some(vol_sum);
                    let denom = args.expected_volume_mm3.abs().max(1e-9);
                    let rel = (vol_sum - args.expected_volume_mm3).abs() / denom;
                    rel_vol_err = Some(rel);
                    if check_err.is_none() && (vol_sum <= 0.0 || rel > 1e-2) {
                        check_err = Some(format!(
                            "volume_mismatch: got {vol_sum:.3} vs expected {:.3} (rel={rel:.2e})",
                            args.expected_volume_mm3
                        ));
                    }
                }
                if let Some(err) = check_err {
                    stage1_err = Some(err);
                } else {
                    stage1_ok = true;
                }
            }
            scene_opt = Some(scene);
        }
    }
    let stage1_ms = t1.elapsed().as_secs_f64() * 1000.0;

    // ----- Stage 2: Local Edit (through-bore / edge fillet / shell) -----
    let t2 = Instant::now();
    let mut stage2_ok = false;
    let mut bore_ok = false;
    let mut fillet_ok = false;
    let mut shell_ok = false;
    let mut bore_err: Option<String> = None;
    let mut fillet_err: Option<String> = None;
    let mut shell_err: Option<String> = None;
    let mut stage2_winner: Option<String> = None;
    let mut stage2_err: Option<String> = None;
    let mut edited_body_opt: Option<Body> = None;

    if stage1_ok
        && let Some(scene) = &scene_opt
        && let Some(primary) = scene.bodies.first()
    {
        if args.trace {
            eprintln!(
                "[trace {}] stage2 start (total {:.1}ms)",
                args.case_id,
                t_total.elapsed().as_secs_f64() * 1000.0
            );
        }
        match probe_through_bore(primary) {
            Ok(b) => {
                bore_ok = true;
                if edited_body_opt.is_none() {
                    stage2_winner = Some("through_bore".to_owned());
                    edited_body_opt = Some(b);
                }
            }
            Err(e) => bore_err = Some(e),
        }
        if args.trace {
            eprintln!(
                "[trace {}] probe_edge_fillet start (stage2 {:.1}ms)",
                args.case_id,
                t2.elapsed().as_secs_f64() * 1000.0
            );
        }
        match probe_edge_fillet(primary) {
            Ok(b) => {
                fillet_ok = true;
                if edited_body_opt.is_none() {
                    stage2_winner = Some("edge_fillet".to_owned());
                    edited_body_opt = Some(b);
                }
            }
            Err(e) => fillet_err = Some(e),
        }
        if args.trace {
            eprintln!(
                "[trace {}] probe_shell start (stage2 {:.1}ms)",
                args.case_id,
                t2.elapsed().as_secs_f64() * 1000.0
            );
        }
        match probe_shell(primary) {
            Ok(b) => {
                shell_ok = true;
                if edited_body_opt.is_none() {
                    stage2_winner = Some("shell".to_owned());
                    edited_body_opt = Some(b);
                }
            }
            Err(e) => shell_err = Some(e),
        }
        stage2_ok = bore_ok || fillet_ok || shell_ok;
        if !stage2_ok {
            stage2_err = Some(format!(
                "all local edits failed (bore: {}; fillet: {}; shell: {})",
                bore_err.as_deref().unwrap_or("-"),
                fillet_err.as_deref().unwrap_or("-"),
                shell_err.as_deref().unwrap_or("-"),
            ));
        }
    } else {
        stage2_err = Some("skipped: stage1_failed".to_owned());
    }
    let stage2_ms = t2.elapsed().as_secs_f64() * 1000.0;

    // ----- Stage 3: HLR Orthographic Drawing Generation -----
    let t3 = Instant::now();
    let mut stage3_ok = false;
    let stage3_err: Option<String>;
    let mut hlr_visible = 0usize;
    let mut hlr_hidden = 0usize;
    let mut hlr_silhouette = 0usize;
    let mut svg_bytes = 0usize;

    if stage1_ok && let Some(scene) = &scene_opt {
        if args.trace {
            eprintln!(
                "[trace {}] stage3 HLR start (total {:.1}ms)",
                args.case_id,
                t_total.elapsed().as_secs_f64() * 1000.0
            );
        }
        let world_bodies: Vec<(String, Body)> = if scene.is_assembly {
            scene
                .bodies
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    let placement = scene
                        .instance_meta
                        .get(i)
                        .map(|m| m.2)
                        .unwrap_or_else(OccurrencePlacement::at_origin);
                    (format!("inst_{i}"), place_body(b, placement))
                })
                .collect()
        } else {
            scene
                .bodies
                .iter()
                .enumerate()
                .map(|(i, b)| (format!("body_{i}"), b.clone()))
                .collect()
        };
        let refs: Vec<(&str, &Body)> = world_bodies
            .iter()
            .map(|(id, b)| (id.as_str(), b))
            .collect();
        let just_bodies: Vec<Body> = world_bodies.iter().map(|(_, b)| b.clone()).collect();
        let diag = scene_diagonal(&just_bodies);
        let max_ext = (diag * 3.0).max(10.0);
        let tol = world_bodies
            .first()
            .map(|(_, b)| b.tolerance)
            .unwrap_or_default();

        match catch_unwind(AssertUnwindSafe(|| orthographic_sheet(&refs, tol))) {
            Ok(sheet) => {
                let mut err = None;
                for (vname, proj) in [
                    ("front", &sheet.front),
                    ("top", &sheet.top),
                    ("right", &sheet.right),
                    ("iso", &sheet.iso),
                ] {
                    match check_projection_view(vname, proj, max_ext) {
                        Ok((v, h, s)) => {
                            hlr_visible += v;
                            hlr_hidden += h;
                            hlr_silhouette += s;
                        }
                        Err(e) => {
                            if err.is_none() {
                                err = Some(e);
                            }
                        }
                    }
                }
                if err.is_none() {
                    match catch_unwind(AssertUnwindSafe(|| {
                        svg_sheet(&sheet, &args.case_id, Unit::Millimetre)
                    })) {
                        Ok(svg) => {
                            svg_bytes = svg.len();
                            if !svg.contains("<svg") || !svg.contains("</svg>") {
                                err = Some("svg_sheet: malformed SVG envelope".to_owned());
                            } else if svg.contains("NaN") || svg.contains("inf") {
                                err = Some("svg_sheet: contains NaN or inf".to_owned());
                            } else {
                                stage3_ok = true;
                            }
                        }
                        Err(payload) => {
                            err = Some(format!("svg_sheet panic: {}", panic_str(payload)));
                        }
                    }
                }
                stage3_err = err;
            }
            Err(payload) => {
                stage3_err = Some(format!("orthographic_sheet panic: {}", panic_str(payload)));
            }
        }
    } else {
        stage3_err = Some("skipped: stage1_failed".to_owned());
    }
    let stage3_ms = t3.elapsed().as_secs_f64() * 1000.0;

    // ----- Stage 4a: STEP Re-export -----
    let t4 = Instant::now();
    let mut stage4_export_ok = false;
    let mut stage4_export_err: Option<String> = None;
    let mut edited_export_ok = false;

    if stage1_ok && let Some(scene) = &scene_opt {
        match export_scene_step(scene, &args.reexport_path) {
            Ok(()) => stage4_export_ok = true,
            Err(err) => stage4_export_err = Some(format!("write_step: {err}")),
        }
    } else {
        stage4_export_err = Some("skipped: stage1_failed".to_owned());
    }

    if let (Some(edited), Some(edit_path)) = (&edited_body_opt, &args.reexport_edited_path)
        && matches!(
            catch_unwind(AssertUnwindSafe(|| write_step(
                edit_path,
                edited,
                Unit::Millimetre
            ))),
            Ok(Ok(()))
        )
    {
        edited_export_ok = true;
    }
    let stage4_export_ms = t4.elapsed().as_secs_f64() * 1000.0;
    let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;

    println!(
        "{{\"id\":{},\"raw_import_ok\":{},\"raw_open_edges\":{},\"raw_validate_ok\":{},\"healed\":{},\"body_count\":{},\"solid_count\":{},\"total_faces\":{},\"total_triangles\":{},\"measured_vol_mm3\":{},\"rel_vol_err\":{},\"stage1_ok\":{},\"stage1_err\":{},\"stage1_ms\":{:.3},\"stage2_ok\":{},\"stage2_winner\":{},\"bore_ok\":{},\"bore_err\":{},\"fillet_ok\":{},\"fillet_err\":{},\"shell_ok\":{},\"shell_err\":{},\"stage2_err\":{},\"stage2_ms\":{:.3},\"stage3_ok\":{},\"stage3_err\":{},\"hlr_visible\":{},\"hlr_hidden\":{},\"hlr_silhouette\":{},\"svg_bytes\":{},\"stage3_ms\":{:.3},\"stage4_export_ok\":{},\"stage4_export_err\":{},\"edited_export_ok\":{},\"stage4_export_ms\":{:.3},\"total_ms\":{:.3}}}",
        json_esc(&args.case_id),
        raw_import_ok,
        raw_open_edges,
        raw_validate_ok,
        healed,
        body_count,
        solid_count,
        total_faces,
        total_triangles,
        json_opt_f64(measured_vol),
        json_opt_f64(rel_vol_err),
        stage1_ok,
        json_opt_str(&stage1_err),
        stage1_ms,
        stage2_ok,
        json_opt_str(&stage2_winner),
        bore_ok,
        json_opt_str(&bore_err),
        fillet_ok,
        json_opt_str(&fillet_err),
        shell_ok,
        json_opt_str(&shell_err),
        json_opt_str(&stage2_err),
        stage2_ms,
        stage3_ok,
        json_opt_str(&stage3_err),
        hlr_visible,
        hlr_hidden,
        hlr_silhouette,
        svg_bytes,
        stage3_ms,
        stage4_export_ok,
        json_opt_str(&stage4_export_err),
        edited_export_ok,
        stage4_export_ms,
        total_ms,
    );
}
