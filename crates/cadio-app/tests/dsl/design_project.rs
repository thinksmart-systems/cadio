//! Opening a design project: the program its builder emits, and the check it answers.

use std::path::Path;

use cadio_app::session::design::{RunStatus, open_with, parse_check};

fn project_and_builder(dir: &Path, check_code: i32) -> String {
    std::fs::write(
        dir.join("Cadio.toml"),
        "[project]\nname = \"ereader\"\nunits = \"mm\"\n[design]\ncrate = \".\"\nentry = [\"frame\"]\n",
    )
    .expect("a project file");
    let program = "\
# cadio-document 2
! id ereader
! name ereader
! units mm
+ frame/wall doc.create_body {\"width\":120.0} @ src/design.rs:4
+ back_cover/wall doc.create_body {\"width\":120.0} @ src/design.rs:9
";
    let answer = "\
# kernel=cadio-kernel 0.4.1  units=mm  tol=0.0000001
rule   min_wall(1.2)          frame                    2.00  ok
rule   mass(<= 180 g)         back_cover                  -  refused
";
    let _ = check_code;
    format!("{program}\u{1}{answer}")
}

#[test]
fn a_project_opens_with_its_parts_and_its_answer() {
    let dir = std::env::temp_dir().join(format!("cadio-project-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch project");
    let bundle = project_and_builder(&dir, 1);

    let builder = |_: &Path, verb: &str| -> Result<(i32, String, String), String> {
        let mut parts = bundle.split('\u{1}');
        let program = parts.next().unwrap_or_default().to_owned();
        let answer = parts.next().unwrap_or_default().to_owned();
        Ok(match verb {
            "emit" => (0, program, String::new()),
            _ => (1, answer, String::new()),
        })
    };

    let project = open_with(&dir, &builder).expect("the project opens");
    assert_eq!(project.parts(), vec!["frame", "back_cover"]);
    assert_eq!(project.status, RunStatus::Findings);
    assert_eq!(project.findings.len(), 2);
    assert_eq!(project.findings[0].entity, "frame");
    assert_eq!(project.findings[0].value, "2.00");
    assert_eq!(project.findings[0].outcome, "ok");
    assert_eq!(project.findings[1].outcome, "refused");
    assert_eq!(
        project.source_of("frame/wall").as_deref(),
        Some("src/design.rs:4")
    );
    assert_eq!(project.manifest.name, "ereader");
}

#[test]
fn a_builder_that_fails_is_a_run_failure_rather_than_a_finding() {
    let dir = std::env::temp_dir().join(format!("cadio-project-fail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch project");
    let bundle = project_and_builder(&dir, 2);
    let builder = |_: &Path, verb: &str| -> Result<(i32, String, String), String> {
        let mut parts = bundle.split('\u{1}');
        let program = parts.next().unwrap_or_default().to_owned();
        let answer = parts.next().unwrap_or_default().to_owned();
        Ok(match verb {
            "emit" => (0, program, "the builder stopped".to_owned()),
            _ => (2, answer, "the builder stopped".to_owned()),
        })
    };
    let project = open_with(&dir, &builder).expect("the program still opens");
    assert_eq!(project.status, RunStatus::RunFailed);
}

#[test]
fn an_emit_that_fails_is_a_run_failure_with_the_builder_s_words() {
    let dir = std::env::temp_dir().join(format!("cadio-project-emit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch project");
    let _ = project_and_builder(&dir, 0);
    let builder = |_: &Path, _: &str| -> Result<(i32, String, String), String> {
        Ok((
            1,
            String::new(),
            "no Cadio.toml in this directory".to_owned(),
        ))
    };
    let project = open_with(&dir, &builder).expect("the window still opens a project");
    assert_eq!(project.status, RunStatus::RunFailed);
    assert_eq!(project.status_word(), "run_failed");
    assert!(
        project.findings[0].value.contains("no Cadio.toml"),
        "{:?}",
        project.findings
    );
}

#[test]
fn the_check_text_reads_back_into_its_columns() {
    let (header, findings) = parse_check(
        "# kernel=k units=mm tol=0.0000001\n\
         rule   min_wall(1.2)          frame                    0.90  FAIL\n",
    );
    assert!(header.starts_with("# kernel=k"));
    assert_eq!(findings[0].kind, "rule");
    assert_eq!(findings[0].subject, "min_wall(1.2)");
    assert_eq!(findings[0].entity, "frame");
    assert_eq!(findings[0].value, "0.90");
    assert_eq!(findings[0].outcome, "FAIL");
}

#[test]
fn the_window_refuses_a_directory_that_holds_no_project() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let error = registry
        .call(
            "design.open",
            json!({"path": "/nonexistent/design", "trust_builder": true }),
            &mut session,
            &ui,
        )
        .expect_err("no project there");
    assert!(error.to_string().contains("Cadio.toml"), "{error}");
}

#[test]
fn changing_one_value_in_the_source_writes_one_statement() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("cadio-edit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch dir");
    let source = dir.join("design.rs");
    let before = "pub fn back_cover() -> Part {\n    Part::new(\"back_cover\")\n        .feature(\"usb\", body_command(9.0, 9.0, 0.6, 0.6))\n}\n";
    std::fs::write(&source, before).expect("a source");

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    let result = registry
        .call(
            "design.edit",
            json!({
                "path": source.to_string_lossy(),
                "part": "back_cover",
                "feature": "usb",
                "from": "9.0",
                "to": "11.0",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    assert_eq!(result.result["changed"], json!(true));

    let after = std::fs::read_to_string(&source).expect("the edited source");
    assert!(
        after.contains("body_command(11.0, 9.0, 0.6, 0.6)"),
        "{after}"
    );
    let changed: Vec<&str> = after
        .lines()
        .zip(before.lines())
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a)
        .collect();
    assert_eq!(changed.len(), 1, "{changed:?}");
}

/// The repository's fixture project opens through the window's own command path: its builder
/// is a crate, so the program and the answer are the project's own.
#[test]
fn the_fixture_project_opens_and_names_the_line_of_a_finding() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("ereader-open", "ereader");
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
        .expect("the fixture project opens");
    assert_eq!(opened.result["parts"], json!(["frame"]));
    assert_eq!(opened.result["status"], json!("findings"));
    assert_eq!(
        opened.result["findings"][0]["value"],
        json!("1.20 at 26/27")
    );
    assert_eq!(opened.result["findings"][0]["outcome"], json!("FAIL"));

    let source = registry
        .call(
            "design.open_source",
            json!({ "part": "frame" }),
            &mut session,
            &ui,
        )
        .expect("the source is known");
    assert_eq!(source.result["source"], json!("src/lib.rs:8"));
}

/// A part builds its own body, and that body is what the check measures.
#[test]
fn a_part_builds_the_body_its_features_declare() {
    let part = cadio_design::Part::new("frame")
        .feature("wall", cadio_design::body_command(120.0, 160.0, 5.0, 5.0))
        .expect("one distinct id");
    let body = part.body().expect("the wall builds");
    assert!((cadio_kernel::mass::volume(&body) - 192000.0).abs() < 1e-6);
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root")
}

/// `cadio init` writes a project that builds: the crate, the project file and the builder.
#[test]
fn an_initialised_project_builds_and_answers_its_check() {
    let dir = std::env::temp_dir().join(format!("cadio-init-build-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let init = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_cadio"))
            .arg("init")
            .arg(&dir)
            .output()
            .expect("init runs")
    };
    let first = init();
    assert!(first.status.success(), "{first:?}");
    assert!(dir.join("Cargo.toml").is_file(), "a project is a crate");
    assert!(!init().status.success(), "a project is not overwritten");

    // The generated project runs its own check, and a finding is what stops it.
    let (code, answer, complaints) = run_check(&dir);
    assert!(
        answer.contains("min_wall(1.3)") && answer.contains("FAIL"),
        "stdout: {answer}\nstderr: {complaints}"
    );
    assert_eq!(code, 1, "{answer}");

    let file = dir.join("Cadio.toml");
    let text = std::fs::read_to_string(&file)
        .unwrap()
        .replace("[\"frame\"]", "[\"frame\", \"ghost\"]");
    std::fs::write(file, format!("{text}\n[configurations.standard]\n")).unwrap();
    for verb in ["emit", "check"] {
        let (code, output, error) = run_builder(&dir, verb);
        assert_eq!(code, 2, "{verb}: {output} {error}");
        assert!(
            output.is_empty() && error.contains("ghost") && error.contains("does not build"),
            "{error}"
        );
    }
}

/// An edit to a real project reloads it, and the finding it changed flips.
#[test]
fn editing_the_fixture_project_flips_its_finding() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let fixture = repo_root().join("fixtures/design/ereader");
    let dir = std::env::temp_dir().join(format!("cadio-fixture-edit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src/bin")).expect("a project tree");
    // A copy with absolute crate paths, so it builds from a temporary directory.
    let manifest = std::fs::read_to_string(fixture.join("Cargo.toml"))
        .expect("the fixture crate")
        // A distinct package name, so the copy's build does not share an artifact with the
        // fixture in the repository.
        .replace(
            "name = \"ereader-design\"",
            "name = \"ereader_design_edit\"",
        )
        .replace(
            "../../../crates/cadio-design",
            &repo_root()
                .join("crates/cadio-design")
                .display()
                .to_string(),
        )
        .replace(
            "../../../crates/cadio-model",
            &repo_root().join("crates/cadio-model").display().to_string(),
        );
    std::fs::write(dir.join("Cargo.toml"), manifest).expect("a crate");
    let workspace_lock = repo_root().join("Cargo.lock");
    if workspace_lock.is_file() {
        let _ = std::fs::copy(&workspace_lock, dir.join("Cargo.lock"));
    }
    std::fs::copy(fixture.join("Cadio.toml"), dir.join("Cadio.toml")).expect("a project file");
    super::write_fresh_source(&fixture, &dir);
    let builder = std::fs::read_to_string(fixture.join("src/bin/design.rs"))
        .expect("the fixture builder")
        .replace("ereader_design::frame()", "ereader_design_edit::frame()");
    own_binary(&dir, "fixture-edit", &builder);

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

    let before = session.design().expect("a project").findings[0].clone();
    assert!(
        before.value.starts_with("1.20"),
        "the wall is 1.2: {before:?}"
    );
    assert_eq!(before.outcome, "FAIL");

    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "wall",
                "from": "0.6",
                "to": "0.75",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands and the project reloads");

    let after = session.design().expect("a project").findings[0].clone();
    assert!(
        after.value.starts_with("1.35"),
        "the wall is 1.35 after the edit: {after:?}"
    );
    assert_eq!(after.outcome, "ok");
}

/// A copy of a fixture project that builds from a temporary directory.
/// Name the copy's builder after the copy, and put the builder there under that name.
///
/// Every fixture declares `builder = "cargo run --bin design --"`, and the app points every project at
/// one build cache on purpose, so one cache holds one `target/debug/design` and cargo's lock covers the
/// build and not the run: two copies therefore hand each other their binaries — a parallel run here saw
/// `pan` missing from a program that was `flange`'s. A copy declares a binary of its own, so the shared
/// cache keeps its one copy of the dependencies and no two copies collide.
fn own_binary(dir: &std::path::Path, tag: &str, builder: &str) {
    let bin = format!("design_{}", tag.replace('-', "_"));
    let file = dir.join("Cadio.toml");
    let project = std::fs::read_to_string(&file).expect("a project file");
    assert!(
        project.contains("--bin design "),
        "the fixture no longer builds a `design` binary: {project}"
    );
    std::fs::write(
        &file,
        project.replace("--bin design ", &format!("--bin {bin} ")),
    )
    .expect("a project file");
    std::fs::write(dir.join("src/bin").join(format!("{bin}.rs")), builder).expect("a builder");
}

/// The app's own lock on the build directory every project shares, so a test that runs a builder
/// itself does not race the window's builds for `target/debug/design`.
fn hold_the_builder() -> Option<cadio_app::session::design::BuilderLock> {
    cadio_app::session::design::shared_build_dir()
        .as_deref()
        .and_then(cadio_app::session::design::BuilderLock::take)
}

/// The builder a project declares, so a test runs the binary the copy built.
fn its_builder(dir: &std::path::Path) -> String {
    let project = std::fs::read_to_string(dir.join("Cadio.toml")).expect("a project file");
    project
        .split("--bin ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or("design")
        .to_owned()
}

fn buildable_copy(tag: &str, fixture: &str) -> std::path::PathBuf {
    let repo = repo_root();
    let source = repo.join("fixtures/design").join(fixture);
    let dir = std::env::temp_dir().join(format!("cadio-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src/bin")).expect("a project tree");

    let crate_name = std::fs::read_to_string(source.join("Cargo.toml"))
        .expect("the fixture crate")
        .lines()
        .find_map(|line| line.strip_prefix("name = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("a package name")
        .to_owned();
    // A package name per copy: two copies of one fixture would otherwise share a build
    // artifact in the target directory, and the second would run the first one's code.
    let package = format!(
        "{}_copy_{}",
        crate_name.replace('-', "_"),
        tag.replace('-', "_")
    );
    let manifest = std::fs::read_to_string(source.join("Cargo.toml"))
        .expect("the fixture crate")
        .replacen(
            &format!("name = \"{crate_name}\""),
            &format!("name = \"{package}\""),
            1,
        )
        .replace(
            "../../../crates/cadio-design",
            &repo.join("crates/cadio-design").display().to_string(),
        )
        .replace(
            "../../../crates/cadio-model",
            &repo.join("crates/cadio-model").display().to_string(),
        );
    std::fs::write(dir.join("Cargo.toml"), manifest).expect("a crate");
    let workspace_lock = repo.join("Cargo.lock");
    if workspace_lock.is_file() {
        let _ = std::fs::copy(&workspace_lock, dir.join("Cargo.lock"));
    }
    std::fs::copy(source.join("Cadio.toml"), dir.join("Cadio.toml")).expect("a project file");
    super::write_fresh_source(&source, &dir);
    let builder = std::fs::read_to_string(source.join("src/bin/design.rs"))
        .expect("the fixture builder")
        .replace(
            &format!("{}::", crate_name.replace('-', "_")),
            &format!("{package}::"),
        );
    own_binary(&dir, tag, &builder);
    dir
}

fn run_check(dir: &std::path::Path) -> (i32, String, String) {
    run_builder(dir, "check")
}

fn run_builder(dir: &Path, verb: &str) -> (i32, String, String) {
    let bin = its_builder(dir);
    let _holding = hold_the_builder();
    let run = std::process::Command::new("cargo")
        .args(["run", "-q", "--offline", "--bin", &bin, "--", verb])
        .current_dir(dir)
        .output()
        .expect("the project's builder runs");
    (
        run.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&run.stdout).into_owned(),
        String::from_utf8_lossy(&run.stderr).into_owned(),
    )
}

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

/// A picked face names the statement it is written in and the number that states it, and editing
/// that number flips the finding — on the picked statement, not on the first one in the part.
#[test]
fn a_picked_face_names_the_statement_and_its_number() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("pick", "ereader");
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

    // The frame's wall is a box: its faces are its four numbers. Find the top one.
    let mut picked = Vec::new();
    for index in 0..6 {
        if let Ok(outcome) = registry.call(
            "design.pick",
            json!({ "entity": "frame/wall", "index": index }),
            &mut session,
            &ui,
        ) {
            picked.push(outcome.result);
        }
    }
    let top = picked
        .iter()
        .find(|pick| pick["parameter"] == json!("above"))
        .cloned()
        .unwrap_or_else(|| panic!("no top face among {picked:?}"));
    assert_eq!(top["part"], json!("frame"));
    assert_eq!(top["source"], json!("src/lib.rs:8"));
    assert!(
        top["statement"]
            .as_str()
            .unwrap_or_default()
            .contains("body_command")
    );
    assert_eq!(top["literal"], json!("0.6"));

    // The statement carries 0.6 twice, so the literal alone cannot say which face it is: the
    // ordinal above can. The fourth number changes, and the third one does not.
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "wall",
                "from": "0.6",
                "nth": 3,
                "to": "0.9",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let after = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the reloaded project");
    let wall = after.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|subject| subject.starts_with("min_wall"))
        })
        .cloned()
        .expect("a wall row");
    assert_eq!(wall["outcome"], json!("ok"), "{wall:?}");
    assert!(
        wall["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("1.50"),
        "{wall:?}"
    );
}

/// A face that is not one of a box's sides says so by name rather than picking a number.
#[test]
fn a_face_that_states_no_number_is_refused_by_name() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("pick-refused", "rounded");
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

    // The panel is a profile: its faces are pieces of an outline, not a box's sides.
    let refused = registry
        .call(
            "design.pick",
            json!({ "entity": "rounded/panel", "index": 0 }),
            &mut session,
            &ui,
        )
        .expect_err("a profile's face states no single number");
    let words = refused.to_string();
    assert!(words.contains("doc.create_profile"), "{words}");

    // And a name the design never wrote is refused too, naming it.
    let unknown = registry
        .call(
            "design.pick",
            json!({ "entity": "rounded/nowhere", "index": 0 }),
            &mut session,
            &ui,
        )
        .expect_err("no such statement");
    assert!(unknown.to_string().contains("rounded/nowhere"));
}

/// A project the window cannot show still opens: the pane has the check's answer, and the reason
/// the viewport is empty is written down rather than guessed at.
#[test]
fn a_program_the_window_cannot_show_says_so() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    // A project file names any builder, so a program may hold a record this build does not have.
    // The pane still opens: the answer is the project's, and the viewport says what failed.
    let dir = buildable_copy("not-shown", "ereader");
    let builder = [
        "fn main() {",
        "    let verb = std::env::args().nth(1).unwrap_or_default();",
        "    match verb.as_str() {",
        "        \"emit\" => {",
        "            print!(\"# cadio-document 2\\n\");",
        "            print!(\"! id hand\\n\");",
        "            print!(\"! name hand\\n\");",
        "            print!(\"! units mm\\n\");",
        "            print!(\"+ part/wall doc.build_a_wall {{\\\"width\\\": 1}}\\n\");",
        "        }",
        "        \"check\" => print!(\"# kernel=cadio-kernel 0.4.1  units=mm  tol=0.000001\\n\"),",
        "        _ => {}",
        "    }",
        "}",
        "",
    ]
    .join("\n");
    // The copy builds its own binary, so the stand-in builder replaces *that* file: writing
    // `design.rs` in a copy whose project file names another binary would change nothing, and the
    // test would pass by reading the builder it meant to replace.
    let named = format!("src/bin/{}.rs", its_builder(&dir));
    std::fs::write(dir.join(named), builder)
        .expect("a builder that writes a record this build lacks");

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
    let notes = opened.result["notes"].as_str().unwrap_or_default();
    assert!(notes.contains("not shown in the viewport"), "{notes}");
    assert!(notes.contains("doc.build_a_wall"), "{notes}");
    assert!(session.features().is_empty(), "nothing was built");

    // And a pick says why there is no face to pick.
    let refused = registry
        .call(
            "design.pick",
            json!({ "entity": "part/wall", "index": 0 }),
            &mut session,
            &ui,
        )
        .expect_err("nothing is shown");
    let words = refused.to_string();
    assert!(words.contains("no face to pick"), "{words}");
}

/// A design whose own build is refused opens with the answer and no geometry: the refusal is the
/// check's, and the viewport has nothing to draw rather than a guess.
#[test]
fn a_design_that_refuses_opens_with_its_answer_and_no_geometry() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("refused-open", "refused");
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
    assert_eq!(opened.result["parts"], json!(["lid"]));
    assert!(
        session.features().is_empty(),
        "a refused design emits no record, so there is no body"
    );
    let refused = registry
        .call(
            "design.pick",
            json!({ "entity": "lid/panel", "index": 0 }),
            &mut session,
            &ui,
        )
        .expect_err("there is no statement to pick");
    assert!(refused.to_string().contains("no face to pick"), "{refused}");
}

/// Two statements in one part: the picked face names its own, and the edit lands there — the/// Two statements in one part: the picked face names its own, and the edit lands there — the
/// part's first statement is untouched.
#[test]
fn a_picked_face_of_a_later_feature_edits_that_statement() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("two", "two");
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

    // The pad is the part's second statement: its top face is its fourth number.
    let mut top = None;
    for index in 0..6 {
        if let Ok(outcome) = registry.call(
            "design.pick",
            json!({ "entity": "two/pad", "index": index }),
            &mut session,
            &ui,
        ) && outcome.result["parameter"] == json!("above")
        {
            top = Some(outcome.result);
            break;
        }
    }
    let top = top.expect("the pad's top face");
    assert_eq!(top["feature"], json!("two/pad"));
    assert_eq!(top["literal"], json!("3.0"));
    assert_eq!(top["index"], json!(3));

    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "two",
                "feature": "pad",
                "from": "3.0",
                "nth": 3,
                "to": "1.0",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");

    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    assert!(
        source.contains("body_command(60.0, 40.0, 2.0, 2.0)"),
        "the part's first statement is untouched: {source}"
    );
    assert!(
        source.contains("body_command(30.0, 20.0, 1.0, 1.0)"),
        "the pad's own number changed: {source}"
    );
    let after = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the reloaded project");
    let wall = after.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|subject| subject.starts_with("min_wall"))
        })
        .cloned()
        .expect("a wall row");
    assert!(
        wall["value"]
            .as_str()
            .unwrap_or_default()
            .starts_with("2.00"),
        "{wall:?}"
    );
}

/// A wall written `0.6` below and `0.6` above reads the same twice: the faces have to name
/// different numbers, or "point at the top" edits the bottom.
#[test]
fn the_two_faces_of_a_symmetric_wall_name_their_own_numbers() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("symmetric", "ereader");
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

    let mut faces = Vec::new();
    for index in 0..6 {
        if let Ok(outcome) = registry.call(
            "design.pick",
            json!({ "entity": "frame/wall", "index": index }),
            &mut session,
            &ui,
        ) {
            faces.push((
                outcome.result["parameter"].clone(),
                outcome.result["index"].clone(),
            ));
        }
    }
    let index_of = |parameter: &str| {
        faces
            .iter()
            .find(|(name, _)| name == &json!(parameter))
            .map(|(_, index)| index.clone())
            .unwrap_or_else(|| panic!("no {parameter} face among {faces:?}"))
    };
    // Both numbers read 0.6, and the two faces still name different ones: below is the third
    // number of `body_command(120.0, 160.0, 0.6, 0.6)` and above is the fourth.
    assert_eq!(index_of("below"), json!(2), "{faces:?}");
    assert_eq!(index_of("above"), json!(3), "{faces:?}");

    // Editing the bottom's number leaves the top's alone.
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "wall",
                "from": "0.6",
                "nth": 2,
                "to": "0.8",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    assert!(
        source.contains("body_command(120.0, 160.0, 0.8, 0.6)"),
        "the bottom's number changed and the top's did not: {source}"
    );
}

/// A statement the formatter wraps over several lines still names its numbers: the window reads
/// the statement, not the one line it starts on.
#[test]
fn a_wrapped_statement_still_names_its_number() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("wrapped", "two");
    let source = dir.join("src/lib.rs");
    let text = std::fs::read_to_string(&source).expect("a source");
    let wrapped = text.replace(
        r#"        .feature("pad", cadio_design::body_command(30.0, 20.0, 1.0, 3.0))"#,
        r#"        .feature(
            "pad",
            cadio_design::body_command(30.0, 20.0, 1.0, 3.0),
        )"#,
    );
    assert_ne!(wrapped, text, "the copy's pad statement is wrapped");
    std::fs::write(&source, &wrapped).expect("the wrapped source");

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

    let mut faces = Vec::new();
    for index in 0..6 {
        if let Ok(outcome) = registry.call(
            "design.pick",
            json!({ "entity": "two/pad", "index": index }),
            &mut session,
            &ui,
        ) {
            faces.push((
                outcome.result["parameter"].clone(),
                outcome.result["index"].clone(),
            ));
        }
    }
    let top = faces
        .iter()
        .find(|(name, _)| name == &json!("above"))
        .unwrap_or_else(|| panic!("no above face among {faces:?}"));
    assert_eq!(
        top.1,
        json!(3),
        "the fourth number of the statement: {faces:?}"
    );

    registry
        .call(
            "design.edit",
            json!({
                "path": source.to_string_lossy(),
                "part": "two",
                "feature": "pad",
                "from": "3.0",
                "nth": 3,
                "to": "2.5",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let after = std::fs::read_to_string(&source).expect("the source");
    assert!(
        after.contains("body_command(30.0, 20.0, 1.0, 2.5)"),
        "the topped number moved and the other three did not: {after}"
    );
}

/// A part built by body booleans is shown: the viewport holds one body — the one the check
/// measured — rather than nothing, and a face of it names the boolean that made it.
#[test]
fn a_composed_part_is_shown_with_the_body_the_check_measured() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("composed", "flange");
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
    let notes = opened.result["notes"].as_str().unwrap_or_default();
    assert!(
        !notes.contains("not shown in the viewport"),
        "the composed parts are shown: {notes}"
    );

    // One body survives the booleans — the plate with its boss and its bolt hole — and the
    // pieces it was combined from are suppressed, so the viewport is the solid the check
    // measured rather than four overlapping ones.
    let visible: Vec<&cadio_app::session::Feature> = session
        .features()
        .iter()
        .filter(|feature| !feature.suppressed && feature.body.is_some())
        .collect();
    assert_eq!(visible.len(), 1, "{:?}", session.features().len());
    let body = visible[0].body.as_ref().expect("a body");
    // The plate's six sides, the boss's wall and cap, and the hole's wall and its two rings: ten
    // faces of its own, not a placeholder and not the pieces it was combined from.
    assert_eq!(body.face_count(), 10, "the composite has its own faces");
    assert!(!body.edges.is_empty() && !body.vertices.is_empty());

    // And it is the body the check measured: the mass the builder printed is this body's
    // volume at the density the source declares.
    let grams: f64 = opened.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|subject| subject.starts_with("mass("))
        })
        .and_then(|finding| finding["value"].as_str())
        .and_then(|value| value.trim_end_matches(" g").parse().ok())
        .expect("the mass the check printed");
    let measured = cadio_kernel::mass::volume(body) * 0.00124;
    assert!(
        (measured - grams).abs() < 0.01,
        "the viewport's body weighs what the check measured: {measured} against {grams}"
    );

    // Its faces name the statements whose surfaces they lie on, and a face of the hole — a
    // profile's wall — is refused naming the command that built it.
    let mut owners = Vec::new();
    let mut refusals = Vec::new();
    for index in 0..body.face_count() {
        match registry.call(
            "design.pick",
            json!({ "entity": "flange/drilled", "index": index }),
            &mut session,
            &ui,
        ) {
            Ok(outcome) => owners.push(outcome.result["feature"].clone()),
            Err(error) => refusals.push(error.to_string()),
        }
    }
    assert!(
        owners.iter().any(|owner| owner == &json!("flange/plate")),
        "the plate's sides name the plate: {owners:?}"
    );
    assert!(
        refusals
            .iter()
            .any(|words| words.contains("doc.create_profile")),
        "the hole's wall is a profile, named as one: {refusals:?}"
    );
}

/// A face of a composed body names the statement whose surface it lies on: the plate's top face
/// of a part built by booleans is the plate's `above`, and stepping it flips the mass.
#[test]
fn a_face_of_a_composed_body_names_the_statement_it_came_from() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("composed-face", "flange");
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

    let faces = session
        .features()
        .iter()
        .find(|feature| feature.id == "flange/drilled")
        .and_then(|feature| feature.body.as_ref())
        .map(|body| body.face_count())
        .expect("the composed body is shown");
    let mut picked = Vec::new();
    let mut errors = Vec::new();
    for index in 0..faces {
        match registry.call(
            "design.pick",
            json!({ "entity": "flange/drilled", "index": index }),
            &mut session,
            &ui,
        ) {
            Ok(outcome) => picked.push(outcome.result.clone()),
            Err(error) => errors.push(format!("{index}: {error}")),
        }
    }
    // The plate is one of the bodies combined into this one, so its sides name the plate: the
    // top face is `above`, and its statement is the plate's own.
    let top = picked
        .iter()
        .find(|pick| pick["parameter"] == json!("above"))
        .unwrap_or_else(|| panic!("no plate top face among {picked:?}, errors {errors:?}"));
    assert_eq!(top["feature"], json!("flange/plate"), "{top}");
    assert_eq!(top["literal"], json!("4.0"), "{top}");
    assert_eq!(top["index"], json!(3), "{top}");
    let source = top["source"].as_str().unwrap_or_default().to_owned();
    assert!(source.contains("src/lib.rs:"), "{top}");

    // And the number it names is the one an edit changes: the plate thickens, and the mass the
    // check answered no longer holds.
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "flange",
                "feature": "plate",
                "from": "4.0",
                "nth": 3,
                "to": "8.0",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let reloaded = registry
        .call("observe.design", json!({}), &mut session, &ui)
        .expect("the reloaded project is readable");
    let mass = reloaded.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|subject| subject.starts_with("mass("))
        })
        .cloned()
        .expect("a mass finding");
    assert_eq!(mass["outcome"], json!("FAIL"), "{mass}");
    let text = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert!(text.contains("above: 8.0"), "{text}");
}

/// A design that states an assembly: the plate once and the lid twice, both lids where the source
/// says, the bill counted from those placements, and one placement stepped moves one instance.
#[test]
fn an_assembly_is_placed_by_its_source_and_counted_by_its_placements() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("product", "product");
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
    assert_eq!(
        opened.result["status"],
        json!("passed"),
        "{:?}",
        opened.result
    );

    // Two occurrences of the lid, each its own entity, at the two positions the source wrote.
    let placed: Vec<(String, [f64; 3])> = session
        .features()
        .iter()
        .filter_map(|feature| {
            feature.occurrence().map(|occurrence| {
                let at = occurrence.placement;
                (feature.id.clone(), [at.x, at.y, at.z])
            })
        })
        .collect();
    assert_eq!(placed.len(), 3, "one plate and two lids: {placed:?}");
    let lids: Vec<&(String, [f64; 3])> = placed
        .iter()
        .filter(|(id, _)| id.contains("/lid#"))
        .collect();
    assert_eq!(lids.len(), 2, "{placed:?}");
    assert!(
        lids.iter().any(|(_, at)| at[0] < -1.0) && lids.iter().any(|(_, at)| at[0] > 1.0),
        "the two lids are on opposite sides: {placed:?}"
    );

    // The parts themselves are not drawn again at their own coordinates: the viewport holds the
    // instances, which is what the check measured.
    let drawn = session
        .features()
        .iter()
        .filter(|feature| feature.body.is_some() && !feature.suppressed && !feature.hidden)
        .count();
    assert_eq!(drawn, 3, "three instances are drawn");
    let hidden = session
        .features()
        .iter()
        .filter(|feature| feature.hidden)
        .map(|feature| feature.id.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        hidden,
        vec!["base/wall", "lid/wall"],
        "the definitions are hidden, not suppressed"
    );

    // The bill is counted from the placements: one row per definition, quantities summed.
    let bom = registry
        .call("observe.bom", json!({}), &mut session, &ui)
        .expect("a bill");
    let rows = bom.result.as_array().expect("rows");
    let row = |definition: &str| {
        rows.iter()
            .find(|row| row["definition"] == json!(definition))
            .cloned()
            .unwrap_or_else(|| panic!("no row for {definition} among {rows:?}"))
    };
    assert_eq!(row("base/wall")["quantity"], json!(1), "{rows:?}");
    assert_eq!(row("lid/wall")["quantity"], json!(2), "{rows:?}");
    assert_eq!(
        row("lid/wall")["name"],
        json!("lid"),
        "the row is named as the source did"
    );

    // The fit the assembly declared is the check's finding, per instance pair.
    let fits: Vec<&serde_json::Value> = opened.result["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|s| s.starts_with("gap("))
        })
        .collect();
    assert_eq!(fits.len(), 2, "one finding per lid: {fits:?}");
    for fit in &fits {
        assert_eq!(fit["outcome"], json!("ok"), "{fit}");
        assert_eq!(fit["entity"], json!("lid ↔ base"), "{fit}");
        assert!(
            fit["value"].as_str().is_some_and(
                |value| value.contains("product/pair/lid#") && value.contains("product/base#1")
            ),
            "the value names the instances it measured: {fit}"
        );
    }

    // Stepping one lid's placement moves that lid and no other: the second instance keeps its x.
    let source = std::fs::read_to_string(dir.join("src/lib.rs")).expect("a source");
    assert!(source.contains("mm(-60.0), mm(0.0), mm(26.0)"), "{source}");
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "pair",
                "feature": "lid#1",
                "from": "60.0",
                "nth": 0,
                "to": "70.0",
            }),
            &mut session,
            &ui,
        )
        .expect("the placement steps");
    let after: Vec<[f64; 3]> = session
        .features()
        .iter()
        .filter_map(|feature| {
            feature.occurrence().map(|occurrence| {
                let at = occurrence.placement;
                [at.x, at.y, at.z]
            })
        })
        .collect();
    assert!(
        after.iter().any(|at| (at[0] + 70.0).abs() < 1e-9),
        "the stepped lid moved: {after:?}"
    );
    assert!(
        after.iter().any(|at| (at[0] - 60.0).abs() < 1e-9),
        "the other lid did not move: {after:?}"
    );
}

/// A fit's finding points at the statement that declared it, so a person can read the gap where it
/// is written rather than in a part that never said it.
#[test]
fn a_fit_finding_reveals_the_line_that_declared_it() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("fit-line", "product");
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
        .find(|finding| {
            finding["subject"]
                .as_str()
                .is_some_and(|s| s.starts_with("gap("))
        })
        .cloned()
        .expect("a fit finding");
    assert!(
        fit["value"]
            .as_str()
            .is_some_and(|value| value.contains("product/pair/lid#")),
        "the value names the nested instances: {fit}"
    );
    let source = fit["source"].as_str().unwrap_or_default();
    assert!(source.starts_with("src/lib.rs:"), "{fit}");
    let line: usize = source
        .rsplit(':')
        .next()
        .unwrap_or_default()
        .parse()
        .expect("a line");
    let text = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    let written = text.lines().nth(line.saturating_sub(1)).unwrap_or_default();
    assert!(
        written.contains(".fit("),
        "the line declares the fit: {written:?}"
    );
}

/// The document's own undo covers the document, not the file: a source edit stays written after
/// `doc.undo`. The source has its own way back (`design.undo`, and `edit.undo` which prefers it),
/// which is what lets a wall be dragged to a thickness and put back.
#[test]
fn an_undo_does_not_restore_a_source_edit() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("undo-source", "ereader");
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
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "wall",
                "from": "0.6",
                "to": "0.7",
            }),
            &mut session,
            &ui,
        )
        .expect("the rule changes");
    let edited = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert!(
        edited.contains("0.7"),
        "a number on the statement was rewritten"
    );
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("the document's undo runs");
    let after = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert!(
        after.contains("0.7"),
        "the source is not on the document's undo stack, so the edit stands"
    );
}

/// An edit the window makes to a source file can be taken back: the source text before it is kept,
/// and `design.undo` writes it again and reloads. That is what a drag would need to be reversible.
#[test]
fn a_source_edit_can_be_taken_back_by_the_window() {
    use cadio_app::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    let dir = buildable_copy("edit-undo", "ereader");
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
    let before = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    registry
        .call(
            "design.edit",
            json!({
                "path": dir.join("src/lib.rs").to_string_lossy(),
                "part": "frame",
                "feature": "wall",
                "from": "0.6",
                "to": "0.85",
            }),
            &mut session,
            &ui,
        )
        .expect("the edit lands");
    let edited = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert!(edited.contains("0.85"), "the edit is written");
    registry
        .call("design.undo", json!({}), &mut session, &ui)
        .expect("the edit is taken back");
    let restored = std::fs::read_to_string(dir.join("src/lib.rs")).expect("the source");
    assert_eq!(restored, before, "the file is what it was");
}

/// A fixture whose part is a plate cut three times reads as the faces a person sees, not as the
/// cells the boolean left: `panel` merges coplanar boolean cells down to 20 faces in the window,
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
    // The composed body is what the last body-building statement leaves, not the plate it started
    // from: the check measures that one too.
    let feature = session
        .features()
        .iter()
        .rev()
        .find(|feature| feature.body.is_some())
        .expect("the part has a body");
    let body = feature.body.as_ref().expect("a body");
    let faces = body.face_count();
    assert_eq!(
        faces, 20,
        "the panel reads as {faces} faces: the boolean's cells are joined before the window reads \
         them"
    );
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
                "command": "cadio_model::commands::Command::Shell(cadio_model::commands::ShellParams { id: \"two/pad\".to_owned(), wall: 1.5, open: Some(\"top\".to_owned()) })",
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
                "command": "cadio_model::commands::Command::Shell(cadio_model::commands::ShellParams { id: \"pan/outer\".to_owned(), wall: 2.0, open: Some(\"top\".to_owned()) })",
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
