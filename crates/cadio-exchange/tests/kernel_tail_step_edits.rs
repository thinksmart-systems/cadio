//! End-to-end STEP exchange + live OCCT 7.9.3 transfer integration tests for Kernel Tail Closures:
//! 1. Open-hardware STEP Stage-2 closures (`H02`, `H35`, `H41`): import -> local fillet edit ->
//!    validate + watertight tessellation + STEP re-export + Cadio readback + OCCT 7.9.3 readback.
//! 2. 3D Shell local self-intersection trimming on stepped brackets & ribbed pockets -> STEP
//!    export + Cadio readback + OCCT 7.9.3 readback.
//! 3. Direct face push/pull & replacement with analytical blend regeneration on stepped & bored
//!    parts -> STEP export + Cadio readback + OCCT 7.9.3 readback.

#![allow(clippy::expect_used, reason = "integration test assertions")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use cadio_exchange::step::{read_step_with_report_as, write_step};
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::boolean::{Hole, cut_through_hole};
use cadio_kernel::capability::{BooleanOperation, Limit};
use cadio_kernel::direct::{move_faces, offset_faces, replace_face};
use cadio_kernel::extrude::{extrude, extrude_on};
use cadio_kernel::shell::{shell, shell_faces};
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, mass, tessellate, tessellate_faces};
use cadio_model::commands::ShellParams;
use cadio_model::{
    Body, EntityId, Plane, Point2, Point3, Profile, Sense, SurfaceDef, Tolerance, Unit, Vector3,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn openhw_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/exchange/open-hardware-step")
}

struct TempStep(PathBuf);

impl TempStep {
    fn new(tag: &str) -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cadio-kernel-tail-{tag}-{}-{seq}.step",
            std::process::id()
        ));
        Self(path)
    }
}

impl Drop for TempStep {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn assert_body_watertight(body: &Body, tag: &str) {
    assert_eq!(validate(body), Ok(()), "{tag}: validate failed");
    let face_meshes = tessellate_faces(body, body.tolerance).expect("tessellate_faces");
    let mut offset = 0usize;
    for (si, shell) in body.shells.iter().enumerate() {
        let end = offset + shell.faces.len();
        let tris: Vec<_> = face_meshes[offset..end]
            .iter()
            .flat_map(|(_, t)| t.iter().copied())
            .collect();
        offset = end;
        assert!(!tris.is_empty(), "{tag} shell[{si}] empty");
        assert!(is_closed(&tris), "{tag} shell[{si}] not watertight");
    }
}

fn verify_step_roundtrip_and_occt(body: &Body, tag: &str, vol_rel_tol: f64) {
    assert_body_watertight(body, tag);
    let expected_vol = mass::volume(body);
    assert!(expected_vol > 0.0, "{tag}: positive volume expected");

    let tmp = TempStep::new(tag);
    write_step(&tmp.0, body, Unit::Millimetre).expect("write_step");

    // 1. Cadio STEP round-trip readback.
    let (rt_body, report) = read_step_with_report_as(&tmp.0, Unit::Millimetre).expect("read_step");
    assert!(
        report.diagnostic.closed && report.diagnostic.open_edges == 0,
        "{tag}: round-trip sewing open edges: {:?}",
        report.diagnostic
    );
    assert_eq!(validate(&rt_body), Ok(()), "{tag}: round-trip validate");
    let rt_vol = mass::volume(&rt_body);
    let rel_err = (rt_vol - expected_vol).abs() / expected_vol.max(1.0);
    assert!(
        rel_err <= vol_rel_tol,
        "{tag}: round-trip vol {rt_vol:.4} vs expected {expected_vol:.4} (rel {rel_err:.6})"
    );

    // 2. Independent live OCCT 7.9.3 transfer verification when CADIO_STEP_READER is set.
    let Ok(reader) = std::env::var("CADIO_STEP_READER") else {
        return;
    };
    let output = Command::new(&reader)
        .arg(&tmp.0)
        .arg("--measure-solids")
        .output()
        .expect("invoke CADIO_STEP_READER");
    assert!(
        output.status.success(),
        "{tag}: OCCT readback failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let solid_lines: Vec<&str> = stdout.lines().filter(|l| l.starts_with("SOLID ")).collect();
    assert_eq!(
        solid_lines.len(),
        1,
        "{tag}: OCCT solid count != 1: {stdout}"
    );
    let occt_vol: f64 = solid_lines[0]
        .split_whitespace()
        .nth(13)
        .expect("volume column (col 13 after SOLID + 12 transform entries)")
        .parse()
        .expect("parse OCCT volume");
    let occt_rel = (occt_vol - expected_vol).abs() / expected_vol.max(1.0);
    assert!(
        occt_rel <= vol_rel_tol,
        "{tag}: OCCT vol {occt_vol:.4} vs expected {expected_vol:.4} (rel {occt_rel:.6})"
    );
}

fn box_from_bounds(x0: f64, x1: f64, y0: f64, y1: f64, z0: f64, z1: f64) -> Body {
    let plane = Plane::new(
        Point3::new(0.5 * (x0 + x1), 0.5 * (y0 + y1), 0.5 * (z0 + z1)),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::rectangle(x1 - x0, y1 - y0),
        plane,
        Limit::offset(0.5 * (z1 - z0)),
        Limit::offset(0.5 * (z1 - z0)),
        Tolerance::default(),
    )
    .expect("box")
}

fn find_plane_at(body: &Body, normal: Vector3, point: Point3) -> EntityId {
    let target = normal.normalized().expect("unit");
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            let Some(SurfaceDef::Plane { origin, normal: n }) = body.surface(f.surface) else {
                return false;
            };
            let n = n.normalized().expect("unit");
            let out = if f.sense == Sense::Forward {
                n
            } else {
                n * -1.0
            };
            out.dot(target) > 0.99 && (point - *origin).dot(out).abs() < 1e-3
        })
        .expect("plane at point")
        .id
}

fn outward_normal_at(body: &Body, face_id: EntityId, pt: Point3) -> Option<Vector3> {
    let face = body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| f.id == face_id)?;
    let surf = body.surface(face.surface)?;
    let n = match surf {
        SurfaceDef::Plane { normal, .. } => normal.normalized()?,
        SurfaceDef::Cylinder { origin, axis, .. } => {
            let ax = axis.normalized()?;
            let off = pt - *origin;
            (off - ax * off.dot(ax)).normalized()?
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let ax = axis.normalized()?;
            let off = pt - *apex;
            let along = off.dot(ax);
            let rad = (off - ax * along).normalized()?;
            (rad - ax * *slope).normalized()?
        }
        SurfaceDef::Sphere { centre, .. } => (pt - *centre).normalized()?,
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            ..
        } => {
            let ax = axis.normalized()?;
            let off = pt - *centre;
            let along = off.dot(ax);
            let rad_vec = off - ax * along;
            let r = rad_vec.length();
            let rad = rad_vec.normalized()?;
            (rad * (r - *major_radius) + ax * along).normalized()?
        }
        SurfaceDef::Nurbs(_) => {
            use cadio_kernel::surface_eval::SurfaceEval;
            let pr = surf.closest_point(pt, face.domain, body.tolerance.linear())?;
            surf.eval(pr.u, pr.v).normal.normalized()?
        }
        _ => return None,
    };
    Some(n * face.sense.sign())
}

fn find_first_stage2_edge_fillet(body: &Body, tag: &str) -> Body {
    let mut cands: Vec<(u8, usize, EntityId, f64)> = Vec::new();
    for (idx, edge) in body.edges.iter().enumerate() {
        let faces = body.faces_of_edge(edge.id);
        if faces.len() != 2 {
            continue;
        }
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        let len = match curve {
            cadio_model::CurveDef::Line { .. } => {
                let (Some(v0), Some(v1)) =
                    (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
                else {
                    continue;
                };
                v0.point.distance(v1.point)
            }
            cadio_model::CurveDef::Circle { radius, span, .. } => radius * span.abs(),
            _ => {
                let (Some(v0), Some(v1)) =
                    (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
                else {
                    continue;
                };
                v0.point.distance(v1.point).max(0.5)
            }
        };
        if !len.is_finite() || len <= body.tolerance.linear() * 10.0 {
            continue;
        }
        let analytic = matches!(
            curve,
            cadio_model::CurveDef::Line { .. } | cadio_model::CurveDef::Circle { .. }
        );
        let mid = curve.point_at(0.5);
        let sharpness = match (
            outward_normal_at(body, faces[0], mid),
            outward_normal_at(body, faces[1], mid),
        ) {
            (Some(n0), Some(n1)) => n0.cross(n1).length(),
            _ => 0.0,
        };
        let sharp = sharpness > 0.15;
        let max_loops = faces
            .iter()
            .filter_map(|&fid| {
                body.shells
                    .iter()
                    .flat_map(|s| &s.faces)
                    .find(|f| f.id == fid)
                    .map(|f| f.loops.len())
            })
            .max()
            .unwrap_or(1);
        let tier = match (sharp, max_loops <= 16, analytic) {
            (true, true, true) => 0,
            (true, true, false) => 1,
            (true, false, _) => 2,
            (false, _, _) => 3,
        };
        cands.push((tier, idx, edge.id, len));
    }
    cands.sort_by_key(|&(tier, idx, _, _)| (tier, idx));
    let mut errs = Vec::new();
    for (_, _, eid, len) in cands.into_iter().take(32) {
        let r = (len * 0.05).clamp(0.05, 1.0);
        match fillet_edges(body, &[eid], r, body.tolerance) {
            Ok(res) => match validate(&res.body) {
                Ok(()) => match tessellate_faces(&res.body, res.body.tolerance) {
                    Ok(fms) => {
                        let mut offset = 0;
                        let mut all_closed = true;
                        for sh in &res.body.shells {
                            let tris: Vec<_> = fms[offset..offset + sh.faces.len()]
                                .iter()
                                .flat_map(|(_, t)| t.iter().copied())
                                .collect();
                            offset += sh.faces.len();
                            if tris.is_empty() || !is_closed(&tris) {
                                all_closed = false;
                                break;
                            }
                        }
                        if all_closed {
                            return res.body;
                        }
                        errs.push(format!("E({}) r={r:.3}: mesh_not_closed", eid.value()));
                    }
                    Err(e) => errs.push(format!("E({}) r={r:.3}: tess {e:?}", eid.value())),
                },
                Err(e) => errs.push(format!("E({}) r={r:.3}: validate {e:?}", eid.value())),
            },
            Err(e) => errs.push(format!("E({}) r={r:.3}: fillet {e}", eid.value())),
        }
    }
    panic!(
        "{tag}: no valid watertight stage-2 edge fillet found; first errs: {:?}",
        &errs[..errs.len().min(8)]
    );
}

#[test]
fn open_hardware_h02_h35_h41_stage2_fillet_step_transfer() {
    for (tag, file) in [
        ("h35_odyssey_gimbal_cm", "35_odyssey_tvc_gimbal_cm.step"),
        ("h41_3dloop_extruder_plate", "41_3dloop_extruder_plate.step"),
        ("h02_so101_base_mount", "02_so101_4040_base_mount.step"),
    ] {
        let path = openhw_dir().join(file);
        let (body, report) =
            read_step_with_report_as(&path, Unit::Millimetre).expect("import fixture");
        assert!(
            report.diagnostic.closed && report.diagnostic.open_edges == 0,
            "{tag}: expected closed solid import: {:?}",
            report.diagnostic
        );

        let edited = find_first_stage2_edge_fillet(&body, tag);
        verify_step_roundtrip_and_occt(&edited, tag, 5e-3);
    }
}

#[test]
fn shell_self_intersection_stepped_bracket_and_ribbed_pocket_step_transfer() {
    // 1. Stepped bracket with thin step (< wall) shelled open bottom.
    let base = box_from_bounds(0.0, 40.0, 0.0, 20.0, 0.0, 20.0);
    let step = box_from_bounds(0.0, 15.0, 0.0, 20.0, 20.0, 22.0);
    let bracket = combine_bodies(&base, &step, BooleanOperation::Union, Tolerance::default())
        .expect("stepped bracket");
    let bottom = find_plane_at(
        &bracket,
        Vector3::new(0.0, 0.0, -1.0),
        Point3::new(20.0, 10.0, 0.0),
    );
    let shelled_bracket =
        shell_faces(&bracket, &[bottom], 3.0, Tolerance::default()).expect("shell stepped bracket");
    verify_step_roundtrip_and_occt(&shelled_bracket, "shelled_stepped_bracket", 1e-3);

    // 2. Ribbed 2D pocket prism with narrow protruding tab (< 2*wall) shelled open top.
    let poly = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 30.0),
        Point2::new(22.0, 30.0),
        Point2::new(22.0, 38.0),
        Point2::new(18.0, 38.0),
        Point2::new(18.0, 30.0),
        Point2::new(0.0, 30.0),
    ])
    .expect("ribbed profile");
    let prism = extrude(
        &poly,
        Limit::offset(8.0),
        Limit::offset(8.0),
        Tolerance::default(),
    )
    .expect("extrude ribbed pocket");
    let shelled_ribbed = shell(
        &prism,
        &ShellParams {
            id: String::new(),
            wall: 3.0,
            open: Some("top".to_owned()),
            face_ids: None,
            selector: None,
        },
        Tolerance::default(),
    )
    .expect("shell ribbed pocket");
    verify_step_roundtrip_and_occt(&shelled_ribbed, "shelled_ribbed_pocket", 1e-3);
}

#[test]
fn direct_round_regen_stepped_and_bored_parts_step_transfer() {
    // 1. Filleted stepped bracket after wall push.
    let base = box_from_bounds(0.0, 30.0, 0.0, 20.0, 0.0, 10.0);
    let step = box_from_bounds(0.0, 12.0, 0.0, 20.0, 10.0, 20.0);
    let bracket = combine_bodies(&base, &step, BooleanOperation::Union, Tolerance::default())
        .expect("stepped bracket");
    let step_wall = find_plane_at(
        &bracket,
        Vector3::new(1.0, 0.0, 0.0),
        Point3::new(12.0, 10.0, 15.0),
    );
    let lower_deck = find_plane_at(
        &bracket,
        Vector3::new(0.0, 0.0, 1.0),
        Point3::new(20.0, 10.0, 10.0),
    );
    let upper_deck = find_plane_at(
        &bracket,
        Vector3::new(0.0, 0.0, 1.0),
        Point3::new(6.0, 10.0, 20.0),
    );
    let e_conc = bracket
        .edges
        .iter()
        .find(|e| {
            let fs = bracket.faces_of_edge(e.id);
            fs.contains(&step_wall) && fs.contains(&lower_deck)
        })
        .expect("concave edge")
        .id;
    let e_conv = bracket
        .edges
        .iter()
        .find(|e| {
            let fs = bracket.faces_of_edge(e.id);
            fs.contains(&step_wall) && fs.contains(&upper_deck)
        })
        .expect("convex edge")
        .id;
    let filleted = fillet_edges(&bracket, &[e_conc, e_conv], 2.0, Tolerance::default())
        .expect("fillet stepped bracket")
        .body;
    let sw = find_plane_at(
        &filleted,
        Vector3::new(1.0, 0.0, 0.0),
        Point3::new(12.0, 10.0, 15.0),
    );
    let pushed = offset_faces(&filleted, &[sw], 4.0).expect("push step wall");
    let mesh = tessellate(&pushed, Tolerance::default()).expect("tessellate pushed");
    assert!(is_closed(&mesh));
    verify_step_roundtrip_and_occt(&pushed, "direct_regen_stepped_bracket", 1e-3);

    // 2. Bored plate with toroidal rim fillet after bore move + top face replace.
    let plate = box_from_bounds(-20.0, 20.0, -20.0, 20.0, -6.0, 6.0);
    let bored = cut_through_hole(&plate, Hole::at(0.0, 0.0, 5.0)).expect("bored plate");
    let top_p = find_plane_at(
        &bored,
        Vector3::new(0.0, 0.0, 1.0),
        Point3::new(15.0, 15.0, 6.0),
    );
    let bore_cyls: Vec<EntityId> = bored
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| matches!(bored.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
        .map(|f| f.id)
        .collect();
    let bore_rims: Vec<EntityId> = bored
        .edges
        .iter()
        .filter(|e| {
            let fs = bored.faces_of_edge(e.id);
            fs.contains(&top_p) && fs.iter().any(|f| bore_cyls.contains(f))
        })
        .map(|e| e.id)
        .collect();
    let filleted_bore = fillet_edges(&bored, &bore_rims, 1.5, Tolerance::default())
        .expect("bore rim fillet")
        .body;
    let bore_after: Vec<EntityId> = filleted_bore
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            matches!(
                filleted_bore.surface(f.surface),
                Some(SurfaceDef::Cylinder { .. })
            )
        })
        .map(|f| f.id)
        .collect();
    let moved_bore = move_faces(&filleted_bore, &bore_after, Vector3::new(4.0, -3.0, 0.0))
        .expect("move filleted bore");
    let top_after = find_plane_at(
        &moved_bore,
        Vector3::new(0.0, 0.0, 1.0),
        Point3::new(15.0, 15.0, 6.0),
    );
    let raised_bore = replace_face(
        &moved_bore,
        top_after,
        SurfaceDef::plane(Point3::new(0.0, 0.0, 9.0), Vector3::new(0.0, 0.0, 1.0)),
        Sense::Forward,
    )
    .expect("replace top face of moved filleted bore");
    verify_step_roundtrip_and_occt(&raised_bore, "direct_regen_bored_plate", 1e-3);
}

// A wall away from the axis must have zero total winding, whether its seam is
// explicit (two opposite uses) or its rims form separate loops. Check the 3D
// traversals independently of the UV trims and of the mesh.
fn assert_balanced_walls(body: &Body) {
    let mut checked = 0;
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let (origin, axis) = match body.surfaces[face.surface.0] {
            SurfaceDef::Cylinder { origin, axis, .. } => (origin, axis),
            SurfaceDef::Cone { apex, axis, .. } => (apex, axis),
            _ => continue,
        };
        let axis = axis.normalized().expect("wall axis");
        let mut turn = 0.0;
        for coedge in face.loops.iter().flat_map(|ring| &ring.coedges) {
            let edge = body.edge(coedge.edge).expect("wall edge");
            let curve = body.curve(edge.curve).expect("wall curve");
            let radial = |t| {
                let v = curve.point_at(t) - origin;
                let r = v - axis * v.dot(axis);
                assert!(
                    r.length() > body.tolerance.linear(),
                    "fixture reaches an apex"
                );
                r
            };
            let sign = body.edge_curve_sense(edge).sign() * coedge.sense.sign();
            let mut a = radial(0.0);
            for i in 1..=64 {
                let b = radial(f64::from(i) / 64.0);
                turn += sign * axis.dot(a.cross(b)).atan2(a.dot(b));
                a = b;
            }
        }
        assert!(
            turn.abs() < std::f64::consts::PI,
            "wall {} winds by {turn} radians",
            face.id
        );
        checked += 1;
    }
    assert!(checked > 0);
}

fn read_rim_fixture(file: &str) -> Body {
    use cadio_exchange::step::{StepError, read_assembly_with_report_as};
    let path = openhw_dir().join(file);
    let unit = Unit::Millimetre;
    match read_assembly_with_report_as(&path, unit) {
        Ok((assembly, _)) => {
            assembly
                .instances
                .into_iter()
                .next()
                .expect("instance")
                .body
        }
        Err(StepError::NoAssembly) => read_step_with_report_as(&path, unit).expect("part").0,
        Err(e) => panic!("reading {file}: {e:?}"),
    }
}

// Freeze the requested edge and radius. A different successful edit is not a substitute.
fn check_round_rim(file: &str, id: u64, radius: f64) {
    assert_round_rim(&read_rim_fixture(file), file, id, radius);
}

fn assert_round_rim(body: &Body, file: &str, id: u64, radius: f64) {
    let unit = Unit::Millimetre;
    assert_balanced_walls(body);
    let edited = fillet_edges(body, &[EntityId::new(id)], radius, body.tolerance)
        .expect("specified rim fillet")
        .body;
    assert_body_watertight(&edited, file);
    assert_balanced_walls(&edited);
    let output = TempStep::new(file);
    write_step(&output.0, &edited, unit).expect("export edited part");
    let (read, report) = read_step_with_report_as(&output.0, unit).expect("read edited part");
    assert!(report.diagnostic.closed);
    assert_eq!(validate(&read), Ok(()));
    assert_eq!(read.shells.len(), edited.shells.len());
    assert_balanced_walls(&read);
}

#[test]
fn round_rim_conical_wall_h18() {
    check_round_rim("18_adafruit_ext_al_box_asm.step", 162, 0.47123889803846897);
}

#[test]
fn round_rim_conical_wall_h27() {
    check_round_rim("27_cycloidal_drive_41b_asm.step", 1156, 1.0);
}

#[test]
fn round_rim_cylinder_rings_h30() {
    check_round_rim("30_chebyshev_pulleys_12b_asm.step", 270, 0.6283185307179586);
}

#[test]
fn round_rim_cylinder_seam_h40() {
    check_round_rim("40_foldarap_x_carriage.step", 150, 0.5026548245743669);
}

#[test]
fn round_rim_does_not_depend_on_the_first_coedge_of_a_loop() {
    let file = "18_adafruit_ext_al_box_asm.step";
    let mut body = read_rim_fixture(file);
    // Move the return leg of the seam to the front, preserving the same traversal.
    for ring in body
        .shells
        .iter_mut()
        .flat_map(|s| &mut s.faces)
        .flat_map(|f| &mut f.loops)
    {
        if ring.coedges.iter().any(|c| c.edge == EntityId::new(162)) {
            ring.coedges.rotate_right(1);
        }
    }
    assert_round_rim(&body, file, 162, 0.47123889803846897);
}
