use std::path::{Path, PathBuf};

/// The test owns the temporary builder, not the shared dependency cache.
#[derive(serde::Serialize)]
#[serde(transparent)]
pub(super) struct Fixture {
    dir: PathBuf,
    #[serde(skip)]
    canonical: PathBuf,
    #[serde(skip)]
    bin: String,
}

impl Fixture {
    pub(super) fn new(dir: PathBuf, bin: String) -> Self {
        // Cargo may record either /var or /private/var. Some tests remove the source before Drop.
        Self {
            canonical: dir.canonicalize().expect("fixture directory"),
            dir,
            bin,
        }
    }
}

impl std::ops::Deref for Fixture {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.dir
    }
}

impl AsRef<Path> for Fixture {
    fn as_ref(&self) -> &Path {
        self
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(target) = cadio_app::session::design::shared_build_dir() {
            self.remove_builder(&self.dir.join(target));
        }
        // Direct cargo runs without CARGO_TARGET_DIR use the fixture's local target.
        if std::env::var_os("CARGO_TARGET_DIR").is_none() {
            self.remove_builder(&self.dir.join("target"));
        }
    }
}

impl Fixture {
    fn remove_builder(&self, target: &Path) {
        let output = target.join("debug").join(&self.bin);
        let exe = output.with_extension(std::env::consts::EXE_EXTENSION);
        let dep = output.with_extension("d");
        if dep.is_symlink() || exe.is_symlink() {
            return;
        }
        let Ok(record) = std::fs::read_to_string(&dep) else {
            return;
        };
        // Never unlink another project's binary, even if a path was reused.
        let Some((output, inputs)) = record.lines().next().and_then(|line| line.split_once(": "))
        else {
            return;
        };
        let output = PathBuf::from(output.replace("\\ ", " "));
        if output != exe && exe.canonicalize().as_ref().ok() != Some(&output) {
            return;
        }
        let inputs = format!(" {inputs} ");
        let ours = [&self.dir, &self.canonical].iter().any(|dir| {
            let source = dir.join("src/bin").join(format!("{}.rs", self.bin));
            let source = source.to_string_lossy().replace(' ', "\\ ");
            inputs.contains(&format!(" {source} "))
        });
        if ours && std::fs::remove_file(exe).is_ok() {
            let _ = std::fs::remove_file(dep);
        }
    }
}

#[test]
fn another_projects_builder_is_not_ours_to_remove() {
    let fixture = fixture_copy("foreign");
    let target = fixture.join("mock target");
    let debug = target.join("debug");
    std::fs::create_dir_all(&debug).unwrap();
    let output = debug.join(&fixture.bin);
    let exe = output.with_extension(std::env::consts::EXE_EXTENSION);
    let dep = output.with_extension("d");
    let escaped = exe.to_string_lossy().replace(' ', "\\ ");
    let marker = format!("{escaped}: /other/src/bin/{}.rs\n", fixture.bin);
    std::fs::write(&exe, "unrelated").unwrap();
    std::fs::write(&dep, &marker).unwrap();
    fixture.remove_builder(&target);
    assert_eq!(std::fs::read_to_string(&exe).unwrap(), "unrelated");
    assert_eq!(std::fs::read_to_string(&dep).unwrap(), marker);

    let source = fixture.join(format!("src/bin/{}.rs", fixture.bin));
    let source = source.to_string_lossy().replace(' ', "\\ ");
    std::fs::write(&dep, format!("{escaped}: {source}\n")).unwrap();
    fixture.remove_builder(&target);
    assert!(!exe.exists() && !dep.exists());
    std::fs::remove_dir_all(&*fixture).unwrap();
}

/// A copy of the fixture project that builds, so a test can edit it without touching the
/// repository.
pub(super) fn fixture_copy(tag: &str) -> Fixture {
    fixture_copy_of(tag, "ereader")
}

/// A copy of any fixture project that builds from a temporary directory.
pub(super) fn fixture_copy_of(tag: &str, fixture: &str) -> Fixture {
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
    Fixture::new(dir, bin)
}
