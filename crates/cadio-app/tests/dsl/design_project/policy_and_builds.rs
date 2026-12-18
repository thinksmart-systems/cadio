use super::{buildable_copy, hold_the_builder, its_builder, run_check};

#[test]
fn a_project_with_no_policy_passes_its_own_run() {
    let dir = buildable_copy("policy", "ereader");
    let project = std::fs::read_to_string(dir.join("Cadio.toml")).expect("a project file");
    std::fs::write(
        dir.join("Cadio.toml"),
        project.replace(
            "fail_on   = [\"rule_fail\", \"unallowed_refusal\"]",
            "fail_on   = []",
        ),
    )
    .expect("a policy");

    let (code, stdout, stderr) = run_check(&dir);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(
        stdout.contains("FAIL"),
        "the finding is still reported: {stdout}"
    );
}

#[test]
fn the_manifest_tolerance_is_what_the_check_uses() {
    let dir = buildable_copy("tolerance", "ereader");
    let project = std::fs::read_to_string(dir.join("Cadio.toml")).expect("a project file");
    std::fs::write(
        dir.join("Cadio.toml"),
        project.replace("tolerance = \"1e-6\"", "tolerance = \"0.2\""),
    )
    .expect("a tolerance");

    let (_, stdout, stderr) = run_check(&dir);
    assert!(stdout.contains("tol=0.2"), "{stdout}\n{stderr}");
}

#[test]
fn the_rule_lives_in_the_design_source() {
    let dir = buildable_copy("rule", "ereader");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(dir.join("src/lib.rs"), source.replace("mm(1.3)", "mm(1.1)")).expect("a rule");

    let (code, stdout, stderr) = run_check(&dir);
    assert_eq!(
        code, 0,
        "a 1.1 minimum holds for a 1.2 wall: {stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("min_wall(1.1)") && stdout.contains("ok"),
        "{stdout}"
    );
}

#[test]
fn an_unconfirmed_refusal_fails_a_real_check() {
    let dir = buildable_copy("refused", "refused");
    let (code, stdout, stderr) = run_check(&dir);
    assert_eq!(code, 1, "{stdout}\n{stderr}");
    assert!(stdout.contains("refuse doc.boolean"), "{stdout}");
    assert!(stdout.contains("refused"), "{stdout}");
}

#[test]
fn a_confirmed_refusal_passes_and_keeps_its_reason() {
    let dir = buildable_copy("confirmed", "refused");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        source.replace(
            "        .expect(\"one distinct id\")",
            "        .expect(\"one distinct id\")\n        .allow_refused(\"doc.boolean\", \"the union lands with the replay\")",
        ),
    )
    .expect("a confirmation");

    let (code, stdout, stderr) = run_check(&dir);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(
        stdout.contains("the union lands with the replay"),
        "{stdout}"
    );
}

#[test]
fn a_stale_confirmation_is_reported() {
    let dir = buildable_copy("stale", "ereader");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        source.replace(
            "        .rule(Rule::MinWall(mm(1.3)))",
            "        .allow_refused(\"doc.boolean\", \"kept for an older kernel\")\n        .rule(Rule::MinWall(mm(1.3)))",
        ),
    )
    .expect("a confirmation");

    let (code, stdout, stderr) = run_check(&dir);
    assert_eq!(code, 1, "{stdout}\n{stderr}");
    assert!(stdout.contains("stale"), "{stdout}");
}

/// The project file names what the builder builds; a name it does not build is refused.
#[test]
fn an_entry_the_builder_does_not_build_is_refused() {
    let dir = buildable_copy("entry", "ereader");
    let project = std::fs::read_to_string(dir.join("Cadio.toml")).expect("a project file");
    std::fs::write(
        dir.join("Cadio.toml"),
        project.replace("entry   = [\"frame\"]", "entry   = [\"frame\", \"ghost\"]"),
    )
    .expect("an entry");

    let (code, _, stderr) = run_check(&dir);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("ghost"), "{stderr}");
    assert!(stderr.contains("does not build"), "{stderr}");
}

/// A passing check writes the exports the project names; the answer on stdout stays the
/// report, and the files are named on the log stream.
#[test]
fn a_passing_check_writes_its_exports() {
    let dir = buildable_copy("export", "ereader");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(dir.join("src/lib.rs"), source.replace("mm(1.3)", "mm(1.1)"))
        .expect("a rule that holds");

    let (code, stdout, stderr) = run_check(&dir);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(
        !stdout.contains("wrote"),
        "the answer is the report alone: {stdout}"
    );
    assert!(dir.join("out/frame.stl").is_file(), "{stderr}");
    assert!(dir.join("out/frame.step").is_file(), "{stderr}");
    assert!(stderr.contains("wrote out/frame.stl"), "{stderr}");
}

/// A check that does not pass writes no file, so a shop never receives geometry the rules
/// refused.
#[test]
fn a_failing_check_writes_nothing() {
    let dir = buildable_copy("noexport", "ereader");
    let (code, stdout, _) = run_check(&dir);
    assert_eq!(code, 1, "{stdout}");
    assert!(!dir.join("out").exists(), "no directory, no files");
}

/// Two parts that share space are reported by the check the project runs, and the project's
/// policy decides whether that stops it.
#[test]
fn an_assembly_reports_the_pair_that_overlaps() {
    let dir = buildable_copy("overlap", "assembly");
    let (code, stdout, stderr) = run_check(&dir);
    assert_eq!(code, 1, "{stdout}\n{stderr}");
    assert!(stdout.contains("hit"), "{stdout}");
    assert!(stdout.contains("interference"), "{stdout}");
    assert!(stdout.contains("frame ↔ lid"), "{stdout}");
    assert!(
        !dir.join("out").exists(),
        "a check that does not pass writes no export"
    );

    // The same design with a policy that does not gate on interference passes its own run and
    // still prints the hit.
    let project = std::fs::read_to_string(dir.join("Cadio.toml")).expect("a project file");
    std::fs::write(
        dir.join("Cadio.toml"),
        project.replace(
            "fail_on   = [\"rule_fail\", \"interference\"]",
            "fail_on   = [\"rule_fail\"]",
        ),
    )
    .expect("a policy");
    let (code, stdout, stderr) = run_check(&dir);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(stdout.contains("frame ↔ lid"), "{stdout}");
    assert!(dir.join("out/frame.stl").is_file(), "it exports now");
}

/// A statement the editor appends still compiles: the write-back's own output is a project.
#[test]
fn an_appended_statement_still_compiles() {
    let dir = buildable_copy("appended", "ereader");
    let source = dir.join("src/lib.rs");
    let before = std::fs::read_to_string(&source).expect("the source");
    let appended = cadio_design::append_feature(
        &before,
        "frame",
        "rib",
        "cadio_design::body_command(2.0, 2.0, 0.3, 0.3)",
    )
    .expect("the append");
    std::fs::write(&source, &appended).expect("the appended source");

    // `emit` compiles the project, so a statement that does not compile cannot reach a program.
    let _holding = hold_the_builder();
    let emit = std::process::Command::new("cargo")
        .args([
            "run",
            "-q",
            "--offline",
            "--bin",
            &its_builder(&dir),
            "--",
            "emit",
        ])
        .current_dir(&dir)
        .output()
        .expect("the builder runs");
    let stdout = String::from_utf8_lossy(&emit.stdout);
    let stderr = String::from_utf8_lossy(&emit.stderr);
    assert!(emit.status.success(), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("frame/rib"),
        "the appended record is emitted: {stdout}"
    );
}

/// Two placed parts: the fit is measured where they sit, the export follows the passing gate,
/// and a source edit moves the finding — through the builder and through the window alike.
#[test]
fn a_fit_is_measured_between_placed_parts_and_follows_the_source() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("fit", "fit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(
        out.lines()
            .any(|line| line.starts_with("fit") && line.contains("0.80") && line.ends_with("ok")),
        "{out}"
    );
    assert!(
        dir.join("out/frame.stl").is_file() && dir.join("out/lid.stl").is_file(),
        "a passing check writes the export"
    );

    // The window reads the same answer the builder printed.
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    let fit = opened.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| finding["kind"] == json!("fit"))
        .cloned()
        .expect("a fit row");
    assert!(
        fit["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("0.80 at ")
    );
    assert_eq!(fit["outcome"], json!("ok"));

    // Move the lid to 0.3 from the frame: the gap is out of band.
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(dir.join("src/lib.rs"), source.replace("120.8", "120.3")).expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    assert!(
        out.lines()
            .any(|line| line.starts_with("fit") && line.contains("0.30") && line.ends_with("FAIL")),
        "{out}"
    );

    // The window reads the same failure, from the same source.
    let after_edit = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    let row = after_edit.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| finding["kind"] == json!("fit"))
        .cloned()
        .expect("a fit row");
    assert!(
        row["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("0.30 at "),
        "{:?}",
        row["value"]
    );
    assert_eq!(row["outcome"], json!("FAIL"));

    // Move it over the frame: the parts share material, which is interference as well.
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(dir.join("src/lib.rs"), source.replace("120.3", "119.0")).expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    assert!(
        out.lines()
            .any(|line| line.starts_with("hit") && line.ends_with("FAIL")),
        "a part moved onto another is a hit: {out}"
    );

    let reopened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    assert_eq!(reopened.result["status"], json!("findings"));
    // The window shows the hit the builder printed, not only that there are findings.
    let hit = reopened.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| finding["kind"] == json!("hit"))
        .cloned()
        .expect("a hit row");
    assert_eq!(hit["outcome"], json!("FAIL"));
    assert!(
        hit["entity"].as_str().unwrap_or_default().contains("↔"),
        "{:?}",
        hit["entity"]
    );
}

/// A part whose body is two features composed: the rules answer the composed solid, and
/// deepening the pocket moves the wall finding through the builder and through the window.
#[test]
fn a_composed_part_is_measured_and_its_pocket_flips_the_wall() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("tray", "tray");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(
        out.lines().any(|line| line.starts_with("rule")
            && line.contains("min_wall")
            && line.contains("4.00")),
        "{out}"
    );
    // 120 x 160 x 20 less a 40 x 40 x 16 pocket, at 1.24 g/cm³.
    assert!(
        out.lines()
            .any(|line| line.starts_with("rule") && line.contains("474.21 g")),
        "{out}"
    );
    assert!(
        dir.join("out/tray.stl").is_file(),
        "the export follows the pass"
    );

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["status"], json!("passed"));

    // Deepen the pocket from 6 to 9: the floor is 1 mm, and the wall rule fails.
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        // The pocket's floor moves from 6 below the plate's top to 9 below it.
        source.replace("disc(-40.0, 6.0, 6.0, 11.0)", "disc(-40.0, 6.0, 9.0, 11.0)"),
    )
    .expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    assert!(
        out.lines().any(|line| line.starts_with("rule")
            && line.contains("min_wall")
            && line.contains("1.00")
            && line.ends_with("FAIL")),
        "{out}"
    );
    assert!(
        out.lines()
            .any(|line| line.starts_with("rule") && line.contains("473.79 g")),
        "the composed mass changed with the pocket: {out}"
    );

    let reopened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    let wall = reopened.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| finding["subject"] == json!("min_wall(1.3)"))
        .cloned()
        .expect("a wall row");
    assert_eq!(wall["outcome"], json!("FAIL"));
    assert!(
        wall["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("1.00")
    );
}

/// A plate with a round feature: the boolean closure reads the cylinder, the check measures the
/// composed body, and the export holds it.
#[test]
fn a_round_feature_is_checked_and_exported_end_to_end() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("round", "round");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    // 9600 - 64π for the holed plate, 9600 + 75π - 64π for the bossed and holed one.
    assert!(out.contains("11.65 g"), "{out}");
    assert!(out.contains("11.95 g"), "{out}");
    assert!(
        out.contains("min_wall(1.3)") && out.contains("4.00"),
        "{out}"
    );
    assert!(
        dir.join("out/cover.stl").is_file() && dir.join("out/bracket.stl").is_file(),
        "both parts export"
    );
    assert!(
        dir.join("out/cover.step").is_file() && dir.join("out/bracket.step").is_file(),
        "both parts round-trip through STEP"
    );

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["status"], json!("passed"));
    assert_eq!(opened.result["parts"], json!(["cover", "bracket"]));
}

/// A program of `count` statements, each one its own box, and a rule about the last.
fn long_source(count: usize) -> String {
    let mut source = String::from(
        "//! A long program: one statement per box.\n\nuse cadio_design::{Part, Rule, mm};\n\npub fn frame() -> Part {\n    Part::new(\"frame\")\n",
    );
    for index in 0..count {
        source.push_str(&format!(
            "        .feature(\"box{index}\", cadio_design::body_command({:.1}, 10.0, 1.0, 1.0))\n        .expect(\"one distinct id\")\n",
            10.0 + index as f64
        ));
    }
    source.push_str("        .rule(Rule::MinWall(mm(1.3)))\n}\n");
    source
}

/// A check with its body cache in a directory of its own, so cold and warm are comparable.
fn run_check_with(dir: &std::path::Path, cache: &std::path::Path) -> (i32, String, String) {
    let bin = its_builder(dir);
    let _holding = hold_the_builder();
    let run = std::process::Command::new("cargo")
        .args(["run", "-q", "--offline", "--bin", &bin, "--", "check"])
        .env("CADIO_BODY_CACHE", cache)
        .current_dir(dir)
        .output()
        .expect("the project's builder runs");
    (
        run.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&run.stdout).into_owned(),
        String::from_utf8_lossy(&run.stderr).into_owned(),
    )
}

/// A long program: a warm run answers every statement but the one that changed, and says so.
#[test]
fn a_long_program_rebuilds_one_statement_and_says_so() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("cadio-long-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cadio = env!("CARGO_BIN_EXE_cadio");
    let init = std::process::Command::new(cadio)
        .arg("init")
        .arg(&dir)
        .output()
        .expect("init runs");
    assert!(init.status.success(), "{init:?}");
    std::fs::write(dir.join("src/lib.rs"), long_source(120)).expect("a long program");

    let cache = dir.join("cache");
    let (code, cold, errors) = run_check_with(&dir, &cache);
    assert_eq!(code, 0, "{cold}\n{errors}");
    assert!(errors.contains("built 120 of 120 features"), "{errors}");

    let (_, again, errors) = run_check_with(&dir, &cache);
    assert!(errors.contains("built 0 of 120 features"), "{errors}");
    assert_eq!(again, cold, "a warm run answers the same bytes");

    // The window opens the same program with the same cache.
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "cache": cache.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["status"], json!("passed"));
    assert!(
        opened.result["notes"]
            .as_str()
            .unwrap_or_default()
            .contains("built 0 of 120 features"),
        "the program was built twice above, so the window answers from the cache: {:?}",
        opened.result["notes"]
    );

    // The last statement is edited through the window's own edit command, which is what the
    // pane's number control calls: it replaces one literal and reloads the project.
    let started = std::time::Instant::now();
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "box119",
                // A width no other statement has, so the edit is one statement's own.
                "from": "129.0",
                "to": "129.5",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands and the project reloads");
    let reloaded = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the reloaded project is readable");
    let took = started.elapsed();
    println!(
        "one edited statement, reloaded through the window: {:.3} s",
        took.as_secs_f64()
    );
    assert_eq!(reloaded.result["status"], json!("passed"));
    assert!(
        reloaded.result["notes"]
            .as_str()
            .unwrap_or_default()
            .contains("built 1 of 120 features"),
        "the other 119 are answered: {:?}",
        reloaded.result["notes"]
    );
    // The time is printed and not asserted. The claim this test gates is that one edited statement is
    // rebuilt and the other hundred and nineteen are answered, checked above in the builder's own
    // words; a budget in seconds asserted beside the rest of the suite measures the machine — it read
    // 17.7 s under load against 1.4 s alone — and a relative budget is no better here, because the
    // cache a cold run is compared against is not the cache the window's reload filled.
    let (_, fresh, _) = run_check_with(&dir, &dir.join("cache-fresh"));
    let (_, warm, errors) = run_check_with(&dir, &cache);
    assert_eq!(warm, fresh, "the warm answer is the cold answer");
    // The window's reload above already rebuilt the one edited statement, so this run answers
    // every statement — and still prints the answer a cold build prints.
    assert!(errors.contains("built 0 of 120 features"), "{errors}");
}

/// A panel with two ports and a corner notch: three cuts in a row on one body, measured, and a
/// deeper port flips the wall past the gate so nothing is written.
#[test]
fn a_panel_takes_several_features_in_a_row() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("panel", "panel");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    // 100 x 60 x 4 less 20 x 10 x 2.5, 10 x 10 x 2.5 and a 10 x 10 corner.
    assert!(out.contains("28.33 g"), "{out}");
    assert!(
        out.lines().any(|line| line.starts_with("rule")
            && line.contains("min_wall")
            && line.contains("1.50")),
        "{out}"
    );
    assert!(dir.join("out/panel.stl").is_file() && dir.join("out/panel.step").is_file());

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["status"], json!("passed"));
    assert_eq!(opened.result["parts"], json!(["panel"]));

    // Deepen the slot by half a millimetre: the floor is 1 mm and the wall rule fails.
    std::fs::remove_dir_all(dir.join("out")).expect("the export directory");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        source.replace(
            "rect(25.0, 0.0, 10.0, 10.0, 0.5, 3.0)",
            "rect(25.0, 0.0, 10.0, 10.0, 1.0, 3.0)",
        ),
    )
    .expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    assert!(out.contains("28.27 g"), "{out}");
    assert!(
        out.lines().any(|line| line.starts_with("rule")
            && line.contains("min_wall")
            && line.contains("1.00")
            && line.ends_with("FAIL")),
        "{out}"
    );
    assert!(
        !dir.join("out").exists(),
        "a failing check writes no export"
    );

    let reopened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    assert_eq!(reopened.result["status"], json!("findings"));
}

/// A boss with a recess in its top: the rim lies on the boss's own face, the check measures the
/// body it belongs to, and deepening the recess into the plate is one run of walls.
#[test]
fn a_recess_in_a_boss_opens_on_the_boss_face() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("recess", "recess");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    // 60 x 40 x 6, plus π·100·7 for the boss, less π·36·2 for the recess.
    assert!(out.contains("20.30 g"), "{out}");
    assert!(
        out.lines().any(|line| line.starts_with("rule")
            && line.contains("min_wall")
            && line.contains("4.00")),
        "{out}"
    );
    assert!(dir.join("out/recess.stl").is_file() && dir.join("out/recess.step").is_file());
    let mesh = std::fs::read_to_string(dir.join("out/recess.stl")).expect("the STL");
    let triangles = cadio_exchange::stl::read_ascii(&mesh).expect("the mesh reads back");
    assert!(cadio_kernel::tessellate::is_closed(&triangles));
    let meshed = cadio_kernel::tessellate::mesh_volume(&triangles);
    assert!((meshed - 16372.92).abs() < 1.0, "{meshed}");

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["status"], json!("passed"));

    // Deepen the recess past the plate's own top face: it becomes one run with a wall in the
    // boss and another in the plate, and its closed form is the cylinder from 10 down to 2.
    std::fs::remove_dir_all(dir.join("out")).expect("the export directory");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        source.replace("disc(6.0, 10.0, 2.0, 2.0)", "disc(6.0, 10.0, 8.0, 2.0)"),
    )
    .expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    // 14400 + π·100·7 for the boss, less π·36·8 for the deeper recess.
    assert!(out.contains("19.46 g"), "{out}");
    assert!(
        dir.join("out/recess.stl").is_file(),
        "the deeper one exports"
    );

    let reopened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    assert_eq!(reopened.result["status"], json!("passed"));
}

/// A turned part is measured turned: the fit holds while the lid is square on its frame, and
/// fails once it is turned, through the builder and through the window.
#[test]
fn turning_a_part_changes_the_gap_the_fit_measures() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("turn", "turn");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(
        out.lines()
            .any(|line| line.starts_with("fit") && line.contains("20.00") && line.ends_with("ok")),
        "{out}"
    );
    assert!(dir.join("out/lid.stl").is_file());

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["status"], json!("passed"));

    // Turn the lid forty-five degrees: its corner reaches further than its side did.
    std::fs::remove_dir_all(dir.join("out")).expect("the export directory");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        source.replace(
            "Placement::at(mm(80.0), mm(0.0), mm(0.0))",
            "Placement::at(mm(80.0), mm(0.0), mm(0.0)).turned(45.0)",
        ),
    )
    .expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    assert!(
        out.lines().any(|line| line.starts_with("fit")
            && line.contains("14.64")
            && line.ends_with("FAIL")),
        "{out}"
    );
    assert!(
        !dir.join("out").exists(),
        "a failing check writes no export"
    );

    let reopened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    let fit = reopened.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| finding["kind"] == json!("fit"))
        .cloned()
        .expect("a fit row");
    assert_eq!(fit["outcome"], json!("FAIL"));
    assert!(
        fit["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("14.64 at "),
        "{:?}",
        fit["value"]
    );
}

/// A panel whose outline is arcs and lines: its export is a closed mesh, and a corner radius that
/// makes the outline cross itself is refused by name rather than written.
#[test]
fn a_rounded_panel_exports_a_closed_mesh() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("rounded", "rounded");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(out.contains("28.76 g"), "{out}");
    assert!(
        out.lines().any(|line| line.starts_with("rule")
            && line.contains("min_wall")
            && line.contains("4.00")),
        "{out}"
    );
    assert!(
        dir.join("out/rounded.step").is_file(),
        "the STEP is written"
    );

    let text = std::fs::read_to_string(dir.join("out/rounded.stl")).expect("the STL");
    let triangles = cadio_exchange::stl::read_ascii(&text).expect("the mesh reads back");
    assert!(
        cadio_kernel::tessellate::is_closed(&triangles),
        "the exported mesh is closed"
    );
    // The mass rule printed 28.76 g at 1.24 g/cm³, which is 23193 mm³; the mesh is that to 1%.
    let meshed = cadio_kernel::tessellate::mesh_volume(&triangles);
    assert!(
        (meshed - 28.76 / 0.00124).abs() < 0.01 * (28.76 / 0.00124),
        "mesh volume {meshed}"
    );
    // And the STEP file holds the same body: the exported surface reads back as the solid it is.
    let (read, unit) =
        cadio_exchange::read_step(&dir.join("out/rounded.step")).expect("the STEP reads back");
    assert_eq!(unit, cadio_model::Unit::Millimetre);
    let stepped = cadio_kernel::mass::volume(&read);
    assert!(
        (stepped - meshed).abs() < 0.01 * meshed,
        "the STEP round-trips the volume: {stepped} against {meshed}"
    );

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["status"], json!("passed"));

    // A corner radius past a quarter of the shorter side makes the outline cross itself.
    std::fs::remove_dir_all(dir.join("out")).expect("the export directory");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        source.replace("profile(8.0)", "profile(35.0)"),
    )
    .expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    assert!(out.contains("the profile crosses itself"), "{out}");
    assert!(
        !dir.join("out").exists(),
        "a refused outline writes no export"
    );

    let reopened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    assert_eq!(reopened.result["status"], json!("findings"));
}

/// A bolt hole that opens on a boss's top and runs out of the plate's bottom crosses the plate's
/// top face on the way: one feature, one run, and both the through and the blind variant answer
/// their own closed form.
#[test]
fn a_bolt_hole_through_a_boss_and_the_plate_is_measured() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("flange", "flange");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    // 80 x 60 x 8, plus π·12²·8 for the boss, less π·3²·16 for the hole: 41566.7 mm³.
    assert!(out.contains("51.54 g"), "{out}");
    assert!(
        out.lines().any(|line| line.starts_with("rule")
            && line.contains("min_wall")
            && line.contains("8.00")),
        "{out}"
    );

    let text = std::fs::read_to_string(dir.join("out/flange.stl")).expect("the STL");
    let triangles = cadio_exchange::stl::read_ascii(&text).expect("the mesh reads back");
    assert!(cadio_kernel::tessellate::is_closed(&triangles));
    let meshed = cadio_kernel::tessellate::mesh_volume(&triangles);
    assert!(
        (meshed - 51.54 / 0.00124).abs() < 0.01 * (51.54 / 0.00124),
        "mesh volume {meshed}"
    );

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["status"], json!("passed"));

    // The blind variant: the hole stops inside the boss, so it removes six millimetres instead of
    // sixteen and the closed form is 38400 + 1098π.
    std::fs::remove_dir_all(dir.join("out")).expect("the export directory");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        source.replace("disc(3.0, 0.0, 5.0, 16.0)", "disc(3.0, 11.0, 5.0, 5.0)"),
    )
    .expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert!(out.contains("51.89 g"), "{out}");
    assert!(
        dir.join("out/flange.stl").is_file(),
        "the blind one exports too"
    );

    let reopened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    assert_eq!(reopened.result["status"], json!("passed"));
}

/// A lid stacked above its frame: standing it on its edge closes the gap the fit and the
/// clearance measure, and lowering it onto the frame is interference — all through the builder
/// and the window.
#[test]
fn a_tilted_plate_is_measured_where_it_stands() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("stand", "stand");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    for subject in ["gap(20.00", "clearance(>= 5.00)"] {
        assert!(
            out.lines()
                .any(|line| line.contains(subject) && line.ends_with("ok")),
            "{out}"
        );
    }
    assert!(out.contains("clear  interference"), "{out}");
    assert!(dir.join("out/lid.stl").is_file());

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let opened = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project opens");
    assert_eq!(opened.result["status"], json!("passed"));

    // Stand the lid on its edge: its half-height is its half-depth, so it reaches ten lower.
    std::fs::remove_dir_all(dir.join("out")).expect("the export directory");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        source.replace(
            "Placement::at(mm(0.0), mm(0.0), mm(26.0))",
            "Placement::at(mm(0.0), mm(0.0), mm(26.0)).tilted(90.0)",
        ),
    )
    .expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    for subject in ["gap(20.00", "clearance(>= 5.00)"] {
        assert!(
            out.lines().any(|line| line.contains(subject)
                && line.contains("3.00")
                && line.ends_with("FAIL")),
            "{out}"
        );
    }
    assert!(
        out.contains("clear  interference"),
        "standing on edge keeps their own space: {out}"
    );
    assert!(
        !dir.join("out").exists(),
        "a failing check writes no export"
    );

    // The window reads the same numbers the builder printed: the rows, not only the status.
    let tilted = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    for prefix in ["gap(", "clearance("] {
        let row = tilted.result["findings"]
            .as_array()
            .expect("findings")
            .iter()
            .find(|finding| {
                finding["subject"]
                    .as_str()
                    .is_some_and(|subject| subject.starts_with(prefix))
            })
            .cloned()
            .unwrap_or_else(|| panic!("a {prefix} row"));
        assert_eq!(row["outcome"], json!("FAIL"), "{row:?}");
        assert!(
            row["value"]
                .as_str()
                .unwrap_or_default()
                .starts_with("3.00 at "),
            "{row:?}"
        );
    }

    // Lower it onto the frame: now they share material.
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    std::fs::write(
        dir.join("src/lib.rs"),
        source.replace("mm(26.0)).tilted(90.0)", "mm(20.0)).tilted(90.0)"),
    )
    .expect("an edit");
    let (code, out, err) = run_check(&dir);
    assert_eq!(code, 1, "stdout: {out}\nstderr: {err}");
    assert!(
        out.lines()
            .any(|line| line.starts_with("hit") && line.ends_with("FAIL")),
        "{out}"
    );

    let lowered = registry
        .call(
            "design.open",
            json!({ "path": dir.to_string_lossy(), "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect("the project reopens");
    assert_eq!(lowered.result["status"], json!("findings"));
    let hit = lowered.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| finding["kind"] == json!("hit"))
        .cloned()
        .expect("a hit row");
    assert_eq!(hit["outcome"], json!("FAIL"));
    assert!(hit["entity"].as_str().unwrap_or_default().contains("↔"));
    // The overlap is the exact shared volume the finding states: lowering the lid onto the frame
    // shares 1080 mm³ of it, and the B-Rep intersection measures it rather than a grid estimate.
    assert_eq!(hit["value"], json!("1080.0 mm³ (exact)"), "{hit:?}");
}
