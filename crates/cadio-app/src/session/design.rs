//! Opening a design project: the program its builder emits, and the check it answers.
//!
//! The window and a headless run take the same path. A project is a `Cadio.toml`, a builder
//! binary that prints the document program, and the same binary's check output. Nothing here
//! re-derives the answer: the check is the project's own, and the window displays it.

use std::path::{Path, PathBuf};
use std::process::Command;

use cadio_design::Manifest;
use cadio_model::Document;

/// One line of the check's answer, as the project printed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingRow {
    pub kind: String,
    pub subject: String,
    pub entity: String,
    pub value: String,
    pub outcome: String,
}

/// What a run of the builder reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStatus {
    /// Every finding holds.
    Passed,
    /// A finding does not hold.
    Findings,
    /// The builder itself failed, so there is no answer.
    RunFailed,
}

impl RunStatus {
    fn from_code(code: i32) -> Self {
        match code {
            0 => RunStatus::Passed,
            1 => RunStatus::Findings,
            _ => RunStatus::RunFailed,
        }
    }
}

/// Why a project could not be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectError {
    pub what: &'static str,
    pub why: String,
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.what, self.why)
    }
}

impl std::error::Error for ProjectError {}

/// A project, opened.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// The directory the project was opened from.
    pub dir: std::path::PathBuf,
    pub manifest: Manifest,
    pub document: Document,
    pub header: String,
    pub findings: Vec<FindingRow>,
    pub status: RunStatus,
    /// What the builder said while it worked: how many features it built, and how many the
    /// body cache answered. A run that reused everything says so here rather than leaving a
    /// reader to guess why it was fast.
    pub notes: String,
    /// Where this project's builder keeps the bodies it has built, when the caller named one.
    /// A reload — an edit, say — keeps it, so an edit costs the statement it changed.
    pub cache: Option<std::path::PathBuf>,
}

impl Project {
    /// The run's status, as one word.
    pub fn status_word(&self) -> &'static str {
        match self.status {
            RunStatus::Passed => "passed",
            RunStatus::Findings => "findings",
            RunStatus::RunFailed => "run_failed",
        }
    }

    /// The parts the program holds, in order, without repeats.
    pub fn parts(&self) -> Vec<String> {
        let mut parts: Vec<String> = Vec::new();
        for record in &self.document.program {
            if let Some((part, _)) = record.id.split_once('/')
                && !parts.iter().any(|seen| seen == part)
            {
                parts.push(part.to_owned());
            }
        }
        parts
    }

    /// The source a record names, if it names one.
    pub fn source_of(&self, record_id: &str) -> Option<String> {
        if let Some(at) = self
            .document
            .program
            .iter()
            .find(|record| record.id == record_id)
            .and_then(|record| record.at.as_ref())
        {
            return Some(at.to_string());
        }
        // A fit's finding names the instances it measured (`lid#1 ↔ base#1`), so the statement
        // that declared it is found by the two definitions those instances are of.
        let (one, other) = record_id.split_once(" ↔ ")?;
        // An instance is a path to a leaf: `product/pair/lid#1` is placed by a statement whose
        // definition is `lid`, so the last segment is what the fit names.
        let definition = |instance: &str| {
            instance
                .trim()
                .split('#')
                .next()
                .unwrap_or(instance)
                .rsplit('/')
                .next()
                .unwrap_or(instance)
                .to_owned()
        };
        let (a, b) = (definition(one), definition(other));
        let same = |record: &cadio_model::Record| {
            let param = |key: &str| record.params.get(key).and_then(serde_json::Value::as_str);
            (param("a") == Some(a.as_str()) && param("b") == Some(b.as_str()))
                || (param("a") == Some(b.as_str()) && param("b") == Some(a.as_str()))
        };
        self.document
            .program
            .iter()
            .filter(|record| record.command == cadio_model::commands::FIT)
            .find(|record| same(record))
            .and_then(|record| record.at.as_ref())
            .map(|at| at.to_string())
    }

    /// The record written at a source line, as its part and feature ids.
    pub fn record_at(&self, file: &str, line: usize) -> Option<(String, String)> {
        let at = self
            .document
            .program
            .iter()
            .find(|record| {
                record
                    .at
                    .as_ref()
                    .is_some_and(|at| at.file == file && at.line as usize == line)
            })
            .and_then(|record| record.at.as_ref())?;
        let record = self
            .document
            .program
            .iter()
            .find(|record| record.at.as_ref() == Some(at))?;
        let (part, feature) = record.id.split_once('/')?;
        Some((part.to_owned(), feature.to_owned()))
    }

    /// The statement written at a source line, as its text.
    ///
    /// A formatter spreads a long statement over several lines, and a number on the second line
    /// is still that statement's number: the pane's controls come from the statement, so a
    /// multi-line call is stepped exactly like a one-line one.
    pub fn statement_at(&self, file: &str, line: usize) -> Option<String> {
        let text = std::fs::read_to_string(self.dir.join(file)).ok()?;
        self.statement_in(file, line, &text).map(str::to_owned)
    }

    /// Resolve the full statement against the same source snapshot that the pane displays.
    pub(crate) fn statement_in<'a>(
        &self,
        file: &str,
        line: usize,
        text: &'a str,
    ) -> Option<&'a str> {
        let (part, feature) = self.record_at(file, line)?;
        let found = cadio_design::locate(text, &part, &feature).ok()?;
        text.get(found.start..found.end)
    }

    /// Where the part's first feature is written, which is the line a finding about the part
    /// points at.
    pub fn source_for_part(&self, part: &str) -> Option<String> {
        self.document
            .program
            .iter()
            .find(|record| record.id.starts_with(&format!("{part}/")))
            .and_then(|record| record.at.as_ref())
            .map(|at| at.to_string())
    }
}

/// How a project's builder binary is invoked.
pub type Builder<'a> = dyn Fn(&Path, &str) -> Result<(i32, String, String), String> + 'a;

/// Open a project in `dir`, running its builder binary.
pub fn open(dir: &Path) -> Result<Project, ProjectError> {
    open_with_cache(dir, None)
}

/// Open a project, telling its builder where to keep the bodies it has already built.
///
/// The cache is derived data and belongs outside the source: a caller that names a directory
/// gets an incremental run, and one that names none gets a build from scratch.
/// The build directory every project shares: the one this process was given, or the app's cache.
///
/// A caller that runs a project's builder itself — a test standing in for the window — takes
/// [`BuilderLock`] on this directory, or it races the window's own builds for `target/debug/design`.
pub fn shared_build_dir() -> Option<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR") {
        return Some(std::path::PathBuf::from(dir));
    }
    cadio_design::Cache::default_location().map(|cache| cache.root().join("target"))
}

/// The right to build and run a project in a build directory that other projects share.
///
/// A build directory holds one `target/debug/design` and every design project names its builder the
/// same, so two builders interleaved — A builds, B builds over it, A runs — make A run B's program.
/// Cargo's own lock covers the build and is released before the program runs, which is exactly the gap
/// this closes. A lock left behind by a builder that was killed costs one wait, not a stuck window.
pub struct BuilderLock {
    path: std::path::PathBuf,
}

impl BuilderLock {
    /// The right to build in `target`, or `None` when the directory cannot be prepared — a builder
    /// that cannot lock still builds, it just cannot promise the artifact is still its own.
    pub fn take(target: &Path) -> Option<Self> {
        let beside = target.parent()?;
        std::fs::create_dir_all(beside).ok()?;
        let path = beside.join(".cadio-builder.lock");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
        loop {
            let opened = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path);
            match opened {
                Ok(_) => return Some(Self { path }),
                Err(_) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                // Nobody gave it up within ten minutes: the builder that held it is gone, and one
                // build nobody else is waiting on is worth more than a window that never opens.
                Err(_) => {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
}

impl Drop for BuilderLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Read a project's `Cadio.toml` without executing its builder, returning `(name, builder)`.
pub fn inspect_builder(dir: &Path) -> Result<(String, String), ProjectError> {
    let file = dir.join("Cadio.toml");
    let manifest_text = std::fs::read_to_string(&file).map_err(|error| ProjectError {
        what: "the project file",
        why: format!("{}: {error}", file.display()),
    })?;
    let manifest = Manifest::parse(&manifest_text).map_err(|error| ProjectError {
        what: "the project file",
        why: error.to_string(),
    })?;
    Ok((manifest.name, manifest.builder))
}

pub fn open_with_cache(dir: &Path, cache: Option<&Path>) -> Result<Project, ProjectError> {
    let (_, builder) = inspect_builder(dir)?;
    open_with_verified_builder(dir, cache, &builder)
}

/// Open a project only if its `Cadio.toml` builder matches the already-verified `expected_builder`,
/// executing that exact verified command without re-reading an untrusted builder string.
pub fn open_with_verified_builder(
    dir: &Path,
    cache: Option<&Path>,
    expected_builder: &str,
) -> Result<Project, ProjectError> {
    // The project says how its builder is invoked, so a fixture can answer without cargo and
    // a real project can use `cargo run --bin design --`.
    let file = dir.join("Cadio.toml");
    let manifest_text = std::fs::read_to_string(&file).map_err(|error| ProjectError {
        what: "the project file",
        why: format!("{}: {error}", file.display()),
    })?;
    let manifest = Manifest::parse(&manifest_text).map_err(|error| ProjectError {
        what: "the project file",
        why: error.to_string(),
    })?;
    if manifest.builder != expected_builder {
        return Err(ProjectError {
            what: "the project builder",
            why: "Cadio.toml builder changed after trust verification; re-confirm trust".to_owned(),
        });
    }
    let words: Vec<String> = expected_builder
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let builder: &Builder<'_> = &|dir, verb| {
        let (program, args) = words.split_first().ok_or_else(|| {
            "the project declares no builder; write `builder` in [design]".to_owned()
        })?;
        let mut command = Command::new(program);
        command.args(args).arg(verb).current_dir(dir);
        if let Some(cache) = cache {
            command.env("CADIO_BODY_CACHE", cache);
        }
        // A project's build artifacts belong outside the project: a window that opens a
        // repository's fixture must not leave a `target/` directory in that repository. One shared
        // build directory is what keeps its one copy of the dependencies, and it is also why the
        // build has to be serialised: it holds one `target/debug/design`, every project names its
        // builder the same, and cargo's lock covers the build and not the run — so without this, a
        // project that finished building is handed the program of whichever project built next.
        let shared = shared_build_dir();
        if let Some(target) = &shared {
            command.env("CARGO_TARGET_DIR", target);
        }
        let _held = shared.as_deref().and_then(BuilderLock::take);
        let output = command.output().map_err(|error| error.to_string())?;
        Ok((
            output.status.code().unwrap_or(2),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    };
    let mut project = open_with(dir, builder)?;
    project.cache = cache.map(std::path::Path::to_owned);
    Ok(project)
}

/// Open a project, with the builder supplied by the caller.
///
/// A test supplies a builder that prints a known program, so the window's path is exercised
/// without invoking cargo inside cargo.
pub fn open_with(dir: &Path, builder: &Builder<'_>) -> Result<Project, ProjectError> {
    let file = dir.join("Cadio.toml");
    let manifest_text = std::fs::read_to_string(&file).map_err(|error| ProjectError {
        what: "the project file",
        why: format!("{}: {error}", file.display()),
    })?;
    let manifest = Manifest::parse(&manifest_text).map_err(|error| ProjectError {
        what: "the project file",
        why: error.to_string(),
    })?;

    let (code, program, complaint) = builder(dir, "emit").map_err(|why| ProjectError {
        what: "the builder",
        why,
    })?;
    if code != 0 {
        // A builder that fails is an outcome the window shows, with its own words: the run
        // failed, so there is no program and no answer to display beside one.
        return Ok(Project {
            dir: dir.to_owned(),
            document: Document::new(
                cadio_model::DocumentId::new(&manifest.name).map_err(|error| ProjectError {
                    what: "the project name",
                    why: error.to_string(),
                })?,
                manifest.name.clone(),
                manifest.units,
            ),
            header: format!("# run failed: the builder exited with {code}"),
            findings: vec![FindingRow {
                kind: "run".to_owned(),
                subject: "emit".to_owned(),
                entity: String::new(),
                value: complaint.trim().to_owned(),
                outcome: "failed".to_owned(),
            }],
            manifest,
            status: RunStatus::RunFailed,
            notes: complaint.trim().to_owned(),
            cache: None,
        });
    }
    let document = Document::parse(&program).map_err(|error| ProjectError {
        what: "the emitted program",
        why: error.to_string(),
    })?;

    let (code, answer, complaint) = builder(dir, "check").map_err(|why| ProjectError {
        what: "the builder",
        why,
    })?;
    let status = RunStatus::from_code(code);
    let (header, mut findings) = parse_check(&answer);
    if status == RunStatus::RunFailed && !complaint.trim().is_empty() {
        findings.push(FindingRow {
            kind: "run".to_owned(),
            subject: "check".to_owned(),
            entity: String::new(),
            value: complaint.trim().to_owned(),
            outcome: "failed".to_owned(),
        });
    }
    Ok(Project {
        dir: dir.to_owned(),
        manifest,
        document,
        header,
        findings,
        status,
        notes: complaint.trim().to_owned(),
        cache: None,
    })
}

/// Read the check's text: a header line, then one finding per line.
pub fn parse_check(text: &str) -> (String, Vec<FindingRow>) {
    let mut header = String::new();
    let mut findings = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            header = line.to_owned();
            continue;
        }
        // The columns are fixed: kind(6) subject(22) entity(20), then the value right-aligned
        // in eight, two spaces, and the outcome word. The widths are **characters**, which is what
        // the writer pads by — slicing bytes here cut a multi-byte subject (`envelope(70 × 80 × 30)`
        // is eight bytes longer than it looks) into the entity column.
        let chars: Vec<char> = line.chars().collect();
        let take = |from: usize, to: usize| -> String {
            let end = to.min(chars.len());
            if from >= end {
                return String::new();
            }
            chars[from..end]
                .iter()
                .collect::<String>()
                .trim()
                .to_owned()
        };
        let kind = take(0, 6);
        let subject = take(7, 29);
        let entity = take(30, 50);
        let tail: String = chars
            .get(51..)
            .map(|rest| rest.iter().collect::<String>())
            .unwrap_or_default();
        let (value, outcome) = match tail.rsplit_once("  ") {
            Some((value, outcome)) => (value.trim().to_owned(), outcome.trim().to_owned()),
            None => (tail.trim().to_owned(), String::new()),
        };
        findings.push(FindingRow {
            kind,
            subject,
            entity,
            value,
            outcome,
        });
    }
    (header, findings)
}

/// The numbers written in a source line, as they appear, in order.
///
/// A literal is a run of digits and a decimal point; a run touching a letter or an underscore
/// is part of a name, so it is skipped.
pub fn literals(line: &str) -> Vec<&str> {
    literal_spans(line)
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

/// The numbers written in a source line, with the offset each starts at.
///
/// A face's number is named by its position in the statement, so a caller that edits one has to
/// know where it is rather than only what it reads: a wall written `0.6` below and `0.6` above
/// reads the same twice.
pub fn literal_spans(line: &str) -> Vec<(usize, &str)> {
    let bytes = line.as_bytes();
    let mut found = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let digit = bytes[start].is_ascii_digit();
        let joined =
            start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        if digit && !joined {
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                end += 1;
            }
            let text = &line[start..end];
            if text.contains('.') && text.len() > 1 {
                found.push((start, text));
            }
            start = end;
            continue;
        }
        start += 1;
    }
    found
}

/// The directory a project is opened from, walking up from `start`.
pub fn find_project(start: &Path) -> Option<PathBuf> {
    let mut here = Some(start);
    while let Some(dir) = here {
        if dir.join("Cadio.toml").is_file() {
            return Some(dir.to_owned());
        }
        here = dir.parent();
    }
    None
}
