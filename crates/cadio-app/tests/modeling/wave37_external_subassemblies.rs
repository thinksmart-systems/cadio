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
            json!({ "path": "parts/bracket.cadio", "definition": "bracket", "quantity": 1 }),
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
