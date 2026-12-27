//! Wave 37 Stage 1 external sub-assemblies: `doc.link_component`, `doc.reload_links`, and nested
//! cross-file composition.
//!
//! 1. A three-level project — root `.cadio` -> external sub-assembly `.cadio` -> external part
//!    `.cadio` and external `.step` part — links, saves, replays and rebuilds the same model.
//! 2. A document with no links keeps a byte-identical `to_text()` and SHA-256 `digest()`, so every
//!    legacy `.cadio` file still round-trips exactly.
//! 3. `observe.bom` multiplies quantities down the link chain and names the file each part is read
//!    from.
//! 4. Editing a leaf part on disk and running `doc.reload_links` re-attaches a mated face through
//!    `BRepScope` + `! anchor`, and the bill and the clash check stay consistent.
//! 5. A `A -> B -> A` link cycle and an escaping path (`../` or `/abs`) are both refused by name.
//!
//! Every file is created in a temporary directory: nothing here is written inside the repository.

use std::path::PathBuf;

use cadio_app::session::brep_scope::RebindMethod;
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_model::{Document, DocumentError, SourceError, SourcePath};
use serde_json::{Value, json};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let dir =
            std::env::temp_dir().join(format!("cadio-w37-{tag}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create temp parent");
        }
        path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn dispatch(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .unwrap_or_else(|error| panic!("`{id}` failed: {error}"))
        .result
}

fn refuse(registry: &Registry, session: &mut Session, id: &str, params: Value) -> String {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .err()
        .unwrap_or_else(|| panic!("`{id}` had to refuse and did not"))
        .to_string()
}

/// A document holding one box of `width` × `height` × `depth`, saved at `path`.
fn write_part(dir: &TempDirGuard, name: &str, width: f64, depth: f64) -> PathBuf {
    let registry = strict_registry();
    let mut session = Session::new();
    dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({
            "name": name.replace(['/', '.'], "_"),
            "width": width,
            "height": 10.0,
            "below": depth * 0.5,
            "above": depth * 0.5,
        }),
    );
    let path = dir.path(name);
    dispatch(
        &registry,
        &mut session,
        "doc.save",
        json!({ "path": path.to_string_lossy() }),
    );
    path
}

/// Save `session` at `path` first: a link resolves beside the file its document lives in.
fn save_before_linking(registry: &Registry, session: &mut Session, path: &std::path::Path) {
    dispatch(
        registry,
        session,
        "doc.save",
        json!({ "path": path.to_string_lossy() }),
    );
}

fn body_of(session: &Session, id: &str) -> cadio_model::Body {
    session
        .features()
        .iter()
        .find(|feature| feature.id == id)
        .and_then(|feature| feature.body.as_ref())
        .map(|body| body.as_ref().clone())
        .unwrap_or_else(|| panic!("feature `{id}` has no body"))
}

fn face_id_by_normal(session: &Session, feature: &str, normal: [f64; 3]) -> u64 {
    let body = body_of(session, feature);
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(cadio_model::SurfaceDef::Plane {
                normal: surface, ..
            }) = body.surface(face.surface)
            else {
                continue;
            };
            let sense = if matches!(face.sense, cadio_model::Sense::Forward) {
                1.0
            } else {
                -1.0
            };
            let facing = [surface.x * sense, surface.y * sense, surface.z * sense];
            if (0..3).all(|axis| (facing[axis] - normal[axis]).abs() < 1e-9) {
                return face.id.value();
            }
        }
    }
    panic!("no face on `{feature}` faces {normal:?}");
}

#[test]
fn a_three_level_cross_file_assembly_links_saves_and_replays_the_same_model() {
    let tmp = TempDirGuard::new("nested");
    // Level 3: two leaf parts, one written as a document and one written as STEP.
    let spacer = write_part(&tmp, "parts/spacer.cadio", 20.0, 5.0);
    let pin = write_part(&tmp, "parts/pin.cadio", 6.0, 12.0);

    let registry = strict_registry();
    let pin_session_source = {
        let mut source = Session::new();
        dispatch(
            &registry,
            &mut source,
            "doc.open",
            json!({ "path": pin.to_string_lossy() }),
        );
        source
    };
    let pin_body = pin_session_source
        .features()
        .iter()
        .find_map(|feature| feature.body.as_ref().map(|body| body.as_ref().clone()))
        .expect("the pin part has a body");
    let step_path = tmp.path("parts/pin.step");
    std::fs::write(
        &step_path,
        cadio_exchange::step_text(&pin_body, cadio_model::Unit::Millimetre).expect("write STEP"),
    )
    .expect("write STEP file");

    // Level 2: an external sub-assembly that links both leaf parts.
    let sub_path = tmp.path("sub/clamp.cadio");
    {
        let mut sub = Session::new();
        save_before_linking(&registry, &mut sub, &sub_path);
        // This document is one file of a project rooted at the folder above it, which is what
        // lets its links reach `../parts`: the boundary a link may not cross is the project's.
        sub.set_link_root(Some(tmp.0.clone()));
        dispatch(
            &registry,
            &mut sub,
            cadio_model::commands::LINK_COMPONENT,
            json!({ "path": "../parts/spacer.cadio", "definition": "spacer", "place": true }),
        );
        dispatch(
            &registry,
            &mut sub,
            cadio_model::commands::LINK_COMPONENT,
            json!({ "path": "../parts/pin.step", "definition": "pin", "place": true, "x": 30.0 }),
        );
        dispatch(
            &registry,
            &mut sub,
            "doc.save",
            json!({ "path": sub_path.to_string_lossy() }),
        );
    }

    // Level 1: the root document links the sub-assembly twice, as two placements.
    let root_path = tmp.path("root.cadio");
    let mut root = Session::new();
    save_before_linking(&registry, &mut root, &root_path);
    let linked = dispatch(
        &registry,
        &mut root,
        cadio_model::commands::LINK_COMPONENT,
        json!({
            "path": "sub/clamp.cadio",
            "definition": "clamp",
            "place": true,
            "x": 0.0,
            "quantity": 2,
        }),
    );
    assert_eq!(linked["definition"], json!("clamp"));
    assert!(
        linked["definitions"]
            .as_array()
            .expect("definitions")
            .iter()
            .any(|id| id == &json!("clamp/spacer/f1")),
        "the nested part keeps its file's identity under the link: {linked}"
    );
    assert!(
        linked["definitions"]
            .as_array()
            .expect("definitions")
            .iter()
            .any(|id| id == &json!("clamp/pin")),
        "the nested STEP part is a definition too: {linked}"
    );
    let mut centers: Vec<_> = root
        .scene()
        .iter()
        .filter(|e| e.visible)
        .map(|entity| entity.bounds().unwrap().center().x.round() as i32)
        .collect();
    centers.sort();
    assert_eq!(centers, [0, 30], "both leaf placements are in the viewport");
    let bill = dispatch(&registry, &mut root, "observe.bom", json!({}));
    assert_eq!(bill.as_array().unwrap().len(), 2);
    assert!(
        bill.as_array()
            .unwrap()
            .iter()
            .all(|row| row["quantity"] == 2)
    );
    dispatch(
        &registry,
        &mut root,
        "doc.save",
        json!({ "path": root_path.to_string_lossy() }),
    );

    // The saved text states every link relatively, and one `! link` line per definition.
    let text = std::fs::read_to_string(&root_path).expect("read saved root");
    assert!(text.contains("! link clamp "), "{text}");
    assert!(text.contains("\"path\":\"sub/clamp.cadio\""), "{text}");
    assert!(
        !text.contains(&tmp.0.to_string_lossy().to_string()),
        "no absolute path is written: {text}"
    );

    // Replaying the saved document rebuilds the same model.
    let saved = Document::parse(&text).expect("the saved document parses");
    let replayed = program::replay_at(&registry, &saved, root_path.parent())
        .expect("the saved document replays");
    let mut original_ids: Vec<String> = root.features().iter().map(|f| f.id.clone()).collect();
    let mut replayed_ids: Vec<String> = replayed.features().iter().map(|f| f.id.clone()).collect();
    original_ids.sort();
    replayed_ids.sort();
    assert_eq!(
        original_ids, replayed_ids,
        "replay creates the same features"
    );
    for feature in root.features() {
        if let Some(volume) = feature.volume() {
            let other = replayed
                .features()
                .iter()
                .find(|candidate| candidate.id == feature.id)
                .and_then(|candidate| candidate.volume())
                .unwrap_or_default();
            assert!(
                (volume - other).abs() < 1e-6,
                "`{}` replays to the same volume ({volume} vs {other})",
                feature.id
            );
        }
    }

    // Opening the saved root through the registry keeps the links working.
    let mut reopened = Session::new();
    dispatch(
        &registry,
        &mut reopened,
        "doc.open",
        json!({ "path": root_path.to_string_lossy() }),
    );
    assert_eq!(reopened.features().len(), root.features().len());
    let _ = spacer;
}

#[test]
fn a_document_without_links_keeps_byte_identical_text_and_digest() {
    let registry = strict_registry();
    let mut session = Session::new();
    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "plain_box", "width": 12.0, "height": 8.0, "below": 2.0, "above": 2.0 }),
    );
    let id = created["id"].as_str().expect("id").to_owned();
    dispatch(
        &registry,
        &mut session,
        "doc.set_params",
        json!({ "id": id, "params": { "width": 14.0 } }),
    );

    let saved = program::save(&session);
    assert!(saved.links.is_empty());
    let text = saved.to_text();
    assert!(!text.contains("! link "), "no link line is written: {text}");

    // The same document with the empty vehicle cleared writes exactly the same bytes.
    let mut without_links = saved.clone();
    without_links.links.clear();
    assert_eq!(text, without_links.to_text());
    assert_eq!(saved.digest(), without_links.digest());

    let mut parsed = Document::parse(&text).expect("the document parses");
    parsed.links.clear();
    assert_eq!(text, parsed.to_text());
}

#[test]
fn the_bill_multiplies_quantities_through_nested_external_sub_assemblies() {
    let tmp = TempDirGuard::new("bom");
    let _leaf = write_part(&tmp, "parts/bracket.cadio", 10.0, 4.0);
    let sub = {
        let registry = strict_registry();
        let mut session = Session::new();
        let path = tmp.path("sub.cadio");
        save_before_linking(&registry, &mut session, &path);
        dispatch(
            &registry,
            &mut session,
            cadio_model::commands::LINK_COMPONENT,
            json!({ "path": "parts/bracket.cadio", "definition": "bracket", "place": true, "quantity": 1 }),
        );
        dispatch(
            &registry,
            &mut session,
            "doc.save",
            json!({ "path": path.to_string_lossy() }),
        );
        path
    };

    let registry = strict_registry();
    let mut session = Session::new();
    let root = tmp.path("root.cadio");
    save_before_linking(&registry, &mut session, &root);
    dispatch(
        &registry,
        &mut session,
        cadio_model::commands::LINK_COMPONENT,
        json!({ "path": sub.file_name().unwrap().to_string_lossy(), "definition": "sub", "place": true, "quantity": 3 }),
    );
    let rows = dispatch(&registry, &mut session, "observe.bom", json!({}));
    let rows = rows.as_array().expect("bill rows");
    assert_eq!(
        rows.len(),
        1,
        "one leaf part, however deep it is linked: {rows:?}"
    );
    assert_eq!(
        rows[0]["quantity"],
        json!(3),
        "three sub-assemblies of one part: {rows:?}"
    );
    assert_eq!(rows[0]["name"], json!("parts_bracket_cadio"), "{rows:?}");
    assert_eq!(
        rows[0]["source_path"],
        json!("sub.cadio"),
        "the row says which file the part is read from: {rows:?}"
    );
    let volume = rows[0]["volume"].as_f64().unwrap_or_default();
    assert!(volume > 0.0, "the leaf part is measured: {rows:?}");
}

#[test]
fn editing_a_leaf_part_and_reloading_links_rebinds_mated_face_through_brep_scope() {
    let tmp = TempDirGuard::new("reload");
    let leaf = write_part(&tmp, "leaf.cadio", 16.0, 4.0);

    let registry = strict_registry();
    let mut session = Session::new();
    // The document has to be saved first: its links resolve beside the file it lives in.
    let root = tmp.path("root.cadio");
    dispatch(
        &registry,
        &mut session,
        "doc.save",
        json!({ "path": root.to_string_lossy() }),
    );
    session.set_link_root(root.parent().map(std::path::Path::to_path_buf));
    let linked = dispatch(
        &registry,
        &mut session,
        cadio_model::commands::LINK_COMPONENT,
        json!({ "path": "leaf.cadio", "definition": "leaf", "place": true }),
    );
    let definition = linked["definitions"][0]
        .as_str()
        .expect("a definition")
        .to_owned();

    // A face of the linked part is mated to a locally built body, and the reference is recorded.
    let created = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "base", "width": 30.0, "height": 20.0, "below": 1.0, "above": 1.0 }),
    );
    let base = created["id"].as_str().expect("base id").to_owned();
    let leaf_face = face_id_by_normal(&session, &definition, [0.0, 0.0, 1.0]);
    let leaf_face_index = face_id_index(&session, &definition, leaf_face);
    dispatch(
        &registry,
        &mut session,
        "doc.mate_from_picks",
        json!({
            "id": "m_leaf",
            "parent_entity": base,
            "parent_face": 0,
            "child_entity": definition,
            "child_face": leaf_face_index,
            "kind": { "kind": "coincident" },
        }),
    );
    dispatch(
        &registry,
        &mut session,
        "doc.save",
        json!({ "path": root.to_string_lossy() }),
    );
    let saved_text = std::fs::read_to_string(&root).expect("read root");
    assert!(
        saved_text.contains(&format!("! anchor {definition} {leaf_face} ")),
        "the mated face is persisted as an anchor: {saved_text}"
    );
    let before = dispatch(&registry, &mut session, "observe.bom", json!({}));
    let before_volume = before[0]["volume"].as_f64().unwrap_or_default();

    // Change the leaf part on disk: a wider plate is a different face geometry.
    {
        let mut editor = Session::new();
        dispatch(
            &registry,
            &mut editor,
            "doc.open",
            json!({ "path": leaf.to_string_lossy() }),
        );
        let id = editor.features()[0].id.clone();
        dispatch(
            &registry,
            &mut editor,
            "doc.set_params",
            json!({ "id": id, "params": { "width": 26.0 } }),
        );
        dispatch(
            &registry,
            &mut editor,
            "doc.save",
            json!({ "path": leaf.to_string_lossy() }),
        );
    }

    let report = dispatch(
        &registry,
        &mut session,
        cadio_model::commands::RELOAD_LINKS,
        json!({}),
    );
    assert_eq!(
        report["reloaded"].as_array().expect("reloaded").len(),
        1,
        "one link changed and was refreshed: {report}"
    );
    assert!(
        report["failures"].as_array().expect("failures").is_empty(),
        "nothing was refused: {report}"
    );
    let rebinds = report["rebinds"].as_array().expect("rebinds");
    assert!(
        rebinds.iter().any(|record| {
            record["consumer"] == json!("m_leaf")
                && record["target"] == json!(definition)
                && record["method"] == json!(RebindMethod::DirectIdentity.as_str())
                || record["method"] == json!(RebindMethod::SignatureFallback.as_str())
        }) && rebinds
            .iter()
            .all(|record| !record["resolved_ids"].as_array().unwrap().is_empty()),
        "the mated face was re-attached on the reloaded body: {report}"
    );

    let after = dispatch(&registry, &mut session, "observe.bom", json!({}));
    let after_volume = after[0]["volume"].as_f64().unwrap_or_default();
    assert!(
        after_volume > before_volume,
        "the bill measures the edited part ({before_volume} -> {after_volume})"
    );

    // The mate still resolves, so the assembly is not left half-bound.
    let dof = dispatch(&registry, &mut session, "observe.assembly_dof", json!({}));
    assert!(
        dof["mate_count"].as_u64().unwrap_or_default() >= 1,
        "the mate survives the reload: {dof}"
    );

    // A second reload with nothing changed refreshes nothing and refuses nothing.
    let quiet = dispatch(
        &registry,
        &mut session,
        cadio_model::commands::RELOAD_LINKS,
        json!({}),
    );
    assert_eq!(quiet["unchanged"].as_array().expect("unchanged").len(), 1);
    assert!(quiet["failures"].as_array().expect("failures").is_empty());

    // And the clash check still answers with the reloaded geometry.
    let clash = dispatch(
        &registry,
        &mut session,
        "observe.clash",
        json!({ "highlight": false }),
    );
    assert!(
        clash["clashes"].is_array(),
        "the clash check answers: {clash}"
    );

    // A link that no longer reads refuses by name and leaves the document as it was.
    std::fs::write(&leaf, "not a document at all").expect("break the leaf file");
    let broken = refuse(
        &registry,
        &mut session,
        cadio_model::commands::RELOAD_LINKS,
        json!({}),
    );
    assert!(broken.contains("could not be reloaded"), "{broken}");
    assert!(
        session
            .features()
            .iter()
            .any(|feature| feature.id == definition),
        "a refused reload keeps the definitions it had"
    );
}

/// The 0-based face index `doc.mate_from_picks` takes for a face id.
fn face_id_index(session: &Session, feature: &str, face_id: u64) -> usize {
    let body = body_of(session, feature);
    body.shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .position(|face| face.id.value() == face_id)
        .expect("the face is on the body")
}

#[test]
fn a_link_cycle_and_an_escaping_path_are_refused_by_name() {
    let tmp = TempDirGuard::new("refusals");
    let registry = strict_registry();

    // A -> B -> A: two documents that link each other.
    let a = tmp.path("a.cadio");
    let b = tmp.path("b.cadio");
    {
        let mut first = Session::new();
        dispatch(
            &registry,
            &mut first,
            "doc.create_body",
            json!({ "name": "a_box", "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
        );
        dispatch(
            &registry,
            &mut first,
            "doc.save",
            json!({ "path": a.to_string_lossy() }),
        );
    }
    {
        let mut second = Session::new();
        save_before_linking(&registry, &mut second, &b);
        dispatch(
            &registry,
            &mut second,
            "doc.create_body",
            json!({ "name": "b_box", "width": 8.0, "height": 8.0, "below": 2.0, "above": 2.0 }),
        );
        dispatch(
            &registry,
            &mut second,
            cadio_model::commands::LINK_COMPONENT,
            json!({ "path": "a.cadio", "definition": "a" }),
        );
        dispatch(
            &registry,
            &mut second,
            "doc.save",
            json!({ "path": b.to_string_lossy() }),
        );
    }
    // Now edit `a` to link `b`, which links `a`: the graph closes on itself.
    {
        let mut editor = Session::new();
        dispatch(
            &registry,
            &mut editor,
            "doc.open",
            json!({ "path": a.to_string_lossy() }),
        );
        let _ = &editor;
        dispatch(
            &registry,
            &mut editor,
            cadio_model::commands::LINK_COMPONENT,
            json!({ "path": "b.cadio", "definition": "b" }),
        );
        dispatch(
            &registry,
            &mut editor,
            "doc.save",
            json!({ "path": a.to_string_lossy() }),
        );
    }

    let mut cyclic = Session::new();
    save_before_linking(&registry, &mut cyclic, &tmp.path("probe/probe.cadio"));
    cyclic.set_link_root(Some(tmp.0.clone()));
    let cycle = refuse(
        &registry,
        &mut cyclic,
        cadio_model::commands::LINK_COMPONENT,
        json!({ "path": "../a.cadio", "definition": "a" }),
    );
    assert!(
        cycle.contains("cycle") && cycle.contains("a.cadio"),
        "the refusal names the cycle: {cycle}"
    );
    assert!(
        cyclic.features().is_empty(),
        "a refused link creates nothing"
    );

    // A path that climbs out of the project, and one that starts at a root.
    let escapes = refuse(
        &registry,
        &mut cyclic,
        cadio_model::commands::LINK_COMPONENT,
        json!({ "path": "../../elsewhere/part.cadio", "definition": "escape" }),
    );
    assert!(escapes.contains("climbs out"), "{escapes}");
    let absolute = refuse(
        &registry,
        &mut cyclic,
        cadio_model::commands::LINK_COMPONENT,
        json!({ "path": "/tmp/part.cadio", "definition": "abs" }),
    );
    assert!(absolute.contains("absolute path"), "{absolute}");
    assert!(cyclic.features().is_empty(), "nothing was created");

    // The model refuses the same two paths where a document is read, not only where one is made.
    assert!(matches!(
        SourcePath::parse("../.."),
        Err(SourceError::Escapes { .. })
    ));
    assert!(matches!(
        SourcePath::parse("/x.cadio"),
        Err(SourceError::Absolute { .. })
    ));
    assert_eq!(
        SourcePath::parse("./parts//pin.cadio")
            .expect("a relative path")
            .as_str(),
        "parts/pin.cadio",
        "one spelling per file, so a path written twice joins one link"
    );
    let cycle_error = cadio_model::external_cycle(&std::collections::BTreeMap::from([
        ("a".to_owned(), vec!["b".to_owned()]),
        ("b".to_owned(), vec!["a".to_owned()]),
    ]))
    .expect("a cycle is found");
    assert_eq!(cycle_error, vec!["a", "b", "a"]);

    // A malformed `! link` line fails the reader strictly instead of being skipped.
    let broken =
        "# cadio-document 2\n! id d\n! name n\n! units mm\n! link part {\"path\":\"/abs.cadio\"}\n";
    assert!(matches!(
        Document::parse(broken),
        Err(DocumentError::InvalidValue { .. })
    ));
}

fn write_placed_pin(registry: &Registry, path: &std::path::Path, x: f64, quantity: i64, tilt: f64) {
    let mut source = Session::new();
    let body = dispatch(
        registry,
        &mut source,
        "doc.create_body",
        json!({
            "name": "Pin", "width": 4.0, "height": 2.0, "below": 1.0, "above": 1.0
        }),
    );
    dispatch(
        registry,
        &mut source,
        "doc.occurrence",
        json!({
            "definition": body["id"], "x": x, "tilt": tilt, "quantity": quantity
        }),
    );
    save_before_linking(registry, &mut source, path);
}

fn assert_placed_pin(
    registry: &Registry,
    session: &mut Session,
    instance: &Value,
    quantity: i64,
    expected: [f64; 6],
) {
    let bill = dispatch(registry, session, "observe.bom", json!({}));
    assert_eq!(bill.as_array().unwrap().len(), 1, "{bill}");
    assert_eq!(bill[0]["quantity"], json!(quantity), "{bill}");
    let doc = dispatch(registry, session, "observe.document", json!({}));
    let features = doc["features"].as_array().unwrap();
    let feature = features
        .iter()
        .find(|f| &f["id"] == instance)
        .expect("placed leaf");
    assert_eq!(feature["hidden"], false, "a placed leaf must be visible");
    let scene = session.scene();
    let shown: Vec<_> = scene.iter().filter(|entity| entity.visible).collect();
    assert_eq!(shown.len(), 1, "one placed body in the viewport");
    let center = shown[0].bounds().unwrap().center();
    for (actual, want) in [center.x, center.y, center.z].into_iter().zip(expected) {
        assert!(
            (f64::from(actual) - want).abs() < 1e-4,
            "viewport centre {center:?} vs {expected:?}"
        );
    }
    for (axis, value) in ["x", "y", "z", "spin", "tilt", "roll"]
        .into_iter()
        .zip(expected)
    {
        let actual = feature["placement"][axis].as_f64().unwrap();
        assert!((actual - value).abs() < 1e-8, "{axis}: {actual} vs {value}");
    }
}

#[test]
fn a_link_places_source_occurrences_in_its_frame_and_counts_each_factor_once() {
    let tmp = TempDirGuard::new("link-frame");
    let registry = strict_registry();
    let source = tmp.path("pins.cadio");
    write_placed_pin(&registry, &source, 5.0, 3, 0.0);
    let root = tmp.path("root.cadio");
    let mut session = Session::new();
    save_before_linking(&registry, &mut session, &root);
    let linked = dispatch(
        &registry,
        &mut session,
        "doc.link_component",
        json!({
            "path": "pins.cadio", "definition": "tray", "place": true, "x": 100.0, "quantity": 2
        }),
    );
    let instance = &linked["occurrences"][0];
    assert_placed_pin(
        &registry,
        &mut session,
        instance,
        6,
        [105., 0., 0., 0., 0., 0.],
    );
    save_before_linking(&registry, &mut session, &root);
    let mut reopened = Session::new();
    dispatch(&registry, &mut reopened, "doc.open", json!({"path": root}));
    assert_placed_pin(
        &registry,
        &mut reopened,
        instance,
        6,
        [105., 0., 0., 0., 0., 0.],
    );
    write_placed_pin(&registry, &source, 8.0, 4, 0.0);
    let reloaded = dispatch(&registry, &mut reopened, "doc.reload_links", json!({}));
    assert_eq!(reloaded["reloaded"].as_array().unwrap().len(), 1);
    assert_placed_pin(
        &registry,
        &mut reopened,
        instance,
        8,
        [108., 0., 0., 0., 0., 0.],
    );
}

#[test]
fn reloading_geometry_preserves_an_explicit_local_occurrence_placement() {
    let tmp = TempDirGuard::new("link-override");
    let registry = strict_registry();
    let path = tmp.path("pins.cadio");
    let write_source = |width| {
        let mut source = Session::new();
        let body = dispatch(
            &registry,
            &mut source,
            "doc.create_body",
            json!({"name": "Pin", "width": width, "height": 2.0, "below": 1.0, "above": 1.0}),
        );
        dispatch(
            &registry,
            &mut source,
            "doc.occurrence",
            json!({"definition": body["id"], "x": 5.0}),
        );
        save_before_linking(&registry, &mut source, &path);
    };
    write_source(4.0);
    let root = tmp.path("root.cadio");
    let mut session = Session::new();
    save_before_linking(&registry, &mut session, &root);
    let link = dispatch(
        &registry,
        &mut session,
        "doc.link_component",
        json!({"path": "pins.cadio", "definition": "tray", "place": true, "x": 100.0}),
    );
    let instance = &link["occurrences"][0];
    let expected = [117., 3., 0., 0., 30., 0.];
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({"id": instance, "x": 117.0, "y": 3.0, "tilt": 30.0}),
    );
    assert_placed_pin(&registry, &mut session, instance, 1, expected);

    write_source(7.0);
    let reload = dispatch(&registry, &mut session, "doc.reload_links", json!({}));
    assert_eq!(reload["reloaded"].as_array().unwrap().len(), 1);
    assert_placed_pin(&registry, &mut session, instance, 1, expected);
    assert!(
        (cadio_kernel::mass::volume(&body_of(&session, instance.as_str().unwrap())) - 28.0).abs()
            < 1e-8
    );

    save_before_linking(&registry, &mut session, &root);
    let mut reopened = Session::new();
    dispatch(&registry, &mut reopened, "doc.open", json!({"path": root}));
    assert_placed_pin(&registry, &mut reopened, instance, 1, expected);
}

#[test]
fn stacked_links_compose_noncommuting_rotations_and_only_count_placed_parts() {
    let tmp = TempDirGuard::new("rotated-links");
    let registry = strict_registry();
    write_placed_pin(&registry, &tmp.path("pins.cadio"), 5., 3, 90.);
    let tray_path = tmp.path("tray.cadio");
    let mut tray = Session::new();
    save_before_linking(&registry, &mut tray, &tray_path);
    let unplaced = dispatch(
        &registry,
        &mut tray,
        "doc.link_component",
        json!({"path":"pins.cadio","definition":"spare","place":false,"quantity":8}),
    );
    assert_eq!(unplaced["occurrences"], json!([]));
    assert_eq!(
        dispatch(&registry, &mut tray, "observe.bom", json!({})),
        json!([])
    );
    let placed = dispatch(
        &registry,
        &mut tray,
        "doc.link_component",
        json!({"path":"pins.cadio","definition":"pins","place":true,"quantity":2,"x":100.,"spin":90.}),
    );
    // Rz(90) applied after Rx(90) maps local X to Y, Y to Z, and Z to X.
    assert_placed_pin(
        &registry,
        &mut tray,
        &placed["occurrences"][0],
        6,
        [100., 5., 0., 90., 0., 90.],
    );
    let bounds = tray.scene_bounds().unwrap();
    assert_eq!(
        [
            bounds.max.x - bounds.min.x,
            bounds.max.y - bounds.min.y,
            bounds.max.z - bounds.min.z
        ],
        [2., 4., 2.],
        "the long local X edge is along world Y"
    );
    save_before_linking(&registry, &mut tray, &tray_path);
    let mut root = Session::new();
    save_before_linking(&registry, &mut root, &tmp.path("root.cadio"));
    let placed = dispatch(
        &registry,
        &mut root,
        "doc.link_component",
        json!({"path":"tray.cadio","definition":"rack","place":true,"quantity":3,"x":7.,"z":2.}),
    );
    assert_eq!(placed["occurrences"].as_array().unwrap().len(), 1);
    assert_placed_pin(
        &registry,
        &mut root,
        &placed["occurrences"][0],
        18,
        [107., 5., 2., 90., 0., 90.],
    );
    let root_path = tmp.path("root.cadio");
    save_before_linking(&registry, &mut root, &root_path);
    let original_tray = std::fs::read(&tray_path).unwrap();
    write_placed_pin(&registry, &tmp.path("pins.cadio"), 8., 4, 90.);
    assert_eq!(std::fs::read(&tray_path).unwrap(), original_tray);
    let refreshed = dispatch(&registry, &mut root, "doc.reload_links", json!({}));
    assert_eq!(refreshed["reloaded"].as_array().unwrap().len(), 1);
    let expected = [107., 8., 2., 90., 0., 90.];
    assert_placed_pin(
        &registry,
        &mut root,
        &placed["occurrences"][0],
        24,
        expected,
    );
    let mut reopened = Session::new();
    dispatch(
        &registry,
        &mut reopened,
        "doc.open",
        json!({"path":root_path}),
    );
    assert_placed_pin(
        &registry,
        &mut reopened,
        &placed["occurrences"][0],
        24,
        expected,
    );
    assert_eq!(
        dispatch(&registry, &mut root, "doc.reload_links", json!({}))["unchanged"],
        json!(["rack"])
    );
}

#[test]
fn a_single_step_assembly_instance_keeps_its_placement_in_the_link() {
    let tmp = TempDirGuard::new("step-link");
    let registry = strict_registry();
    let mut source = Session::new();
    let body = dispatch(
        &registry,
        &mut source,
        "doc.create_body",
        json!({
            "name":"Pin","width":5.,"height":2.,"below":1.,"above":1.
        }),
    );
    let body = body_of(&source, body["id"].as_str().unwrap());
    let assembly = cadio_exchange::StepExportAssembly {
        name: "Pins".into(),
        unit: cadio_model::Unit::Millimetre,
        parts: vec![cadio_exchange::StepPartSpec {
            name: "Pin".into(),
            body,
            color_rgb: None,
            placements: vec![cadio_model::OccurrencePlacement {
                x: 5.,
                spin: 30.,
                ..Default::default()
            }],
        }],
    };
    cadio_exchange::write_step_assembly(&tmp.path("part.step"), &assembly).unwrap();
    let mut root = Session::new();
    save_before_linking(&registry, &mut root, &tmp.path("root.cadio"));
    let made = dispatch(
        &registry,
        &mut root,
        "doc.link_component",
        json!({"path":"part.step","place":true,"quantity":2,"x":100.,"spin":90.}),
    );
    assert_eq!(made["occurrences"].as_array().unwrap().len(), 1);
    assert_placed_pin(
        &registry,
        &mut root,
        &made["occurrences"][0],
        2,
        [100., 5., 0., 120., 0., 0.],
    );
}

#[test]
fn reloading_refuses_to_substitute_a_different_occurrence_of_the_same_definition() {
    let tmp = TempDirGuard::new("link-identity");
    let registry = strict_registry();
    let path = tmp.path("pins.cadio");
    write_placed_pin(&registry, &path, 5., 3, 0.);
    let mut root = Session::new();
    save_before_linking(&registry, &mut root, &tmp.path("root.cadio"));
    let made = dispatch(
        &registry,
        &mut root,
        "doc.link_component",
        json!({"path":"pins.cadio","place":true,"x":100.,"quantity":2}),
    );
    let mut editor = Session::new();
    dispatch(&registry, &mut editor, "doc.open", json!({"path":path}));
    dispatch(
        &registry,
        &mut editor,
        "doc.set_suppressed",
        json!({"id":"f2","suppressed":true}),
    );
    dispatch(
        &registry,
        &mut editor,
        "doc.occurrence",
        json!({"definition":"f1","x":50.,"quantity":7}),
    );
    save_before_linking(&registry, &mut editor, &path);
    assert!(refuse(&registry, &mut root, "doc.reload_links", json!({})).contains("members"));
    assert_placed_pin(
        &registry,
        &mut root,
        &made["occurrences"][0],
        6,
        [105., 0., 0., 0., 0., 0.],
    );
}

#[test]
fn linking_requires_a_free_definition_identity_and_preserves_existing_instances() {
    let tmp = TempDirGuard::new("unique-links");
    let registry = strict_registry();
    let source = tmp.path("pins.cadio");
    write_placed_pin(&registry, &source, 5., 3, 0.);
    let mut root = Session::new();
    save_before_linking(&registry, &mut root, &tmp.path("root.cadio"));
    let params = |definition: &str, x: f64| {
        json!({
            "path":"pins.cadio", "definition":definition, "place":true, "quantity":2, "x":x,
        })
    };
    let local = dispatch(
        &registry,
        &mut root,
        "doc.create_body",
        json!({
            "name":"Base", "width":1., "height":1., "below":1., "above":1.
        }),
    );
    dispatch(
        &registry,
        &mut root,
        "doc.link_component",
        params("left", 0.),
    );
    let original = dispatch(&registry, &mut root, "observe.document", json!({}));
    let bill = dispatch(&registry, &mut root, "observe.bom", json!({}));
    let (undo, revision) = (root.undo_depth(), root.revision());
    for occupied in ["left", local["id"].as_str().unwrap()] {
        let why = refuse(
            &registry,
            &mut root,
            "doc.link_component",
            params(occupied, 100.),
        );
        assert!(why.contains(occupied), "{why}");
        assert_eq!(
            dispatch(&registry, &mut root, "observe.document", json!({})),
            original
        );
        assert_eq!(
            dispatch(&registry, &mut root, "observe.bom", json!({})),
            bill
        );
        assert_eq!((root.undo_depth(), root.revision()), (undo, revision));
    }
    dispatch(
        &registry,
        &mut root,
        "doc.link_component",
        params("f2", 100.),
    );
    let rows = dispatch(&registry, &mut root, "observe.bom", json!({}));
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert!(rows.as_array().unwrap().iter().all(|r| r["quantity"] == 6));
    let mut centers: Vec<_> = root
        .scene()
        .iter()
        .filter(|e| e.visible)
        .map(|entity| entity.bounds().unwrap().center().x.round() as i32)
        .collect();
    centers.sort();
    assert_eq!(centers, [0, 5, 105]);
    let next = dispatch(
        &registry,
        &mut root,
        "doc.create_body",
        json!({
            "width":1., "height":1., "below":1., "above":1.
        }),
    );
    assert_eq!(next["id"], "f3", "the allocator must skip the link's f2");
    assert_eq!(root.features().iter().filter(|f| f.id == "f2").count(), 1);
}

#[test]
fn step_imports_share_repeated_products_and_preserve_other_products_and_frames() {
    let tmp = TempDirGuard::new("import-products");
    let registry = strict_registry();
    let mut source = Session::new();
    let mut parts = Vec::new();
    for (name, width, angles) in [("Pin", 2., vec![0., 90.]), ("Plate", 10., vec![0.])] {
        let id = dispatch(
            &registry,
            &mut source,
            "doc.create_body",
            json!({
                "name":name, "width":width, "height":2., "below":1., "above":1.
            }),
        );
        parts.push(cadio_exchange::StepPartSpec {
            name: name.into(),
            body: body_of(&source, id["id"].as_str().unwrap()),
            color_rgb: None,
            placements: angles
                .into_iter()
                .map(|roll| cadio_model::OccurrencePlacement {
                    roll,
                    ..Default::default()
                })
                .collect(),
        });
    }
    let path = tmp.path("mixed.step");
    cadio_exchange::write_step_assembly(
        &path,
        &cadio_exchange::StepExportAssembly {
            name: "Mixed".into(),
            unit: cadio_model::Unit::Millimetre,
            parts,
        },
    )
    .unwrap();
    for command in ["doc.import_assembly", "doc.import_subassembly"] {
        let mut session = Session::new();
        let imported = dispatch(&registry, &mut session, command, json!({"path":path}));
        let volumes = |session: &Session| {
            let mut rows: Vec<_> = session
                .features()
                .iter()
                .filter_map(|f| {
                    f.occurrence().map(|_| {
                        (
                            f.volume().unwrap().round() as i64,
                            f.placement.tilt.round() as i64,
                            f.placement.roll.round() as i64,
                        )
                    })
                })
                .collect();
            rows.sort();
            rows
        };
        assert_eq!(
            volumes(&session),
            vec![(8, 0, 0), (8, 0, 90), (40, 0, 0)],
            "{command} {imported}"
        );
        let bill = dispatch(&registry, &mut session, "observe.bom", json!({}));
        let mut qty: Vec<_> = bill
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["quantity"].as_i64().unwrap())
            .collect();
        qty.sort();
        assert_eq!(qty, [1, 2], "{bill}");
        if command == "doc.import_assembly" {
            assert_eq!(imported["instances"], 3);
            assert!((imported["volume"].as_f64().unwrap() - 56.).abs() < 1e-6);
        }
        let parent = tmp.path(&format!("{command}.cadio"));
        save_before_linking(&registry, &mut session, &parent);
        let mut reopened = Session::new();
        dispatch(&registry, &mut reopened, "doc.open", json!({"path":parent}));
        assert_eq!(volumes(&reopened), volumes(&session));
        assert_eq!(
            dispatch(&registry, &mut reopened, "observe.bom", json!({})),
            bill
        );
    }
}

#[test]
fn link_definition_rejects_the_member_separator_before_save_or_reload() {
    let tmp = TempDirGuard::new("link-ownership");
    let registry = strict_registry();
    let kit = tmp.path("kit.cadio");
    let spare = tmp.path("spare.cadio");
    write_placed_pin(&registry, &kit, 5., 3, 0.);
    write_placed_pin(&registry, &spare, 8., 2, 0.);
    let root = tmp.path("root.cadio");
    let mut session = Session::new();
    save_before_linking(&registry, &mut session, &root);
    for (id, path) in [("kit", "kit.cadio"), ("kit-spare", "spare.cadio")] {
        dispatch(
            &registry,
            &mut session,
            "doc.link_component",
            json!({"definition":id,"path":path,"place":true}),
        );
    }
    let revision = session.revision();
    let why = refuse(
        &registry,
        &mut session,
        "doc.link_component",
        json!({"definition":"kit/spare","path":"spare.cadio","place":true}),
    );
    assert!(why.contains("definition identity"), "{why}");
    assert_eq!(session.revision(), revision);
    save_before_linking(&registry, &mut session, &root);
    let mut reopened = Session::new();
    dispatch(&registry, &mut reopened, "doc.open", json!({"path":root}));

    write_placed_pin(&registry, &kit, 11., 4, 0.);
    let result = dispatch(
        &registry,
        &mut reopened,
        "doc.reload_links",
        json!({"definition":"kit"}),
    );
    assert_eq!(result["reloaded"][0]["definition"], "kit");
    assert_eq!(result["reloaded"].as_array().unwrap().len(), 1);

    let links = reopened.linked_components();
    assert_eq!(links.len(), 2);
    for (link, id, count) in [(&links[0], "kit", 4), (&links[1], "kit-spare", 2)] {
        assert_eq!(link.definition, id);
        assert_eq!(link.parts, [format!("{id}/f1")]);
        assert_eq!(link.quantity, count);
    }
    let bill = dispatch(&registry, &mut reopened, "observe.bom", json!({}));
    let quantities: std::collections::BTreeMap<_, _> = bill
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["definition"].as_str().unwrap(),
                row["quantity"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(quantities, [("kit/f1", 4), ("kit-spare/f1", 2)].into());
}

#[test]
fn linked_assembly_keeps_its_document_folder_on_parameter_rebuild() {
    let tmp = TempDirGuard::new("linked-width");
    let leaf = write_part(&tmp, "motor.cadio", 10., 4.);
    let root = tmp.path("assembly.cadio");
    let registry = strict_registry();
    let mut session = Session::new();
    save_before_linking(&registry, &mut session, &root);
    for (id, params) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"above":4,"below":4}),
        ),
        ("doc.set_parameter", json!({"name":"span","expr":"60"})),
        (
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        ),
        (
            "doc.link_component",
            json!({"path":"motor.cadio","definition":"motor","place":true,"x":80}),
        ),
        ("doc.save", json!({"path":root})),
    ] {
        dispatch(&registry, &mut session, id, params);
    }
    let mut opened = Session::new();
    dispatch(&registry, &mut opened, "doc.open", json!({"path":root}));
    let compared = dispatch(&registry, &mut opened, "doc.compare", json!({"path":root}));
    assert_eq!(compared["unchanged"], true);
    let mut recovered = Session::new();
    dispatch(
        &registry,
        &mut recovered,
        "doc.recover",
        json!({"path":root}),
    );
    let text = std::fs::read_to_string(&root).unwrap();
    dispatch(
        &registry,
        &mut recovered,
        "doc.load_text",
        json!({"text":text}),
    );
    assert_eq!(recovered.features(), opened.features());
    let before = opened.undo_depth();
    dispatch(
        &registry,
        &mut opened,
        "doc.set_parameter",
        json!({"name":"span","expr":"70"}),
    );
    assert_eq!(opened.undo_depth(), before + 1);
    assert!((cadio_kernel::mass::volume(&body_of(&opened, "f1")) - 20160.).abs() < 1e-7);
    let motor = opened
        .features()
        .iter()
        .find(|f| f.occurrence().is_some())
        .unwrap();
    assert_eq!(motor.placement.x, 80.);
    assert!((motor.volume().unwrap() - 400.).abs() < 1e-7);
    let revision = opened.revision();
    std::fs::remove_file(leaf).unwrap();
    let error = refuse(
        &registry,
        &mut opened,
        "doc.set_parameter",
        json!({"name":"span","expr":"80"}),
    );
    assert!(error.contains("motor.cadio"), "{error}");
    assert_eq!(opened.revision(), revision);
    assert_eq!(opened.undo_depth(), before + 1);
    assert_eq!(opened.evaluated_parameters()["span"], 70.);
}

#[test]
fn a_unique_step_definition_keeps_its_source_identity_in_a_saved_link() {
    let tmp = TempDirGuard::new("step-source-identity");
    let registry = strict_registry();
    let root = tmp.path("root.cadio");
    let mut session = Session::new();
    std::fs::write(
        tmp.path("plates.step"),
        include_str!("../../../../fixtures/exchange/assembly-two-plates.step"),
    )
    .unwrap();
    save_before_linking(&registry, &mut session, &root);
    dispatch(
        &registry,
        &mut session,
        "doc.link_component",
        json!({"path":"plates.step","definition":"kit","place":true,"quantity":2}),
    );
    save_before_linking(&registry, &mut session, &root);

    let mut reopened = Session::new();
    dispatch(&registry, &mut reopened, "doc.open", json!({"path":root}));
    let bill = dispatch(&registry, &mut reopened, "observe.bom", json!({}));
    // The unique (product, formation, definition) tuple is the persisted
    // source key. Its position in the usage graph cannot rename this part.
    let key = cadio_model::content_digest(b"5:plate0:6:design");
    assert_eq!(bill.as_array().unwrap().len(), 1);
    assert_eq!(bill[0]["definition"], format!("kit/{key}"));
    assert_eq!(bill[0]["quantity"], 4);
}
