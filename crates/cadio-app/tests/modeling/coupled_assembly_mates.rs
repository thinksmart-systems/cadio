//! Wave 3 Track 3B integration tests in `cadio-app` modeling suite:
//! - Coupled gear train + rack-and-pinion + cam-follower + bounded slider/angle limits +
//!   `flexible: true` sub-assembly save/reload `.cadio` replay matching live placements within `1e-9`.
//! - Legacy Wave 1/2 `.cadio` assembly documents omitting `flexible` default to rigid (`false`).
//! - Read-only `observe.assembly_constraints` reporting exact remaining DOF, consistent redundant
//!   mates vs conflicting mate sets, singular value summary, active/inactive limit states, and
//!   flexible occurrences without mutating `session.revision()` or undo history.
//! - Atomic undo/redo and upfront refusal of invalid advanced mates leaving revision unchanged.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_model::Document;
use serde_json::{Value, json};

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn dispatch(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .unwrap_or_else(|err| panic!("`{id}` failed: {err}"))
        .result
}

fn z_anchor(entity: &str, origin: [f64; 3]) -> Value {
    json!({
        "entity": entity,
        "origin": origin,
        "normal": [0.0, 0.0, 1.0],
        "ref_axis": [1.0, 0.0, 0.0],
        "label": "z",
    })
}

fn x_anchor(entity: &str, origin: [f64; 3]) -> Value {
    json!({
        "entity": entity,
        "origin": origin,
        "normal": [1.0, 0.0, 0.0],
        "ref_axis": [0.0, 0.0, 1.0],
        "label": "x",
    })
}

fn y_anchor(entity: &str, origin: [f64; 3]) -> Value {
    json!({
        "entity": entity,
        "origin": origin,
        "normal": [0.0, 1.0, 0.0],
        "ref_axis": [1.0, 0.0, 0.0],
        "label": "y",
    })
}

fn make_box_def(registry: &Registry, session: &mut Session, name: &str) -> String {
    dispatch(
        registry,
        session,
        "doc.create_body",
        json!({ "name": name, "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )["id"]
        .as_str()
        .expect("body id")
        .to_owned()
}

fn place_occ(
    registry: &Registry,
    session: &mut Session,
    def: &str,
    pos: [f64; 3],
    spin: f64,
    grounded: bool,
    flexible: bool,
) -> String {
    let mut params = json!({
        "definition": def,
        "x": pos[0],
        "y": pos[1],
        "z": pos[2],
        "spin": spin,
        "quantity": 1,
    });
    if grounded {
        params["grounded"] = json!(true);
    }
    if flexible {
        params["flexible"] = json!(true);
    }
    dispatch(registry, session, "doc.occurrence", params)["id"]
        .as_str()
        .expect("occurrence id")
        .to_owned()
}

fn placements_by_id(session: &Session) -> BTreeMap<String, [f64; 6]> {
    session
        .computed_features()
        .iter()
        .filter(|f| !f.suppressed)
        .map(|f| {
            let p = f.placement.to_occurrence_placement();
            (f.id.clone(), [p.x, p.y, p.z, p.spin, p.tilt, p.roll])
        })
        .collect()
}

#[test]
fn coupled_gear_rack_cam_and_limit_assembly_persists_replays_and_observes_read_only() {
    let registry = strict_registry();
    let mut session = Session::new();

    let def = make_box_def(&registry, &mut session, "part");
    let frame = place_occ(
        &registry,
        &mut session,
        &def,
        [0.0, 0.0, 0.0],
        0.0,
        true,
        false,
    );
    let pinion = place_occ(
        &registry,
        &mut session,
        &def,
        [0.0, 0.0, 0.0],
        0.0,
        false,
        false,
    );
    let gear = place_occ(
        &registry,
        &mut session,
        &def,
        [40.0, 0.0, 0.0],
        0.0,
        false,
        false,
    );
    let rack = place_occ(
        &registry,
        &mut session,
        &def,
        [0.0, 25.0, 0.0],
        0.0,
        false,
        false,
    );
    let cam = place_occ(
        &registry,
        &mut session,
        &def,
        [90.0, 0.0, 0.0],
        0.0,
        false,
        false,
    );
    let follower = place_occ(
        &registry,
        &mut session,
        &def,
        [90.0, 26.0, 0.0],
        0.0,
        false,
        false,
    );
    let slider_clamped = place_occ(
        &registry,
        &mut session,
        &def,
        [55.0, 60.0, 0.0],
        0.0,
        false,
        true,
    );
    let slider_free = place_occ(
        &registry,
        &mut session,
        &def,
        [22.0, 80.0, 0.0],
        0.0,
        false,
        true,
    );

    // 1. Gear train: pinion driven to 30 deg -> gear (ratio 2.0, reverse=true) lands at -60 deg.
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "rev_pinion",
            "parent": z_anchor(&frame, [0.0, 0.0, 0.0]),
            "child": z_anchor(&pinion, [0.0, 0.0, 0.0]),
            "kind": { "kind": "revolute", "angle": 30.0 }
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "rev_gear",
            "parent": z_anchor(&frame, [40.0, 0.0, 0.0]),
            "child": z_anchor(&gear, [0.0, 0.0, 0.0]),
            "kind": { "kind": "free_revolute" }
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "gear_pair",
            "parent": z_anchor(&pinion, [0.0, 0.0, 0.0]),
            "child": z_anchor(&gear, [0.0, 0.0, 0.0]),
            "kind": { "kind": "gear", "ratio": 2.0, "reverse": true }
        }),
    );

    // 2. Rack & pinion: pitch_radius = 15 mm -> dx = 15 * pi/6.
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "slide_rack",
            "parent": x_anchor(&frame, [0.0, 25.0, 0.0]),
            "child": x_anchor(&rack, [0.0, 0.0, 0.0]),
            "kind": { "kind": "free_slider" }
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "rack_pinion",
            "parent": z_anchor(&pinion, [0.0, 0.0, 0.0]),
            "child": x_anchor(&rack, [0.0, 0.0, 0.0]),
            "kind": { "kind": "rack_and_pinion", "pitch_radius": 15.0, "reverse": false }
        }),
    );

    // 3. Eccentric cam (center=[6, 0], radius=20) + roller r=4 at cam angle 60 deg.
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "rev_cam",
            "parent": z_anchor(&frame, [90.0, 0.0, 0.0]),
            "child": z_anchor(&cam, [0.0, 0.0, 0.0]),
            "kind": { "kind": "revolute", "angle": 60.0 }
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "slide_follower",
            "parent": y_anchor(&frame, [90.0, 0.0, 0.0]),
            "child": y_anchor(&follower, [0.0, 0.0, 0.0]),
            "kind": { "kind": "free_slider" }
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "cam_contact",
            "parent": z_anchor(&cam, [0.0, 0.0, 0.0]),
            "child": y_anchor(&follower, [0.0, 0.0, 0.0]),
            "kind": {
                "kind": "cam_follower",
                "profile": { "profile_kind": "circle", "center": [6.0, 0.0], "radius": 20.0 },
                "follower_radius": 4.0,
                "contact_sense": 1.0
            }
        }),
    );

    // 4. Two limit-distance sliders marked flexible: one clamped at max=40, one free at x=22.
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "slide_clamped",
            "parent": x_anchor(&frame, [0.0, 60.0, 0.0]),
            "child": x_anchor(&slider_clamped, [0.0, 0.0, 0.0]),
            "kind": { "kind": "free_slider" }
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "limit_clamped",
            "parent": x_anchor(&frame, [0.0, 60.0, 0.0]),
            "child": x_anchor(&slider_clamped, [0.0, 0.0, 0.0]),
            "kind": { "kind": "limit_distance", "min": 10.0, "max": 40.0 }
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "slide_free",
            "parent": x_anchor(&frame, [0.0, 80.0, 0.0]),
            "child": x_anchor(&slider_free, [0.0, 0.0, 0.0]),
            "kind": { "kind": "free_slider" }
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "limit_free",
            "parent": x_anchor(&frame, [0.0, 80.0, 0.0]),
            "child": x_anchor(&slider_free, [0.0, 0.0, 0.0]),
            "kind": { "kind": "limit_distance", "min": 10.0, "max": 40.0 }
        }),
    );

    let live_poses = placements_by_id(&session);
    assert!((live_poses[&gear][3] - (-60.0)).abs() <= 1e-8);
    assert!((live_poses[&rack][0] - (15.0 * PI / 6.0)).abs() <= 1e-8);
    let theta = 60.0_f64.to_radians();
    let expected_lift = 6.0 * theta.sin() + (24.0_f64 * 24.0 - (6.0 * theta.cos()).powi(2)).sqrt();
    assert!((live_poses[&follower][1] - expected_lift).abs() <= 1e-8);
    assert!((live_poses[&slider_clamped][0] - 40.0).abs() <= 1e-8);
    assert!((live_poses[&slider_free][0] - 22.0).abs() <= 1e-8);

    // Read-only `observe.assembly_constraints` must NOT mutate revision or undo history.
    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let diag = dispatch(
        &registry,
        &mut session,
        "observe.assembly_constraints",
        json!({}),
    );
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert_eq!(diag["mate_count"], json!(12));
    assert_eq!(
        diag["total_dof"],
        json!(1),
        "only slider_free retains 1 DOF: {diag:?}"
    );
    assert_eq!(diag["conflicting_mate_ids"], json!([]));
    assert!(diag["residual"].as_f64().unwrap() <= 1e-9);
    assert_eq!(
        diag["flexible_occurrences"].as_array().unwrap().len(),
        2,
        "expected both flexible occurrences reported: {diag:?}"
    );
    let limits = diag["active_limits"].as_array().unwrap();
    let clamped_lim = limits
        .iter()
        .find(|l| l["mate_id"] == "limit_clamped")
        .expect("limit_clamped entry");
    let free_lim = limits
        .iter()
        .find(|l| l["mate_id"] == "limit_free")
        .expect("limit_free entry");
    assert_eq!(clamped_lim["state"], json!("active_upper"));
    assert_eq!(free_lim["state"], json!("inactive"));

    // Save `.cadio` text -> parse -> replay -> verify exact parity within `1e-9`.
    let cadio_text = program::save(&session).to_text();
    let parsed = Document::parse(&cadio_text).expect("parse .cadio");
    let mut replayed = program::replay(&registry, &parsed).expect("replay coupled .cadio");
    let replayed_poses = placements_by_id(&replayed);
    for (id, live) in &live_poses {
        let rep = replayed_poses
            .get(id)
            .unwrap_or_else(|| panic!("missing replayed feature `{id}`"));
        for k in 0..6 {
            assert!(
                (live[k] - rep[k]).abs() <= 1e-9,
                "replay drift on `{id}` axis {k}: live={}, replayed={}",
                live[k],
                rep[k]
            );
        }
    }

    let rep_rev = replayed.revision();
    let rep_diag = dispatch(
        &registry,
        &mut replayed,
        "observe.assembly_constraints",
        json!({}),
    );
    assert_eq!(replayed.revision(), rep_rev);
    assert_eq!(rep_diag["total_dof"], json!(1));
    assert_eq!(rep_diag["conflicting_mate_ids"], json!([]));

    // Atomic undo removes the last mate and restores revision cleanly; redo brings it back.
    session.undo();
    assert_eq!(session.mates().len(), 11);
    session.redo();
    assert_eq!(session.mates().len(), 12);
}

#[test]
fn observe_assembly_constraints_distinguishes_redundant_mates_and_conflicting_refusals() {
    let registry = strict_registry();
    let mut session = Session::new();

    let def = make_box_def(&registry, &mut session, "block");
    let a = place_occ(
        &registry,
        &mut session,
        &def,
        [0.0, 0.0, 0.0],
        0.0,
        true,
        false,
    );
    let b = place_occ(
        &registry,
        &mut session,
        &def,
        [20.0, 0.0, 0.0],
        0.0,
        false,
        false,
    );

    // Consistent redundant mates: Fastened + redundant Parallel on same pair -> residual 0, redundant_mate_ids = ["redundant_parallel"].
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "fasten_ab",
            "parent": z_anchor(&a, [0.0, 0.0, 0.0]),
            "child": z_anchor(&b, [0.0, 0.0, 0.0]),
            "kind": { "kind": "fastened", "offset": [20.0, 0.0, 0.0], "angles": [0.0, 0.0, 0.0] }
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "redundant_parallel",
            "parent": z_anchor(&a, [0.0, 0.0, 0.0]),
            "child": z_anchor(&b, [0.0, 0.0, 0.0]),
            "kind": { "kind": "parallel" }
        }),
    );

    let rev = session.revision();
    let report = dispatch(
        &registry,
        &mut session,
        "observe.assembly_constraints",
        json!({}),
    );
    assert_eq!(session.revision(), rev);
    assert_eq!(report["status"], json!("over_constrained"));
    assert_eq!(report["total_dof"], json!(0));
    assert!(report["residual"].as_f64().unwrap() <= 1e-9);
    assert_eq!(report["redundant_mate_ids"], json!(["redundant_parallel"]));
    assert_eq!(report["conflicting_mate_ids"], json!([]));

    // Conflicting mate refuses atomically without mutating revision, naming the conflicting mate.
    let err = registry
        .call(
            "doc.mate",
            json!({
                "id": "conflicting_dist_30",
                "parent": x_anchor(&a, [0.0, 0.0, 0.0]),
                "child": x_anchor(&b, [0.0, 0.0, 0.0]),
                "kind": { "kind": "distance", "value": 30.0 }
            }),
            &mut session,
            &UiSnapshot::default(),
        )
        .expect_err("conflicting distance mate must refuse");
    assert!(
        err.to_string().contains("conflicting_dist_30") || err.to_string().contains("fasten_ab"),
        "expected conflicting mate ID in refusal: {err}"
    );
    assert_eq!(session.revision(), rev);
    assert_eq!(session.mates().len(), 2);

    // Invalid advanced mate parameter refuses upfront without mutating revision.
    let bad_err = registry
        .call(
            "doc.mate",
            json!({
                "id": "zero_ratio_gear",
                "parent": z_anchor(&a, [0.0, 0.0, 0.0]),
                "child": z_anchor(&b, [0.0, 0.0, 0.0]),
                "kind": { "kind": "gear", "ratio": 0.0, "reverse": false }
            }),
            &mut session,
            &UiSnapshot::default(),
        )
        .expect_err("gear with ratio=0 must refuse");
    assert!(
        bad_err.to_string().contains("zero_ratio_gear") && bad_err.to_string().contains("ratio"),
        "expected mate ID and parameter in refusal: {bad_err}"
    );
    assert_eq!(session.revision(), rev);
}

#[test]
fn legacy_wave1_wave2_cadio_without_flexible_replays_as_rigid() {
    let registry = strict_registry();
    let legacy_cadio = r#"# cadio-document 2
! id legacy_asm
! name Legacy Assembly
! units mm
+ b1 doc.create_body {"name":"block","width":10,"height":10,"below":5,"above":5}
+ o1 doc.occurrence {"definition":"f1","x":0,"y":0,"z":0,"spin":0,"tilt":0,"roll":0,"quantity":1}
+ o2 doc.occurrence {"definition":"f1","x":30,"y":0,"z":0,"spin":0,"tilt":0,"roll":0,"quantity":1}
+ m1 doc.mate {"id":"dist_25","parent":{"entity":"f2","origin":[0,0,0],"normal":[1,0,0],"ref_axis":[0,0,1],"label":"x"},"child":{"entity":"f3","origin":[0,0,0],"normal":[1,0,0],"ref_axis":[0,0,1],"label":"x"},"kind":{"kind":"slider","offset":25}}
"#;

    let doc = Document::parse(legacy_cadio).expect("parse legacy .cadio");
    let mut session = program::replay(&registry, &doc).expect("replay legacy .cadio");
    assert!(
        session.flexible_occurrences().is_empty(),
        "legacy assembly omitting `flexible` must default to rigid"
    );
    let diag = dispatch(
        &registry,
        &mut session,
        "observe.assembly_constraints",
        json!({}),
    );
    assert_eq!(diag["flexible_occurrences"], json!([]));
    assert_eq!(diag["conflicting_mate_ids"], json!([]));
    assert_eq!(diag["total_dof"], json!(0));
    let o2 = session
        .computed_features()
        .iter()
        .find(|f| f.id == "f3")
        .expect("f3");
    assert!((o2.placement.x - 25.0).abs() <= 1e-9);
}

#[test]
fn imported_subassembly_flexible_true_promotes_internal_mates_while_default_stays_rigid() {
    let registry = strict_registry();
    let dir = std::env::temp_dir().join(format!("cadio-w3b-flex-sub-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let sub_path = dir.join("slider_sub.cadio");

    // Build and save a reusable slider sub-assembly with an internal FreeSlider mate.
    let mut sub = Session::new();
    let def = make_box_def(&registry, &mut sub, "link");
    let rail = place_occ(
        &registry,
        &mut sub,
        &def,
        [0.0, 0.0, 0.0],
        0.0,
        false,
        false,
    );
    let carriage = place_occ(
        &registry,
        &mut sub,
        &def,
        [10.0, 0.0, 0.0],
        0.0,
        false,
        false,
    );
    dispatch(
        &registry,
        &mut sub,
        "doc.mate",
        json!({
            "id": "internal_slide",
            "parent": x_anchor(&rail, [0.0, 0.0, 0.0]),
            "child": x_anchor(&carriage, [0.0, 0.0, 0.0]),
            "kind": { "kind": "free_slider" }
        }),
    );
    std::fs::write(&sub_path, program::save(&sub).to_text()).expect("write subassembly .cadio");

    // 1. Default import (`flexible` omitted -> false): stays rigid, zero promoted internal mates.
    let mut rigid_parent = Session::new();
    let rigid_out = dispatch(
        &registry,
        &mut rigid_parent,
        "doc.import_subassembly",
        json!({ "path": sub_path.display().to_string() }),
    );
    assert!(
        rigid_out["subassembly"].get("flexible").is_none(),
        "rigid default subassembly omits `flexible` for backward compatibility: {rigid_out:?}"
    );
    assert!(rigid_parent.flexible_occurrences().is_empty());
    assert!(rigid_parent.mates().is_empty());

    // 2. Flexible import (`flexible: true`): promotes internal FreeSlider into parent solver!
    let mut flex_parent = Session::new();
    let flex_out = dispatch(
        &registry,
        &mut flex_parent,
        "doc.import_subassembly",
        json!({ "path": sub_path.display().to_string(), "flexible": true }),
    );
    assert_eq!(flex_out["subassembly"]["flexible"], json!(true));
    let occs = flex_out["occurrences"].as_array().unwrap();
    assert_eq!(occs.len(), 2);
    assert_eq!(flex_parent.flexible_occurrences().len(), 2);
    assert_eq!(flex_parent.mates().len(), 1);

    // Pull the carriage occurrence to x = 42 mm via parent Coincident mate; rail stays at x = 0.
    let rail_occ = occs[0].as_str().unwrap().to_owned();
    let carriage_occ = occs[1].as_str().unwrap().to_owned();
    let drv_def = make_box_def(&registry, &mut flex_parent, "driver");
    let drv = place_occ(
        &registry,
        &mut flex_parent,
        &drv_def,
        [42.0, 0.0, 0.0],
        0.0,
        true,
        false,
    );
    dispatch(
        &registry,
        &mut flex_parent,
        "doc.mate",
        json!({
            "id": "pin_rail",
            "parent": x_anchor(&drv, [-42.0, 0.0, 0.0]),
            "child": x_anchor(&rail_occ, [0.0, 0.0, 0.0]),
            "kind": { "kind": "fastened", "offset": [0.0, 0.0, 0.0], "angles": [0.0, 0.0, 0.0] }
        }),
    );
    dispatch(
        &registry,
        &mut flex_parent,
        "doc.mate",
        json!({
            "id": "pull_carriage",
            "parent": x_anchor(&drv, [0.0, 0.0, 0.0]),
            "child": x_anchor(&carriage_occ, [0.0, 0.0, 0.0]),
            "kind": { "kind": "coincident" }
        }),
    );

    let poses = placements_by_id(&flex_parent);
    assert!((poses[&rail_occ][0] - 0.0).abs() <= 1e-8);
    assert!((poses[&carriage_occ][0] - 42.0).abs() <= 1e-8);

    let diag = dispatch(
        &registry,
        &mut flex_parent,
        "observe.assembly_constraints",
        json!({}),
    );
    assert_eq!(diag["total_dof"], json!(0));
    assert_eq!(diag["conflicting_mate_ids"], json!([]));
    assert_eq!(diag["flexible_occurrences"].as_array().unwrap().len(), 2);

    let _ = std::fs::remove_dir_all(&dir);
}
