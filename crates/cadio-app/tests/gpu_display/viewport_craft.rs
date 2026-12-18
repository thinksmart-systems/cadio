//! Studio viewport craft verification via headless `view.capture` (`1280x720`):
//! - All 4 `MaterialPreset`s (`Clay`, `Aluminum`, `Slate`, `Acrylic`) on curved/filleted geometry
//! - Smooth curved ramp gradients across fillets and cylindrical walls
//! - Crisp edge contrast in `shaded_edges`
//! - Soft radial/directional ground contact shadow below resting bodies without sky tinting
//! - Clean Dark and Light viewport theme separation (`body_edge`, `ink`, and ground shadow)

use serde_json::{Value, json};

use cadio_app::agent::{Host, Request, Response};

const CAPTURE_W: u32 = 1280;
const CAPTURE_H: u32 = 720;
const DARK_BG: [u8; 3] = [20, 22, 26];
const LIGHT_BG: [u8; 3] = [238, 241, 245];

fn call(host: &mut Host, id: &str, params: Value) -> Response {
    host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    })
}

fn unbase64(text: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let index = |byte: u8| {
        alphabet
            .iter()
            .position(|candidate| *candidate == byte)
            .expect("valid base64 character") as u32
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

fn capture_rgba(host: &mut Host, bg: [u8; 3]) -> Option<(image::RgbaImage, Vec<u8>)> {
    let captured = call(
        host,
        "view.capture",
        json!({ "width": CAPTURE_W, "height": CAPTURE_H, "background": bg }),
    );
    if !captured.ok {
        let msg = captured
            .error
            .as_ref()
            .and_then(|err| err["message"].as_str())
            .unwrap_or("");
        if msg.contains("no adapter") {
            eprintln!("SKIP: view.capture: {msg}");
            return None;
        }
        panic!("view.capture failed: {captured:?}");
    }
    let result = captured.result.expect("capture result");
    assert_eq!(result["mime"], json!("image/png"));
    assert_eq!(result["width"], json!(CAPTURE_W));
    assert_eq!(result["height"], json!(CAPTURE_H));
    let png = unbase64(result["data"].as_str().expect("base64 png"));
    let img = image::load_from_memory(&png).expect("valid PNG").to_rgba8();
    assert_eq!((img.width(), img.height()), (CAPTURE_W, CAPTURE_H));
    Some((img, png))
}

fn filleted_host() -> Host {
    let mut host = Host::new();
    let made = call(
        &mut host,
        "doc.create_body",
        json!({ "width": 20.0, "height": 14.0, "below": 4.0, "above": 4.0 }),
    );
    assert!(made.ok, "doc.create_body failed: {made:?}");
    let filleted = call(
        &mut host,
        "doc.fillet",
        json!({ "id": "f1", "radius": 2.5 }),
    );
    assert!(filleted.ok, "doc.fillet failed: {filleted:?}");
    let holed = call(
        &mut host,
        "doc.cut_hole",
        json!({ "id": "f1", "radius": 3.0 }),
    );
    assert!(holed.ok, "doc.cut_hole failed: {holed:?}");
    host
}

fn luma(px: [u8; 4]) -> f32 {
    (f32::from(px[0]) + f32::from(px[1]) + f32::from(px[2])) / 3.0
}

#[derive(Debug)]
struct ForegroundStats {
    mean_luma: f32,
    min_luma: f32,
    max_luma: f32,
    mean_r: f32,
    mean_b: f32,
    count: usize,
}

fn measure_foreground(img: &image::RgbaImage, bg: [u8; 3]) -> ForegroundStats {
    let mut sum_l = 0.0f64;
    let mut sum_r = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut min_l = f32::INFINITY;
    let mut max_l = f32::NEG_INFINITY;
    let mut count = 0usize;

    // Exclude the soft ground shadow region by looking at pixels that differ substantially from
    // the background sheet (`> 24` in any channel).
    for pixel in img.pixels() {
        let p = pixel.0;
        let differs = p[..3]
            .iter()
            .zip(bg.iter())
            .any(|(c, b)| c.abs_diff(*b) > 24);
        if !differs {
            continue;
        }
        let l = luma(p);
        sum_l += f64::from(l);
        sum_r += f64::from(p[0]);
        sum_b += f64::from(p[2]);
        min_l = min_l.min(l);
        max_l = max_l.max(l);
        count += 1;
    }
    assert!(
        count > 10_000,
        "expected substantial foreground pixels, got {count}"
    );
    ForegroundStats {
        mean_luma: (sum_l / count as f64) as f32,
        min_luma: min_l,
        max_luma: max_l,
        mean_r: (sum_r / count as f64) as f32,
        mean_b: (sum_b / count as f64) as f32,
        count,
    }
}

#[test]
fn all_four_materials_render_distinct_studio_captures_at_1280x720() {
    let mut host = filleted_host();
    assert!(call(&mut host, "view.style", json!({ "style": "shaded" })).ok);

    let mut captures = Vec::new();
    let mut stats_by_name = std::collections::BTreeMap::new();
    for material in ["clay", "aluminum", "slate", "acrylic"] {
        let switched = call(&mut host, "view.material", json!({ "material": material }));
        assert!(switched.ok, "view.material {material}: {switched:?}");
        let Some((img, png)) = capture_rgba(&mut host, DARK_BG) else {
            return;
        };
        let stats = measure_foreground(&img, DARK_BG);
        stats_by_name.insert(material, stats);
        captures.push((material, png));
    }

    let clay = &stats_by_name["clay"];
    let aluminum = &stats_by_name["aluminum"];
    let slate = &stats_by_name["slate"];
    let acrylic = &stats_by_name["acrylic"];

    assert!(clay.count > 10_000);
    assert_eq!(clay.count, aluminum.count);
    assert_eq!(clay.count, slate.count);
    assert_eq!(clay.count, acrylic.count);

    assert!(
        clay.mean_luma > 130.0 && (clay.mean_b - clay.mean_r).abs() < 20.0,
        "Clay should read as warm/neutral bright studio clay: {clay:?}"
    );
    assert!(
        slate.mean_luma + 35.0 < clay.mean_luma,
        "Slate must read distinctly darker than Clay: slate={slate:?}, clay={clay:?}"
    );
    assert!(
        (aluminum.max_luma - aluminum.min_luma) > (clay.max_luma - clay.min_luma) + 15.0
            && aluminum.max_luma >= 225.0,
        "Aluminum must show stronger metallic specular contrast than matte Clay: aluminum={aluminum:?}, clay={clay:?}"
    );
    assert!(
        acrylic.mean_b > acrylic.mean_r + 30.0 && acrylic.max_luma >= 190.0,
        "Acrylic must render cool blue studio albedo with sharp specular peak: {acrylic:?}"
    );

    for i in 0..captures.len() {
        for j in (i + 1)..captures.len() {
            assert_ne!(
                captures[i].1, captures[j].1,
                "materials {} and {} produced identical PNG captures",
                captures[i].0, captures[j].0
            );
        }
    }
}

#[test]
fn curved_cylinder_wall_shades_with_smooth_continuous_ramp_in_capture() {
    let mut host = Host::new();
    let made = call(
        &mut host,
        "doc.create_cylinder",
        json!({ "radius": 8.0, "height": 14.0 }),
    );
    assert!(made.ok, "doc.create_cylinder failed: {made:?}");
    // View perpendicular to the Z-axis cylinder (`Right` = +X) so the entire center scanline
    // traverses the curved cylindrical wall without crossing a sharp end-cap crease.
    assert!(call(&mut host, "view.named", json!({ "name": "right" })).ok);
    assert!(call(&mut host, "view.style", json!({ "style": "shaded" })).ok);
    assert!(
        call(
            &mut host,
            "view.material",
            json!({ "material": "aluminum" })
        )
        .ok
    );

    let Some((img, _)) = capture_rgba(&mut host, DARK_BG) else {
        return;
    };

    // Sample the center vertical column across the curved cylinder wall (in Right view, screen Y
    // sweeps radially around the Z-axis cylindrical wall without crossing the end caps).
    let x = CAPTURE_W / 2;
    let mut col_tones = Vec::new();
    for y in 0..CAPTURE_H {
        let p = img.get_pixel(x, y).0;
        let differs = p[..3]
            .iter()
            .zip(DARK_BG.iter())
            .any(|(c, b)| c.abs_diff(*b) > 20);
        if differs {
            col_tones.push((y, luma(p)));
        }
    }
    assert!(
        col_tones.len() > 120,
        "expected wide curved cylinder cross-section, got {} px",
        col_tones.len()
    );
    // Trim 3 anti-aliased boundary pixels at each silhouette edge and verify continuity.
    let interior = &col_tones[3..col_tones.len() - 3];
    let min_t = interior
        .iter()
        .map(|(_, t)| *t)
        .fold(f32::INFINITY, f32::min);
    let max_t = interior
        .iter()
        .map(|(_, t)| *t)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_t - min_t >= 25.0,
        "curved cylinder should exhibit clear studio tonal ramp (got {min_t:.1}..{max_t:.1})"
    );
    let max_jump = interior
        .windows(2)
        .filter(|w| w[1].0 == w[0].0 + 1)
        .map(|w| (w[1].1 - w[0].1).abs())
        .fold(0.0f32, f32::max);
    assert!(
        max_jump <= 6.0,
        "curved wall shading must interpolate smoothly without facet steps (max adjacent step {max_jump:.2})"
    );
}

#[test]
fn shaded_edges_and_ground_contact_shadow_behave_cleanly_in_capture() {
    let mut host = filleted_host();
    assert!(call(&mut host, "view.material", json!({ "material": "clay" })).ok);

    // Capture in `shaded` and `shaded_edges` over Light studio background so ground contact
    // shadow darkening is directly measurable below the resting body without sky tinting.
    assert!(call(&mut host, "view.style", json!({ "style": "shaded" })).ok);
    let Some((shaded_img, _)) = capture_rgba(&mut host, LIGHT_BG) else {
        return;
    };

    assert!(call(&mut host, "view.style", json!({ "style": "shaded_edges" })).ok);
    let Some((edges_img, _)) = capture_rgba(&mut host, LIGHT_BG) else {
        return;
    };

    // 1. Far sky corners must remain completely untinted by ground shadow.
    for (cx, cy) in [
        (2, 2),
        (CAPTURE_W - 3, 2),
        (2, CAPTURE_H - 3),
        (CAPTURE_W - 3, CAPTURE_H - 3),
    ] {
        assert_eq!(
            edges_img.get_pixel(cx, cy).0,
            [LIGHT_BG[0], LIGHT_BG[1], LIGHT_BG[2], 255],
            "corner ({cx},{cy}) must remain exact background without shadow tinting"
        );
    }

    // 2. Measure ground contact shadow directly below the resting body's bottom silhouette:
    // shadow pixels are softer than the body (`LIGHT_BG - luma` between 8 and 70) and sit
    // unchanged between `shaded` and `shaded_edges` (no edge lines on the floor).
    let bg_luma = luma([LIGHT_BG[0], LIGHT_BG[1], LIGHT_BG[2], 255]);
    let mut shadow_count = 0usize;
    let mut max_shadow_drop = 0.0f32;
    let mut min_shadow_drop = f32::INFINITY;
    for y in (CAPTURE_H / 2)..CAPTURE_H {
        for x in 0..CAPTURE_W {
            let s_px = shaded_img.get_pixel(x, y).0;
            let e_px = edges_img.get_pixel(x, y).0;
            if s_px != e_px {
                continue;
            }
            let drop = bg_luma - luma(s_px);
            if (8.0..=70.0).contains(&drop) {
                shadow_count += 1;
                max_shadow_drop = max_shadow_drop.max(drop);
                min_shadow_drop = min_shadow_drop.min(drop);
            }
        }
    }
    assert!(
        shadow_count > 400,
        "expected measurable soft ground contact shadow footprint below body, got {shadow_count} px"
    );
    assert!(
        max_shadow_drop >= 18.0 && min_shadow_drop <= 12.0,
        "ground contact shadow should darken softly near contact and feather smoothly (drop {min_shadow_drop:.1}..{max_shadow_drop:.1})"
    );

    // 3. Crisp edge contrast in `shaded_edges` vs `shaded`: `shaded_edges` adds distinct
    // dark-slate edge pixels along creases and rims without inflating the body into the sky.
    let mut edge_diff_pixels = 0usize;
    for (s_px, e_px) in shaded_img.pixels().zip(edges_img.pixels()) {
        let delta = u16::from(s_px.0[0].abs_diff(e_px.0[0]))
            + u16::from(s_px.0[1].abs_diff(e_px.0[1]))
            + u16::from(s_px.0[2].abs_diff(e_px.0[2]));
        if delta > 45 && luma(e_px.0) + 15.0 < luma(s_px.0) {
            edge_diff_pixels += 1;
        }
    }
    assert!(
        edge_diff_pixels > 400,
        "shaded_edges must draw crisp contrasting crease/rim lines over shaded faces: {edge_diff_pixels} px"
    );

    // 4. Wireframe suppresses faces and ground contact shadow cleanly.
    assert!(call(&mut host, "view.style", json!({ "style": "wireframe" })).ok);
    let Some((wire_img, _)) = capture_rgba(&mut host, LIGHT_BG) else {
        return;
    };
    let wire_shadow_only = wire_img
        .pixels()
        .filter(|px| {
            let drop = bg_luma - luma(px.0);
            (8.0..=70.0).contains(&drop)
        })
        .count();
    let wire_lines = wire_img.pixels().filter(|px| luma(px.0) < 90.0).count();
    assert!(
        wire_lines > 400,
        "wireframe draws dark ink edges on light theme: {wire_lines}"
    );
    assert!(
        wire_shadow_only < shadow_count / 4,
        "wireframe must suppress ground contact shadow (found {wire_shadow_only} vs {shadow_count})"
    );
}

#[test]
fn dark_and_light_viewport_themes_separate_cleanly_in_capture() {
    let mut host = filleted_host();
    assert!(call(&mut host, "view.material", json!({ "material": "clay" })).ok);
    assert!(call(&mut host, "view.style", json!({ "style": "shaded_edges" })).ok);

    let Some((dark_edges_img, _)) = capture_rgba(&mut host, DARK_BG) else {
        return;
    };
    let Some((light_edges_img, _)) = capture_rgba(&mut host, LIGHT_BG) else {
        return;
    };

    let dark_corner = luma(dark_edges_img.get_pixel(2, 2).0);
    let light_corner = luma(light_edges_img.get_pixel(2, 2).0);
    assert!(
        dark_corner < 30.0 && light_corner > 225.0 && (light_corner - dark_corner) > 195.0,
        "Dark and Light viewport backgrounds must separate cleanly: dark={dark_corner:.1}, light={light_corner:.1}"
    );

    // Compare body edge tones between Dark (`body_edge` = near-black) and Light (`body_edge` = slate).
    assert!(call(&mut host, "view.style", json!({ "style": "shaded" })).ok);
    let Some((dark_shaded_img, _)) = capture_rgba(&mut host, DARK_BG) else {
        return;
    };
    let Some((light_shaded_img, _)) = capture_rgba(&mut host, LIGHT_BG) else {
        return;
    };

    let collect_edge_stats = |shaded: &image::RgbaImage, edged: &image::RgbaImage| -> (f32, f32) {
        let mut sum = 0.0f64;
        let mut min_edge = f32::INFINITY;
        let mut count = 0usize;
        for (s_px, e_px) in shaded.pixels().zip(edged.pixels()) {
            let diff = u16::from(s_px.0[0].abs_diff(e_px.0[0]))
                + u16::from(s_px.0[1].abs_diff(e_px.0[1]))
                + u16::from(s_px.0[2].abs_diff(e_px.0[2]));
            if diff > 100 && luma(e_px.0) + 25.0 < luma(s_px.0) {
                let el = luma(e_px.0);
                sum += f64::from(el);
                min_edge = min_edge.min(el);
                count += 1;
            }
        }
        assert!(count > 150, "expected core edge pixels, got {count}");
        ((sum / count as f64) as f32, min_edge)
    };

    let (dark_edge_luma, dark_edge_min) = collect_edge_stats(&dark_shaded_img, &dark_edges_img);
    let (light_edge_luma, light_edge_min) = collect_edge_stats(&light_shaded_img, &light_edges_img);
    assert!(
        dark_edge_min < 45.0 && light_edge_min > 95.0 && light_edge_luma > dark_edge_luma + 35.0,
        "Dark (`body_edge` dark) and Light (`body_edge` slate) edge tokens must separate: dark=({dark_edge_luma:.1}, min={dark_edge_min:.1}), light=({light_edge_luma:.1}, min={light_edge_min:.1})"
    );

    // Wireframe ink separation: light ink on dark theme vs dark ink on light theme.
    assert!(call(&mut host, "view.style", json!({ "style": "wireframe" })).ok);
    let Some((dark_wire_img, _)) = capture_rgba(&mut host, DARK_BG) else {
        return;
    };
    let Some((light_wire_img, _)) = capture_rgba(&mut host, LIGHT_BG) else {
        return;
    };
    let dark_wire_ink: usize = dark_wire_img
        .pixels()
        .filter(|px| luma(px.0) > 180.0)
        .count();
    let light_wire_ink: usize = light_wire_img
        .pixels()
        .filter(|px| luma(px.0) < 65.0)
        .count();
    assert!(
        dark_wire_ink > 400 && light_wire_ink > 400,
        "wireframe ink must invert cleanly between Dark (bright ink={dark_wire_ink}) and Light (dark ink={light_wire_ink})"
    );
}

#[test]
fn triangulated_sphere_shades_smoothly_across_curvature_in_capture() {
    use cadio_app::session::Placement;
    use cadio_model::{
        Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Point3, Sense,
        Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
    };
    use cadio_viewer::{CameraState, NamedView, Viewport};

    let mut b = Builder::new();
    let v_eq = b.id();
    let e_eq = b.id();
    let f0 = b.id();
    let f1 = b.id();
    let radius = 8.0;
    let centre = Point3::new(0.0, 0.0, 0.0);
    let body = Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: f0,
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e_eq,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: f1,
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e_eq,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges: vec![Edge {
            id: e_eq,
            curve: CurveRef(0),
            vertices: [v_eq, v_eq],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v_eq,
            point: Point3::new(radius, 0.0, 0.0),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::sphere(centre, radius)],
        curves: vec![CurveDef::circle(
            centre,
            Vector3::new(0.0, 0.0, 1.0),
            radius,
        )],
        tolerance: Tolerance::default(),
    };

    let entity = cadio_app::session::display::entity(&body, "sphere", true, Placement::default());
    let viewport = Viewport::new(CAPTURE_W as f32, CAPTURE_H as f32);
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 30.0);
    // Front (+Z) faces a single hemisphere cleanly without crossing the z=0 seam.
    camera.set_named_view(NamedView::Front);
    if let Some(bounds) = entity.bounds() {
        camera.fit(bounds, viewport);
    }

    let style = cadio_app::session::CaptureStyle {
        display: cadio_app::session::DisplayStyle::Shaded,
        material: cadio_app::session::MaterialPreset::Aluminum,
        section_plane: [0.0; 4],
        ground_shadow: true,
        dark_theme: Some(true),
        ..Default::default()
    };
    let Some(captured) =
        cadio_app::gpu::capture_styled(&[entity], &camera, CAPTURE_W, CAPTURE_H, DARK_BG, style)
    else {
        return;
    };
    let img = image::load_from_memory(&captured.png)
        .expect("valid PNG")
        .to_rgba8();
    let y = CAPTURE_H / 2;
    let mut row_tones = Vec::new();
    for x in 0..CAPTURE_W {
        let p = img.get_pixel(x, y).0;
        let differs = p[..3]
            .iter()
            .zip(DARK_BG.iter())
            .any(|(c, b)| c.abs_diff(*b) > 20);
        if differs {
            row_tones.push((x, luma(p)));
        }
    }
    assert!(
        row_tones.len() > 200,
        "sphere should cover >200 px across center scanline, got {}",
        row_tones.len()
    );
    let interior = &row_tones[4..row_tones.len() - 4];
    let min_t = interior
        .iter()
        .map(|(_, t)| *t)
        .fold(f32::INFINITY, f32::min);
    let max_t = interior
        .iter()
        .map(|(_, t)| *t)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_jump = interior
        .windows(2)
        .filter(|w| w[1].0 == w[0].0 + 1)
        .map(|w| (w[1].1 - w[0].1).abs())
        .fold(0.0f32, f32::max);
    assert!(
        max_t - min_t >= 45.0 && max_jump <= 5.5,
        "triangulated sphere in Aluminum must shade smoothly without facet steps: range={min_t:.1}..{max_t:.1}, max_jump={max_jump:.2}"
    );
}

#[test]
fn parallel_view_rays_give_a_flat_panel_uniform_reflections() {
    use cadio_app::session::{CaptureStyle, DisplayStyle, MaterialPreset};
    use cadio_viewer::{CameraState, Projection, Vec3};
    let mut host = Host::new();
    assert!(
        call(
            &mut host,
            "doc.create_body",
            json!({"width":20,"height":2,"below":10,"above":10})
        )
        .ok
    );
    let scene = host.session().scene();
    let mut camera = CameraState::new(Vec3::ZERO, 24.);
    // The centre of the metal reflection is near white. Measure its
    // falloff away from the key and the subtler slate response near it.
    let key = Vec3::new(-0.4, 0.9, -0.2);
    for (material, direction) in [
        (MaterialPreset::Slate, key),
        (MaterialPreset::Aluminum, Vec3::new(0., 1., 0.)),
    ] {
        assert!(camera.look_normal_to(Vec3::new(0., 1., 0.), direction));
        for projection in [Projection::Perspective, Projection::Orthographic] {
            camera.set_projection(projection);
            let style = CaptureStyle {
                display: DisplayStyle::Shaded,
                material,
                ground_shadow: false,
                ..Default::default()
            };
            let captured =
                cadio_app::gpu::capture_styled(&scene, &camera, 384, 384, DARK_BG, style).unwrap();
            let img = image::load_from_memory(&captured.png).unwrap().to_rgba8();
            let mut range = (255, 0);
            for x in 100..284 {
                let v = img.get_pixel(x, 192).0[0];
                range = (range.0.min(v), range.1.max(v));
            }
            let contrast = range.1 - range.0;
            assert!(range.0 > 40, "{material:?} {projection:?} {range:?}");
            match projection {
                Projection::Perspective => {
                    assert!(contrast > 3, "{material:?} {projection:?} {range:?}")
                }
                Projection::Orthographic => {
                    assert!(contrast <= 1, "{material:?} {projection:?} {range:?}")
                }
            }
        }
    }
}

#[test]
fn triplanar_pbr_presets_per_entity_materials_and_external_pack_render_distinctly() {
    use cadio_app::session::{CaptureStyle, DisplayStyle, MaterialPreset};
    use cadio_viewer::{CameraState, NamedView, Viewport};

    let mut host = Host::new();
    let b1 = call(
        &mut host,
        "doc.create_body",
        json!({ "name": "left_block", "width": 30.0, "height": 30.0, "above": 15.0, "below": 15.0 }),
    );
    assert!(b1.ok, "create left_block: {b1:?}");
    let id1 = b1.result.as_ref().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let b2 = call(
        &mut host,
        "doc.create_body",
        json!({ "name": "right_block", "width": 30.0, "height": 30.0, "above": 15.0, "below": 15.0 }),
    );
    assert!(b2.ok, "create right_block: {b2:?}");
    let id2 = b2.result.as_ref().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        call(
            &mut host,
            "doc.place",
            json!({ "id": id2, "x": 42.0, "y": 0.0, "z": 0.0 })
        )
        .ok
    );

    let scene = host.session().scene();
    let viewport = Viewport::new(384.0, 288.0);
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 120.0);
    camera.set_named_view(NamedView::Iso);
    if let Some(bounds) = cadio_viewer::scene_bounds(&scene) {
        camera.fit(bounds, viewport);
    }

    // 1. Built-in textured triplanar PBR presets render distinctly from scalar Clay.
    let clay = cadio_app::gpu::capture_styled(
        &scene,
        &camera,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: MaterialPreset::Clay,
            ..Default::default()
        },
    )
    .expect("clay capture");
    let knurled = cadio_app::gpu::capture_styled(
        &scene,
        &camera,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: MaterialPreset::KnurledSteel,
            ..Default::default()
        },
    )
    .expect("knurled steel capture");
    let carbon = cadio_app::gpu::capture_styled(
        &scene,
        &camera,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: MaterialPreset::CarbonFiber,
            ..Default::default()
        },
    )
    .expect("carbon fiber capture");

    let diff_ratio = |a: &[u8], b: &[u8]| -> f64 {
        let ia = image::load_from_memory(a).unwrap().to_rgba8();
        let ib = image::load_from_memory(b).unwrap().to_rgba8();
        let changed = ia
            .pixels()
            .zip(ib.pixels())
            .filter(|(pa, pb)| {
                pa.0[0].abs_diff(pb.0[0]) > 4
                    || pa.0[1].abs_diff(pb.0[1]) > 4
                    || pa.0[2].abs_diff(pb.0[2]) > 4
            })
            .count();
        changed as f64 / (ia.width() * ia.height()) as f64
    };
    assert!(
        diff_ratio(&clay.png, &knurled.png) > 0.05,
        "knurled_steel must differ visibly from clay"
    );
    assert!(
        diff_ratio(&knurled.png, &carbon.png) > 0.05,
        "carbon_fiber must differ visibly from knurled_steel"
    );

    // 2. Per-entity material assignment + external Comfy Tatami / CC0 pack loading via view.material.
    let pack_dir = std::env::temp_dir().join(format!("cadio-gpu-pbr-ext-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&pack_dir);
    std::fs::create_dir_all(&pack_dir).unwrap();
    image::RgbaImage::from_pixel(64, 64, image::Rgba([215, 110, 60, 255]))
        .save(pack_dir.join("albedo.png"))
        .unwrap();
    image::RgbaImage::from_pixel(64, 64, image::Rgba([128, 128, 255, 255]))
        .save(pack_dir.join("normal.png"))
        .unwrap();
    image::GrayImage::from_pixel(64, 64, image::Luma([80]))
        .save(pack_dir.join("roughness.png"))
        .unwrap();
    image::GrayImage::from_pixel(64, 64, image::Luma([240]))
        .save(pack_dir.join("ao.png"))
        .unwrap();
    std::fs::write(
        pack_dir.join("material.json"),
        r#"{"name":"copper_ext","metallic":0.95,"tile_mm":30.0,"normal_convention":"dx"}"#,
    )
    .unwrap();

    let set_left = call(
        &mut host,
        "view.material",
        json!({ "material": "carbon_fiber", "entity": id1 }),
    );
    assert!(set_left.ok, "set per-entity carbon_fiber: {set_left:?}");

    // Policy check: pack_dir must be refused when allow_paths does not permit it.
    let denied = call(
        &mut host,
        "view.material",
        json!({
            "material": "copper_ext",
            "entity": id2,
            "pack_dir": pack_dir.display().to_string()
        }),
    );
    assert!(!denied.ok, "pack_dir without allow_paths must be refused");

    // Reserved built-in preset names cannot be overwritten by an external pack_dir.
    let reserved = host.call(Request {
        id: "view.material".to_owned(),
        params: json!({
            "material": "clay",
            "entity": id2,
            "pack_dir": pack_dir.display().to_string()
        }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![pack_dir.clone()],
    });
    assert!(
        !reserved.ok,
        "registering pack_dir under reserved preset name `clay` must be refused"
    );

    // With allow_paths permitting pack_dir, loading and assigning succeeds.
    let set_right = host.call(Request {
        id: "view.material".to_owned(),
        params: json!({
            "material": "copper_ext",
            "entity": id2,
            "pack_dir": pack_dir.display().to_string()
        }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![pack_dir.clone()],
    });
    assert!(set_right.ok, "load + assign external pack: {set_right:?}");

    let view = host.session().view();
    let mixed = cadio_app::gpu::capture_styled(
        &scene,
        &camera,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: view.material(),
            material_override: view.material_override().map(str::to_owned),
            entity_materials: host.session().entity_materials().clone(),
            pbr_packs: view.pbr_packs().clone(),
            ..Default::default()
        },
    )
    .expect("mixed per-entity capture");
    assert!(
        diff_ratio(&carbon.png, &mixed.png) > 0.04,
        "per-entity external copper pack on right_block must visibly differ from uniform carbon_fiber"
    );

    // Hiding the first entity must not shift the second entity's material slot.
    let mut hidden_scene = scene.clone();
    hidden_scene[0].visible = false;
    let only_right_clay = cadio_app::gpu::capture_styled(
        &hidden_scene,
        &camera,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: MaterialPreset::Clay,
            ..Default::default()
        },
    )
    .expect("hidden_scene clay capture");
    let only_right_copper = cadio_app::gpu::capture_styled(
        &hidden_scene,
        &camera,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: view.material(),
            material_override: view.material_override().map(str::to_owned),
            entity_materials: host.session().entity_materials().clone(),
            pbr_packs: view.pbr_packs().clone(),
            ..Default::default()
        },
    )
    .expect("hidden_scene copper capture");
    assert!(
        diff_ratio(&only_right_clay.png, &only_right_copper.png) > 0.02,
        "hiding left_block must preserve right_block's copper_ext material override"
    );

    // Enforcing GPU dynamic pack capacity (10): filling 9 more distinct names succeeds,
    // and the 11th distinct name is refused before mutating session state.
    for idx in 1..cadio_app::gpu::pbr::PBR_MAX_DYNAMIC_PACKS {
        let extra = host.call(Request {
            id: "view.material".to_owned(),
            params: json!({
                "material": format!("copper_extra_{idx}"),
                "entity": id2,
                "pack_dir": pack_dir.display().to_string()
            }),
            token: String::new(),
            if_revision: None,
            allow_paths: vec![pack_dir.clone()],
        });
        assert!(extra.ok, "slot {idx} should fit within capacity: {extra:?}");
    }
    let overflow = host.call(Request {
        id: "view.material".to_owned(),
        params: json!({
            "material": "copper_overflow",
            "entity": id2,
            "pack_dir": pack_dir.display().to_string()
        }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![pack_dir.clone()],
    });
    assert!(
        !overflow.ok,
        "11th distinct external pack must be refused at capacity"
    );

    // Clearing a per-entity override via `material: "default"` restores global inheritance.
    let reset_left = call(
        &mut host,
        "view.material",
        json!({ "material": "default", "entity": id1 }),
    );
    assert!(reset_left.ok, "reset per-entity material: {reset_left:?}");
    assert_eq!(reset_left.result.as_ref().unwrap()["changed"], json!(true));
    assert!(!host.session().entity_materials().contains_key(&id1));

    // Persisting and reopening a document preserves per-entity materials in `# cadio-document 2`.
    let assign_again = call(
        &mut host,
        "view.material",
        json!({ "material": "brushed_aluminum", "entity": id1 }),
    );
    assert!(assign_again.ok);
    let doc_path = pack_dir.join("pbr_roundtrip.cadio");
    let saved = host.call(Request {
        id: "doc.save".to_owned(),
        params: json!({ "path": doc_path.display().to_string() }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![pack_dir.clone()],
    });
    assert!(saved.ok, "save document with materials: {saved:?}");
    assert!(!host.session().is_dirty(), "doc.save clears dirty flag");

    // Per-entity material edits mark the document dirty, bump revision, and participate in undo/redo.
    let rev_before = host.session().revision();
    let edit_mat = call(
        &mut host,
        "view.material",
        json!({ "material": "anodized_black", "entity": id1 }),
    );
    assert!(edit_mat.ok);
    assert!(
        host.session().is_dirty(),
        "per-entity material change must mark document dirty"
    );
    assert!(
        host.session().revision() > rev_before,
        "per-entity material change must advance revision"
    );
    assert_eq!(
        host.session()
            .entity_materials()
            .get(&id1)
            .map(String::as_str),
        Some("anodized_black")
    );
    assert!(call(&mut host, "doc.undo", json!({})).ok);
    assert_eq!(
        host.session()
            .entity_materials()
            .get(&id1)
            .map(String::as_str),
        Some("brushed_aluminum"),
        "undo must restore previous per-entity material"
    );
    assert!(call(&mut host, "doc.redo", json!({})).ok);
    assert_eq!(
        host.session()
            .entity_materials()
            .get(&id1)
            .map(String::as_str),
        Some("anodized_black"),
        "redo must reapply per-entity material"
    );

    let mut reopened = Host::new();
    let opened = reopened.call(Request {
        id: "doc.open".to_owned(),
        params: json!({ "path": doc_path.display().to_string() }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![pack_dir.clone()],
    });
    assert!(opened.ok, "reopen document with materials: {opened:?}");
    assert_eq!(
        reopened
            .session()
            .entity_materials()
            .get(&id1)
            .map(String::as_str),
        Some("brushed_aluminum")
    );

    // Adopting a `.cadio` patch that updates `! material` carries the new material into live state.
    let original_text = std::fs::read_to_string(&doc_path).expect("read saved cadio doc");
    let patched_text = original_text.replace(
        &format!("! material {id1} brushed_aluminum"),
        &format!("! material {id1} knurled_steel"),
    );
    assert_ne!(original_text, patched_text);
    let patched_path = pack_dir.join("pbr_patched.cadio");
    std::fs::write(&patched_path, &patched_text).expect("write patched cadio doc");
    let reviewed = reopened.call(Request {
        id: "doc.patch".to_owned(),
        params: json!({ "path": patched_path.display().to_string() }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![pack_dir.clone()],
    });
    assert!(reviewed.ok, "doc.patch updating material: {reviewed:?}");
    let review_res = reviewed.result.as_ref().unwrap();
    let patched = reopened.call(Request {
        id: "doc.apply_patch".to_owned(),
        params: json!({
            "path": patched_path.display().to_string(),
            "base_digest": review_res["base_digest"],
            "expected_digest": review_res["digest"],
        }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![pack_dir.clone()],
    });
    assert!(patched.ok, "doc.apply_patch updating material: {patched:?}");
    assert_eq!(
        reopened
            .session()
            .entity_materials()
            .get(&id1)
            .map(String::as_str),
        Some("knurled_steel"),
        "doc.apply_patch must adopt replayed entity_materials"
    );
    assert!(call(&mut reopened, "doc.undo", json!({})).ok);
    assert_eq!(
        reopened
            .session()
            .entity_materials()
            .get(&id1)
            .map(String::as_str),
        Some("brushed_aluminum"),
        "undoing doc.apply_patch must restore prior entity_materials"
    );
    let _ = std::fs::remove_dir_all(&pack_dir);
}

#[test]
fn per_entity_materials_preserve_authored_rust_source_and_survive_rust_edits() {
    let mut host = Host::new();
    let created = call(
        &mut host,
        "doc.create_body",
        json!({ "name": "plate", "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    );
    assert!(created.ok, "doc.create_body: {created:?}");
    let id = created.result.as_ref().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let lifted = call(&mut host, "observe.rust_dsl", json!({}));
    assert!(lifted.ok, "observe.rust_dsl: {lifted:?}");
    let base_source = lifted.result.as_ref().unwrap()["source"]
        .as_str()
        .unwrap()
        .to_owned();
    let authored_v1 = format!("// authored-comment-v1\n{base_source}");
    let applied_v1 = call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": authored_v1 }),
    );
    assert!(applied_v1.ok, "doc.apply_rust_dsl v1: {applied_v1:?}");
    assert_eq!(
        host.session().authored_rust_source(),
        Some(authored_v1.as_str())
    );

    // Assigning and resetting a per-body material must preserve authored Rust source & AST bindings.
    let assigned = call(
        &mut host,
        "view.material",
        json!({ "material": "carbon_fiber", "entity": id }),
    );
    assert!(assigned.ok, "assign material: {assigned:?}");
    assert_eq!(
        host.session().authored_rust_source(),
        Some(authored_v1.as_str()),
        "assigning per-entity material must not discard authored Rust source"
    );
    assert!(
        host.session().ast_bindings().is_some(),
        "assigning per-entity material must not discard AST bindings"
    );

    let reset = call(
        &mut host,
        "view.material",
        json!({ "material": "default", "entity": id }),
    );
    assert!(reset.ok, "reset material: {reset:?}");
    assert_eq!(
        host.session().authored_rust_source(),
        Some(authored_v1.as_str()),
        "resetting per-entity material must not discard authored Rust source"
    );

    // Re-assign material, then edit Rust source: material assignment must survive doc.apply_rust_dsl.
    let reassigned = call(
        &mut host,
        "view.material",
        json!({ "material": "brushed_aluminum", "entity": id }),
    );
    assert!(reassigned.ok);
    let authored_v2 = format!("// authored-comment-v2\n{base_source}");
    let applied_v2 = call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": authored_v2 }),
    );
    assert!(applied_v2.ok, "doc.apply_rust_dsl v2: {applied_v2:?}");
    assert_eq!(
        host.session().authored_rust_source(),
        Some(authored_v2.as_str())
    );
    assert_eq!(
        host.session()
            .entity_materials()
            .get(&id)
            .map(String::as_str),
        Some("brushed_aluminum"),
        "doc.apply_rust_dsl must retain enclosing document entity_materials"
    );
}

#[test]
fn pbr_metals_have_high_dynamic_contrast_and_crevice_ao() {
    use cadio_app::session::{CaptureStyle, DisplayStyle, MaterialPreset};
    use cadio_viewer::{CameraState, NamedView, Viewport};

    // 1) Smooth metallic cylinder in BrushedAluminum must exhibit strong studio highlight-to-shadow
    //    dynamic contrast (unclamped microfacet specular + ACES Filmic + HDR studio IBL).
    let mut host = Host::new();
    let cyl = call(
        &mut host,
        "doc.create_cylinder",
        json!({ "name": "shaft", "radius": 18.0, "height": 50.0 }),
    );
    assert!(cyl.ok, "doc.create_cylinder: {cyl:?}");
    let scene = host.session().scene();
    let viewport = Viewport::new(384.0, 288.0);
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 100.0);
    camera.set_named_view(NamedView::Iso);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }
    let Some(metal_cap) = cadio_app::gpu::capture_styled(
        &scene,
        &camera,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: MaterialPreset::BrushedAluminum,
            ground_shadow: false,
            ..Default::default()
        },
    ) else {
        return;
    };
    let metal_img = image::load_from_memory(&metal_cap.png)
        .expect("valid PNG")
        .to_rgba8();
    let mut fg_lumas: Vec<f32> = metal_img
        .pixels()
        .filter(|px| {
            let d = (i16::from(px.0[0]) - i16::from(DARK_BG[0])).abs()
                + (i16::from(px.0[1]) - i16::from(DARK_BG[1])).abs()
                + (i16::from(px.0[2]) - i16::from(DARK_BG[2])).abs();
            d > 12
        })
        .map(|px| luma(px.0))
        .collect();
    assert!(
        fg_lumas.len() > 2_000,
        "expected >2000 cylinder foreground pixels, got {}",
        fg_lumas.len()
    );
    fg_lumas.sort_by(|a, b| a.total_cmp(b));
    let p05 = fg_lumas[fg_lumas.len() * 5 / 100];
    let p98 = fg_lumas[fg_lumas.len() * 98 / 100];
    assert!(
        p98 - p05 >= 100.0 && p98 / p05.max(1.0) >= 2.0,
        "BrushedAluminum cylinder must show crisp metallic studio contrast: p05={p05:.1}, p98={p98:.1}"
    );

    // 2) Concave 90-degree interior junction with SSAO (`ground_shadow: true`) must be measurably
    //    darker in the assembly than with SSAO disabled (`ground_shadow: false`).
    let mut l_host = Host::new();
    assert!(
        call(
            &mut l_host,
            "doc.create_body",
            json!({ "name": "floor", "width": 50.0, "height": 50.0, "above": 4.0, "below": 4.0 })
        )
        .ok
    );
    let wall = call(
        &mut l_host,
        "doc.create_body",
        json!({ "name": "wall", "width": 10.0, "height": 50.0, "above": 22.0, "below": 4.0 }),
    );
    assert!(wall.ok);
    let wall_id = wall.result.as_ref().unwrap()["id"].as_str().unwrap();
    assert!(
        call(
            &mut l_host,
            "doc.place",
            json!({ "id": wall_id, "x": -18.0, "y": 0.0, "z": 18.0 })
        )
        .ok
    );
    let l_scene = l_host.session().scene();
    let mut l_cam = CameraState::new(cadio_viewer::Vec3::ZERO, 100.0);
    l_cam.set_named_view(NamedView::Iso);
    if let Some(bounds) = l_host.session().scene_bounds() {
        l_cam.fit(bounds, viewport);
    }
    let no_ao = cadio_app::gpu::capture_styled(
        &l_scene,
        &l_cam,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: MaterialPreset::Clay,
            ground_shadow: false,
            ..Default::default()
        },
    )
    .expect("no-AO capture");
    let with_ao = cadio_app::gpu::capture_styled(
        &l_scene,
        &l_cam,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: MaterialPreset::Clay,
            ground_shadow: true,
            ..Default::default()
        },
    )
    .expect("AO capture");
    let img_no_ao = image::load_from_memory(&no_ao.png).unwrap().to_rgba8();
    let img_with_ao = image::load_from_memory(&with_ao.png).unwrap().to_rgba8();
    let darkened_pixels = img_no_ao
        .pixels()
        .zip(img_with_ao.pixels())
        .filter(|(a, b)| luma(a.0) > 40.0 && luma(a.0) - luma(b.0) >= 6.0)
        .count();
    assert!(
        darkened_pixels >= 150,
        "16-tap contact SSAO must visibly darken the concave wall-floor crevice (got {darkened_pixels} px)"
    );
}

#[test]
fn directional_pcf_shadow_map_casts_visible_part_on_part_shadow() {
    use cadio_app::session::{CaptureStyle, DisplayStyle, MaterialPreset};
    use cadio_viewer::{CameraState, NamedView, Viewport};

    // Place a wide receiver base plate and an elevated canopy block offset along the studio
    // key light direction `[0.56, 0.76, 0.33]` so the canopy casts a clear shadow onto the base.
    let mut host = Host::new();
    let base = call(
        &mut host,
        "doc.create_body",
        json!({ "name": "receiver", "width": 80.0, "height": 8.0, "above": 40.0, "below": 40.0 }),
    );
    assert!(base.ok, "create receiver: {base:?}");
    let base_id = base.result.as_ref().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        call(
            &mut host,
            "doc.place",
            json!({ "id": base_id, "x": 0.0, "y": 0.0, "z": 0.0 })
        )
        .ok
    );

    let canopy = call(
        &mut host,
        "doc.create_body",
        json!({ "name": "canopy", "width": 26.0, "height": 6.0, "above": 13.0, "below": 13.0 }),
    );
    assert!(canopy.ok, "create canopy: {canopy:?}");
    let canopy_id = canopy.result.as_ref().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        call(
            &mut host,
            "doc.place",
            json!({ "id": canopy_id, "x": 14.0, "y": 24.0, "z": 8.0 })
        )
        .ok
    );

    let scene = host.session().scene();
    let viewport = Viewport::new(384.0, 288.0);
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 120.0);
    camera.set_named_view(NamedView::Iso);
    if let Some(bounds) = host.session().scene_bounds() {
        camera.fit(bounds, viewport);
    }

    let Some(unshadowed) = cadio_app::gpu::capture_styled(
        &scene,
        &camera,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: MaterialPreset::BrushedAluminum,
            ground_shadow: false,
            ..Default::default()
        },
    ) else {
        return;
    };
    let shadowed = cadio_app::gpu::capture_styled(
        &scene,
        &camera,
        384,
        288,
        DARK_BG,
        CaptureStyle {
            display: DisplayStyle::Shaded,
            material: MaterialPreset::BrushedAluminum,
            ground_shadow: true,
            ..Default::default()
        },
    )
    .expect("shadowed capture");

    let img_lit = image::load_from_memory(&unshadowed.png)
        .expect("valid PNG")
        .to_rgba8();
    let img_shd = image::load_from_memory(&shadowed.png)
        .expect("valid PNG")
        .to_rgba8();
    let cast_shadow_pixels = img_lit
        .pixels()
        .zip(img_shd.pixels())
        .filter(|(a, b)| luma(a.0) > 60.0 && luma(a.0) - luma(b.0) >= 18.0)
        .count();
    assert!(
        cast_shadow_pixels >= 400,
        "2048x2048 PCF shadow map must cast a clear part-on-part shadow on the receiver plate (got {cast_shadow_pixels} px)"
    );
}

#[test]
fn expanded_industrial_pbr_presets_and_studio_ground_catcher_render_cleanly() {
    use cadio_app::session::{CaptureStyle, DisplayStyle};
    use cadio_viewer::{CameraState, NamedView, Viewport};

    let mut host = Host::new();
    let req = json!({ "name": "roller", "radius": 18.0, "height": 42.0 });
    assert!(call(&mut host, "doc.create_cylinder", req).ok);
    let scene = host.session().scene();
    let mut camera = CameraState::new(cadio_viewer::Vec3::ZERO, 100.0);
    camera.set_named_view(NamedView::Iso);
    if let Some(b) = host.session().scene_bounds() {
        camera.fit(b, Viewport::new(320.0, 240.0));
    }
    let names = [
        "anodized_red",
        "anodized_cobalt",
        "polished_brass",
        "copper",
        "chrome_steel",
        "cast_iron",
        "clear_acrylic",
    ];
    let mut stats = std::collections::BTreeMap::new();
    let mut pngs = Vec::new();
    for name in names {
        assert!(cadio_app::gpu::MaterialPreset::parse(name).is_some());
        let style = CaptureStyle {
            display: DisplayStyle::Shaded,
            material_override: Some(name.to_owned()),
            ground_shadow: false,
            ..Default::default()
        };
        let Some(cap) = cadio_app::gpu::capture_styled(&scene, &camera, 320, 240, DARK_BG, style)
        else {
            return;
        };
        let img = image::load_from_memory(&cap.png).unwrap().to_rgba8();
        let (mut sr, mut sb, mut sl, mut lo, mut hi, mut n) =
            (0.0, 0.0, 0.0, 255.0f32, 0.0f32, 0usize);
        for px in img.pixels() {
            if (0..3).any(|c| px.0[c].abs_diff(DARK_BG[c]) > 16) {
                let l = luma(px.0);
                sr += f64::from(px.0[0]);
                sb += f64::from(px.0[2]);
                sl += f64::from(l);
                lo = lo.min(l);
                hi = hi.max(l);
                n += 1;
            }
        }
        assert!(n > 1_500, "{name} foreground too small: {n}");
        stats.insert(name, (sr / n as f64, sb / n as f64, sl / n as f64, lo, hi));
        pngs.push((name, cap.png));
    }
    for i in 0..pngs.len() {
        for j in (i + 1)..pngs.len() {
            assert_ne!(pngs[i].1, pngs[j].1, "{} == {}", pngs[i].0, pngs[j].0);
        }
    }
    assert!(stats["anodized_red"].0 > stats["anodized_red"].1 + 30.0);
    assert!(stats["anodized_cobalt"].1 > stats["anodized_cobalt"].0 + 30.0);
    assert!(stats["polished_brass"].0 > stats["polished_brass"].1 + 25.0);
    assert!(stats["copper"].0 > stats["copper"].1 + 30.0);
    assert!(
        stats["chrome_steel"].4 >= 210.0
            && stats["chrome_steel"].4 - stats["chrome_steel"].3 >= 110.0
    );
    assert!(stats["cast_iron"].2 + 15.0 < stats["chrome_steel"].2);

    // Studio cyclorama gradient backdrop + automatic PCF ground shadow catcher in studio PBR mode.
    let studio_style = CaptureStyle {
        display: DisplayStyle::Shaded,
        material_override: Some("chrome_steel".to_owned()),
        ground_shadow: true,
        ..Default::default()
    };
    let studio = cadio_app::gpu::capture_styled(&scene, &camera, 320, 240, DARK_BG, studio_style)
        .expect("studio capture");
    let img = image::load_from_memory(&studio.png).unwrap().to_rgba8();
    let (corner_l, mid_bg_l) = (luma(img.get_pixel(4, 4).0), luma(img.get_pixel(28, 108).0));
    assert!(
        mid_bg_l > corner_l + 8.0,
        "backdrop: {corner_l:.1} -> {mid_bg_l:.1}"
    );
    let floor_ref = luma(img.get_pixel(12, 184).0);
    let dark_floor = (145..228)
        .flat_map(|y| (64..256).map(move |x| (x, y)))
        .filter(|&(x, y)| floor_ref - luma(img.get_pixel(x, y).0) >= 6.0)
        .count();
    assert!(
        dark_floor >= 200,
        "ground shadow catcher darkened {dark_floor} px"
    );
}
