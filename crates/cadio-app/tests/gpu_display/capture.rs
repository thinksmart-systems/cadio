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
