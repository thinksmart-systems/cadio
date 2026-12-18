use std::path::Path;

use cadio_app::session::Session;
use serde_json::{Value, json};

use super::{call_strict, save_session_via_doc_save, strict_registry};

pub(super) fn nema17_bracket_constraints(foot_length: f64) -> Value {
    json!([
        {"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0},
        {"kind": "horizontal", "segment": 0},
        {"kind": "distance", "a": 0, "b": 1, "value": foot_length},
        {"kind": "perpendicular", "a": 0, "b": 1},
        {"kind": "distance", "a": 1, "b": 2, "value": 6.0},
        {"kind": "parallel", "a": 0, "b": 2},
        {"kind": "perpendicular", "a": 2, "b": 3},
        {"kind": "distance", "a": 3, "b": 4, "value": 42.3},
        {"kind": "horizontal", "segment": 4},
        {"kind": "distance", "a": 4, "b": 5, "value": 6.0},
        {"kind": "vertical", "segment": 5},
    ])
}

pub(super) fn build_nema17_bracket_document(dir: &Path) -> String {
    let registry = strict_registry();
    let mut session = Session::new();
    session.set_name("NEMA-17 Mounting Bracket".to_owned());

    // f1: L-bracket frame (42.3 mm wide, 42.3 mm foot, 48.3 mm vertical flange, 6.0 mm wall)
    let f1 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": [
                [0.0, 0.0],
                [41.0, 0.6],
                [41.5, 6.4],
                [6.4, 5.7],
                [5.8, 47.5],
                [-0.4, 48.9]
            ],
            "below": 21.15,
            "above": 21.15,
            "name": "L-Bracket Frame"
        }),
    )["id"]
        .as_str()
        .expect("f1 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_constraints",
        json!({
            "id": f1,
            "constraints": nema17_bracket_constraints(42.3),
        }),
    );

    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::FILLET,
        json!({
            "id": f1,
            "radius": 1.5,
        }),
    );

    // f2: NEMA-17 42.3 x 42.3 x 5.0 mm faceplate with centered Ø22.0 mm pilot bore
    let f2 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({
            "width": 42.3,
            "height": 42.3,
            "below": 2.5,
            "above": 2.5,
            "name": "NEMA-17 Pilot Faceplate"
        }),
    )["id"]
        .as_str()
        .expect("f2 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({
            "id": f2,
            "radius": 11.0,
        }),
    );

    call_strict(
        &registry,
        &mut session,
        "doc.place",
        json!({
            "id": f2,
            "x": -2.5,
            "y": 27.15,
            "z": 0.0,
            "spin": 0.0,
            "tilt": 0.0,
            "roll": 90.0
        }),
    );

    // f3: M3 x 10 mm socket cap fastener definition (hidden), placed 4x at 31.0 mm bolt pattern
    let f3 = call_strict(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({
            "radius": 1.5,
            "height": 10.0,
            "name": "M3x10 Mounting Bolt"
        }),
    )["id"]
        .as_str()
        .expect("f3 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f3, "hidden": true }),
    );

    for (y, z) in [(42.65, 15.5), (11.65, 15.5), (11.65, -15.5), (42.65, -15.5)] {
        call_strict(
            &registry,
            &mut session,
            "doc.occurrence",
            json!({
                "definition": f3,
                "x": -0.5,
                "y": y,
                "z": z,
                "spin": 0.0,
                "tilt": 0.0,
                "roll": 90.0,
                "quantity": 1
            }),
        );
    }

    save_session_via_doc_save(&registry, &mut session, dir, "nema17_bracket.cadio")
}

pub(super) fn build_flanged_coupling_document(dir: &Path) -> String {
    let registry = strict_registry();
    let mut session = Session::new();
    session.set_name("Flanged Shaft Coupling".to_owned());

    // f1: Revolved chamfered coupling flange (Ø64 mm -> Ø56 mm OD, 10 mm thick, Ø20 mm bore)
    call_strict(
        &registry,
        &mut session,
        "doc.revolve",
        json!({
            "inner": 10.0,
            "outer": 32.0,
            "top": 28.0,
            "height": 10.0,
            "axis": "z",
            "angle": 360.0,
            "name": "Coupling Flange"
        }),
    );

    // f2: Coaxial revolved hub collar (Ø36 mm OD, 20 mm tall, Ø20 mm bore)
    let f2 = call_strict(
        &registry,
        &mut session,
        "doc.revolve",
        json!({
            "inner": 10.0,
            "outer": 18.0,
            "top": 18.0,
            "height": 20.0,
            "axis": "z",
            "angle": 360.0,
            "name": "Hub Collar"
        }),
    )["id"]
        .as_str()
        .expect("f2 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.place",
        json!({
            "id": f2,
            "x": 0.0,
            "y": 0.0,
            "z": 10.0,
            "spin": 0.0,
            "tilt": 0.0,
            "roll": 0.0
        }),
    );

    // f3: Drive shaft definition (Ø19.9 mm for 0.05 mm radial slip fit, 50 mm length), placed as f4
    let f3 = call_strict(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({
            "radius": 9.95,
            "height": 50.0,
            "name": "Drive Shaft Ø19.9"
        }),
    )["id"]
        .as_str()
        .expect("f3 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f3, "hidden": true }),
    );

    let f4 = call_strict(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({
            "definition": f3,
            "x": 0.0,
            "y": 0.0,
            "z": 15.0,
            "spin": 0.0,
            "tilt": 0.0,
            "roll": 0.0,
            "quantity": 1
        }),
    )["id"]
        .as_str()
        .expect("f4 id")
        .to_owned();

    // f5: M6 flange bolt definition, placed 4x on Ø48.0 mm bolt circle (R = 24.0 mm)
    let f5 = call_strict(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({
            "radius": 3.0,
            "height": 16.0,
            "name": "M6x16 Flange Bolt"
        }),
    )["id"]
        .as_str()
        .expect("f5 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f5, "hidden": true }),
    );

    for (x, y) in [(24.0, 0.0), (0.0, 24.0), (-24.0, 0.0), (0.0, -24.0)] {
        call_strict(
            &registry,
            &mut session,
            "doc.occurrence",
            json!({
                "definition": f5,
                "x": x,
                "y": y,
                "z": 5.0,
                "spin": 0.0,
                "tilt": 0.0,
                "roll": 0.0,
                "quantity": 1
            }),
        );
    }

    // f10: Declared shaft-to-bore slip fit (0.05 mm ± 0.01 mm)
    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::FIT,
        json!({
            "a": "f1",
            "b": f4,
            "declared": 0.05,
            "tolerance": 0.01
        }),
    );

    save_session_via_doc_save(&registry, &mut session, dir, "flanged_coupling.cadio")
}

pub(super) fn rect_constraints_centered(width: f64, height: f64) -> Value {
    json!([
        {"kind": "fixed", "vertex": 0, "x": -0.5 * width, "y": -0.5 * height},
        {"kind": "horizontal", "segment": 0},
        {"kind": "vertical", "segment": 1},
        {"kind": "horizontal", "segment": 2},
        {"kind": "vertical", "segment": 3},
        {"kind": "distance", "a": 0, "b": 1, "value": width},
        {"kind": "distance", "a": 1, "b": 2, "value": height},
    ])
}

pub(super) fn build_enclosure_shell_document(dir: &Path) -> String {
    let registry = strict_registry();
    let mut session = Session::new();
    session.set_name("Electronics Enclosure Shell".to_owned());

    // f1: Parametric outer enclosure blank (100 x 65 x 30 mm) driven by constraints
    let f1 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": [[-48.0, -31.0], [49.0, -33.0], [51.0, 32.0], [-49.0, 33.5]],
            "below": 15.0,
            "above": 15.0,
            "name": "Enclosure Blank"
        }),
    )["id"]
        .as_str()
        .expect("f1 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_constraints",
        json!({
            "id": f1,
            "constraints": rect_constraints_centered(100.0, 65.0),
        }),
    );

    // f2: Hollowed enclosure housing (2.5 mm wall and floor, open on top)
    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::SHELL,
        json!({
            "id": f1,
            "wall": 2.5,
            "open": "top"
        }),
    );

    // f3: Corner-filleted enclosure lid (100 x 65 x 3.0 mm, R4 corners), placed as f5
    let f3 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": [[-48.0, -31.0], [49.0, -33.0], [51.0, 32.0], [-49.0, 33.5]],
            "below": 1.5,
            "above": 1.5,
            "name": "Enclosure Lid"
        }),
    )["id"]
        .as_str()
        .expect("f3 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_constraints",
        json!({
            "id": f3,
            "constraints": rect_constraints_centered(100.0, 65.0),
        }),
    );

    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::FILLET,
        json!({
            "id": f3,
            "radius": 4.0
        }),
    );

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f3, "hidden": true }),
    );

    // f4: Internal PCB M3 standoff boss (8 x 8 x 6 mm with Ø3.2 mm bore), placed 4x on 80 x 45 mm pattern
    let f4 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({
            "width": 8.0,
            "height": 8.0,
            "below": 3.0,
            "above": 3.0,
            "name": "PCB Standoff M3"
        }),
    )["id"]
        .as_str()
        .expect("f4 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({
            "id": f4,
            "radius": 1.6
        }),
    );

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f4, "hidden": true }),
    );

    let mut call = |cmd, params| call_strict(&registry, &mut session, cmd, params);
    // Build all definitions before instancing. A solved lid cannot supply
    // the local layout of the post definition in the part DSL.
    call(
        "doc.place",
        json!({"id":"f2","x":0.,"y":0.,"z":0.,"spin":0.,"tilt":0.,"roll":0.}),
    );
    call(
        "doc.occurrence",
        json!({"definition":f3,"quantity":1,"x":0.,"y":0.,"z":16.5,"spin":0.,"tilt":0.,"roll":0.}),
    );

    for (x, y) in [(40.0, 22.5), (-40.0, 22.5), (-40.0, -22.5), (40.0, -22.5)] {
        call(
            "doc.occurrence",
            json!({
                "definition": f4,
                "x": x,
                "y": y,
                "z": -9.5,
                "spin": 0.0,
                "tilt": 0.0,
                "roll": 0.0,
                "quantity": 1
            }),
        );
    }

    call("doc.set_parameter", json!({"name":"wall","expr":"2.5"}));
    call(
        "doc.bind_parameter",
        json!({"target":"h3.wall","expr":"wall"}),
    );
    for h in 13..=16 {
        call(
            "doc.bind_parameter",
            json!({"target":format!("h{h}.z"),"expr":"wall - 12"}),
        );
    }
    for partner in ["f5", "f6", "f7", "f8", "f9"] {
        call(
            "doc.fit",
            json!({"a":"f2","b":partner,"declared":0.,"tolerance":0.001}),
        );
    }
    let anchor = |entity: &str| {
        json!({
            "entity":entity,"label":"center","origin":[0.,0.,0.],
            "normal":[0.,0.,1.],"ref_axis":[1.,0.,0.]
        })
    };
    call(
        "doc.mate",
        json!({
            "id":"lid_axis","parent":anchor("f2"),"child":anchor("f5"),
            "kind":{"kind":"slider","offset":16.5}
        }),
    );
    save_session_via_doc_save(&registry, &mut session, dir, "enclosure_shell.cadio")
}
