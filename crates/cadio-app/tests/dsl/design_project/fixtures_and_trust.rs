use super::buildable_copy;

/// A fixture whose part is a plate cut three times reads as the faces a person sees, not as the
/// cells the boolean left: the notched prism has eight faces and each pocket adds five,
/// and its volume and closure are the same either way.
#[test]
fn a_fixture_part_reads_as_faces_not_cells() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("faces", "panel");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    let body = session
        .features()
        .iter()
        .rev()
        .find_map(|feature| feature.body.as_ref())
        .expect("the composed panel");
    assert_eq!(body.face_count(), 18, "panel with two pockets");
    let top = body.shells[0]
        .faces
        .iter()
        .find(|f| f.loops.len() == 3)
        .expect("both ports share a cap");
    assert_eq!(top.loops.iter().filter(|l| l.internal).count(), 2);
    let volume = cadio_kernel::mass::volume(body);
    assert!(
        (volume - 22_850.0).abs() < 0.5,
        "and the joins change no material: {volume} mm³, which the check reports as 28.33 g"
    );
    cadio_kernel::validate::validate(body).expect("one closed manifold");
    let mesh = cadio_kernel::tessellate::tessellate(body, cadio_model::Tolerance::default())
        .expect("a mesh");
    assert!(
        cadio_kernel::tessellate::is_closed(&mesh),
        "and the mesh closes"
    );
}

/// A shell is a real part, not a kernel function with a test: `fixtures/design/pan` is a box
/// hollowed to a two-millimetre wall with its top open, and the window reads it as 19 392 mm³,
/// 24.05 g, a minimum wall of 2.00 and a closed mesh.
#[test]
fn a_shell_fixture_is_measured_by_the_window() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("shell", "pan");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    let opened = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the project is open");
    let findings = opened.result["findings"].as_array().expect("findings");
    let value_of = |prefix: &str| {
        findings
            .iter()
            .find(|finding| {
                finding["subject"]
                    .as_str()
                    .is_some_and(|subject| subject.starts_with(prefix))
            })
            .and_then(|finding| finding["value"].as_str())
            .map(str::to_owned)
            .unwrap_or_default()
    };
    assert_eq!(
        value_of("mass("),
        "24.05 g",
        "the shell weighs what the check printed: {opened:?}"
    );
    assert!(
        value_of("min_wall(").starts_with("2.00"),
        "and its wall is the two millimetres the source asked for: {opened:?}"
    );

    let body = session
        .features()
        .iter()
        .rev()
        .find(|feature| feature.body.is_some())
        .and_then(|feature| feature.body.as_ref())
        .expect("the part has a body");
    let volume = cadio_kernel::mass::volume(body);
    assert!(
        (volume - 19_392.0).abs() < 0.5,
        "the hollow box is the closed form: {volume} mm³"
    );
    cadio_kernel::validate::validate(body).expect("one closed manifold");
    let mesh = cadio_kernel::tessellate::tessellate(body, cadio_model::Tolerance::default())
        .expect("a mesh");
    assert!(
        cadio_kernel::tessellate::is_closed(&mesh),
        "and the shell exports closed"
    );
}

/// A statement can be added to a real project, not only a number changed: `design.append` writes the
/// statement where a person would have written it, reloads the project, and the check the source
/// declares passes on the part that now has one more step.
#[test]
fn a_statement_can_be_added_to_a_fixture_and_the_check_passes() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("append", "two");
    let before = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");

    // The two boxes are joined into one body: one more statement, written where a person would
    // have written it — after the last feature, before the rules.
    let appended = registry
        .call(
            "design.append",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "two",
                "id": "join",
                "command": "cadio_model::commands::Command::Boolean(cadio_model::commands::BooleanParams { a: \"two/wall\".to_owned(), b: \"two/pad\".to_owned(), operation: \"union\".to_owned(), fuzzy_tolerance: None, tools: Vec::new() })",
            }),
            &mut session,
            &ui,
        )
        .expect("the statement is added");
    assert_eq!(appended.result["changed"], json!(true));

    let after = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    // Exactly one statement was added, and every line the file had is still there in order.
    let added: Vec<&str> = after
        .lines()
        .filter(|line| !before.lines().any(|old| old == *line))
        .collect();
    assert_eq!(added.len(), 1, "one statement added: {added:?}");
    assert!(added[0].contains("feature(\"join\""), "{added:?}");
    assert!(
        after.find(".feature(\"join\")") < after.find(".rule("),
        "the statement goes before the rules:\n{after}"
    );
    assert!(
        before
            .lines()
            .filter(|line| !line.trim().is_empty())
            .all(|line| after.lines().any(|new| new == line)),
        "and nothing else was touched:\n{after}"
    );

    // The check reads the part that now has one more step, and passes.
    let observed = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the project is open");
    assert_eq!(
        observed.result["status"],
        json!("passed"),
        "the check passes on the part with the added statement: {:?}",
        observed.result
    );
    let visible = session
        .features()
        .iter()
        .filter(|feature| !feature.suppressed && feature.body.is_some())
        .count();
    assert_eq!(visible, 1, "the union leaves one body");

    // One undo takes the statement back out, byte for byte.
    registry
        .call("edit.undo", json!({}), &mut session, &ui)
        .expect("the statement is taken back");
    let restored = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(restored, before, "the file is what it was");
}

/// Renaming a part in the window takes its placements, its fit and its qualified references with
/// it: the check still passes, and the finding that names an instance names the new identity.
#[test]
fn renaming_a_part_takes_its_placements_and_fits_with_it() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("rename", "product");
    let before = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let manifest_before = std::fs::read_to_string(dir.join("Cadio.toml")).expect("the manifest");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    registry
        .call(
            "design.rename",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "from": "lid",
                "to": "cover",
            }),
            &mut session,
            &ui,
        )
        .expect("the identity is renamed");

    let after = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert!(
        after.contains("Part::new(\"cover\")") && after.contains(".fit(\"cover\", \"base\""),
        "the definition and the fit moved together:\n{after}"
    );
    assert!(
        !after.contains("\"lid\""),
        "no reference is left behind:\n{after}"
    );

    // The check reads the renamed project, and the fit still measures the same gap per instance.
    let observed = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the project is open");
    assert_eq!(
        observed.result["status"],
        json!("passed"),
        "the renamed project checks: {:?}",
        observed.result
    );
    let instances: Vec<String> = observed.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter_map(|finding| finding["value"].as_str())
        .filter(|value| value.contains("cover"))
        .map(str::to_owned)
        .collect();
    assert!(
        instances
            .iter()
            .any(|value| value.contains("product/pair/cover#1")),
        "the finding names the renamed instance: {instances:?}"
    );

    // The project file names the parts the builder builds, so it moved with the source: a rename
    // that left it behind would leave a project whose builder refuses.
    let manifest_after = std::fs::read_to_string(dir.join("Cadio.toml")).expect("the manifest");
    assert!(
        manifest_after.contains("\"cover\"") && !manifest_after.contains("\"lid\""),
        "the entry list moved too:\n{manifest_after}"
    );

    // And one undo puts both back, byte for byte: a half-restored project would refuse.
    registry
        .call("edit.undo", json!({}), &mut session, &ui)
        .expect("the rename is taken back");
    let restored = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(restored, before, "the source is what it was");
    let manifest_restored = std::fs::read_to_string(dir.join("Cadio.toml")).expect("the manifest");
    assert_eq!(
        manifest_restored, manifest_before,
        "and the project file with it"
    );
}

/// A real project turns from passing to failing on a rule that measures something a person cares
/// about: the pan is 80 mm across, and a 70 mm envelope says so by name.
#[test]
fn an_envelope_rule_turns_a_fixture_from_passing_to_failing() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("envelope", "pan");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let with_rule = |width: f64| {
        source.replace(
            ".rule(Rule::MinWall(mm(1.9)))",
            &format!(
                ".rule(Rule::MinWall(mm(1.9)))\n        .rule(Rule::envelope(mm({width:.1}), mm(80.0), mm(30.0)))"
            ),
        )
    };
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());

    // A pan 80 mm across against a 70 mm envelope: the check fails, and says which way.
    std::fs::write(dir.join("src/lib.rs"), with_rule(70.0)).expect("the rule is written");
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    let failed = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the project is open");
    // A rule that fails is a finding, which is what the status says: run, findings, passed.
    assert_eq!(
        failed.result["status"],
        json!("findings"),
        "{:?}",
        failed.result
    );
    let envelope = failed.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| finding["subject"] == json!("envelope"))
        .expect("the envelope finding");
    assert_eq!(envelope["entity"], json!("pan"), "{envelope}");
    assert_eq!(envelope["outcome"], json!("FAIL"), "{envelope}");
    assert!(
        envelope["value"]
            .as_str()
            .unwrap_or_default()
            .contains("10.00 beyond 70.00 on x"),
        "the finding names the axis and the overage: {envelope}"
    );

    // Widen the envelope and the same part passes: the rule is the thing that changed.
    std::fs::write(dir.join("src/lib.rs"), with_rule(90.0)).expect("the rule is written");
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    let passed = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the project is open");
    assert_eq!(
        passed.result["status"],
        json!("passed"),
        "{:?}",
        passed.result
    );
}

/// The statement a person adds can be a shell: the pad of a two-box part is hollowed from the window,
/// the project reloads, and the check passes on the body that now has one more step.
#[test]
fn a_shell_can_be_added_to_a_fixture_and_the_check_passes() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("shell-append", "two");
    let before = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    registry
        .call(
            "design.append",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "two",
                "id": "hollow",
                "command": "cadio_model::commands::Command::Shell(cadio_model::commands::ShellParams { id: \"two/pad\".to_owned(), wall: 1.5, open: Some(\"top\".to_owned()), ..Default::default() })",
            }),
            &mut session,
            &ui,
        )
        .expect("the shell is added");

    let after = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let added: Vec<&str> = after
        .lines()
        .filter(|line| !before.lines().any(|old| old == *line))
        .collect();
    assert_eq!(added.len(), 1, "one statement added: {added:?}");
    assert!(added[0].contains("feature(\"hollow\""), "{added:?}");
    assert!(
        after.find(".feature(\"hollow\")") < after.find(".rule("),
        "the statement is written before the rules:\n{after}"
    );
    assert!(
        before
            .lines()
            .filter(|line| !line.trim().is_empty())
            .all(|line| after.lines().any(|new| new == line)),
        "and every line the file had is still there:\n{after}"
    );

    let observed = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the project is open");
    assert_eq!(
        observed.result["status"],
        json!("passed"),
        "the hollowed pad still keeps the wall the part declares: {:?}",
        observed.result
    );
    let min_wall = observed.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|subject| subject.starts_with("min_wall("))
        })
        .expect("the wall finding");
    assert!(
        min_wall["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("1.50"),
        "the shell's wall is what the rule measured: {min_wall}"
    );

    // One undo takes the statement back out, byte for byte.
    registry
        .call("edit.undo", json!({}), &mut session, &ui)
        .expect("the statement is taken back");
    let restored = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(restored, before, "the file is what it was");
}

/// The criterion's own case: a shell added to a copy of the pan fixture. The pan is hollowed from its
/// outer box, so shelling that box again is a statement the kernel accepts and the rules still pass —
/// 24.05 g and a 2.00 mm wall, the numbers the fixture already states.
#[test]
fn a_shell_added_to_the_pan_fixture_still_passes_its_check() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("pan-shell", "pan");
    let before = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    registry
        .call(
            "design.append",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "pan",
                "id": "again",
                "command": "cadio_model::commands::Command::Shell(cadio_model::commands::ShellParams { id: \"pan/outer\".to_owned(), wall: 2.0, open: Some(\"top\".to_owned()), ..Default::default() })",
            }),
            &mut session,
            &ui,
        )
        .expect("the shell is added");

    let after = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(
        after.lines().count(),
        before.lines().count() + 1,
        "one line added:\n{after}"
    );
    assert!(
        after.find(".feature(\"again\")") < after.find(".rule("),
        "the statement is written before the rules:\n{after}"
    );

    let observed = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the project is open");
    assert_eq!(
        observed.result["status"],
        json!("passed"),
        "the pan still passes its own check: {:?}",
        observed.result
    );
    let values: Vec<String> = observed.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter_map(|finding| {
            Some(format!(
                "{} {}",
                finding["subject"].as_str()?,
                finding["value"].as_str()?
            ))
        })
        .collect();
    assert!(
        values
            .iter()
            .any(|value| value.contains("min_wall(1.9)") && value.contains("2.00")),
        "the wall is still 2.00: {values:?}"
    );
    assert!(
        values.iter().any(|value| value.contains("24.05 g")),
        "and the mass is still 24.05 g: {values:?}"
    );
    assert!(
        before
            .lines()
            .filter(|line| !line.trim().is_empty())
            .all(|line| after.lines().any(|new| new == line)),
        "and every line the file had is still there:\n{after}"
    );

    // One undo takes the statement back out, byte for byte.
    registry
        .call("edit.undo", json!({}), &mut session, &ui)
        .expect("the statement is taken back");
    let restored = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(restored, before, "the file is what it was");
}

#[test]
fn design_open_refuses_untrusted_builder_until_trusted_and_rechecks_on_change() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("cadio-untrusted-design-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let marker = dir.join("executed.marker");
    let builder_script = dir.join("builder.sh");
    std::fs::write(
        &builder_script,
        format!(
            "#!/bin/sh\ntouch \"{}\"\nif [ \"$1\" = \"emit\" ]; then\n  printf '# cadio-document 2\\n! id untrusted-check\\n! name untrusted-check\\n! units mm\\n'\nelse\n  printf 'status: passed\\n'\nfi\n",
            marker.display()
        ),
    )
    .expect("write builder script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&builder_script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
    }
    let write_manifest = |builder_cmd: &str| {
        std::fs::write(
            dir.join("Cadio.toml"),
            format!(
                "[project]\nname = \"untrusted-check\"\nunits = \"mm\"\n\n[design]\nbuilder = \"{builder_cmd}\"\n"
            ),
        )
        .expect("write manifest");
    };
    write_manifest(&builder_script.display().to_string());

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());

    // 1. Opening without trust_builder: true must refuse and never execute the builder.
    let err = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect_err("untrusted design project must be refused");
    assert!(
        err.to_string().contains("untrusted design project"),
        "expected untrusted refusal, got: {err}"
    );
    assert!(
        !marker.exists(),
        "untrusted builder must not have been executed"
    );

    // 2. Explicitly trusting runs the builder and records trust for this (dir, builder).
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("trusted design project opens");
    assert!(marker.exists(), "trusted builder executed");

    // 3. Reopening the same trusted (dir, builder) succeeds without re-passing trust_builder.
    registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("already-trusted builder reopens");

    // 4. Changing Cadio.toml's builder invalidates trust and refuses again.
    let _ = std::fs::remove_file(&marker);
    write_manifest(&format!("{} --changed", builder_script.display()));
    let err_changed = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect_err("modified builder command must require re-trust");
    assert!(
        err_changed.to_string().contains("untrusted design project"),
        "expected untrusted refusal after builder change, got: {err_changed}"
    );
    assert!(
        !marker.exists(),
        "modified untrusted builder must not have been executed"
    );

    // 5. Stale confirmation prompt (trusted_builder != current Cadio.toml builder) must refuse.
    let err_stale = registry
        .call(
            "design.open",
            json!({
                "path": dir.to_string_lossy(),
                "trust_builder": true,
                "trusted_builder": builder_script.display().to_string(),
            }),
            &mut session,
            &ui,
        )
        .expect_err("stale confirmation trusted_builder must be refused");
    assert!(
        err_stale
            .to_string()
            .contains("builder changed since confirmation prompt"),
        "expected stale confirmation refusal, got: {err_stale}"
    );
    assert!(
        !marker.exists(),
        "stale-confirmed builder must not have been executed"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
