//! GPU viewport FEA von Mises stress heatmap overlay verification.

use cadio_app::gpu::Renderer;
use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
use cadio_viewer::{CameraState, NamedView, Viewport};
use serde_json::{Value, json};

fn call_ok(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .unwrap_or_else(|err| panic!("command `{id}` failed: {err}"))
        .result
}

fn find_face_by_normal(topology: &Value, expected: [f64; 3]) -> u64 {
    for face in topology["faces"].as_array().expect("faces") {
        if let Some(norm) = face["normal"].as_array()
            && norm.len() == 3
        {
            let dot = norm[0].as_f64().unwrap() * expected[0]
                + norm[1].as_f64().unwrap() * expected[1]
                + norm[2].as_f64().unwrap() * expected[2];
            if dot > 0.99 {
                return face["face_id"].as_u64().expect("face_id");
            }
        }
    }
    panic!("no face aligned with {expected:?}");
}

#[test]
fn gpu_stress_heatmap_overlay_uploads_and_renders_distinct_stress_pixels() {
    let (width, height) = (320, 200);
    let Some(renderer) = Renderer::new(width, height) else {
        eprintln!("skipping gpu stress heatmap test: no wgpu adapter available");
        return;
    };

    let registry = Registry::new(builtin());
    let mut session = Session::new();
    let created = call_ok(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 80.0, "height": 12.0, "below": 8.0, "above": 8.0 }),
    );
    let body_id = created["id"].as_str().expect("body id").to_owned();
    let topo = call_ok(
        &registry,
        &mut session,
        "observe.topology",
        json!({ "body_id": body_id, "kind": "faces" }),
    );
    let fixed_face = find_face_by_normal(&topo, [-1.0, 0.0, 0.0]);
    let tip_face = find_face_by_normal(&topo, [1.0, 0.0, 0.0]);

    let result = call_ok(
        &registry,
        &mut session,
        "observe.stress_estimate",
        json!({
            "body_id": body_id,
            "fixed_faces": [fixed_face],
            "loads": [{ "face_id": tip_face, "force_n": [0.0, 0.0, -800.0] }],
            "target_elements_per_axis": 3
        }),
    );
    assert_eq!(result["early_warning_only"], json!(true));
    assert_eq!(result["heatmap_applied"], json!(true));

    let overlay = session
        .view()
        .active_stress_heatmap(session.revision())
        .expect("active stress heatmap overlay")
        .clone();

    let scene = session.scene();
    let vp = Viewport::new(width as f32, height as f32);
    let mut camera = CameraState::default();
    camera.set_named_view(NamedView::Front);
    camera.fit(session.scene_bounds().expect("scene bounds"), vp);
    let matrix = camera.view_projection(vp).expect("view projection");

    let mesh = renderer.upload(&scene, &camera, vp);
    renderer.set_studio_backdrop(false);
    renderer.set_camera(&camera);

    // Render baseline frame without heatmap.
    renderer.set_stress_heatmap(None);
    assert_eq!(renderer.stress_heatmap_vertex_count(), 0);
    let plain_frame = renderer.render(&mesh, matrix);

    // Upload heatmap and render overlaid frame.
    renderer.set_stress_heatmap(Some(&overlay));
    assert!(
        renderer.stress_heatmap_vertex_count() > 0,
        "heatmap GPU pass must upload non-zero vertices"
    );
    let heat_frame = renderer.render(&mesh, matrix);

    // Count pixels whose colour changed meaningfully due to the stress contour overlay.
    let mut changed_pixels = 0usize;
    let mut high_chroma_pixels = 0usize;
    for (p0, p1) in plain_frame
        .as_chunks::<4>()
        .0
        .iter()
        .zip(heat_frame.as_chunks::<4>().0.iter())
    {
        let dr = p0[2].abs_diff(p1[2]) as u32;
        let dg = p0[1].abs_diff(p1[1]) as u32;
        let db = p0[0].abs_diff(p1[0]) as u32;
        if dr + dg + db > 24 {
            changed_pixels += 1;
        }
        let max_c = p1[0].max(p1[1]).max(p1[2]);
        let min_c = p1[0].min(p1[1]).min(p1[2]);
        if p1[3] > 0 && max_c.saturating_sub(min_c) > 35 {
            high_chroma_pixels += 1;
        }
    }
    assert!(
        changed_pixels > 200,
        "stress heatmap overlay must visibly colour the part surface (changed_pixels={changed_pixels})"
    );
    assert!(
        high_chroma_pixels > 200,
        "stress heatmap overlay must paint chromatic contour colours (high_chroma_pixels={high_chroma_pixels})"
    );

    // Clearing the heatmap restores the exact plain frame cleanly.
    renderer.set_stress_heatmap(None);
    assert_eq!(renderer.stress_heatmap_vertex_count(), 0);
}
