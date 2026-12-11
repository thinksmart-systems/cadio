/// A copy of the fixture project that builds, so a test can edit it without touching the
/// repository.
pub(super) fn fixture_copy(tag: &str) -> std::path::PathBuf {
    fixture_copy_of(tag, "ereader")
}

/// A copy of any fixture project that builds from a temporary directory.
pub(super) fn fixture_copy_of(tag: &str, fixture: &str) -> std::path::PathBuf {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root");
    let source = repo.join("fixtures/design").join(fixture);
    let crate_name = std::fs::read_to_string(source.join("Cargo.toml"))
        .expect("the fixture crate")
        .lines()
        .find_map(|line| line.strip_prefix("name = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("a package name")
        .to_owned();
    // Concurrent test processes also share Cargo's top-level binary path.
    let tag = format!("{tag}-{}", std::process::id());
    let package = format!(
        "{}_pane_{}",
        crate_name.replace('-', "_"),
        tag.replace('-', "_")
    );
    let dir = std::env::temp_dir().join(format!("cadio-pane-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src/bin")).expect("a project tree");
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
    // Every fixture names its builder `design`, and a shared build directory holds one
    // `target/debug/design`: two copies of two fixtures therefore hand each other their binaries — a
    // test here saw `rounded`'s part missing from a program that was `two`'s. A copy builds its own
    // binary, so the shared cache keeps its one copy of the dependencies and no two copies collide.
    let bin = format!("design-{}", tag.replace('_', "-"));
    let project = std::fs::read_to_string(source.join("Cadio.toml"))
        .expect("a project file")
        .replace("--bin design", &format!("--bin {bin}"));
    std::fs::write(dir.join("Cadio.toml"), project).expect("a project file");
    std::fs::write(
        dir.join("src/lib.rs"),
        std::fs::read(source.join("src/lib.rs")).expect("fixture source"),
    )
    .expect("a source");
    let builder = std::fs::read_to_string(source.join("src/bin/design.rs"))
        .expect("the fixture builder")
        .replace(
            &format!("{}::", crate_name.replace('-', "_")),
            &format!("{package}::"),
        );
    std::fs::write(dir.join(format!("src/bin/{bin}.rs")), builder).expect("a builder");
    dir
}
