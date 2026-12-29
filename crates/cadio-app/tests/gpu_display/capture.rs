//! A picture of the viewport: the renderer's own frame, at the size asked for, and nothing on the desk.

use std::io::Cursor;
use std::path::PathBuf;

use serde_json::{Value, json};

use cadio_app::agent::{Host, Request, Response};
use cadio_app::mcp::{self, Backend};

fn call(host: &mut Host, id: &str, params: Value) -> Response {
    host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    })
}

fn plate() -> Host {
    let mut host = Host::new();
    let made = call(
        &mut host,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    assert!(made.ok, "{made:?}");
    host
}

/// The base64 alphabet is fixed, so a decoder in a test is a dozen lines rather than a dependency.
fn unbase64(text: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let index = |byte: u8| {
        alphabet
            .iter()
            .position(|candidate| *candidate == byte)
            .expect("a base64 character") as u32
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

#[test]
fn a_capture_is_the_size_asked_for_and_is_the_model_not_the_desk() {
    let mut host = plate();
    let before = call(&mut host, "observe.document", json!({}));
    let captured = call(
        &mut host,
        "view.capture",
        json!({ "width": 400, "height": 300 }),
    );
    assert!(captured.ok, "{captured:?}");
    let result = captured.result.expect("a picture");
    assert_eq!(result["mime"], json!("image/png"));
    assert_eq!(result["width"], json!(400));
    assert_eq!(result["height"], json!(300));

    let png = unbase64(result["data"].as_str().expect("base64"));
    let image = image::load_from_memory(&png).expect("a PNG decodes");
    assert_eq!((image.width(), image.height()), (400, 300));

    // The body is painted, and painted *large*: a picture of the background with a few grid lines on
    // it differs from the corner too, so the claim is a share of the frame, not one pixel.
    let pixels = image.to_rgba8();
    let corner = pixels.get_pixel(2, 2).0;
    let painted = pixels
        .pixels()
        .filter(|pixel| {
            pixel.0[..3]
                .iter()
                .zip(corner[..3].iter())
                .any(|(channel, background)| channel.abs_diff(*background) > 8)
        })
        .count();
    let share = painted as f32 / (pixels.width() * pixels.height()) as f32;
    assert!(
        share > 0.1,
        "the body fills {:.1}% of the frame",
        share * 100.0
    );

    // Asking for a picture is not a change.
    let after = call(&mut host, "observe.document", json!({}));
    let revision = |response: Response| response.result.expect("a document")["revision"].clone();
    assert_eq!(revision(before), revision(after));
}

#[test]
fn the_same_camera_gives_the_same_bytes() {
    let mut host = plate();
    let first = call(
        &mut host,
        "view.capture",
        json!({ "width": 320, "height": 240 }),
    );
    let second = call(
        &mut host,
        "view.capture",
        json!({ "width": 320, "height": 240 }),
    );
    assert!(first.ok && second.ok);
    assert_eq!(
        first.result.expect("a picture")["data"],
        second.result.expect("a picture")["data"],
        "the renderer is a function of the model and the camera"
    );
}

#[test]
fn a_capture_reaches_a_client_as_an_image_block() {
    let mut backend = Backend::Owned(Box::new(plate()));
    let mut input = String::new();
    for message in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": { "name": "view.capture", "arguments": { "width": 200, "height": 150 } } }),
    ] {
        input.push_str(&serde_json::to_string(&message).expect("a message"));
        input.push('\n');
    }
    let mut output = Vec::new();
    mcp::serve(
        Cursor::new(input.into_bytes()),
        &mut output,
        &mut backend,
        &[PathBuf::from("/tmp")],
    )
    .expect("the loop runs");
    let answers: Vec<Value> = String::from_utf8(output)
        .expect("UTF-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("an answer"))
        .collect();
    let result = &answers[1]["result"];
    assert_eq!(result["isError"], json!(false), "{result}");
    let content = result["content"].as_array().expect("content");
    let image = content
        .iter()
        .find(|block| block["type"] == json!("image"))
        .expect("an image block");
    assert_eq!(image["mimeType"], json!("image/png"));
    let png = unbase64(image["data"].as_str().expect("base64"));
    let decoded = image::load_from_memory(&png).expect("a PNG decodes");
    assert_eq!((decoded.width(), decoded.height()), (200, 150));
}

/// A scale multiplies both sides: the same framing, more pixels.
#[test]
fn a_scale_multiplies_the_picture() {
    let mut host = plate();
    host.session_mut().view_mut().set_viewport(200.0, 150.0);
    let captured = call(
        &mut host,
        "view.capture",
        json!({ "width": 200, "height": 150, "scale": 2.0 }),
    );
    assert!(captured.ok, "{captured:?}");
    let result = captured.result.expect("a picture");
    assert_eq!(result["width"], json!(400), "{result}");
    assert_eq!(result["height"], json!(300));
    let png = unbase64(result["data"].as_str().expect("base64"));
    let decoded = image::load_from_memory(&png).expect("a PNG");
    assert_eq!((decoded.width(), decoded.height()), (400, 300));
}

/// The ground is the caller's colour, so a client gets an opaque picture of its own choosing.
#[test]
fn a_background_is_the_ground_under_the_model() {
    let mut host = plate();
    host.session_mut().view_mut().set_viewport(320.0, 240.0);
    let captured = call(
        &mut host,
        "view.capture",
        json!({ "width": 320, "height": 240, "background": [200, 30, 30] }),
    );
    assert!(captured.ok, "{captured:?}");
    let png = unbase64(
        captured.result.expect("a picture")["data"]
            .as_str()
            .expect("base64"),
    );
    let image = image::load_from_memory(&png).expect("a PNG").to_rgba8();
    let corner = image.get_pixel(2, 2).0;
    assert_eq!(corner[3], 255, "the ground is opaque");
    assert!(
        corner[0] > 150 && corner[1] < 80,
        "the corner is the ground the caller asked for: {corner:?}"
    );
}

/// The picture is where the CPU frame says it is: the same camera, projected by the viewer, is what
/// both paths draw — so the body's painted bounds and the frame's face bounds are the same rectangle.
#[test]
fn the_body_is_where_the_cpu_frame_says_it_is() {
    let mut host = plate();
    let viewport = cadio_viewer::Viewport::new(400.0, 300.0);
    // Frame the body the way the window does, then back off so the body is strictly inside the
    // picture: at a framing that fills the pane, both rectangles touch the border and the check says
    // nothing.
    let bounds = host.session().scene_bounds().expect("the body has bounds");
    {
        let view = host.session_mut().view_mut();
        view.set_viewport(viewport.width, viewport.height);
        let camera = view.camera_mut();
        camera.fit(bounds, viewport);
        camera.dolly(0.55);
    }
    let scene = host.session().scene();
    let camera = *host.session().view().camera();

    let captured = call(
        &mut host,
        "view.capture",
        json!({ "width": 400, "height": 300 }),
    );
    assert!(captured.ok, "{captured:?}");
    let png = unbase64(
        captured.result.expect("a picture")["data"]
            .as_str()
            .expect("base64"),
    );
    let image = image::load_from_memory(&png).expect("a PNG").to_rgba8();

    // The CPU frame's own rectangle: every face outline, in the viewport's pixels.
    let frame = cadio_viewer::Frame::build(&scene, &camera, viewport).expect("a frame");
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for item in &frame.items {
        for face in &item.faces {
            for point in &face.points {
                min_x = min_x.min(point.x);
                min_y = min_y.min(point.y);
                max_x = max_x.max(point.x);
                max_y = max_y.max(point.y);
            }
        }
    }
    assert!(max_x > min_x, "the frame has faces to compare with");

    // The GPU picture's own rectangle: every pixel that is not the ground, with the ground read from
    // the corner rather than assumed.
    let ground = image.get_pixel(1, 1).0;
    let (mut gx0, mut gy0, mut gx1, mut gy1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for (x, y, pixel) in image.enumerate_pixels() {
        let differs = pixel.0[..3]
            .iter()
            .zip(ground[..3].iter())
            .any(|(channel, background)| channel.abs_diff(*background) > 8);
        if differs {
            gx0 = gx0.min(x);
            gy0 = gy0.min(y);
            gx1 = gx1.max(x);
            gy1 = gy1.max(y);
        }
    }
    assert!(gx1 > gx0 && gy1 > gy0, "the body was painted");

    // A picture cannot show what falls outside it, so the comparison is with the visible part of the
    // frame's rectangle, not with the whole of it.
    let (min_x, min_y) = (min_x.max(0.0), min_y.max(0.0));
    let (max_x, max_y) = (max_x.min(399.0), max_y.min(299.0));

    let tolerance = 0.02 * 400.0;
    for (name, gpu, cpu) in [
        ("left", gx0 as f32, min_x),
        ("top", gy0 as f32, min_y),
        ("right", gx1 as f32, max_x),
        ("bottom", gy1 as f32, max_y),
    ] {
        assert!(
            (gpu - cpu).abs() <= tolerance,
            "the {name} edge is at {gpu} in the picture and {cpu} in the frame"
        );
    }
}

fn capture_rgba(host: &mut Host, params: Value) -> (Vec<u8>, image::RgbaImage) {
    let resp = call(host, "view.capture", params);
    assert!(resp.ok, "{resp:?}");
    let png = unbase64(
        resp.result.expect("capture result")["data"]
            .as_str()
            .expect("base64"),
    );
    let img = image::load_from_memory(&png)
        .expect("decode PNG")
        .to_rgba8();
    (png, img)
}

fn rgba_diff_pixels(a: &image::RgbaImage, b: &image::RgbaImage, threshold: u32) -> usize {
    a.pixels()
        .zip(b.pixels())
        .filter(|(p0, p1)| {
            let dr = p0.0[0].abs_diff(p1.0[0]) as u32;
            let dg = p0.0[1].abs_diff(p1.0[1]) as u32;
            let db = p0.0[2].abs_diff(p1.0[2]) as u32;
            dr + dg + db > threshold
        })
        .count()
}

/// P1 #2: `view.capture` must render active `view.zebra` reflection stripes and return
/// byte-identical plain frames when Zebra is toggled back off.
#[test]
fn view_capture_renders_active_zebra_stripes_and_restores_plain_when_disabled() {
    if cadio_app::gpu::Renderer::new(64, 64).is_none() {
        eprintln!("skipping zebra capture test: no wgpu adapter available");
        return;
    }
    let mut host = Host::new();
    let cyl = call(
        &mut host,
        "doc.create_cylinder",
        json!({ "radius": 10.0, "height": 24.0 }),
    );
    assert!(cyl.ok, "{cyl:?}");

    let params = json!({ "width": 320, "height": 240, "view": "front", "backend": "gpu" });
    let (plain_png, plain_img) = capture_rgba(&mut host, params.clone());

    let z_on = call(
        &mut host,
        "view.zebra",
        json!({ "enabled": true, "stripe_count": 16, "orientation_deg": 0.0, "axis": "view" }),
    );
    assert!(z_on.ok, "{z_on:?}");
    let (zebra_png, zebra_img) = capture_rgba(&mut host, params.clone());
    assert_ne!(
        plain_png, zebra_png,
        "view.capture with view.zebra enabled must not be byte-identical to plain shaded capture"
    );
    let diff = rgba_diff_pixels(&plain_img, &zebra_img, 24);
    assert!(
        diff > 500,
        "zebra capture must visibly alter the curved cylinder pixels (diff={diff})"
    );

    let z_off = call(&mut host, "view.zebra", json!({ "enabled": false }));
    assert!(z_off.ok, "{z_off:?}");
    let (restored_png, _) = capture_rgba(&mut host, params);
    assert_eq!(
        plain_png, restored_png,
        "disabling view.zebra must restore byte-identical plain shaded capture"
    );
}

/// P1 #2: `view.capture` must render active `view.curvature_comb` quills & envelopes and return
/// byte-identical plain frames when Curvature Comb is disabled.
#[test]
fn view_capture_renders_active_curvature_comb_quills_and_restores_plain_when_disabled() {
    if cadio_app::gpu::Renderer::new(64, 64).is_none() {
        eprintln!("skipping curvature comb capture test: no wgpu adapter available");
        return;
    }
    let mut host = Host::new();
    let cyl = call(
        &mut host,
        "doc.create_cylinder",
        json!({ "radius": 10.0, "height": 20.0 }),
    );
    assert!(cyl.ok, "{cyl:?}");

    let params = json!({ "width": 320, "height": 240, "view": "iso", "backend": "gpu" });
    let (plain_png, plain_img) = capture_rgba(&mut host, params.clone());

    let comb_on = call(
        &mut host,
        "view.curvature_comb",
        json!({ "enabled": true, "metric": "mean", "scale": 15.0, "samples": 24 }),
    );
    assert!(comb_on.ok, "{comb_on:?}");
    let (comb_png, comb_img) = capture_rgba(&mut host, params.clone());
    assert_ne!(
        plain_png, comb_png,
        "view.capture with view.curvature_comb enabled must differ from plain shaded capture"
    );
    let diff = rgba_diff_pixels(&plain_img, &comb_img, 20);
    assert!(
        diff > 40,
        "curvature comb capture must visibly render quills and envelopes (diff={diff})"
    );

    let comb_off = call(
        &mut host,
        "view.curvature_comb",
        json!({ "enabled": false }),
    );
    assert!(comb_off.ok, "{comb_off:?}");
    let (restored_png, _) = capture_rgba(&mut host, params);
    assert_eq!(
        plain_png, restored_png,
        "disabling view.curvature_comb must restore byte-identical plain shaded capture"
    );
}

/// P1 #4: Authoring semantic MBD/PMI Datums and GD&T FCFs visibly renders 3D leader/flag
/// indicators in `view.capture`.
#[test]
fn view_capture_renders_3d_pmi_datum_and_fcf_overlays() {
    if cadio_app::gpu::Renderer::new(64, 64).is_none() {
        eprintln!("skipping PMI 3D overlay capture test: no wgpu adapter available");
        return;
    }
    let mut host = plate();
    let body_id = host.session().features()[0].id.clone();

    let params = json!({ "width": 360, "height": 270, "view": "iso", "backend": "gpu" });
    let (plain_png, plain_img) = capture_rgba(&mut host, params.clone());

    let datum = call(
        &mut host,
        "doc.add_datum_feature",
        json!({
            "id": "datum_a",
            "label": "A",
            "body_id": body_id,
            "anchor_id": "top",
            "datum_kind": "plane"
        }),
    );
    assert!(datum.ok, "{datum:?}");

    let fcf = call(
        &mut host,
        "doc.add_fcf",
        json!({
            "id": "fcf_flat",
            "characteristic": { "kind": "flatness" },
            "tolerance_mm": 0.05,
            "body_id": body_id,
            "anchor_id": "front"
        }),
    );
    assert!(fcf.ok, "{fcf:?}");

    let (pmi_png, pmi_img) = capture_rgba(&mut host, params);
    assert_ne!(
        plain_png, pmi_png,
        "view.capture with authored PMI must visibly differ from plain shaded capture"
    );
    let diff = rgba_diff_pixels(&plain_img, &pmi_img, 20);
    assert!(
        diff > 40,
        "3D PMI datum & FCF indicators must visibly render in view.capture (diff={diff})"
    );
}

/// P1 #4: Generating a CAM toolpath visibly renders color-coded 3D rapid/cutting polylines in
/// `view.capture`.
#[test]
fn view_capture_renders_3d_cam_toolpath_overlay() {
    if cadio_app::gpu::Renderer::new(64, 64).is_none() {
        eprintln!("skipping CAM toolpath overlay capture test: no wgpu adapter available");
        return;
    }
    let mut host = plate();
    let body_id = host.session().features()[0].id.clone();

    let params = json!({ "width": 360, "height": 270, "view": "iso", "backend": "gpu" });
    let (plain_png, plain_img) = capture_rgba(&mut host, params.clone());

    let tp = call(
        &mut host,
        "doc.generate_toolpath",
        json!({
            "body_id": body_id,
            "name": "Top Facing",
            "tool": {
                "tool_number": 1,
                "kind": "flat_end_mill",
                "diameter_mm": 6.0,
                "flute_length_mm": 20.0,
                "corner_radius_mm": 0.0,
                "spindle_rpm": 12000.0,
                "feed_mm_min": 800.0,
                "plunge_mm_min": 250.0
            },
            "operation": {
                "kind": "facing",
                "stock_z_top_mm": 6.0,
                "target_z_mm": 5.0,
                "stepover_mm": 4.0,
                "axial_depth_mm": 1.0
            }
        }),
    );
    assert!(tp.ok, "{tp:?}");

    let (cam_png, cam_img) = capture_rgba(&mut host, params);
    assert_ne!(
        plain_png, cam_png,
        "view.capture with active CAM toolpath must visibly differ from plain shaded capture"
    );
    let diff = rgba_diff_pixels(&plain_img, &cam_img, 20);
    assert!(
        diff > 60,
        "3D CAM toolpath polylines must visibly render in view.capture (diff={diff})"
    );
}

/// P1 #4: Active clash diagnostics (`observe.clash` with default highlight) visibly highlight
/// colliding bodies in `view.capture`, while dry (`highlight: false`) checks leave plain captures
/// byte-identical.
#[test]
fn view_capture_renders_clash_highlight_overlay_when_active() {
    if cadio_app::gpu::Renderer::new(64, 64).is_none() {
        eprintln!("skipping clash highlight capture test: no wgpu adapter available");
        return;
    }
    let mut host = Host::new();
    let a = call(
        &mut host,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    );
    assert!(a.ok, "{a:?}");
    let b = call(
        &mut host,
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    );
    assert!(b.ok, "{b:?}");
    let b_id = b.result.expect("body b")["id"]
        .as_str()
        .expect("b id")
        .to_owned();
    let placed = call(
        &mut host,
        "doc.place",
        json!({ "id": b_id, "x": 8.0, "y": 0.0, "z": 0.0 }),
    );
    assert!(placed.ok, "{placed:?}");

    let params = json!({ "width": 320, "height": 240, "view": "iso", "backend": "gpu" });
    let (plain_png, plain_img) = capture_rgba(&mut host, params.clone());

    // Dry clash check (`highlight: false`) must keep plain capture byte-identical.
    let dry = call(&mut host, "observe.clash", json!({ "highlight": false }));
    assert!(dry.ok, "{dry:?}");
    let (dry_png, _) = capture_rgba(&mut host, params.clone());
    assert_eq!(
        plain_png, dry_png,
        "dry observe.clash must not alter plain shaded view.capture"
    );

    // Highlighted clash check enables the clash highlight overlay in view.capture.
    let active = call(&mut host, "observe.clash", json!({}));
    assert!(active.ok, "{active:?}");
    let (clash_png, clash_img) = capture_rgba(&mut host, params);
    assert_ne!(
        plain_png, clash_png,
        "view.capture with active clash highlight must differ from plain capture"
    );
    let diff = rgba_diff_pixels(&plain_img, &clash_img, 24);
    assert!(
        diff > 500,
        "clash highlight must tint the colliding bodies visibly in view.capture (diff={diff})"
    );
    // Verify red shift on highlighted pixels (signal red axis_x tint).
    let red_shifted = plain_img
        .pixels()
        .zip(clash_img.pixels())
        .filter(|(p0, p1)| p1.0[0] > p0.0[0].saturating_add(15))
        .count();
    assert!(
        red_shifted > 300,
        "clash highlight must apply a visible red tint to clashing bodies (red_shifted={red_shifted})"
    );
}
