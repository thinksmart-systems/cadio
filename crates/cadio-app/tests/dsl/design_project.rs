//! Opening a design project: the program its builder emits, and the check it answers.

mod fixtures_and_trust;
mod picking_and_editing;
mod policy_and_builds;

use std::path::{Path, PathBuf};

use crate::design_fixture::Fixture;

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
    let dir = own_binary(dir, "fixture-edit", &builder);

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
fn own_binary(dir: PathBuf, tag: &str, builder: &str) -> Fixture {
    let bin = format!("design_{}_{}", tag.replace('-', "_"), std::process::id());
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
    Fixture::new(dir, bin)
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

fn buildable_copy(tag: &str, fixture: &str) -> Fixture {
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
    own_binary(dir, tag, &builder)
}

#[test]
fn a_temporary_builder_leaves_no_shared_binary() {
    let dir = buildable_copy("cleanup", "ereader");
    let bin = its_builder(&dir);
    let target =
        cadio_app::session::design::shared_build_dir().unwrap_or_else(|| dir.join("target"));
    let output = dir.join(&target).join("debug").join(&bin);
    let exe = output.with_extension(std::env::consts::EXE_EXTENSION);
    let dep = output.with_extension("d");
    let _held = hold_the_builder();
    let run = std::process::Command::new("cargo")
        .args(["run", "-q", "--offline", "--bin", &bin, "--", "emit"])
        .current_dir(&dir)
        .env("CARGO_TARGET_DIR", &target)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(exe.is_file() && dep.is_file());
    drop(dir);
    assert!(!exe.exists() && !dep.exists(), "leaked {}", exe.display());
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
