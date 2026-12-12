//! Golden corpus of 6 realistic engineering Rust DSL parts validated end-to-end:
//!   DSL evaluation (`doc.apply_rust_dsl` + `cadio_design::eval_rust_dsl`)
//!   -> B-Rep validation (closure, analytical volume/area/centroid, complete pcurves)
//!   -> STEP (`read_step` round-trip) & 3MF (`read_3mf` round-trip) export
//!   -> 2D Drawing HLR projection (`build_engineering_drawing` + SVG & PDF export)
//!   -> Headless GPU `view.capture` shaded PNG verification.

use std::path::{Path, PathBuf};

use cadio_app::agent::{Host, Request, Response};
use cadio_design::eval_rust_dsl;
use cadio_exchange::{read_3mf, read_step};
use cadio_kernel::hlr::{TitleBlock, build_engineering_drawing};
use cadio_kernel::mass::{area, centroid, volume};
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, tessellate};
use cadio_model::Tolerance;
use serde_json::{Value, json};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cadio-dsl-golden-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn call(host: &mut Host, id: &str, params: Value, allow: &[&Path]) -> Response {
    host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths: allow.iter().map(|p| p.to_path_buf()).collect(),
    })
}

fn unbase64(text: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let index = |byte: u8| {
        alphabet
            .iter()
            .position(|candidate| *candidate == byte)
            .expect("valid base64") as u32
    };
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let mut packed = 0u32;
        let mut padding = 0;
        for (place, byte) in chunk.iter().enumerate() {
            if *byte == b'=' {
                padding += 1;
                packed <<= 6;
            } else {
                packed |= index(*byte) << (18 - 6 * place);
            }
        }
        out.push((packed >> 16) as u8);
        if padding < 2 {
            out.push((packed >> 8) as u8);
        }
        if padding < 1 {
            out.push(packed as u8);
        }
    }
    out
}

fn assert_shaded_capture(label: &str, host: &mut Host) {
    let fit = call(host, "view.fit", json!({}), &[]);
    assert!(fit.ok, "{label}: view.fit failed: {fit:?}");

    let (w, h) = (320u32, 240u32);
    let captured = call(
        host,
        "view.capture",
        json!({ "width": w, "height": h, "background": [18, 22, 28] }),
        &[],
    );
    if !captured.ok {
        let msg = captured
            .error
            .as_ref()
            .and_then(|e| e["message"].as_str())
            .unwrap_or("");
        if msg.contains("no adapter") && std::env::var_os("CADIO_REQUIRE_GPU").is_none() {
            eprintln!("SKIP: {label} view.capture: {msg}");
            return;
        }
        panic!("{label}: view.capture failed: {captured:?}");
    }
    let result = captured.result.expect("capture result");
    assert_eq!(result["mime"], json!("image/png"));
    assert_eq!(result["width"], json!(w));
    assert_eq!(result["height"], json!(h));

    let png = unbase64(result["data"].as_str().expect("base64 png"));
    let image = image::load_from_memory(&png).expect("valid PNG").to_rgba8();
    assert_eq!((image.width(), image.height()), (w, h));

    let corner = image.get_pixel(2, 2).0;
    assert_eq!(corner[3], 255, "{label}: opaque background");

    let mut fg_count = 0usize;
    let mut min_luma = 255u32;
    let mut max_luma = 0u32;
    for pixel in image.pixels() {
        let differs = pixel.0[..3]
            .iter()
            .zip(corner[..3].iter())
            .any(|(c, bg)| c.abs_diff(*bg) > 8);
        if differs {
            fg_count += 1;
            let luma = (pixel.0[0] as u32 + pixel.0[1] as u32 + pixel.0[2] as u32) / 3;
            min_luma = min_luma.min(luma);
            max_luma = max_luma.max(luma);
        }
    }
    let total = (w * h) as usize;
    assert!(
        fg_count > total / 200,
        "{label}: foreground too sparse ({fg_count} / {total})"
    );
    assert!(
        fg_count < total * 98 / 100,
        "{label}: frame must retain distinct background"
    );
    assert!(
        max_luma > 30 && max_luma.saturating_sub(min_luma) >= 12,
        "{label}: expected shaded variation, luma [{min_luma}, {max_luma}]"
    );
}

fn verify_golden_part(
    label: &str,
    source: &str,
    expected_vol_range: (f64, f64),
    expected_primary_step: bool,
) {
    let tmp = TempDir::new(label);
    let allow = [tmp.path()];

    // 1. Direct `cadio_design::eval_rust_dsl` check for parts
    let eval = eval_rust_dsl(source).unwrap_or_else(|e| panic!("{label}: eval_rust_dsl: {e}"));
    assert!(!eval.parts.is_empty(), "{label}: must declare >= 1 part");

    // 2. Apply via live `Host` session (`doc.apply_rust_dsl`)
    let mut host = Host::new();
    let applied = call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": source }),
        &[],
    );
    assert!(
        applied.ok,
        "{label}: doc.apply_rust_dsl failed: {applied:?}"
    );

    // 3. B-Rep closure, volume, surface area, centroid, and complete pcurves across visible bodies
    let visible_bodies: Vec<(String, cadio_model::Body)> = host
        .session()
        .features()
        .iter()
        .filter(|f| !f.suppressed && !f.hidden)
        .filter_map(|f| f.body.as_ref().map(|b| (f.id.clone(), (**b).clone())))
        .collect();
    assert!(!visible_bodies.is_empty(), "{label}: no visible bodies");

    let mut total_vol = 0.0;
    let mut total_area = 0.0;
    for (fid, body) in &visible_bodies {
        validate(body).unwrap_or_else(|e| panic!("{label}/{fid}: validate: {e:?}"));
        for shell in &body.shells {
            for face in &shell.faces {
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        assert!(
                            coedge.pcurve.is_some(),
                            "{label}/{fid}: missing coedge pcurve"
                        );
                    }
                }
            }
        }
        let tris = tessellate(body, body.tolerance)
            .unwrap_or_else(|e| panic!("{label}/{fid}: tessellate: {e}"));
        assert!(is_closed(&tris), "{label}/{fid}: mesh not closed");
        let v = volume(body);
        let a = area(body);
        let c = centroid(body).unwrap_or_else(|e| panic!("{label}/{fid}: centroid: {e}"));
        assert!(v > 0.0 && a > 0.0);
        assert!(c.x.is_finite() && c.y.is_finite() && c.z.is_finite());
        total_vol += v;
        total_area += a;
    }
    assert!(
        total_vol >= expected_vol_range.0 && total_vol <= expected_vol_range.1,
        "{label}: total volume {total_vol} outside {:?}",
        expected_vol_range
    );
    assert!(total_area > 0.0);

    // 4. STEP & 3MF export non-empty & valid round-trip
    if expected_primary_step {
        let step_path = tmp.path().join(format!("{label}.step"));
        let primary_id = visible_bodies.last().unwrap().0.clone();
        let step_res = call(
            &mut host,
            "doc.export_step",
            json!({ "id": primary_id, "path": step_path.to_str().unwrap() }),
            &allow,
        );
        assert!(step_res.ok, "{label}: doc.export_step failed: {step_res:?}");
        let step_text = std::fs::read_to_string(&step_path).expect("read step");
        assert!(
            step_text.contains("ISO-10303-21;"),
            "{label}: invalid STEP header"
        );
        let (reimported, _) =
            read_step(&step_path).unwrap_or_else(|e| panic!("{label}: read_step: {e}"));
        assert!(reimported.face_count() > 0);
        assert!(volume(&reimported) > 0.0);
    }

    let threemf_path = tmp.path().join(format!("{label}.3mf"));
    let threemf_res = call(
        &mut host,
        "doc.export_3mf",
        json!({ "path": threemf_path.to_str().unwrap() }),
        &allow,
    );
    assert!(
        threemf_res.ok,
        "{label}: doc.export_3mf failed: {threemf_res:?}"
    );
    let mf_bytes = std::fs::read(&threemf_path).expect("read 3mf");
    assert!(!mf_bytes.is_empty());
    let mf_model = read_3mf(&threemf_path).unwrap_or_else(|e| panic!("{label}: read_3mf: {e}"));
    assert!(!mf_model.objects.is_empty(), "{label}: 3MF has no objects");
    assert!(
        !mf_model.items.is_empty(),
        "{label}: 3MF has no build items"
    );

    // 5. 2D Drawing HLR projection & SVG / PDF export
    let scene_refs: Vec<(&str, &cadio_model::Body)> = visible_bodies
        .iter()
        .map(|(id, b)| (id.as_str(), b))
        .collect();
    let drawing = build_engineering_drawing(
        &scene_refs,
        TitleBlock {
            title: label.to_owned(),
            ..TitleBlock::default()
        },
        None,
        Tolerance::default(),
    );
    assert!(
        !drawing.sheet.front.segments.is_empty()
            && !drawing.sheet.top.segments.is_empty()
            && !drawing.sheet.right.segments.is_empty()
            && !drawing.sheet.iso.segments.is_empty(),
        "{label}: HLR orthographic projections must be non-empty"
    );

    let svg_path = tmp.path().join(format!("{label}.svg"));
    let svg_res = call(
        &mut host,
        "doc.export_svg",
        json!({ "path": svg_path.to_str().unwrap(), "sheet": true }),
        &allow,
    );
    assert!(svg_res.ok, "{label}: doc.export_svg failed: {svg_res:?}");
    let svg_text = std::fs::read_to_string(&svg_path).expect("read svg");
    assert!(
        svg_text.contains("<svg") && (svg_text.contains("<line") || svg_text.contains("<path"))
    );

    let pdf_path = tmp.path().join(format!("{label}.pdf"));
    let pdf_res = call(
        &mut host,
        "doc.export_pdf",
        json!({ "path": pdf_path.to_str().unwrap(), "title": label }),
        &allow,
    );
    assert!(pdf_res.ok, "{label}: doc.export_pdf failed: {pdf_res:?}");
    let pdf_bytes = std::fs::read(&pdf_path).expect("read pdf");
    assert!(
        pdf_bytes.starts_with(b"%PDF-1.4"),
        "{label}: invalid PDF header"
    );
    assert!(
        String::from_utf8_lossy(&pdf_bytes).contains("%%EOF"),
        "{label}: missing %%EOF"
    );

    // 6. Headless GPU `view.capture` shaded frame
    assert_shaded_capture(label, &mut host);
}

#[test]
fn golden_1_machined_l_bracket_with_rib_counterbore_and_fillets() {
    let source = r#"
use cadio_design::{Part, Plane, Sketch};

pub fn l_bracket() -> Part {
    // Base L-bracket extrusion in XY plane (50 mm foot x 45 mm upright, 6 mm thick),
    // extruded 30 mm along Z (z in [-15, 15]).
    let foot = 50.0;
    let upright = 45.0;
    let wall = 6.0;
    Part::new("l_bracket")
        .sketch(
            "l_frame",
            Sketch::on(Plane::XY)
                .named("L-Bracket Body")
                .closed_loop([
                    [0.0, 0.0],
                    [foot, 0.0],
                    [foot, wall],
                    [wall, wall],
                    [wall, upright],
                    [0.0, upright],
                ])
                .extrude(15.0, 15.0),
        )
        // Fillet vertical edges of the L-bracket profile
        .fillet("edge_fillets", "l_frame", 1.5)
        // Mounting through-bore on the foot (at x = 36, y = 3, through Z)
        .cylinder("bore_cyl", 1.5, 40.0)
        .place_feature(
            "bore_tool",
            "bore_cyl",
            cadio_design::Placement::at(cadio_design::mm(36.0), cadio_design::mm(3.0), cadio_design::mm(0.0)),
        )
        .subtract("mount_hole", "edge_fillets", "bore_tool")
        // Counterbore pocket on the top of the foot
        .sketch(
            "cbore_pocket",
            Sketch::on(Plane::XY)
                .at(13.0)
                .closed_loop([[32.0, 1.0], [40.0, 1.0], [40.0, 5.0], [32.0, 5.0]])
                .extrude(2.0, 3.0),
        )
        .subtract("with_cbore", "mount_hole", "cbore_pocket")
        // Stiffening triangular gusset rib centered along Z (z in [-2.5, 2.5])
        .sketch(
            "rib",
            Sketch::on(Plane::XY)
                .closed_loop([[2.0, 2.0], [24.0, 2.0], [2.0, 24.0]])
                .extrude(2.5, 2.5),
        )
        .union("bracket_final", "with_cbore", "rib")
}
"#;
    verify_golden_part("l_bracket", source, (12000.0, 19000.0), true);
}

#[test]
fn golden_2_bolted_pipe_flange_with_circular_pattern_and_chamfered_boss() {
    let source = r#"
use cadio_design::{Assembly, Part, Placement, mm};

pub fn pipe_flange() -> Part {
    // Revolved flange ring with tapered neck boss (inner bore r=12, outer r=42 -> tapered top r=38)
    // and chamfered outer boss edge.
    Part::new("pipe_flange")
        .revolve_named("flange", "Pipe Flange", 12.0, 42.0, 38.0, 10.0)
        .chamfer("boss_chamfer", "flange", [0], 1.0)
}

pub fn flange_bolt() -> Part {
    Part::new("flange_bolt").cylinder_named("bolt", "M6 Flange Bolt", 2.8, 16.0)
}

pub fn flange_assembly() -> Result<Assembly, String> {
    let mut asm = Assembly::new("flange_assembly");
    asm = asm.place("pipe_flange", Placement::origin(), 1)?;
    asm = asm.pattern_circular(
        "flange_bolt",
        Placement::at(mm(28.0), mm(0.0), mm(5.0)),
        [0.0, 0.0, 5.0],
        [0.0, 0.0, 1.0],
        6,
        360.0,
        1,
    )?;
    Ok(asm)
}
"#;
    verify_golden_part("pipe_flange", source, (48000.0, 56000.0), true);
}

#[test]
fn golden_3_slotted_housing_with_linear_pattern_fins_and_shell() {
    let source = r#"
use cadio_design::{Assembly, Part, Placement, mm};

pub fn housing() -> Part {
    // Shelled electronics housing (80 x 50 x 24 mm, 2.5 mm wall, open top)
    // with a mounting slot on the base.
    Part::new("housing")
        .box_("blank", 80.0, 50.0, 12.0, 12.0)
        .shell("shell_body", "blank", 2.5, "top")
        .slot_named("vent_slot", "Vent Slot", 22.0, 6.0, 6.0)
        .place_feature("vent_pos", "vent_slot", Placement::at(mm(0.0), mm(0.0), mm(-11.0)))
        .subtract("housing_cut", "shell_body", "vent_pos")
}

pub fn heatsink_fin() -> Part {
    Part::new("heatsink_fin").box_named("fin", "Cooling Fin", 2.0, 44.0, 6.0, 6.0)
}

pub fn finned_assembly() -> Result<Assembly, String> {
    let mut asm = Assembly::new("finned_assembly");
    asm = asm.place("housing", Placement::origin(), 1)?;
    asm = asm.pattern_linear(
        "heatsink_fin",
        Placement::at(mm(-24.0), mm(0.0), mm(-18.5)),
        [1.0, 0.0, 0.0],
        5,
        12.0,
        1,
    )?;
    Ok(asm)
}
"#;
    verify_golden_part("slotted_housing", source, (25000.0, 42000.0), true);
}

#[test]
fn golden_4_lofted_and_swept_transition_nozzle() {
    let source = r#"
use cadio_design::{LoftSection, Part, Plane, Sketch, SweepCurve, SweepOptions};

pub fn nozzle() -> Part {
    // Lofted square-to-tapered duct (24x24 -> 14x14 over 20 mm)
    // joined with a swept outlet neck (14x14 rounded profile with end_scale 0.85 over 16 mm).
    let r = 2.0;
    let d = r * 0.7071067811865476;
    Part::new("nozzle")
        .datum_plane("mid_dp", "xy", 20.0)
        .loft_named(
            "transition",
            "Transition Duct",
            [
                LoftSection::points([[-12.0, -12.0], [12.0, -12.0], [12.0, 12.0], [-12.0, 12.0]]),
                LoftSection::points([[-7.0, -7.0], [7.0, -7.0], [7.0, 7.0], [-7.0, 7.0]])
                    .on("mid_dp"),
            ],
        )
        .sketch(
            "outlet_prof",
            Sketch::on(Plane::XY)
                .closed_loop([
                    [-5.0, -7.0],
                    [5.0, -7.0],
                    [7.0, -5.0],
                    [7.0, 5.0],
                    [5.0, 7.0],
                    [-5.0, 7.0],
                    [-7.0, 5.0],
                    [-7.0, -5.0],
                ])
                .arc(1, [5.0 + d, -5.0 - d])
                .arc(3, [5.0 + d, 5.0 + d])
                .arc(5, [-5.0 - d, 5.0 + d])
                .arc(7, [-5.0 - d, -5.0 - d])
                .extrude(0.5, 0.5),
        )
        .sweep_with(
            "outlet_neck",
            "outlet_prof",
            SweepCurve::Line {
                start: [0.0, 0.0, 20.0],
                end: [0.0, 0.0, 36.0],
            },
            SweepOptions::new().end_scale(0.85),
        )
}
"#;
    verify_golden_part("transition_nozzle", source, (7000.0, 12000.0), true);
}

#[test]
fn golden_5_revolved_stepped_drive_shaft_with_chamfer_keyway_and_fillet() {
    let source = r#"
use cadio_design::{Part, Plane, Sketch};

pub fn drive_shaft() -> Part {
    // Hollow stepped drive shaft (inner r=4, outer r=16 -> tapered r=12, height 45 mm)
    // with end chamfer, axial keyway pocket cut, and filleted shaft journal block.
    Part::new("drive_shaft")
        .revolve_named("shaft_body", "Stepped Shaft", 4.0, 16.0, 12.0, 45.0)
        .chamfer("end_chamfer", "shaft_body", [0], 1.2)
        // Secondary keyed hub collar with fillet and keyway cut
        .box_("hub_key_base", 24.0, 24.0, 2.0, 8.0)
        .fillet("hub_fillet", "hub_key_base", 2.0)
        .sketch(
            "keyway_tool",
            Sketch::on(Plane::XY)
                .at(6.0)
                .closed_loop([[-13.0, -2.5], [0.0, -2.5], [0.0, 2.5], [-13.0, 2.5]])
                .extrude(2.5, 3.0),
        )
        .subtract("hub_with_keyway", "hub_fillet", "keyway_tool")
}
"#;
    verify_golden_part("drive_shaft", source, (25000.0, 35000.0), true);
}

#[test]
fn golden_6_multibody_mated_assembly_hinge() {
    let source = r#"
use cadio_design::{Assembly, MateKind, Part, Placement, TopologyAnchor, mm};

pub fn hinge_leaf() -> Part {
    Part::new("hinge_leaf")
        .box_named("leaf", "Hinge Leaf", 36.0, 20.0, 2.0, 2.0)
        .cut_hole_at("hole_a", "leaf", -10.0, 0.0, 2.5)
        .cylinder("hole_b_tool", 2.5, 10.0)
        .place_feature(
            "hole_b_pos",
            "hole_b_tool",
            Placement::at(mm(10.0), mm(0.0), mm(0.0)),
        )
        .subtract("leaf_final", "hole_a", "hole_b_pos")
}

pub fn hinge_pin() -> Part {
    Part::new("hinge_pin").cylinder_named("pin", "Hinge Pin", 3.0, 24.0)
}

pub fn hinge_asm() -> Result<Assembly, String> {
    Assembly::new("hinge_asm")
        .place("hinge_leaf", Placement::origin(), 1)?
        .place("hinge_leaf", Placement::at(mm(40.0), mm(0.0), mm(0.0)), 1)?
        .place("hinge_pin", Placement::at(mm(20.0), mm(0.0), mm(0.0)).tilted(90.0), 1)?
        .mate(
            "leaf_fasten",
            TopologyAnchor::new("hinge_asm/hinge_leaf#1", [0.0, 0.0, 2.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "top"),
            TopologyAnchor::new("hinge_asm/hinge_leaf#2", [0.0, 0.0, 2.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "top"),
            MateKind::Fastened {
                offset: [40.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        )?
        .mate(
            "pin_revolute",
            TopologyAnchor::new("hinge_asm/hinge_leaf#1", [20.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], "knuckle"),
            TopologyAnchor::new("hinge_asm/hinge_pin#1", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "axis"),
            MateKind::Revolute { angle: 15.0 },
        )
}
"#;
    verify_golden_part("hinge_asm", source, (5000.0, 7000.0), false);
}
