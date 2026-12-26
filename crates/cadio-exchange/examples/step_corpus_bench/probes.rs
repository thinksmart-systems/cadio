//! Non-panicking STEP import, validation, secondary edit, and roundtrip probes.

use std::collections::BTreeSet;
use std::f64::consts::TAU;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Instant;

use cadio_exchange::step::{
    StepError, StepImportReport, read_assembly_with_report, read_step_with_report, write_step,
};
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::direct::offset_faces;
use cadio_kernel::error::KernelError;
use cadio_kernel::heal::{HealOptions, HealReport, diagnose_defects, heal_body};
use cadio_kernel::shell::shell;
use cadio_kernel::validate::validate;
use cadio_kernel::{Hole, cut_through_hole, is_closed, mass, tessellate};
use cadio_model::commands::ShellParams;
use cadio_model::{Body, BodyKind, CurveDef, EntityId, Point3, SurfaceDef, Unit};

use crate::report::classify_cluster;
use crate::{FileResult, TempStepFile};

fn body_kind_label(kind: BodyKind) -> &'static str {
    match kind {
        BodyKind::Solid => "Solid",
        BodyKind::Sheet => "Sheet",
        BodyKind::Wire => "Wire",
        BodyKind::NonManifold => "NonManifold",
    }
}

fn import_step_bodies(path: &Path) -> Result<(Vec<Body>, StepImportReport, bool), String> {
    match read_assembly_with_report(path) {
        Ok((assembly, report)) => {
            let bodies = assembly.instances.into_iter().map(|i| i.body).collect();
            Ok((bodies, report, true))
        }
        Err(StepError::NoAssembly) => {
            let (body, report) = read_step_with_report(path).map_err(|e| e.to_string())?;
            Ok((vec![body], report, false))
        }
        Err(err) => Err(err.to_string()),
    }
}

fn body_bounds(body: &Body) -> Option<(Point3, Point3)> {
    let first = body.vertices.first()?.point;
    let mut min = first;
    let mut max = first;
    for v in &body.vertices {
        min.x = min.x.min(v.point.x);
        min.y = min.y.min(v.point.y);
        min.z = min.z.min(v.point.z);
        max.x = max.x.max(v.point.x);
        max.y = max.y.max(v.point.y);
        max.z = max.z.max(v.point.z);
    }
    Some((min, max))
}

fn body_min_span(body: &Body) -> f64 {
    body_bounds(body)
        .map(|(min, max)| (max.x - min.x).min(max.y - min.y).min(max.z - min.z))
        .unwrap_or(1.0)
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
    let dx = v1.x - v0.x;
    let dy = v1.y - v0.y;
    let dz = v1.z - v0.z;
    Some((dx * dx + dy * dy + dz * dz).sqrt())
}

fn panic_to_string(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

fn run_secondary_edit_probe(body: &Body) -> Result<&'static str, String> {
    if body.kind != BodyKind::Solid {
        return Err(format!("non-solid body ({})", body_kind_label(body.kind)));
    }

    let mut first_err: Option<String> = None;

    // Probe 1: deterministic candidate edge fillet on up to 32 edges.
    for edge in body.edges.iter().take(32) {
        let len = edge_approx_length(body, edge).unwrap_or(1.0);
        if !len.is_finite() || len <= body.tolerance.linear() * 10.0 {
            continue;
        }
        let radius = (len * 0.05).clamp(0.05, 1.0);
        match catch_unwind(AssertUnwindSafe(|| {
            fillet_edges(body, &[edge.id], radius, body.tolerance)
        })) {
            Ok(Ok(res)) => {
                if validate(&res.body).is_ok() {
                    return Ok("fillet_edge");
                }
            }
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(format!("fillet: {err}"));
                }
            }
            Err(payload) => {
                if first_err.is_none() {
                    first_err = Some(format!("fillet panic: {}", panic_to_string(payload)));
                }
            }
        }
    }

    // Probe 2: deterministic through-hole cut at the XY bounding box center.
    if let Some((min, max)) = body_bounds(body) {
        let span_x = max.x - min.x;
        let span_y = max.y - min.y;
        let min_span = span_x.min(span_y);
        if min_span > body.tolerance.linear() * 20.0 {
            let hole = Hole {
                centre_x: 0.5 * (min.x + max.x),
                centre_y: 0.5 * (min.y + max.y),
                radius: (min_span * 0.05).clamp(0.05, 1.0),
            };
            match catch_unwind(AssertUnwindSafe(|| cut_through_hole(body, hole))) {
                Ok(Ok(cut_body)) => {
                    if validate(&cut_body).is_ok() {
                        return Ok("cut_through_hole");
                    }
                }
                Ok(Err(err)) => {
                    if first_err.is_none() {
                        first_err = Some(format!("cut_through_hole: {err}"));
                    }
                }
                Err(payload) => {
                    if first_err.is_none() {
                        first_err = Some(format!(
                            "cut_through_hole panic: {}",
                            panic_to_string(payload)
                        ));
                    }
                }
            }
        }
    }

    Err(first_err.unwrap_or_else(|| "no valid secondary edit candidate".to_string()))
}

fn run_offset_faces_probe(body: &Body) -> Result<(), String> {
    if body.kind != BodyKind::Solid {
        return Err(format!("non-solid body ({})", body_kind_label(body.kind)));
    }
    let min_span = body_min_span(body);
    let dist = (min_span * 0.02).clamp(0.01, 0.5);

    // Prefer planar faces first, then non-planar faces, bounded to 6 candidates for speed.
    let mut candidates: Vec<EntityId> = Vec::new();
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. })) {
            candidates.push(face.id);
            if candidates.len() >= 4 {
                break;
            }
        }
    }
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if !candidates.contains(&face.id) {
            candidates.push(face.id);
            if candidates.len() >= 6 {
                break;
            }
        }
    }

    let mut first_err: Option<String> = None;
    for face_id in candidates {
        match catch_unwind(AssertUnwindSafe(|| offset_faces(body, &[face_id], dist))) {
            Ok(Ok(out)) => {
                if let Err(verr) = validate(&out) {
                    if first_err.is_none() {
                        first_err = Some(format!("validate after offset_faces: {}", verr.check()));
                    }
                } else {
                    return Ok(());
                }
            }
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err.to_string());
                }
            }
            Err(payload) => {
                if first_err.is_none() {
                    first_err = Some(format!("panic: {}", panic_to_string(payload)));
                }
            }
        }
    }

    Err(first_err.unwrap_or_else(|| "no candidate face for offset_faces".to_string()))
}

fn run_shell_probe(body: &Body) -> Result<(), String> {
    if body.kind != BodyKind::Solid {
        return Err(format!("non-solid body ({})", body_kind_label(body.kind)));
    }
    let min_span = body_min_span(body);
    let wall = (min_span * 0.05).clamp(0.05, 1.0);

    let mut first_err: Option<String> = None;
    for open in [Some("top".to_owned()), None] {
        let params = ShellParams::new("bench_shell", wall, open);
        match catch_unwind(AssertUnwindSafe(|| shell(body, &params, body.tolerance))) {
            Ok(Ok(shelled)) => {
                if let Err(verr) = validate(&shelled) {
                    if first_err.is_none() {
                        first_err = Some(format!("validate after shell: {}", verr.check()));
                    }
                } else {
                    return Ok(());
                }
            }
            Ok(Err(err)) => {
                if first_err.is_none() {
                    first_err = Some(err.to_string());
                }
            }
            Err(payload) => {
                if first_err.is_none() {
                    first_err = Some(format!("panic: {}", panic_to_string(payload)));
                }
            }
        }
    }

    Err(first_err.unwrap_or_else(|| "shell probe failed".to_string()))
}

fn run_roundtrip_probe(body: &Body) -> Result<Option<f64>, String> {
    let tmp = TempStepFile::new("rt");
    match catch_unwind(AssertUnwindSafe(|| {
        write_step(tmp.path(), body, Unit::Millimetre)
    })) {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return Err(format!("write_step: {err}")),
        Err(payload) => return Err(format!("write_step panic: {}", panic_to_string(payload))),
    }

    let (rt_body, _rt_report) =
        match catch_unwind(AssertUnwindSafe(|| read_step_with_report(tmp.path()))) {
            Ok(Ok(ok)) => ok,
            Ok(Err(err)) => return Err(format!("read_step_with_report: {err}")),
            Err(payload) => {
                return Err(format!(
                    "read_step_with_report panic: {}",
                    panic_to_string(payload)
                ));
            }
        };

    if rt_body.kind != body.kind {
        return Err(format!(
            "kind changed across roundtrip ({} -> {})",
            body_kind_label(body.kind),
            body_kind_label(rt_body.kind)
        ));
    }

    match catch_unwind(AssertUnwindSafe(|| validate(&rt_body))) {
        Ok(Ok(())) => {}
        Ok(Err(err)) => return Err(format!("validate: {}", err.check())),
        Err(payload) => return Err(format!("validate panic: {}", panic_to_string(payload))),
    }

    if body.kind != BodyKind::Solid {
        return Ok(None);
    }

    let vol_before = match catch_unwind(AssertUnwindSafe(|| mass::volume(body))) {
        Ok(v) => v,
        Err(payload) => {
            return Err(format!(
                "mass::volume(before) panic: {}",
                panic_to_string(payload)
            ));
        }
    };
    let vol_after = match catch_unwind(AssertUnwindSafe(|| mass::volume(&rt_body))) {
        Ok(v) => v,
        Err(payload) => {
            return Err(format!(
                "mass::volume(after) panic: {}",
                panic_to_string(payload)
            ));
        }
    };
    if !vol_before.is_finite() || !vol_after.is_finite() {
        return Err(format!(
            "non-finite volume across roundtrip (before={vol_before}, after={vol_after})"
        ));
    }
    let denom = vol_before.abs().max(1e-9);
    let rel_delta = (vol_after - vol_before).abs() / denom;
    if rel_delta > 1e-3 {
        return Err(format!(
            "volume delta {rel_delta:.3e} > 1e-3 (before={vol_before:.4}, after={vol_after:.4})"
        ));
    }
    Ok(Some(rel_delta))
}

pub(crate) fn evaluate_file(path: &Path, max_file_mb: Option<f64>) -> FileResult {
    let path_str = path.display().to_string();
    let file_bytes = fs::metadata(path).map_or(0, |m| m.len());

    if let Some(limit_mb) = max_file_mb {
        let size_mb = (file_bytes as f64) / (1024.0 * 1024.0);
        if size_mb > limit_mb {
            return FileResult {
                path: path_str,
                status: "skipped_size_limit".to_string(),
                file_bytes,
                duration_ms: 0.0,
                import_ok: false,
                is_assembly: false,
                body_count: 0,
                body_kinds: Vec::new(),
                open_edges: 0,
                validate_ok: false,
                tessellate_ok: false,
                triangle_count: 0,
                watertight: false,
                secondary_edit_ok: false,
                secondary_edit_kind: None,
                offset_faces_ok: false,
                shell_ok: false,
                roundtrip_ok: false,
                roundtrip_rel_vol_delta: None,
                failure_cluster: None,
                failure_clusters: Vec::new(),
                diagnostic: Some(format!(
                    "skipped: {size_mb:.2} MiB > --max-file-mb {limit_mb:.2}"
                )),
            };
        }
    }

    let start = Instant::now();
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        evaluate_file_inner(path, &path_str, file_bytes)
    }));
    let duration_ms = start.elapsed().as_secs_f64() * 1000.0;

    match panicked {
        Ok(mut res) => {
            res.duration_ms = duration_ms;
            res
        }
        Err(payload) => {
            let panic_msg = panic_to_string(payload);
            let cluster = classify_cluster("panic", &panic_msg);
            FileResult {
                path: path_str,
                status: "fail".to_string(),
                file_bytes,
                duration_ms,
                import_ok: false,
                is_assembly: false,
                body_count: 0,
                body_kinds: Vec::new(),
                open_edges: 0,
                validate_ok: false,
                tessellate_ok: false,
                triangle_count: 0,
                watertight: false,
                secondary_edit_ok: false,
                secondary_edit_kind: None,
                offset_faces_ok: false,
                shell_ok: false,
                roundtrip_ok: false,
                roundtrip_rel_vol_delta: None,
                failure_cluster: Some(cluster.clone()),
                failure_clusters: vec![cluster],
                diagnostic: Some(format!("panic: {panic_msg}")),
            }
        }
    }
}

fn evaluate_file_inner(path: &Path, path_str: &str, file_bytes: u64) -> FileResult {
    let (mut bodies, report, is_assembly) = match import_step_bodies(path) {
        Ok(ok) => ok,
        Err(err) => {
            let cluster = classify_cluster("import", &err);
            return FileResult {
                path: path_str.to_string(),
                status: "fail".to_string(),
                file_bytes,
                duration_ms: 0.0,
                import_ok: false,
                is_assembly: false,
                body_count: 0,
                body_kinds: Vec::new(),
                open_edges: 0,
                validate_ok: false,
                tessellate_ok: false,
                triangle_count: 0,
                watertight: false,
                secondary_edit_ok: false,
                secondary_edit_kind: None,
                offset_faces_ok: false,
                shell_ok: false,
                roundtrip_ok: false,
                roundtrip_rel_vol_delta: None,
                failure_cluster: Some(cluster.clone()),
                failure_clusters: vec![cluster],
                diagnostic: Some(err),
            };
        }
    };

    let mut open_edges = report.diagnostic.open_edges;
    let mut diag_closed = report.diagnostic.closed;
    let mut heal_failures: Vec<(String, String)> = Vec::new();
    if !bodies.is_empty()
        && (!diag_closed
            || bodies
                .iter()
                .any(|b| b.kind != BodyKind::Wire && validate(b).is_err()))
    {
        let (rem_open, closed_after, failures) =
            heal_bodies_with_accounting(&mut bodies, HealOptions::industrial(), heal_body);
        open_edges = rem_open;
        diag_closed = closed_after;
        heal_failures = failures;
    }

    let body_count = bodies.len();
    let body_kinds: Vec<String> = bodies
        .iter()
        .map(|b| body_kind_label(b.kind).to_string())
        .collect();

    let mut all_validate = !bodies.is_empty();
    let mut all_tessellate = !bodies.is_empty();
    let mut all_watertight = !bodies.is_empty() && diag_closed;
    let mut total_triangles = 0usize;
    let mut first_diag: Option<String> = None;
    let mut clusters: BTreeSet<String> = BTreeSet::new();
    let mut primary_cluster: Option<String> = None;

    let mut record_failure = |cluster: String, diag: String| {
        if primary_cluster.is_none() {
            primary_cluster = Some(cluster.clone());
        }
        if first_diag.is_none() {
            first_diag = Some(diag);
        }
        clusters.insert(cluster);
    };

    for (cluster, diag) in heal_failures {
        all_watertight = false;
        record_failure(cluster, diag);
    }

    for (idx, body) in bodies.iter().enumerate() {
        match catch_unwind(AssertUnwindSafe(|| validate(body))) {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                all_validate = false;
                all_watertight = false;
                record_failure(
                    format!("validate: {}", err.check()),
                    format!("body[{idx}] validate: {}", err.check()),
                );
            }
            Err(payload) => {
                all_validate = false;
                all_watertight = false;
                let pmsg = panic_to_string(payload);
                record_failure(
                    classify_cluster("validate", &format!("panic: {pmsg}")),
                    format!("body[{idx}] validate panic: {pmsg}"),
                );
            }
        }

        match catch_unwind(AssertUnwindSafe(|| tessellate(body, body.tolerance))) {
            Ok(Ok(tris)) => {
                total_triangles += tris.len();
                let closed = is_closed(&tris);
                if body.kind != BodyKind::Solid || !closed {
                    all_watertight = false;
                    if !closed {
                        record_failure(
                            "watertight: mesh_not_closed".to_string(),
                            format!("body[{idx}] mesh is not closed"),
                        );
                    } else {
                        record_failure(
                            format!("watertight: non_solid ({})", body_kind_label(body.kind)),
                            format!(
                                "body[{idx}] non-solid ({}) not watertight",
                                body_kind_label(body.kind)
                            ),
                        );
                    }
                }
            }
            Ok(Err(err)) => {
                all_tessellate = false;
                all_watertight = false;
                let emsg = err.to_string();
                record_failure(
                    classify_cluster("tessellate", &emsg),
                    format!("body[{idx}] tessellate: {emsg}"),
                );
            }
            Err(payload) => {
                all_tessellate = false;
                all_watertight = false;
                let pmsg = panic_to_string(payload);
                record_failure(
                    classify_cluster("tessellate", &format!("panic: {pmsg}")),
                    format!("body[{idx}] tessellate panic: {pmsg}"),
                );
            }
        }
    }

    if !diag_closed {
        record_failure(
            "sewing: open_edges".to_string(),
            format!(
                "open_edges={} warnings={:?}",
                report.diagnostic.open_edges, report.diagnostic.warnings
            ),
        );
    }

    let mut edit_ok = false;
    let mut edit_kind = None;
    let mut offset_ok = false;
    let mut shell_ok = false;
    let mut roundtrip_ok = false;
    let mut roundtrip_delta = None;

    if let Some(primary) = bodies.first() {
        match run_secondary_edit_probe(primary) {
            Ok(kind) => {
                edit_ok = true;
                edit_kind = Some(kind.to_string());
            }
            Err(err) => {
                record_failure(
                    classify_cluster("secondary_edit", &err),
                    format!("secondary_edit: {err}"),
                );
            }
        }

        match run_offset_faces_probe(primary) {
            Ok(()) => offset_ok = true,
            Err(err) => {
                record_failure(
                    classify_cluster("offset_faces", &err),
                    format!("offset_faces: {err}"),
                );
            }
        }

        match run_shell_probe(primary) {
            Ok(()) => shell_ok = true,
            Err(err) => {
                record_failure(classify_cluster("shell", &err), format!("shell: {err}"));
            }
        }

        match run_roundtrip_probe(primary) {
            Ok(delta) => {
                roundtrip_ok = true;
                roundtrip_delta = delta;
            }
            Err(err) => {
                record_failure(
                    classify_cluster("roundtrip", &err),
                    format!("roundtrip: {err}"),
                );
            }
        }
    }

    let status =
        if all_validate && all_watertight && edit_ok && offset_ok && shell_ok && roundtrip_ok {
            "ok".to_string()
        } else if all_validate && all_watertight {
            "partial".to_string()
        } else {
            "fail".to_string()
        };

    FileResult {
        path: path_str.to_string(),
        status,
        file_bytes,
        duration_ms: 0.0,
        import_ok: true,
        is_assembly,
        body_count,
        body_kinds,
        open_edges,
        validate_ok: all_validate,
        tessellate_ok: all_tessellate,
        triangle_count: total_triangles,
        watertight: all_watertight,
        secondary_edit_ok: edit_ok,
        secondary_edit_kind: edit_kind,
        offset_faces_ok: offset_ok,
        shell_ok,
        roundtrip_ok,
        roundtrip_rel_vol_delta: roundtrip_delta,
        failure_cluster: primary_cluster,
        failure_clusters: clusters.into_iter().collect(),
        diagnostic: first_diag,
    }
}

/// Run industrial healing across non-wire bodies while preserving open-edge counts and explicit
/// failure diagnostics whenever healing returns an error or panics.
fn heal_bodies_with_accounting<F>(
    bodies: &mut [Body],
    opts: HealOptions,
    heal_fn: F,
) -> (usize, bool, Vec<(String, String)>)
where
    F: Fn(&Body, HealOptions) -> Result<(Body, HealReport), KernelError>,
{
    let mut remaining_open = 0usize;
    let mut heal_failed = false;
    let mut failures = Vec::new();
    for (idx, body) in bodies.iter_mut().enumerate() {
        if body.kind == BodyKind::Wire {
            continue;
        }
        match catch_unwind(AssertUnwindSafe(|| heal_fn(body, opts))) {
            Ok(Ok((healed, hrep))) => {
                remaining_open += hrep.post_check.open_edges;
                *body = healed;
            }
            Ok(Err(err)) => {
                heal_failed = true;
                remaining_open += diagnose_defects(body, opts).open_edges;
                failures.push((
                    classify_cluster("heal", &err.to_string()),
                    format!("body[{idx}] heal: {err}"),
                ));
            }
            Err(payload) => {
                heal_failed = true;
                remaining_open += diagnose_defects(body, opts).open_edges;
                let pmsg = panic_to_string(payload);
                failures.push((
                    classify_cluster("heal", &format!("panic: {pmsg}")),
                    format!("body[{idx}] heal panic: {pmsg}"),
                ));
            }
        }
    }
    let diag_closed =
        !heal_failed && remaining_open == 0 && bodies.iter().all(|b| b.kind == BodyKind::Solid);
    (remaining_open, diag_closed, failures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_kernel::{Limit, extrude};
    use cadio_model::{Profile, Tolerance};

    #[test]
    fn heal_failure_and_panic_retain_open_edge_counts() {
        let mut open_box = extrude(
            &Profile::rectangle(20.0, 10.0),
            Limit::offset(5.0),
            Limit::offset(5.0),
            Tolerance::default(),
        )
        .expect("box");
        open_box.shells[0].faces.pop();
        open_box.kind = BodyKind::Sheet;
        let expected_open = diagnose_defects(&open_box, HealOptions::industrial()).open_edges;
        assert!(expected_open >= 4, "open box has >= 4 open edges");

        let mut bodies = vec![open_box.clone()];
        let (open, closed, failures) =
            heal_bodies_with_accounting(&mut bodies, HealOptions::industrial(), |_, _| {
                panic!("simulated heal panic");
            });
        assert_eq!(open, expected_open, "panic must retain open-edge count");
        assert!(!closed, "panic must keep diag_closed=false");
        assert_eq!(failures.len(), 1);
        assert!(failures[0].1.contains("heal panic"), "{failures:?}");

        let mut bodies_err = vec![open_box];
        let (open_e, closed_e, failures_e) =
            heal_bodies_with_accounting(&mut bodies_err, HealOptions::industrial(), |_, _| {
                Err(KernelError::Degenerate {
                    what: "simulated heal error",
                })
            });
        assert_eq!(open_e, expected_open, "error must retain open-edge count");
        assert!(!closed_e);
        assert_eq!(failures_e.len(), 1);
        assert!(failures_e[0].1.contains("simulated heal error"));
    }
}
