//! Saving and replaying a session as a document.
//!
//! The saved form is the authored history, not the model: replaying it produces
//! the same entities, which is what makes a review anchor survive a reload. See
//! `openspec/changes/deliver-document-program/`.

use std::collections::BTreeSet;

use cadio_model::Document;

use super::{Registry, Session, UiSnapshot};

impl Session {
    pub(super) fn feature_ids(&self) -> BTreeSet<String> {
        self.features().iter().map(|f| f.id.clone()).collect()
    }

    /// Membership uses the old IDs. Creation order always comes from the model.
    pub(super) fn created_since(&self, known: &BTreeSet<String>) -> Vec<String> {
        self.features()
            .iter()
            .filter(|f| !known.contains(&f.id))
            .map(|f| f.id.clone())
            .collect()
    }

    /// Bind an edit to the feature it actually changed. Only an unbound authored
    /// command may choose a target at execution time. Keep the source intact.
    fn replay_params(&self, record: &cadio_model::Record) -> Result<serde_json::Value, String> {
        let mut params = self.resolve_cut_faces(record)?;
        let last = self.features().last().map(|feature| feature.id.as_str());
        if let Some(target) = record.recipe_target(last, |id| self.resolve_feature_alias(id))? {
            if !params.is_null() && !params.is_object() {
                return Err("parameters must be an object".into());
            }
            params["id"] = target.into();
        }
        Ok(params)
    }

    /// A tile can take one or both operands from the selection. The resulting recipe
    /// already names both bodies in order, even after the command changes the selection.
    pub(super) fn authored_record(
        &self,
        id: String,
        command: &str,
        params: serde_json::Value,
        created: &[String],
    ) -> cadio_model::Record {
        if let [result] = created
            && let Some(recipe) = self
                .document_feature(result)
                .and_then(|f| f.recipe.as_ref())
            && recipe.is_boolean()
        {
            let operands = &recipe.params;
            let params = if recipe.command == cadio_model::commands::CUT {
                serde_json::json!({"target":operands["a"],"tool":operands["b"]})
            } else {
                operands.clone()
            };
            return cadio_model::Record::new(id, &recipe.command, params);
        }
        let mut record = cadio_model::Record::new(id, command, params);
        if let [created] = created
            && let [.., previous, feature] = self.features()
            && &feature.id == created
            && previous.body.is_some()
            && cadio_model::Record::can_arrange(command, &record.params)
        {
            record = record.resolving("beside", [previous.id.clone()]);
        }
        record
    }
}

/// Why a document could not be replayed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramError {
    /// The document names a command this build does not have.
    UnknownCommand { record: String, command: String },
    /// A command refused. The document is not partially applied.
    Refused { record: String, message: String },
    /// Replay produced different entities than the document recorded. The
    /// document was written by a different kernel or edited by hand.
    IdentityMismatch {
        record: String,
        expected: Vec<String>,
        actual: Vec<String>,
    },
}

impl std::fmt::Display for ProgramError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProgramError::UnknownCommand { record, command } => {
                write!(f, "record {record}: unknown command `{command}`")
            }
            ProgramError::Refused { record, message } => {
                write!(f, "record {record}: {message}")
            }
            ProgramError::IdentityMismatch {
                record,
                expected,
                actual,
            } => write!(
                f,
                "record {record}: expected created {expected:?}, got {actual:?}"
            ),
        }
    }
}

impl std::error::Error for ProgramError {}

/// Authored inputs and linked components, without anchors or geometry records.
pub(super) fn inputs(session: &Session) -> Document {
    let mut document = Document::new(session.document.id.clone(), session.name(), session.unit());
    document.parameters = session.parameters().clone();
    document.bindings = session.bindings().clone();
    document.links = component_links(session);
    document.custom_features = session.custom_features().to_vec();
    document.entity_materials = session.entity_materials().clone();
    copy_configurations(session, &mut document);
    document
}

fn component_links(session: &Session) -> Vec<cadio_model::DocumentLink> {
    let mut links = Vec::new();
    for feature in session.features() {
        let Some(link) = super::links::link_of(feature) else {
            continue;
        };
        let Some(definition) = feature
            .recipe
            .as_ref()
            .and_then(|recipe| recipe.params.get("definition"))
            .and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        if definition != feature.id {
            continue;
        }
        if let Ok(entry) = cadio_model::DocumentLink::new(feature.id.clone(), link) {
            links.push(entry);
        }
    }
    links.sort_by(|a, b| a.definition.cmp(&b.definition));
    links
}

/// The document a session would save.
pub fn save(session: &Session) -> Document {
    let mut document = inputs(session);
    for record in session.program() {
        document.push(record.clone());
    }
    document.layout = session
        .layout()
        .map(|(browser, properties)| cadio_model::document::Layout {
            browser,
            properties,
        });
    let referenced = collect_referenced_entity_ids(&document.program);
    if !referenced.is_empty() {
        document.anchors = session.brep_scope().export_anchors(&referenced);
    }
    document
}

const ENTITY_ID_PARAM_KEYS: &[&str] = &[
    "edge_id",
    "edge_ids",
    "keep_edge_ids",
    "face",
    "faces",
    "face_ids",
    "face_a",
    "face_b",
    "face_c_remove",
    "vertex",
    "vertex_id",
    "vertex_ids",
    "entity_id",
    "entity_ids",
];

fn collect_referenced_entity_ids(
    program: &[cadio_model::Record],
) -> std::collections::BTreeSet<(String, u64)> {
    let mut referenced = std::collections::BTreeSet::new();
    for record in program {
        let Some(feature_id) = record
            .params
            .get("id")
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                record
                    .params
                    .get("target")
                    .and_then(serde_json::Value::as_str)
            })
            .or_else(|| {
                record
                    .resolved
                    .get("target")
                    .and_then(|ids| ids.first())
                    .map(String::as_str)
            })
        else {
            continue;
        };

        if let Some(obj) = record.params.as_object() {
            for &key in ENTITY_ID_PARAM_KEYS {
                // Draft uses indices and a supported cut edit has its own operand anchor.
                // Neither identifies a persistent cell in the final result.
                if key == "faces"
                    && (record.command == cadio_model::commands::DRAFT
                        || record.resolved.contains_key("cut_faces"))
                {
                    continue;
                }
                let Some(value) = obj.get(key) else {
                    continue;
                };
                match value {
                    serde_json::Value::Number(num) => {
                        if let Some(eid) = num.as_u64() {
                            referenced.insert((feature_id.to_owned(), eid));
                        }
                    }
                    serde_json::Value::Array(items) => {
                        for item in items {
                            if let Some(eid) = item.as_u64() {
                                referenced.insert((feature_id.to_owned(), eid));
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some(serde_json::Value::Array(edge_setbacks)) = obj.get("edge_setbacks") {
                for spec in edge_setbacks {
                    if let Some(eid) = spec.get("edge").and_then(serde_json::Value::as_u64) {
                        referenced.insert((feature_id.to_owned(), eid));
                    }
                }
            }
        }

        // A mate names its two anchors by entity, and those entities are what a reload has to
        // re-attach when the linked part behind one of them changes. The anchors live in the
        // parameters rather than in entity-id fields, so they are read here by name.
        if matches!(
            record.command.as_str(),
            cadio_model::commands::MATE
                | cadio_model::commands::REMOVE_MATE
                | cadio_model::commands::SET_MATE_VALUE
        ) {
            for key in ["parent", "child"] {
                if let Some(entity) = record
                    .params
                    .get(key)
                    .and_then(|anchor| anchor.get("entity"))
                    .and_then(serde_json::Value::as_str)
                {
                    referenced.insert((entity.to_owned(), 0));
                }
            }
        }

        for (kind, ids) in &record.resolved {
            if matches!(kind.as_str(), "created" | "deleted" | "target") {
                continue;
            }
            for id_str in ids {
                if let Ok(eid) = id_str.parse::<u64>() {
                    referenced.insert((feature_id.to_owned(), eid));
                }
            }
        }
    }
    referenced
}

/// The actual destination of a save, shared by the writer and the agent's path checks.
pub(crate) fn save_destination(session: &Session, requested: Option<&str>) -> String {
    requested
        .or_else(|| session.path())
        .map_or_else(|| default_path(session), str::to_owned)
}

/// Where a document that has never been saved is written.
///
/// Under the user's data directory rather than beside the working directory: a
/// document is a user artifact, and a shell must be able to save one without
/// asking for a path it has no picker for yet.
pub fn default_path(session: &Session) -> String {
    default_path_in(&data_dir(), session)
}

/// The same path inside a given data directory.
///
/// The document goes where `data_dir()` says, not where the environment says twice: a save used
/// to compute its own base and so ignored `CADIO_DATA_HOME`, which meant a scripted run wrote
/// into the directory a person was working in. A test can call this with its own directory
/// without touching the environment.
pub fn default_path_in(dir: &std::path::Path, session: &Session) -> String {
    let base = dir.to_path_buf();
    let name = session
        .name()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>();
    base.join("documents")
        .join(format!("{name}.cadio"))
        .to_string_lossy()
        .into_owned()
}

thread_local! {
    /// The directory this thread was told to use, when it was told.
    static DATA_DIR: std::cell::RefCell<Option<std::path::PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `f` with `dir` as this thread's data directory.
///
/// `CADIO_DATA_HOME` sets it for a whole run, and a run executes many tests at once: two of them open
/// a document, remember it and end a session in the same directory, so one test's save deletes the
/// other's unsaved work and a menu lists a store that changed under it. Setting the environment
/// variable per test is neither safe nor possible — another thread may be reading it — and a data
/// directory belongs to a session, which belongs to a thread.
pub fn with_data_dir<T>(dir: impl AsRef<std::path::Path>, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<std::path::PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) {
            DATA_DIR.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = DATA_DIR.with(|slot| slot.borrow_mut().replace(dir.as_ref().to_path_buf()));
    let _restore = Restore(previous);
    f()
}

/// The data directory Cadio keeps its own state in.
///
/// `CADIO_DATA_HOME` overrides it, so a test run cannot write recovery files or
/// recent documents into the directory a person is working in; [`with_data_dir`] overrides that for
/// one thread.
pub fn data_dir() -> std::path::PathBuf {
    if let Some(dir) = DATA_DIR.with(|slot| slot.borrow().clone()) {
        return dir;
    }
    if let Some(dir) = std::env::var_os("CADIO_DATA_HOME") {
        return std::path::PathBuf::from(dir);
    }
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME") {
        return std::path::PathBuf::from(dir).join("cadio");
    }
    #[cfg(windows)]
    if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
        return std::path::PathBuf::from(dir).join("cadio");
    }
    std::env::var_os("HOME")
        .map(|home| std::path::PathBuf::from(home).join(".local/share"))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("cadio")
}

/// Where unsaved work is kept so a crash cannot lose it.
///
/// One file for the installation, not one per document name: after a restart the
/// session does not yet know what the unsaved document was called, so a name-keyed
/// file would be written under one name and looked for under another. The name
/// lives inside the file, where recovery can read it.
pub fn autosave_path() -> String {
    autosave_path_in(&data_dir())
}

/// The recovery file inside a given data directory.
pub fn autosave_path_in(dir: &std::path::Path) -> String {
    dir.join("autosave")
        .join("recovery.cadio")
        .to_string_lossy()
        .into_owned()
}

/// Write the current document to the recovery file.
///
/// Called after every recorded change: a person should never lose work to a
/// process that died, and the file is small because the document is a program.
pub fn autosave(session: &Session) -> std::io::Result<String> {
    autosave_at(&data_dir(), session)
}

/// Atomically write `bytes` to `path` via a unique sibling temp file, `sync_all()`, and `rename`.
///
/// If writing or syncing fails, the previous file at `path` remains intact and the temporary file
/// is removed on a best-effort basis.
pub fn atomic_write(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    atomic_write_with_mode(path, bytes, None)
}

/// Atomically write `bytes` to `path` with `0o600` permissions on Unix before renaming into place.
pub fn atomic_write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    atomic_write_with_mode(path, bytes, Some(0o600))
}

fn atomic_write_with_mode(
    path: &std::path::Path,
    bytes: &[u8],
    unix_mode: Option<u32>,
) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(parent)?;
    let stem = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_else(|| std::borrow::Cow::Borrowed("cadio"));
    let pid = std::process::id();

    #[cfg(unix)]
    let effective_mode = unix_mode.or_else(|| {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path)
            .ok()
            .map(|meta| meta.permissions().mode() & 0o777)
    });

    let mut tmp_path = None;
    let mut tmp_file = None;
    for _ in 0..64 {
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{stem}.tmp.{pid}.{seq}"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        if let Some(mode) = effective_mode {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(mode);
        }
        #[cfg(not(unix))]
        let _ = unix_mode;
        match opts.open(&candidate) {
            Ok(file) => {
                tmp_path = Some(candidate);
                tmp_file = Some(file);
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    let (Some(tmp_path), Some(file)) = (tmp_path, tmp_file) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate unique temporary file for atomic write",
        ));
    };

    let write_res = (|| -> std::io::Result<()> {
        {
            let mut file = file;
            #[cfg(unix)]
            if let Some(mode) = effective_mode {
                use std::os::unix::fs::PermissionsExt as _;
                file.set_permissions(std::fs::Permissions::from_mode(mode))?;
            }
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_res
}

/// Recovery writing, with the directory given: a test needs its own place.
pub fn autosave_at(dir: &std::path::Path, session: &Session) -> std::io::Result<String> {
    let path = autosave_path_in(dir);
    atomic_write(
        std::path::Path::new(&path),
        save(session).to_text().as_bytes(),
    )?;
    Ok(path)
}

/// One document a person opened, and when.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct Recent {
    pub path: String,
    /// Seconds since the Unix epoch, the last time this document was opened.
    pub opened_at: u64,
}

/// Documents opened or saved recently, most recently opened first.
pub fn recent() -> Vec<Recent> {
    recent_at(&data_dir())
}

/// The recent list in a given directory.
///
/// The file is one `<seconds>\t<path>` line per document. A line without a
/// timestamp is a file written before the list carried one; it keeps its place
/// and sorts below everything with a time.
pub fn recent_at(dir: &std::path::Path) -> Vec<Recent> {
    let path = dir.join("recent.txt");
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<Recent> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter_map(|line| match line.split_once('\t') {
            // Only a line that starts with a time is a record. A torn line from a
            // write that was interrupted is dropped rather than read as a path
            // with a tab in it.
            // A path cannot contain a tab; a line that does is the remains of two
            // writes that were interrupted, and is dropped rather than read as a
            // document nobody can open.
            Some((seconds, path))
                if seconds.parse::<u64>().is_ok()
                    && !path.trim().is_empty()
                    && !path.contains('\t') =>
            {
                Some(Recent {
                    path: path.to_owned(),
                    opened_at: seconds.parse().unwrap_or(0),
                })
            }
            Some(_) => None,
            // A list written before entries carried a time keeps its order.
            None => Some(Recent {
                path: line.to_owned(),
                opened_at: 0,
            }),
        })
        .collect();
    // Most recent first, and a document appears once: sorting is stable, so the
    // stored order is the tie-break for entries written before times existed.
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.opened_at));
    let mut seen = std::collections::BTreeSet::new();
    entries.retain(|entry| seen.insert(entry.path.clone()));
    entries.truncate(32);
    entries
}

/// The paths of the recent documents, most recent first.
pub fn recent_paths() -> Vec<String> {
    recent().into_iter().map(|entry| entry.path).collect()
}

/// Remember a document as opened now.
pub fn remember(path: &str) {
    remember_at(&data_dir(), path)
}

/// Remember a document in a given directory as opened now.
pub fn remember_at(dir: &std::path::Path, path: &str) {
    let now = crate::time::SystemTime::now()
        .duration_since(crate::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default();
    remember_at_time(dir, path, now);
}

/// Remember a document as opened at `opened_at`, for a caller with its own clock.
///
/// The file is a log, not a table: an open appends one line and the reader keeps
/// the newest line per document. Appending means two writes cannot lose each
/// other, which a read-modify-write of the whole list would; the log is compacted
/// when it grows past a screenful of opens.
pub fn remember_at_time(dir: &std::path::Path, path: &str, opened_at: u64) {
    use std::io::Write as _;
    // One writer at a time: appends are atomic, but the compaction that follows
    // reads the whole log and writes it back, and an append that landed in
    // between would be lost.
    static RECENT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _writing = RECENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let file = dir.join("recent.txt");
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    {
        let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
        else {
            return;
        };
        // One write, one line: formatting first keeps the append atomic, so two
        // documents opened at once cannot interleave into one mangled record.
        let line = format!("{opened_at}\t{path}\n");
        let _ = log.write_all(line.as_bytes());
    }
    let lines = std::fs::read_to_string(&file)
        .map(|text| text.lines().count())
        .unwrap_or_default();
    if lines > 256 {
        let mut text = String::new();
        for entry in recent_at(dir) {
            use std::fmt::Write as _;
            let _ = writeln!(text, "{}\t{}", entry.opened_at, entry.path);
        }
        let _ = atomic_write(&file, text.as_bytes());
    }
}

/// Check a document against this build's commands before replaying it.
pub fn validate(registry: &Registry, document: &Document) -> Result<(), ProgramError> {
    for record in &document.program {
        let command =
            registry
                .get(&record.command)
                .ok_or_else(|| ProgramError::UnknownCommand {
                    record: record.id.clone(),
                    command: record.command.clone(),
                })?;
        if !command.records_call(&record.params) {
            return Err(ProgramError::Refused {
                record: record.id.clone(),
                message: format!("{} is an action outside document history", record.command),
            });
        }
    }
    Ok(())
}

/// A document with evaluated parameter and binding values resolved into its program records.
pub(super) struct ResolvedDocument {
    pub document: Document,
    pub parameters: std::collections::BTreeMap<String, f64>,
    pub bindings: std::collections::BTreeMap<String, f64>,
}

/// Evaluate a document's parameters and resolve bindings into a cloned `Document`.
pub(super) fn resolve_document(document: &Document) -> Result<ResolvedDocument, ProgramError> {
    let mut resolved = document.clone();
    let parameters = resolved
        .evaluate_parameters()
        .map_err(|error| ProgramError::Refused {
            record: "parameters".to_owned(),
            message: error.to_string(),
        })?;
    let bindings = resolved
        .resolve_bindings()
        .map_err(|error| ProgramError::Refused {
            record: "bindings".to_owned(),
            message: error.to_string(),
        })?;
    Ok(ResolvedDocument {
        document: resolved,
        parameters,
        bindings,
    })
}

/// Where a document resolves its links and how far those links can reach.
/// Capture both at submission time, before a worker leaves the owning tab.
#[derive(Clone, Default)]
pub struct ReplayLocation {
    pub(super) base: Option<std::path::PathBuf>,
    pub(super) project: Option<std::path::PathBuf>,
    pub(super) pinned: bool,
}

impl ReplayLocation {
    fn new(base: Option<&std::path::Path>, project: Option<&std::path::Path>) -> Self {
        Self {
            base: base.map(Into::into),
            project: project.map(Into::into),
            pinned: false,
        }
    }

    /// A file owns the links beside it, including a bare filename in the current folder.
    pub fn file(path: &str) -> Self {
        let parent = std::path::Path::new(path).parent().map(|p| {
            if p.as_os_str().is_empty() {
                std::path::Path::new(".")
            } else {
                p
            }
        });
        Self::new(parent, None)
    }

    /// Use the same document folder and project boundary as the live session.
    pub fn of(session: &Session) -> Self {
        Self {
            base: session.link_base(),
            project: session.link_root(),
            pinned: false,
        }
    }

    pub(crate) fn reviewed(mut self) -> Self {
        self.pinned = true;
        self
    }

    pub(super) fn child(owner: &Session, parent: std::path::PathBuf) -> Self {
        Self {
            base: Some(parent),
            project: Some(super::links::project_root(owner)),
            pinned: owner.location.pinned,
        }
    }
}

pub(super) fn rebuild(
    registry: &Registry,
    document: &Document,
    current: &Session,
) -> Result<Session, ProgramError> {
    replay_inner(
        registry,
        document,
        Some(current.brep_scope()),
        ReplayLocation::of(current),
        current.primitives.clone(),
    )
    .map(|(session, _)| session)
}

/// Initialize a non-recording session carrying a document's name, units, layout, and parameters.
pub(super) fn prepare_replay_session(document: &Document) -> Session {
    let mut session = Session::new();
    session.set_recording(false);
    // The name travels with the document, so a reopened part is called what it
    // was called rather than "Untitled document".
    session.document.id = document.id.clone();
    session.set_name(document.name.clone());
    // The unit travels with the document too: a part written in centimetres reopens
    // in centimetres, and its bare numbers mean what they meant when it was saved.
    session.set_units(document.units);
    if let Some(layout) = document.layout {
        session.set_layout(layout.browser, layout.properties);
    }
    session.set_parameter_state(
        document.parameters.clone(),
        document.bindings.clone(),
        std::collections::BTreeMap::new(),
        std::collections::BTreeMap::new(),
    );
    session.set_configuration_state(
        document.configurations.clone(),
        document.active_configuration.clone(),
    );
    session.set_custom_features(document.custom_features.clone());
    session.set_entity_materials_from_document(document.entity_materials.clone());
    session
}

/// Execute a single document program record against `session` and verify its created identity.
pub fn replay_record(
    registry: &Registry,
    session: &mut Session,
    ui: &UiSnapshot,
    record: &cadio_model::Record,
) -> Result<(), ProgramError> {
    // Export commands write external files as side effects; replaying a saved
    // document must not overwrite or recreate files on disk.
    if record.command.starts_with("doc.export_") {
        return Ok(());
    }
    let params = session
        .replay_params(record)
        .map_err(|message| ProgramError::Refused {
            record: record.id.clone(),
            message,
        })?;
    let known = session.feature_ids();
    // The identity of what this record creates: the one the writing session reported, or
    // — for a design source, which writes its own — the record's own id. The entity keeps
    // it, so the program, a check result and a pick name the same thing.
    // Three kinds of record: one that reports what it created is checked against that
    // report; one written by a design source names its own identity, marked by the source
    // location it carries, and that identity is honoured; an edit creates nothing, so
    // there is nothing to name or compare.
    let expected: Vec<String> = match record.resolved.get("created") {
        Some(created) if !created.is_empty() => {
            session.expect_id(None);
            created.clone()
        }
        _ if record.at.is_some()
            && record.may_create_feature()
            && !record.resolved.contains_key("target") =>
        {
            session.expect_id(Some(record.id.clone()));
            vec![record.id.clone()]
        }
        _ => {
            session.expect_id(None);
            Vec::new()
        }
    };
    // A record that carries a source location is a design statement: its body states its
    // own coordinates, and its boolean combines solids rather than outlines.
    if let Some(ids) = record.resolved.get("beside") {
        let [id] = ids.as_slice() else {
            return Err(ProgramError::Refused {
                record: record.id.clone(),
                message: "expected one neighbouring body".to_owned(),
            });
        };
        if !cadio_model::Record::can_arrange(&record.command, &params)
            || session
                .document_feature(id)
                .and_then(|f| f.body.as_ref())
                .is_none()
        {
            return Err(ProgramError::Refused {
                record: record.id.clone(),
                message: format!("missing neighbouring body `{id}`"),
            });
        }
        session.beside = Some(id.clone());
    }
    let edit_target_before = if record.at.is_some()
        && let Some(target_id) = record.resolved.get("target").and_then(|ids| ids.first())
        && record.id != *target_id
    {
        let resolved_target = session.resolve_feature_alias(target_id).to_owned();
        session
            .document_feature(&resolved_target)
            .and_then(|f| f.body.clone())
            .map(|body| (resolved_target, body))
    } else {
        None
    };
    session.set_statement_record(record.at.is_some());
    let outcome = registry.replay(&record.command, params, session, ui);
    session.expect_id(None);
    session.set_statement_record(false);
    session.beside = None;
    outcome.map_err(|error| ProgramError::Refused {
        record: record.id.clone(),
        message: error.to_string(),
    })?;
    // What the call actually added, which is what the record recorded when it
    // was written: a construction may report only the feature it returns.
    let actual = session.created_since(&known);
    // A record that creates nothing (an edit, a suppression) has nothing to compare.
    if !expected.is_empty() && expected != actual {
        return Err(ProgramError::IdentityMismatch {
            record: record.id.clone(),
            expected,
            actual,
        });
    }
    if record.at.is_some()
        && let Some(target_id) = record.resolved.get("target").and_then(|ids| ids.first())
        && record.id != *target_id
    {
        if actual.len() == 1 {
            session.register_feature_alias(&record.id, &actual[0]);
        } else if actual.is_empty() && !session.features().iter().any(|f| f.id == record.id) {
            session.register_feature_alias(&record.id, target_id);
            if let Some((resolved_target, before_body)) = edit_target_before
                && let Some(after_body) = session
                    .document_feature(&resolved_target)
                    .and_then(|f| f.body.as_ref())
                    .cloned()
            {
                session.brep_scope.record_edit_introduced_faces(
                    &resolved_target,
                    &record.id,
                    &before_body,
                    &after_body,
                );
            }
        }
    }
    Ok(())
}

/// Rebuild a session by re-running a document's programs in order.
///
/// Replay records nothing: the document already is the record, and a second copy
/// would make "what was done" depend on how many times it was opened.
pub fn replay(registry: &Registry, document: &Document) -> Result<Session, ProgramError> {
    replay_with_prior_scope(registry, document, None)
}

/// Replay a document that was opened from a file, with its relative external links resolved
/// against `parent` — the folder the file itself is in.
///
/// Without it a linked component would resolve against the data directory, because a document
/// that has no path yet has no folder: the same `.cadio` would then mean two different models
/// depending on where it was opened from.
pub fn replay_at(
    registry: &Registry,
    document: &Document,
    parent: Option<&std::path::Path>,
) -> Result<Session, ProgramError> {
    replay_inner(
        registry,
        document,
        None,
        ReplayLocation::new(parent, None),
        Default::default(),
    )
    .map(|(session, _)| session)
}

/// Replay a document that is one file of a project rooted at `project`.
///
/// A sub-assembly beside its parts links `../parts/pin.cadio`, so the folder it lives in is where
/// its own links start and the project is as far as they may reach.
pub(super) fn replay_in_project(
    registry: &Registry,
    document: &Document,
    location: ReplayLocation,
) -> Result<Session, ProgramError> {
    replay_inner(registry, document, None, location, Default::default()).map(|(session, _)| session)
}

/// Replay a document into a fresh [`Session`] seeded with optional prior [`super::brep_scope::BRepScope`]
/// signatures and rebind audit records so downstream entity references survive upstream edits.
pub fn replay_with_prior_scope(
    registry: &Registry,
    document: &Document,
    prior: Option<&super::brep_scope::BRepScope>,
) -> Result<Session, ProgramError> {
    replay_inner(
        registry,
        document,
        prior,
        ReplayLocation::default(),
        Default::default(),
    )
    .map(|(session, _)| session)
}

fn copy_configurations(session: &Session, document: &mut Document) {
    document.configurations = session.configurations().clone();
    document.active_configuration = session.active_configuration().map(str::to_owned);
}

/// Rust edits the base program. Units and variant rows belong to the enclosing document.
/// Replay validates all columns and applies the selected row to the new bindings.
pub(crate) fn rust_edit(
    session: &Session,
    source: &str,
) -> Result<
    (
        Document,
        cadio_design::AstBindingMap,
        Vec<cadio_design::DeclaredParam>,
    ),
    String,
> {
    let evaluated = cadio_design::eval_rust_dsl(source).map_err(|error| error.to_string())?;
    let mut document = evaluated.document;
    document.id = session.document.id.clone();
    document.units = session.unit();
    let mut merged_materials = session.entity_materials().clone();
    let prev_materials = session
        .authored_rust_source()
        .and_then(|prev_source| cadio_design::eval_rust_dsl(prev_source).ok())
        .map(|prev_eval| prev_eval.document.entity_materials)
        .unwrap_or_default();
    for (entity, prev_mat) in &prev_materials {
        if merged_materials.get(entity) == Some(prev_mat) {
            merged_materials.remove(entity);
        }
    }
    for (entity, new_mat) in document.entity_materials {
        if prev_materials.get(&entity) == Some(&new_mat) && merged_materials.contains_key(&entity) {
            continue;
        }
        merged_materials.insert(entity, new_mat);
    }
    document.entity_materials = merged_materials;
    copy_configurations(session, &mut document);
    Ok((document, evaluated.bindings, evaluated.declared_params))
}

/// Review the selected model and every other named configuration. An unselected
/// default can carry placeholders that every declared configuration overrides.
/// Return only the model that opening the reviewed document would install.
pub(crate) fn replay_candidate(
    registry: &Registry,
    document: &Document,
    location: ReplayLocation,
) -> Result<Session, (Option<String>, ProgramError)> {
    let location = location.reviewed();
    let selected = replay_editable(registry, document, location.clone())
        .map_err(|error| (document.active_configuration.clone(), error))?;
    if !document.configurations.is_empty() {
        let mut variant = document.clone();
        for name in document.configurations.keys() {
            if document.active_configuration.as_ref() == Some(name) {
                continue;
            }
            variant.active_configuration = Some(name.clone());
            replay_editable(registry, &variant, location.clone())
                .map_err(|error| (Some(name.clone()), error))?;
        }
    }
    Ok(selected)
}

/// Install a program for further editing, retaining the references bound during replay.
pub(crate) fn replay_editable(
    registry: &Registry,
    document: &Document,
    location: ReplayLocation,
) -> Result<Session, ProgramError> {
    let (mut session, program) =
        replay_inner(registry, document, None, location, Default::default())?;
    session.set_recording(true);
    session.set_program(program);
    Ok(session)
}

fn replay_inner(
    registry: &Registry,
    document: &Document,
    prior: Option<&super::brep_scope::BRepScope>,
    location: ReplayLocation,
    primitives: super::primitives::PrimitiveBodies,
) -> Result<(Session, Vec<cadio_model::Record>), ProgramError> {
    replay_traced(registry, document, prior, location, primitives, |_| {})
}

pub(super) fn replay_traced(
    registry: &Registry,
    document: &Document,
    prior: Option<&super::brep_scope::BRepScope>,
    location: ReplayLocation,
    primitives: super::primitives::PrimitiveBodies,
    mut completed: impl FnMut(&cadio_model::Record),
) -> Result<(Session, Vec<cadio_model::Record>), ProgramError> {
    validate(registry, document)?;
    let mut resolved = resolve_document(document)?;
    super::weldment::precompute_miter_extensions(&mut resolved.document);
    let ui = UiSnapshot::default();
    let mut session = prepare_replay_session(&resolved.document);
    session.primitives = primitives;
    session
        .primitives
        .retain(|_, body| body.strong_count() != 0);
    session.location = location;
    if !resolved.document.anchors.is_empty() {
        session.seed_signature_anchors(&resolved.document.anchors);
    }
    if let Some(prior_scope) = prior {
        session.seed_prior_scope(prior_scope);
    }
    session.set_parameter_state(
        resolved.document.parameters.clone(),
        resolved.document.bindings.clone(),
        resolved.parameters,
        resolved.bindings,
    );

    session.set_defer_mate_solve(true);
    for record in &mut resolved.document.program {
        if record.command != cadio_model::commands::MATE && session.has_pending_deferred_mates() {
            session
                .flush_deferred_mates()
                .map_err(|message| ProgramError::Refused {
                    record: record.id.clone(),
                    message,
                })?;
        }
        replay_record(registry, &mut session, &ui, record)?;
        // A source selector can be a face index. Bind it against this edit's own inputs,
        // before later edits change the result or the index is mistaken for a cell ID.
        if record.at.is_some() && !record.resolved.contains_key("cut_faces") {
            session.record_cut_faces(record);
        }
        completed(record);
    }
    session.set_defer_mate_solve(false);
    if session.has_pending_deferred_mates() {
        session
            .flush_deferred_mates()
            .map_err(|message| ProgramError::Refused {
                record: "mates".into(),
                message,
            })?;
    }
    session.apply_persisted_custom_feature_suppressions();
    if session.location.pinned {
        let actual = component_links(&session);
        for link in &actual {
            let expected = document
                .links
                .iter()
                .find(|saved| saved.definition == link.definition);
            if link.source.digest.is_none() || expected != Some(link) {
                return Err(ProgramError::Refused {
                    record: link.definition.clone(),
                    message: format!(
                        "linked file {} changed or has no reviewed digest. Reload the assembly and review again",
                        link.source.path.as_str()
                    ),
                });
            }
        }
        if actual.len() != document.links.len() {
            return Err(ProgramError::Refused {
                record: "links".into(),
                message: "the proposed document did not reproduce all linked definitions".into(),
            });
        }
        session.location.pinned = false;
    }
    Ok((session, resolved.document.program))
}

#[cfg(test)]
mod tests {

    use super::super::builtin;
    use super::*;
    use cadio_model::{DocumentId, Record};

    fn registry() -> Registry {
        Registry::new(builtin())
    }

    #[test]
    fn an_unsaved_document_is_written_where_the_data_directory_says() {
        // A save once computed its own base from the environment and so ignored
        // `CADIO_DATA_HOME`: a scripted run wrote into the directory a person was working in,
        // over their document. The path is the data directory's, and this test runs under the
        // same override the suite does, so the old code fails it.
        let session = Session::new();
        let path = default_path(&session);
        let data = data_dir();
        assert!(
            path.starts_with(data.to_string_lossy().as_ref()),
            "the document is under the data directory: {path} outside {}",
            data.display()
        );
        assert!(
            std::path::Path::new(&path)
                .ends_with(std::path::Path::new("documents").join("untitled-document.cadio")),
            "and it is named after the document: {path}"
        );
        let elsewhere = default_path_in(std::path::Path::new("/tmp/elsewhere"), &session);
        assert_eq!(
            std::path::PathBuf::from(elsewhere),
            std::path::Path::new("/tmp/elsewhere")
                .join("documents")
                .join("untitled-document.cadio")
        );
    }

    #[test]
    fn a_saved_document_holds_the_authored_history_only() {
        let registry = registry();
        let mut session = Session::new();
        let ui = UiSnapshot::default();
        registry
            .call("doc.create_body", serde_json::json!({}), &mut session, &ui)
            .expect("adds a body");
        registry
            .call(
                "view.orbit",
                serde_json::json!({"yaw": 10.0, "pitch": 0.0}),
                &mut session,
                &ui,
            )
            .expect("orbits");

        let document = save(&session);
        assert_eq!(document.program.len(), 1, "orbiting is not history");
        assert_eq!(document.program[0].command, "doc.create_body");
    }

    #[test]
    fn replaying_a_document_reproduces_the_entities_it_created() {
        let registry = registry();
        let ui = UiSnapshot::default();
        let mut session = Session::new();
        registry
            .call("doc.create_body", serde_json::json!({}), &mut session, &ui)
            .expect("adds one");
        registry
            .call("doc.create_body", serde_json::json!({}), &mut session, &ui)
            .expect("adds two");

        let document = save(&session);
        let replayed = replay(&registry, &document).expect("replays");
        assert_eq!(
            replayed.features(),
            session.features(),
            "the same records produce the same features"
        );
        assert_eq!(replayed.program(), &[], "replay does not record itself");
    }

    #[test]
    fn a_document_with_an_unknown_command_is_refused_before_anything_runs() {
        let registry = registry();
        let mut document = Document::new(
            DocumentId::new("d").expect("id"),
            "test",
            cadio_model::Unit::Millimetre,
        );
        document.push(Record::new(
            "h1",
            "doc.invent_something",
            serde_json::json!({}),
        ));
        let error = replay(&registry, &document).err().expect("unknown command");
        assert_eq!(
            error,
            ProgramError::UnknownCommand {
                record: "h1".to_owned(),
                command: "doc.invent_something".to_owned(),
            }
        );
    }

    #[test]
    fn an_identity_that_does_not_match_is_refused() {
        let registry = registry();
        let ui = UiSnapshot::default();
        let mut session = Session::new();
        registry
            .call("doc.create_body", serde_json::json!({}), &mut session, &ui)
            .expect("adds one");

        let mut document = save(&session);
        document.program[0]
            .resolved
            .insert("created".to_owned(), vec!["not-this-one".to_owned()]);
        let error = replay(&registry, &document).err().expect("wrong identity");
        assert!(matches!(error, ProgramError::IdentityMismatch { .. }));
    }

    #[test]
    fn replaying_a_document_skips_export_commands_without_writing_files() {
        let registry = registry();
        let ui = UiSnapshot::default();
        let mut session = Session::new();
        registry
            .call("doc.create_body", serde_json::json!({}), &mut session, &ui)
            .expect("adds body");

        let exported = std::env::temp_dir().join(format!(
            "cadio-program-replay-skip-{}.step",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&exported);
        registry
            .call(
                "doc.export_step",
                serde_json::json!({"path": exported.to_string_lossy()}),
                &mut session,
                &ui,
            )
            .expect("exports step");
        assert!(exported.exists(), "export wrote the initial file");

        let document = save(&session);
        assert_eq!(document.program.len(), 2, "export record stays in history");
        assert_eq!(document.program[1].command, "doc.export_step");

        std::fs::remove_file(&exported).expect("deletes exported file");
        assert!(!exported.exists());

        let replayed = replay(&registry, &document).expect("replays without recreating export");
        assert_eq!(replayed.features(), session.features());
        assert!(
            !exported.exists(),
            "replay must not recreate a deleted doc.export_* file"
        );
    }

    #[test]
    fn replay_refuses_deferred_mate_with_unknown_occurrence() {
        let registry = registry();
        let ui = UiSnapshot::default();
        let mut session = Session::new();
        let part_id = registry
            .call("doc.create_body", serde_json::json!({}), &mut session, &ui)
            .expect("create_body")
            .result["id"]
            .as_str()
            .expect("part id")
            .to_owned();
        let occ = registry
            .call(
                "doc.occurrence",
                serde_json::json!({ "definition": part_id }),
                &mut session,
                &ui,
            )
            .expect("occurrence")
            .result["id"]
            .as_str()
            .expect("occ id")
            .to_owned();

        let mut document = save(&session);
        document.push(Record::new(
            "r_bad_mate",
            cadio_model::commands::MATE,
            serde_json::json!({
                "id": "dangling",
                "parent": { "entity": occ, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "p" },
                "child":  { "entity": "does_not_exist", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "c" },
                "kind": { "kind": "free_revolute" }
            }),
        ));

        let err = replay(&registry, &document)
            .err()
            .expect("replay must refuse dangling mate endpoint");
        assert!(
            err.to_string()
                .contains("unknown child occurrence `does_not_exist`"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn recent_compaction_on_257th_open_keeps_trailing_newline_and_preserves_258th_entry() {
        let dir = std::env::temp_dir().join(format!("cadio-recent-compact-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        // Trigger compaction on the 257th write.
        for i in 1..=257u64 {
            let path = format!("/tmp/part-{:02}.cadio", i % 10);
            remember_at_time(&dir, &path, 1_000 + i);
        }
        let compacted = std::fs::read_to_string(dir.join("recent.txt")).expect("read recent.txt");
        assert!(
            compacted.ends_with('\n'),
            "compacted recent.txt must end with trailing newline"
        );
        let before_258 = recent_at(&dir);
        let last_compacted = before_258
            .last()
            .expect("compacted entries exist")
            .path
            .clone();

        // 258th open must append cleanly on a new line without corrupting either entry.
        remember_at_time(&dir, "/tmp/fresh-258.cadio", 5_000);
        let after_258 = recent_at(&dir);
        assert_eq!(
            after_258.first().map(|e| e.path.as_str()),
            Some("/tmp/fresh-258.cadio")
        );
        assert!(
            after_258.iter().any(|e| e.path == last_compacted),
            "last compacted entry `{last_compacted}` must survive 258th append"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_replaces_without_leftover_temps_and_preserves_autosave() {
        let dir = std::env::temp_dir().join(format!("cadio-atomic-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        let target = dir.join("doc.cadio");
        atomic_write(&target, b"version-1").expect("first write");
        assert_eq!(std::fs::read(&target).expect("read v1"), b"version-1");
        atomic_write(&target, b"version-2").expect("second write");
        assert_eq!(std::fs::read(&target).expect("read v2"), b"version-2");

        // No stray temporary sibling files left behind.
        let entries: Vec<String> = std::fs::read_dir(&dir)
            .expect("read_dir")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["doc.cadio".to_owned()]);

        let session = Session::new();
        let saved = autosave_at(&dir, &session).expect("autosave");
        assert!(std::path::Path::new(&saved).is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            for mode in [0o600_u32, 0o664_u32] {
                let perm_path = dir.join(format!("perm-{mode:o}.cadio"));
                std::fs::write(&perm_path, b"seed").expect("seed");
                std::fs::set_permissions(&perm_path, std::fs::Permissions::from_mode(mode))
                    .expect("chmod seed");
                atomic_write(&perm_path, b"updated").expect("atomic replace");
                let actual = std::fs::metadata(&perm_path)
                    .expect("meta")
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(actual, mode, "atomic_write must preserve mode {mode:o}");
            }
            let priv_path = dir.join("private.cadio");
            std::fs::write(&priv_path, b"seed").expect("seed private");
            std::fs::set_permissions(&priv_path, std::fs::Permissions::from_mode(0o644))
                .expect("chmod 644");
            atomic_write_private(&priv_path, b"secret").expect("private replace");
            let priv_actual = std::fs::metadata(&priv_path)
                .expect("priv meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(priv_actual, 0o600, "atomic_write_private must enforce 0600");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
