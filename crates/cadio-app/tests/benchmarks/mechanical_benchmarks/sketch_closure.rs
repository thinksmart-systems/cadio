use super::*;
use crate::native::Mounted;
use cadio_app::shell_nsh::state::Workbench;
type State = std::rc::Rc<std::cell::RefCell<Workbench>>;

fn plane_to_screen(view: &State, cx: &mut Mounted, u: f64, v: f64) -> (f32, f32) {
    let handle = cx
        .handles()
        .into_iter()
        .find(|handle: &HandleInfo| handle.name == "viewport")
        .expect("a sketch or viewport handle");
    let viewport = cadio_viewer::Viewport::new(handle.width, handle.height);
    {
        let camera = *view.borrow().session().view().camera();
        let screen = camera
            .project(cadio_viewer::Vec3::new(u as f32, v as f32, 0.0), viewport)
            .unwrap_or_else(|| panic!("({u}, {v}) is not on screen"))
            .screen;
        (screen.x, screen.y)
    }
}

/// Stage 1 sketching closure: extend, fillet, chamfer, the live snap cue and constraint state,
/// then a closed loop extruded into a valid solid of positive volume.
#[test]
fn stage1_sketch_closure_to_solid_benchmark() {
    let cx = &mut Mounted::new(Workbench::new());
    let view = cx.state.clone();

    {
        cx.frame();
    };
    let call = |cx: &mut Mounted, id: &str, params: Value| -> Value {
        let out = {
            {
                let shell = &mut *view.borrow_mut();
                shell
                    .call(id, params)
                    .map(|outcome| outcome.result)
                    .unwrap_or_else(|error| panic!("`{id}` refused: {error}"))
            }
        };
        cx.frame();
        out
    };

    // 1. An open segment extended onto a construction line, and its plain refusal afterwards.
    call(cx, "sketch.begin", json!({ "plane": "xy" }));
    for [x, y] in [[0.0, 0.0], [4.0, 0.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    call(cx, "sketch.construction", json!({ "enabled": true }));
    for [x, y] in [[8.0, -2.0], [8.0, 2.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    call(cx, "sketch.construction", json!({ "enabled": false }));
    let extended = call(cx, "sketch.extend", json!({ "segment": 0 }));
    assert_eq!(extended["segment"], json!(0));
    assert_eq!(extended["to"], json!([8.0, 0.0]));
    let observed = call(cx, "observe.sketch", json!({}));
    assert_eq!(
        observed["vertices"][1],
        json!([8.0, 0.0]),
        "extended endpoint"
    );
    let refused = {
        {
            let shell = &mut *view.borrow_mut();
            shell
                .call("sketch.extend", json!({ "segment": 0 }))
                .err()
                .map(|error| error.to_string())
        }
    };
    assert!(
        refused.as_deref().unwrap().contains("cannot be extended"),
        "the refusal names the condition: {refused:?}"
    );
    call(cx, "sketch.cancel", json!({}));

    // 2. The live inference cue reads as one word while hovering level with the previous point.
    call(cx, "sketch.begin", json!({ "plane": "xy" }));
    for [x, y] in [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    // Keep distinct inference targets outside the 12 px loop capture radius
    // regardless of the initial camera framing or workspace dimensions.
    let (x0, y0) = plane_to_screen(&view, cx, 0., 0.);
    let (x1, y1) = plane_to_screen(&view, cx, 1., 0.);
    let factor = (x1 - x0).hypot(y1 - y0) / 24.;
    call(cx, "view.zoom", json!({ "factor": factor }));
    let (sx, sy) = plane_to_screen(&view, cx, 0., 0.);
    cx.viewport_hover(sx + 2., sy);
    cx.frame();
    assert_eq!(
        call(cx, "observe.sketch", json!({}))["snap"].as_str(),
        Some("closeloop"),
        "hovering near the first point should offer to close the loop"
    );
    let (hx, hy) = plane_to_screen(&view, cx, 1.3, 2.02);
    cx.viewport_hover(hx, hy);
    cx.frame();
    assert_eq!(
        call(cx, "observe.sketch", json!({}))["snap"].as_str(),
        Some("horizontal"),
        "the live cue reads the horizontal inference"
    );
    let dof_before = call(cx, "observe.sketch", json!({}))["dof"]
        .as_u64()
        .expect("an active sketch states its DOF");
    assert!(dof_before > 0, "a free outline has freedom left");
    let state = call(cx, "observe.sketch", json!({}))["constraint_status"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(state.starts_with("Under-constrained"), "{state}");
    call(
        cx,
        "sketch.constrain",
        json!({ "kind": "horizontal", "segment": 0 }),
    );
    let dof_after = call(cx, "observe.sketch", json!({}))["dof"]
        .as_u64()
        .expect("an active sketch states its DOF");
    assert!(
        dof_after < dof_before,
        "the constraint removes freedom: {dof_before} -> {dof_after}"
    );
    call(cx, "sketch.cancel", json!({}));

    // 3. A rectangle's corner fillet becomes one tangent arc and drops the stale constraint.
    call(cx, "sketch.begin", json!({ "plane": "xy" }));
    call(cx, "sketch.tool", json!({ "tool": "center_rect" }));
    for [x, y] in [[0.0, 0.0], [2.0, 1.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    call(
        cx,
        "sketch.constrain",
        json!({ "kind": "horizontal", "segment": 0 }),
    );
    let fillet = call(
        cx,
        "sketch.fillet",
        json!({ "segment": 0, "other_segment": 1, "radius": 0.5 }),
    );
    assert_eq!(fillet["radius"], json!(0.5));
    assert!((fillet["tangent_length"].as_f64().unwrap() - 0.5).abs() < 1e-6);
    assert_eq!(
        call(cx, "observe.sketch", json!({}))["arcs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        call(cx, "observe.sketch", json!({}))["constraints"]
            .as_array()
            .unwrap()
            .len(),
        0,
        "the corner edit drops the constraint naming the renumbered segment"
    );
    call(cx, "sketch.cancel", json!({}));

    // 4. A rectangle with one bevelled corner closes into a solid of the exact area it keeps.
    call(cx, "sketch.begin", json!({ "plane": "xy" }));
    call(cx, "sketch.tool", json!({ "tool": "center_rect" }));
    for [x, y] in [[0.0, 0.0], [2.0, 1.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    let rectangle = call(cx, "observe.sketch", json!({}))["vertices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| cadio_model::Point2::new(p[0].as_f64().unwrap(), p[1].as_f64().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(rectangle.len(), 4, "a rectangle is four corners");
    let rectangle_area = 0.5
        * (0..rectangle.len())
            .map(|index| {
                let a = rectangle[index];
                let b = rectangle[(index + 1) % rectangle.len()];
                a.x * b.y - b.x * a.y
            })
            .sum::<f64>()
            .abs();
    assert!(rectangle_area > 0.0, "the outline has an area");

    let chamfer = call(
        cx,
        "sketch.chamfer",
        json!({ "segment": 0, "other_segment": 1, "distance1": 0.5, "distance2": 0.25 }),
    );
    assert_eq!(chamfer["distance1"], json!(0.5));
    assert_eq!(chamfer["distance2"], json!(0.25));
    assert_eq!(
        call(cx, "observe.sketch", json!({}))["arcs"]
            .as_array()
            .unwrap()
            .len(),
        0,
        "a chamfer is a straight bevel"
    );
    call(cx, "sketch.set_depth", json!({ "depth": 10.0 }));
    let created = call(cx, "sketch.close", json!({}));
    let id = created["id"]
        .as_str()
        .expect("the closed outline's body")
        .to_owned();
    assert!(
        call(cx, "observe.sketch", json!({}))["snap"]
            .as_str()
            .is_none(),
        "the preview clears with the sketch"
    );

    let registry = strict_registry();
    let document = program::save(view.borrow().session());
    let replayed = program::replay(&registry, &document).expect("the outline replays");
    assert!(
        replayed.features().iter().any(|feature| feature.id == id),
        "the closed outline replays to its own body: {id}"
    );
    let body = assert_closed_solid(&replayed, &id, "stage1-sketch");
    // The bevel is a right triangle of legs 0.5 and 0.25 cut out of the rectangle.
    let expected_area = rectangle_area - 0.5 * 0.5 * 0.25;
    let volume = cadio_kernel::mass::volume(&body);
    assert!(
        (volume - expected_area * 10.0).abs() < 0.05,
        "the bevelled rect extrudes to {} mm3, got {volume}",
        expected_area * 10.0
    );

    println!(
        "BENCHMARK stage1_sketch_closure_to_solid: dof={dof_before}->{dof_after}, state={state}, arcs=0, volume={volume:.4}, expected={:.4}",
        expected_area * 10.0
    );
}
