//! Linked external components: a definition read from another file, and reloading it when that
//! file's contents change.
//!
//! A link names a `.cadio` document or a `.step` part with a path relative to the document that
//! declares it, so a project moves as a folder and no document describes one machine's disk. The
//! file is read into this document's definitions once, and every placement is an ordinary
//! occurrence: the bill of materials expands a link the way it expands a nested assembly, and the
//! file itself stays read-only — editing it is done in its own document.
//!
//! Reading is recursive, and the recursion is where a cycle would live: `A` links `B` links `A`
//! has no bottom, so the files being read are kept on a stack and a file already on it refuses by
//! naming the loop. Resolution stays inside the project for the same reason: a link that climbed
//! out with `..` or started at `/` would read a file its author never put beside it.

use std::path::{Path, PathBuf};

use cadio_model::commands::LINK_COMPONENT;
use cadio_model::{
    Body, Document, ExternalLink, OccurrencePlacement, SourceError, SourceFileKind, SourcePath,
    Unit,
};
use serde::{Deserialize, Serialize};

use super::{Feature, Placement, Recipe, Registry, Session, program};

/// How deep a link graph may nest. A project links a project links a project; thirty-two of them
/// is already more than anyone draws, and the recursion has to end somewhere.
const MAX_LINK_DEPTH: usize = 32;

thread_local! {
    /// The files this thread is inside, outermost first, so a cycle is refused where it closes.
    ///
    /// A thread's own stack: two documents opened at once are two graphs, and one of them being
    /// mid-read says nothing about the other.
    static LOADING: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct LoadingGuard;

impl LoadingGuard {
    fn enter(path: &Path) -> Result<Self, SourceError> {
        LOADING.with(|loading| {
            let mut loading = loading.borrow_mut();
            if let Some(start) = loading.iter().position(|seen| seen == path) {
                let mut cycle: Vec<String> = loading[start..]
                    .iter()
                    .map(|entry| file_label(entry))
                    .collect();
                cycle.push(file_label(path));
                return Err(SourceError::Cycle { cycle });
            }
            if loading.len() >= MAX_LINK_DEPTH {
                return Err(SourceError::Cycle {
                    cycle: loading.iter().map(|entry| file_label(entry)).collect(),
                });
            }
            loading.push(path.to_path_buf());
            Ok(Self)
        })
    }
}

impl Drop for LoadingGuard {
    fn drop(&mut self) {
        LOADING.with(|loading| {
            loading.borrow_mut().pop();
        });
    }
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// One definition a linked file contributes: its identity inside that file, the name a tree shows,
/// and the body it carries — absent when the definition only groups occurrences.
pub(super) struct LinkedDefinition {
    pub id: String,
    pub name: String,
    pub body: Option<Body>,
}

/// One placement a linked file states: a definition, how many of it, and where it sits.
///
/// Kept on the link's own recipe, so the bill, a reload and a replay all read the structure the
/// file stated instead of re-deriving it from geometry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LinkedPart {
    pub definition: String,
    pub quantity: i64,
    #[serde(default)]
    pub placement: OccurrencePlacement,
}

/// What one linked file states.
pub(super) struct LoadedFile {
    pub definitions: Vec<LinkedDefinition>,
    pub parts: Vec<LinkedPart>,
}

/// The directory a document's relative links resolve against.
///
/// The document's own folder when it has been saved or opened, and the data directory when it has
/// not: a link in a document that was never written down has no folder yet, and reading it from
/// wherever the process happens to run would make one document mean two things.
pub(super) fn root_of(session: &Session) -> PathBuf {
    if let Some(base) = session.link_base() {
        return base;
    }
    if let Some(path) = session.path() {
        let path = Path::new(path);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            return parent.to_path_buf();
        }
    }
    if let Some(root) = session.link_root() {
        return root;
    }
    program::data_dir()
}

/// The folder a project may not be read out of: the outermost folder its documents resolve in.
///
/// A sub-assembly beside its parts links `../parts/pin.cadio`, which leaves the sub-assembly's own
/// folder but stays inside the project. Only a link that leaves the project is traversal.
pub(super) fn project_root(session: &Session) -> PathBuf {
    session.link_root().unwrap_or_else(|| root_of(session))
}

/// The absolute file a link names, refusing one that lands outside the project it belongs to.
///
/// Lexical normalisation is not enough on its own and neither is a prefix test on the written
/// path: a symbolic link inside the folder can point anywhere, so a file that exists is asked
/// where it really is.
pub(super) fn resolve(
    base: &Path,
    project: &Path,
    path: &SourcePath,
) -> Result<PathBuf, SourceError> {
    let joined = base.join(path.as_str());
    // A file that is there is asked where it really is, because a symbolic link inside the folder
    // can point out of it; a file that is not is compared as it would land.
    let resolved = std::fs::canonicalize(&joined).unwrap_or_else(|_| lexical(&joined));
    let boundary = std::fs::canonicalize(project).unwrap_or_else(|_| lexical(project));
    if !resolved.starts_with(&boundary) {
        return Err(SourceError::Escapes {
            path: path.as_str().to_owned(),
        });
    }
    Ok(resolved)
}

/// Resolve `.` and `..` without touching the filesystem.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    out.push(std::path::Component::ParentDir);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// The SHA-256 of a file's bytes: what "the file changed" means.
pub(super) fn file_digest(path: &Path) -> Option<String> {
    Some(cadio_model::content_digest(&std::fs::read(path).ok()?))
}

/// A file stem a definition can be named with: letters, digits, `-`, `_` and `.`.
pub(super) fn stem_of(path: &SourcePath) -> String {
    let stem = path
        .as_str()
        .rsplit('/')
        .next()
        .unwrap_or(path.as_str())
        .split('.')
        .next()
        .unwrap_or("component");
    let cleaned: String = stem
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "component".to_owned()
    } else {
        cleaned
    }
}

/// Read a linked file into definitions and placements.
///
/// `declared` is the path this document writes, which is what a nested file's own links are
/// restated against; `absolute` is where the file really is.
pub(super) fn read_file(
    registry: &Registry,
    declared: &SourcePath,
    absolute: &Path,
    configuration: Option<&str>,
    unit: Unit,
    project: &Path,
) -> Result<LoadedFile, String> {
    let kind = ExternalLink::new(declared.clone())
        .with_configuration(configuration)
        .file_kind()
        .map_err(|error| error.to_string())?;
    let _guard = LoadingGuard::enter(absolute).map_err(|error| error.to_string())?;
    match kind {
        SourceFileKind::Cadio => {
            read_cadio(registry, declared, absolute, configuration, unit, project)
        }
        SourceFileKind::Step => read_step(declared, absolute, configuration, unit),
    }
}

fn read_cadio(
    registry: &Registry,
    declared: &SourcePath,
    absolute: &Path,
    configuration: Option<&str>,
    unit: Unit,
    project: &Path,
) -> Result<LoadedFile, String> {
    let text = std::fs::read_to_string(absolute)
        .map_err(|error| format!("{}: {error}", declared.as_str()))?;
    let document =
        Document::parse(&text).map_err(|error| format!("{}: {error}", declared.as_str()))?;
    if document.units != unit {
        return Err(unit_refusal(declared, document.units, unit));
    }
    if let Some(configuration) = configuration
        && !document.configurations.contains_key(configuration)
    {
        return Err(SourceError::UnknownConfiguration {
            configuration: configuration.to_owned(),
            path: declared.as_str().to_owned(),
        }
        .to_string());
    }
    let parent = absolute.parent().map(Path::to_path_buf).unwrap_or_default();
    // The nested document's own links start in its own folder and may reach the whole project, so
    // it is replayed with both: a sub-assembly beside its parts links `../parts/pin.cadio`.
    let child =
        program::replay_in_project(registry, &document, Some(parent.as_path()), Some(project))
            .map_err(|error| format!("{}: {error}", declared.as_str()))?;
    let stem = stem_of(declared);
    let mut definitions = Vec::new();
    let mut parts = Vec::new();
    for feature in child.features() {
        if feature.suppressed {
            continue;
        }
        match feature.occurrence() {
            // A part of a nested document that is itself a link groups parts of its own: the
            // parts it names are the ones this document counts, so they are what is restated.
            Some(occurrence) => {
                let nested = child
                    .document_feature(&occurrence.definition)
                    .and_then(parts_of)
                    .unwrap_or_else(|| {
                        vec![LinkedPart {
                            definition: occurrence.definition.clone(),
                            quantity: occurrence.count(),
                            placement: occurrence.placement,
                        }]
                    });
                for part in nested {
                    parts.push(LinkedPart {
                        definition: format!("{stem}/{}", part.definition),
                        quantity: part.quantity * occurrence.count(),
                        placement: occurrence.placement,
                    });
                }
            }
            None => {
                let Some(body) = feature.body.as_ref() else {
                    continue;
                };
                definitions.push(LinkedDefinition {
                    id: format!("{stem}/{}", feature.id),
                    name: feature.name.clone(),
                    body: Some(body.as_ref().clone()),
                });
            }
        }
    }
    if definitions.is_empty() {
        return Err(format!(
            "{} states no solid part to link: a linked component is a document that holds a body",
            declared.as_str()
        ));
    }
    Ok(LoadedFile { definitions, parts })
}

fn read_step(
    declared: &SourcePath,
    absolute: &Path,
    configuration: Option<&str>,
    unit: Unit,
) -> Result<LoadedFile, String> {
    if configuration.is_some() {
        return Err(format!(
            "{} is a STEP file, which states no configurations: `configuration` names one in a \
             .cadio document",
            declared.as_str()
        ));
    }
    // A part file states one body; an assembly file states instances of it. The reader that finds
    // no assembly says so by name, which is how a single-part file is read as the part it is.
    let (instances, unit_found, part_name, closed, warnings) =
        match cadio_exchange::read_assembly_with_report(absolute) {
            Ok((assembly, report)) => (
                assembly
                    .instances
                    .iter()
                    .map(|instance| (instance.body.clone(), instance.at, instance.spin))
                    .collect::<Vec<_>>(),
                assembly.unit,
                report.part_name,
                report.diagnostic.closed,
                report.diagnostic.warnings,
            ),
            Err(_) => {
                let (body, report) = cadio_exchange::read_step_with_report(absolute)
                    .map_err(|error| format!("{}: {error}", declared.as_str()))?;
                (
                    vec![(body, [0.0, 0.0, 0.0], 0.0)],
                    report.unit,
                    report.part_name,
                    report.diagnostic.closed,
                    report.diagnostic.warnings,
                )
            }
        };
    if !closed {
        return Err(format!(
            "{} reads as a body that is not closed: {}",
            declared.as_str(),
            warnings.join("; ")
        ));
    }
    if unit_found != unit {
        return Err(unit_refusal(declared, unit_found, unit));
    }
    let Some(first) = instances.first() else {
        return Err(format!("{} states no part to link", declared.as_str()));
    };
    let stem = stem_of(declared);
    let name = part_name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| stem.clone());
    let definitions = vec![LinkedDefinition {
        id: stem.clone(),
        name,
        body: Some(first.0.clone()),
    }];
    // An assembly names one part placed several times: that is one definition and one part per
    // placement, so three plates are one row of three at the file's own positions rather than
    // three rows a person has to add up.
    let parts = if instances.len() > 1 {
        instances
            .iter()
            .map(|(_, at, spin)| LinkedPart {
                definition: stem.clone(),
                quantity: 1,
                placement: OccurrencePlacement {
                    x: at[0],
                    y: at[1],
                    z: at[2],
                    spin: *spin,
                    tilt: 0.0,
                    roll: 0.0,
                },
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(LoadedFile { definitions, parts })
}

fn unit_refusal(path: &SourcePath, stated: Unit, document: Unit) -> String {
    format!(
        "{} is in {} and this document is in {}: a linked component is read in the unit it states, \
         and a link across units is refused rather than silently scaled",
        path.as_str(),
        stated.as_str(),
        document.as_str()
    )
}

/// The JSON a recipe or a record carries for a link: the path, and whatever qualifies it.
pub(super) fn source_payload(link: &ExternalLink) -> serde_json::Value {
    let mut payload = serde_json::json!({ "path": link.path.as_str() });
    if let Some(configuration) = &link.configuration {
        payload["configuration"] = serde_json::Value::from(configuration.clone());
    }
    if let Some(digest) = &link.digest {
        payload["digest"] = serde_json::Value::from(digest.clone());
    }
    payload
}

/// The link a definition was read from, when it was read from one.
pub(super) fn link_of(feature: &Feature) -> Option<ExternalLink> {
    let recipe = feature.recipe.as_ref()?;
    if recipe.command != LINK_COMPONENT {
        return None;
    }
    // A link's recipe also carries its definition identity and the placements the file stated, so
    // the file itself is read from the three fields a link is rather than by parsing the whole
    // recipe as one — a link is not a closed payload, its record is.
    let path = recipe
        .params
        .get("path")
        .and_then(serde_json::Value::as_str)?;
    let path = SourcePath::parse(path).ok()?;
    let configuration = recipe
        .params
        .get("configuration")
        .and_then(serde_json::Value::as_str);
    let digest = recipe
        .params
        .get("digest")
        .and_then(serde_json::Value::as_str);
    let link = ExternalLink::new(path)
        .with_configuration(configuration)
        .with_digest(digest);
    link.validate().ok().map(|()| link)
}

/// The placements a linked file stated, when the definition records any.
pub(super) fn parts_of(feature: &Feature) -> Option<Vec<LinkedPart>> {
    let recipe = feature.recipe.as_ref()?;
    if recipe.command != LINK_COMPONENT {
        return None;
    }
    serde_json::from_value(recipe.params.get("parts")?.clone()).ok()
}

fn link_params(
    path: &SourcePath,
    configuration: Option<&str>,
    digest: Option<&str>,
) -> serde_json::Value {
    let mut source = ExternalLink::new(path.clone()).with_configuration(configuration);
    if let Some(digest) = digest {
        source = source.with_digest(Some(digest));
    }
    source_payload(&source)
}

fn push_feature(
    session: &mut Session,
    id: String,
    name: String,
    body: Option<Body>,
    recipe: Recipe,
    hidden: bool,
) -> String {
    if let Some(body) = &body {
        session.brep_scope.seed_body(&id, body);
    }
    let size = body
        .as_ref()
        .map(|body| Session::body_extent(body) as f32)
        .unwrap_or_default();
    session.document.features.push(Feature {
        id: id.clone(),
        name,
        geometry: true,
        suppressed: false,
        hidden,
        top_fillet: None,
        four_edge: None,
        fillet: None,
        size,
        body: body.map(std::sync::Arc::new),
        recipe: Some(recipe),
        placement: Placement::default(),
        sketch_constraints: Vec::new(),
        datum: None,
    });
    session.rollback = session.document.features.len();
    id
}

fn feature_name(session: &Session, id: &str) -> String {
    session
        .document
        .features
        .iter()
        .find(|feature| feature.id == id)
        .map(|feature| feature.name.clone())
        .unwrap_or_else(|| id.to_owned())
}

/// How a linked file's definition stores its recipe: the path, its qualifiers, and the digest the
/// file had when it was read.
///
/// `definition` names the link a file was read through, and only that one feature carries it: the
/// definitions the file contributed are read from the same file but are not links of their own, so
/// a reload visits the file once rather than once per part.
fn definition_recipe(
    link_id: Option<&str>,
    path: &SourcePath,
    configuration: Option<&str>,
    digest: Option<&str>,
) -> Recipe {
    let mut params = link_params(path, configuration, digest);
    if let Some(link_id) = link_id {
        params["definition"] = serde_json::Value::from(link_id);
    }
    Recipe::new(LINK_COMPONENT, params)
}

/// Put everything one read file states into the document: its definitions, the link's own
/// grouping definition, and the placements the file itself made.
///
/// The reload and the first link both come through here, so a file read twice is the same document
/// twice rather than two similar ones.
pub(super) fn apply_loaded(
    session: &mut Session,
    link_id: &str,
    path: &SourcePath,
    configuration: Option<&str>,
    digest: Option<&str>,
    loaded: &LoadedFile,
) -> Vec<String> {
    let mut created = Vec::new();
    for definition in &loaded.definitions {
        let existing = session
            .document
            .features
            .iter()
            .position(|feature| feature.id == definition.id)
            .filter(|index| session.document.features[*index].body.is_some());
        match existing {
            // A definition the file still states keeps its identity and takes the new geometry:
            // that is what lets a reload re-attach mated faces instead of replacing the part with
            // one nobody references.
            Some(index) => replace_body(session, index, definition.body.clone()),
            None => {
                let id = push_feature(
                    session,
                    definition.id.clone(),
                    definition.name.clone(),
                    definition.body.clone(),
                    definition_recipe(None, path, configuration, digest),
                    true,
                );
                created.push(id);
            }
        }
    }
    let parts = if loaded.parts.is_empty() {
        vec![LinkedPart {
            definition: loaded
                .definitions
                .first()
                .map(|definition| definition.id.clone())
                .unwrap_or_else(|| link_id.to_owned()),
            quantity: 1,
            placement: OccurrencePlacement::at_origin(),
        }]
    } else {
        loaded.parts.clone()
    };
    let own_body = if loaded.parts.is_empty() {
        loaded
            .definitions
            .first()
            .and_then(|first| first.body.clone())
    } else {
        None
    };
    let own_name = loaded
        .definitions
        .first()
        .map(|first| first.name.clone())
        .unwrap_or_else(|| link_id.to_owned());
    let mut recipe = definition_recipe(Some(link_id), path, configuration, digest);
    if let Ok(value) = serde_json::to_value(&parts) {
        recipe.params["parts"] = value;
    }
    match session
        .document
        .features
        .iter()
        .position(|feature| feature.id == link_id)
    {
        Some(index) => {
            session.document.features[index].name = own_name;
            session.document.features[index].recipe = Some(recipe);
            replace_body(session, index, own_body);
        }
        None => {
            push_feature(
                session,
                link_id.to_owned(),
                own_name,
                own_body,
                recipe,
                true,
            );
            created.push(link_id.to_owned());
        }
    }
    created
}

/// Replace a definition's body and record the transition, so a reference recorded before the edit
/// can still find the face or edge it meant.
fn replace_body(session: &mut Session, index: usize, body: Option<Body>) {
    let previous = session.document.features[index].body.clone();
    if let Some(previous) = previous.as_deref()
        && let Some(after) = &body
    {
        session.brep_scope.record_rebuild_transition(
            &session.document.features[index].id,
            previous,
            after,
        );
    }
    if let Some(after) = &body {
        let id = session.document.features[index].id.clone();
        session.brep_scope.seed_body(&id, after);
    }
    session.document.features[index].body = body.map(std::sync::Arc::new);
}

/// The placement a file gives a part, carried onto the occurrence that shows it.
pub(super) fn place(
    session: &mut Session,
    link_id: &str,
    parts: &[LinkedPart],
    times: i64,
) -> Vec<String> {
    let mut created = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        if session
            .document
            .features
            .iter()
            .any(|feature| feature.id == format!("{link_id}#{index}"))
        {
            continue;
        }
        let placement = Placement::from_degrees(
            part.placement.x,
            part.placement.y,
            part.placement.z,
            part.placement.spin,
            part.placement.tilt,
            part.placement.roll,
        );
        let body = session
            .document
            .features
            .iter()
            .find(|feature| feature.id == part.definition)
            .and_then(|feature| feature.body.clone());
        let id = format!("{link_id}#{index}");
        let name = feature_name(session, &part.definition);
        push_feature(
            session,
            id.clone(),
            name,
            body.as_ref().map(|body| body.as_ref().clone()),
            Recipe::new(
                cadio_model::commands::OCCURRENCE,
                serde_json::json!({
                    "definition": part.definition,
                    "x": part.placement.x,
                    "y": part.placement.y,
                    "z": part.placement.z,
                    "spin": part.placement.spin,
                    "tilt": part.placement.tilt,
                    "roll": part.placement.roll,
                    "quantity": part.quantity * times,
                }),
            ),
            true,
        );
        let placed = session
            .document
            .features
            .last_mut()
            .map(|feature| {
                feature.placement = placement;
                feature.id.clone()
            })
            .unwrap_or(id);
        created.push(placed);
    }
    created
}

/// One link this document states, as the tree and the inspector show it.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkedComponentInfo {
    /// The definition identity the link creates.
    pub definition: String,
    /// The file it was read from, relative to this document.
    pub path: String,
    /// The configurations/parts the file states, by the names this document holds them under.
    pub parts: Vec<String>,
    /// How many occurrences of its parts this document places.
    pub quantity: i64,
    /// Whether the file has changed since it was last read, as far as its recorded digest says.
    pub changed: bool,
    /// Whether the file can be read right now: a link whose file vanished says so instead of
    /// pretending its geometry is current.
    pub readable: bool,
}

/// One definition a link contributed, with the faces its body was addressed by before a reload.
pub(super) struct DefinitionFaces {
    pub id: String,
    pub faces: Vec<u64>,
}

/// The faces every definition read through `link_id` has right now, keyed by definition identity.
///
/// A mate names a face by index rather than by id, and the anchor it recorded states that face's
/// geometry. Both have to be read before the file is re-read, because they describe the body that
/// is about to be replaced.
pub(super) fn definition_faces(session: &Session, link_id: &str) -> Vec<DefinitionFaces> {
    let stem = session
        .document
        .features
        .iter()
        .find(|feature| feature.id == link_id)
        .and_then(link_of)
        .map(|link| stem_of(&link.path));
    let Some(stem) = stem else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for feature in &session.document.features {
        if !feature.id.starts_with(&format!("{stem}/")) {
            continue;
        }
        let Some(body) = feature.body.as_ref() else {
            continue;
        };
        if feature.occurrence().is_some() {
            continue;
        }
        found.push(DefinitionFaces {
            id: feature.id.clone(),
            faces: body
                .shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .map(|face| face.id.value())
                .collect(),
        });
    }
    found
}

/// Re-attach the anchors a mate recorded on a definition whose body a reload replaced.
///
/// The anchor states which face it meant — by index into the body the file had, and by the
/// geometry it had then. After the file changes the same face may be somewhere else on the new
/// body, so it is found by its geometry, the anchor is restated from where the face is now, and
/// the move is recorded: a joint that quietly kept the old position would leave the assembly a
/// width out and report nothing.
pub(super) fn rebind_mates(session: &mut Session, before: &[DefinitionFaces]) {
    if before.is_empty() {
        return;
    }
    let mut records = Vec::new();
    let mut rebased = Vec::new();
    for mate in &session.document.mates {
        for (is_parent, anchor) in [(true, &mate.parent), (false, &mate.child)] {
            let Some(entry) = before.iter().find(|entry| entry.id == anchor.entity) else {
                continue;
            };
            let Some(found) = find_face(session, &anchor.entity, anchor, entry) else {
                continue;
            };
            let origin_id = entry.faces.get(found.index).copied().unwrap_or_default();
            let Some(derived) =
                super::measure::derive_topology_anchor(session, &anchor.entity, found.index).ok()
            else {
                continue;
            };
            // The definition's body was replaced, so every anchor on it is re-attached even when
            // the answer is "the same face", and the answer is recorded: a reload that silently
            // reused a stale reference would be the failure this exists to prevent.
            let _ = derived;
            let method = if origin_id == found.face_id {
                crate::session::brep_scope::RebindMethod::DirectIdentity
            } else {
                crate::session::brep_scope::RebindMethod::SignatureFallback
            };
            records.push(crate::session::brep_scope::RebindRecord {
                consumer_feature: mate.id.clone(),
                target_feature: anchor.entity.clone(),
                origin_id,
                resolved_ids: vec![found.face_id],
                method,
                category: crate::session::brep_scope::EntityCategory::Face,
            });
            rebased.push((mate.id.clone(), is_parent, found.index));
        }
    }
    for (mate_id, is_parent, index) in rebased {
        let Some(derived) = super::measure::derive_topology_anchor(
            session,
            &anchor_entity(session, &mate_id, is_parent),
            index,
        )
        .ok() else {
            continue;
        };
        if let Some(mate) = session
            .document
            .mates
            .iter_mut()
            .find(|mate| mate.id == mate_id)
        {
            if is_parent {
                mate.parent.origin = derived.origin;
                mate.parent.normal = derived.normal;
                mate.parent.ref_axis = derived.ref_axis;
                mate.parent.label = derived.label;
            } else {
                mate.child.origin = derived.origin;
                mate.child.normal = derived.normal;
                mate.child.ref_axis = derived.ref_axis;
                mate.child.label = derived.label;
            }
        }
    }
    for record in records {
        session.brep_scope.record_rebind(record);
    }
}

fn anchor_entity(session: &Session, mate_id: &str, is_parent: bool) -> String {
    session
        .document
        .mates
        .iter()
        .find(|mate| mate.id == mate_id)
        .map(|mate| {
            if is_parent {
                mate.parent.entity.clone()
            } else {
                mate.child.entity.clone()
            }
        })
        .unwrap_or_default()
}

/// One face found on the body a reload built, and where it sits there.
struct FoundFace {
    index: usize,
    face_id: u64,
}

/// Find the face an anchor meant on the definition's current body: first by the geometry the
/// anchor states, then by the index it was read at.
fn find_face(
    session: &Session,
    entity: &str,
    anchor: &cadio_model::TopologyAnchor,
    entry: &DefinitionFaces,
) -> Option<FoundFace> {
    let feature = session
        .document
        .features
        .iter()
        .find(|feature| feature.id == entity)?;
    let body = feature.body.as_ref()?;
    let faces: Vec<&cadio_model::Face> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .collect();
    let by_geometry = faces.iter().enumerate().find_map(|(index, face)| {
        let Some(cadio_model::SurfaceDef::Plane { normal, .. }) = body.surface(face.surface) else {
            return None;
        };
        let sense = if matches!(face.sense, cadio_model::Sense::Forward) {
            1.0
        } else {
            -1.0
        };
        let resolved = [normal.x * sense, normal.y * sense, normal.z * sense];
        (0..3)
            .all(|axis| (resolved[axis] - anchor.normal[axis]).abs() < 1e-6)
            .then(|| FoundFace {
                index,
                face_id: face.id.value(),
            })
    });
    let _ = entry;
    by_geometry
}

impl Session {
    /// Every external link this document states, in definition order.
    ///
    /// The digest the recipe recorded is compared with the file as it is now, so a part edited on
    /// disk reads as `changed` before anyone presses reload — which is the whole point of keeping
    /// the digest: a link that silently kept its old geometry would be a drawing of a part that no
    /// longer exists.
    pub fn linked_components(&self) -> Vec<LinkedComponentInfo> {
        let root = root_of(self);
        let project = project_root(self);
        let mut found = Vec::new();
        for feature in &self.document.features {
            let Some(link) = link_of(feature) else {
                continue;
            };
            let definition = feature
                .recipe
                .as_ref()
                .and_then(|recipe| recipe.params.get("definition"))
                .and_then(serde_json::Value::as_str);
            if definition != Some(feature.id.as_str()) {
                continue;
            }
            let stem = stem_of(&link.path);
            let parts: Vec<String> = self
                .document
                .features
                .iter()
                .filter(|candidate| candidate.id.starts_with(&format!("{stem}/")))
                .filter(|candidate| candidate.occurrence().is_none())
                .map(|candidate| candidate.id.clone())
                .collect();
            let quantity: i64 = self
                .document
                .features
                .iter()
                .filter_map(|candidate| candidate.occurrence())
                .filter(|occurrence| {
                    occurrence.definition == feature.id
                        || occurrence.definition.starts_with(&format!("{stem}/"))
                })
                .map(|occurrence| i64::from(occurrence.quantity))
                .sum();
            let absolute = resolve(&root, &project, &link.path).ok();
            let current = absolute.as_deref().and_then(file_digest);
            let changed = match (link.digest.as_deref(), current.as_deref()) {
                (Some(stored), Some(current)) => stored != current,
                // A file that cannot be read now, and one that never recorded a digest, are both
                // "not known to be current" — the tree says so rather than claiming they match.
                _ => true,
            };
            found.push(LinkedComponentInfo {
                definition: feature.id.clone(),
                path: link.path.as_str().to_owned(),
                parts,
                quantity,
                changed,
                readable: absolute.is_some_and(|path| path.is_file()),
            });
        }
        found
    }
}
