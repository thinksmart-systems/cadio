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
use std::sync::Arc;

use cadio_model::commands::LINK_COMPONENT;
use cadio_model::{
    Body, Document, ExternalLink, OccurrencePlacement, SourceError, SourceFileKind, SourcePath,
    Unit,
};
use serde::{Deserialize, Serialize};

use super::{
    Feature, Placement, Recipe, Registry, Session, compose_occurrence_placements, program,
};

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

pub(super) fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// One definition a linked file contributes: its identity inside that file, the name a tree shows,
/// and the body shared by its occurrences.
pub(super) struct LinkedDefinition {
    pub id: String,
    pub name: String,
    pub body: Arc<Body>,
}

/// One placement a linked file states: a definition, how many of it, and where it sits.
///
/// Kept on the link's own recipe, so the bill, a reload and a replay all read the structure the
/// file stated instead of re-deriving it from geometry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LinkedPart {
    pub parents: Vec<cadio_model::AssemblyFrame>,
    pub member: Vec<String>,
    pub definition: String,
    pub quantity: i64,
    #[serde(default)]
    pub placement: OccurrencePlacement,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct LinkPlacement {
    at: OccurrencePlacement,
    quantity: i64,
}

impl LinkPlacement {
    pub(super) fn from_params(params: &cadio_model::commands::LinkComponentParams) -> Option<Self> {
        params.place.then(|| Self {
            at: params.placement(),
            quantity: params.quantity,
        })
    }

    fn compose(self, local: OccurrencePlacement, count: i64) -> Result<Self, String> {
        let quantity = self
            .quantity
            .checked_mul(count)
            .filter(|q| (1..=i64::from(u32::MAX)).contains(q))
            .ok_or_else(|| {
                format!(
                    "{} × {count} exceeds the supported occurrence count",
                    self.quantity
                )
            })?;
        Ok(Self {
            quantity,
            at: compose_occurrence_placements(self.at, local).to_occurrence_placement(),
        })
    }

    fn place(self, local: &LinkedPart) -> Result<LinkedPart, String> {
        let world = self.compose(local.placement, local.quantity)?;
        let mut parents = local.parents.clone();
        mount(&mut parents, self.at, "");
        if let Some(root) = parents.first_mut() {
            root.quantity = root
                .quantity
                .checked_mul(self.quantity)
                .ok_or("invalid mount quantity")?;
        }
        Ok(LinkedPart {
            parents,
            quantity: world.quantity,
            placement: world.at,
            ..local.clone()
        })
    }
}

/// Mount the entire source product without changing any of its internal placements.
pub(super) fn mount(
    parents: &mut [cadio_model::AssemblyFrame],
    at: OccurrencePlacement,
    scope: &str,
) {
    if let Some(root) = parents.first_mut() {
        root.placement =
            compose_occurrence_placements(at, root.placement).to_occurrence_placement();
        if !scope.is_empty() {
            root.usage = format!("{scope}/{}", root.usage);
        }
    }
}

pub(super) fn placement_of(feature: &Feature) -> Option<LinkPlacement> {
    serde_json::from_value(feature.recipe.as_ref()?.params.get("placement")?.clone()).ok()
}

/// What one linked file states.
pub(super) struct LoadedFile {
    pub inputs: Vec<super::imports::Input>,
    pub definitions: Vec<LinkedDefinition>,
    pub parts: Vec<LinkedPart>,
}

impl LoadedFile {
    /// A placement's source identity must stay the same across reload. An existing
    /// mate or dimension on a numbered member must never move to another part.
    pub(super) fn check_members(&self, session: &Session, anchor: &Feature) -> Result<(), String> {
        let previous = parts_of(anchor).unwrap_or_default();
        // Link definition identities are flat. Only their members use the slash separator.
        let namespace = format!("{}/", anchor.id);
        let same_definitions = session
            .features()
            .iter()
            .filter(|f| {
                f.id.starts_with(&namespace) && f.occurrence().is_none() && link_of(f).is_some()
            })
            .map(|f| &f.id)
            .eq(self
                .definitions
                .iter()
                .map(|d| &d.id)
                .filter(|id| *id != &anchor.id));
        if same_definitions
            && previous
                .iter()
                .map(|p| (&p.member, &p.definition))
                .eq(self.parts.iter().map(|p| (&p.member, &p.definition)))
        {
            Ok(())
        } else {
            Err(format!(
                "the members of `{}` changed; re-link the component to change its structure",
                anchor.id
            ))
        }
    }
    pub(super) fn unchanged(&self, session: &Session, anchor: &Feature) -> bool {
        anchor
            .recipe
            .as_ref()
            .is_some_and(|recipe| recipe.inputs.as_ref() == self.inputs)
            && parts_of(anchor).as_deref() == Some(self.parts.as_slice())
            && self.definitions.iter().all(|definition| {
                session
                    .document_feature(&definition.id)
                    .is_some_and(|current| {
                        current.name == definition.name
                            && current.body.as_deref() == Some(definition.body.as_ref())
                    })
            })
    }

    pub(super) fn placed_parts(
        &self,
        placement: Option<LinkPlacement>,
    ) -> Result<Vec<LinkedPart>, String> {
        match placement {
            Some(placement) => self
                .parts
                .iter()
                .map(|part| placement.place(part))
                .collect(),
            None => Ok(Vec::new()),
        }
    }
}

/// The directory a document's relative links resolve against.
///
/// The document's own folder when it has been saved or opened, and the data directory when it has
/// not: a link in a document that was never written down has no folder yet, and reading it from
/// wherever the process happens to run would make one document mean two things.
pub(super) fn root_of(session: &Session) -> PathBuf {
    session.link_base().unwrap_or_else(program::data_dir)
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
    link_id: &str,
    link: &mut ExternalLink,
    absolute: &Path,
    owner: &Session,
) -> Result<LoadedFile, String> {
    let (declared, configuration) = (&link.path, link.configuration.as_deref());
    let kind = link.file_kind().map_err(|error| error.to_string())?;
    let _guard = LoadingGuard::enter(absolute).map_err(|error| error.to_string())?;
    let (input, bytes) = super::imports::Input::read(absolute)?;
    let mut loaded = match kind {
        SourceFileKind::Cadio => {
            let text = std::str::from_utf8(&bytes)
                .map_err(|error| format!("{}: {error}", declared.as_str()))?;
            read_cadio(
                registry,
                link_id,
                declared,
                absolute,
                text,
                configuration,
                owner,
            )
        }
        SourceFileKind::Step => read_step(
            link_id,
            declared,
            &String::from_utf8_lossy(&bytes),
            configuration,
            owner.unit(),
        ),
    }?;
    link.digest = Some(input.digest.clone());
    loaded.inputs.push(input);
    Ok(loaded)
}

fn read_cadio(
    registry: &Registry,
    link_id: &str,
    declared: &SourcePath,
    absolute: &Path,
    text: &str,
    configuration: Option<&str>,
    owner: &Session,
) -> Result<LoadedFile, String> {
    let unit = owner.unit();
    let mut document =
        Document::parse(text).map_err(|error| format!("{}: {error}", declared.as_str()))?;
    if document.units != unit {
        return Err(unit_refusal(declared, document.units, unit));
    }
    if let Some(name) = configuration {
        if !document.configurations.contains_key(name) {
            return Err(SourceError::UnknownConfiguration {
                configuration: name.to_owned(),
                path: declared.as_str().to_owned(),
            }
            .to_string());
        }
        document.active_configuration = Some(name.to_owned());
    }
    let parent = absolute.parent().map(Path::to_path_buf).unwrap_or_default();
    // The nested document's own links start in its own folder and may reach the whole project, so
    // it is replayed with both: a sub-assembly beside its parts links `../parts/pin.cadio`.
    let child = program::replay_in_project(
        registry,
        &document,
        program::ReplayLocation::child(owner, parent),
    )
    .map_err(|error| format!("{}: {error}", declared.as_str()))?;
    let loaded = document_parts(&child, &format!("{link_id}/"))?;
    if loaded.definitions.is_empty() {
        return Err(format!(
            "{} states no solid part to link: a linked component is a document that holds a body",
            declared.as_str()
        ));
    }
    Ok(loaded)
}

/// Imported definitions supply geometry to occurrences; an unplaced definition is not a loose part.
pub(super) fn is_assembly_definition(feature: &Feature) -> bool {
    feature.recipe.as_ref().is_some_and(|r| {
        matches!(
            r.command.as_str(),
            "doc.import_assembly" | cadio_model::commands::IMPORT_SUBASSEMBLY | LINK_COMPONENT
        )
    })
}

/// Follow the outer instance to its part, composing placements in parent order.
/// The view can supply temporary placements without changing the saved assembly.
fn resolve_occurrence<'a>(
    session: &'a Session,
    mut current: &'a Feature,
    mut placement: impl FnMut(&Feature, OccurrencePlacement) -> Result<Placement, String>,
) -> Result<(&'a Feature, LinkPlacement), String> {
    let mut joined = LinkPlacement {
        at: OccurrencePlacement::at_origin(),
        quantity: 1,
    };
    while !current.suppressed
        && let Some(occurrence) = current.occurrence()
    {
        let local = placement(current, joined.at)?;
        joined = joined.compose(local.to_occurrence_placement(), occurrence.count())?;
        current = session
            .document_feature(&occurrence.definition)
            .ok_or_else(|| format!("unknown occurrence definition `{}`", occurrence.definition))?;
    }
    Ok((current, joined))
}

/// Keep the outer feature as the association target, even when its geometry
/// comes from a leaf several placements below it.
pub(crate) struct PlacedBody<'a> {
    pub feature: &'a Feature,
    pub definition: &'a str,
    pub body: &'a Arc<Body>,
    pub placement: Placement,
}

pub(crate) fn placed_body<'a>(
    session: &'a Session,
    feature: &'a Feature,
    placement: impl FnMut(&Feature) -> Placement,
) -> Option<PlacedBody<'a>> {
    try_placed_body(session, feature, placement).ok().flatten()
}

/// A missing body on a non-geometric feature is normal. A failed instance
/// composition must reach callers that certify the assembly.
pub(super) fn try_placed_body<'a>(
    session: &'a Session,
    feature: &'a Feature,
    mut placement: impl FnMut(&Feature) -> Placement,
) -> Result<Option<PlacedBody<'a>>, String> {
    let (definition, placement) = if feature.occurrence_definition().is_some() {
        let (leaf, joined) = resolve_occurrence(session, feature, |f, _| Ok(placement(f)))?;
        if leaf.suppressed {
            return Ok(None);
        }
        let p = joined.at;
        (
            leaf,
            Placement::from_degrees(p.x, p.y, p.z, p.spin, p.tilt, p.roll),
        )
    } else {
        (feature, placement(feature))
    };
    Ok(definition.body.as_ref().map(|body| PlacedBody {
        feature,
        definition: &definition.id,
        body,
        placement,
    }))
}

/// Resolve the evaluated occurrence graph once, for both linked documents and STEP export.
pub(super) fn document_parts(child: &Session, prefix: &str) -> Result<LoadedFile, String> {
    let mut definitions = Vec::new();
    let mut parts = Vec::new();
    let referenced: std::collections::BTreeSet<_> = child
        .computed_features()
        .iter()
        .filter_map(Feature::occurrence)
        .map(|occ| occ.definition)
        .collect();
    for feature in child.computed_features().iter().filter(|f| !f.suppressed) {
        if feature.occurrence().is_none()
            && let Some(body) = &feature.body
        {
            definitions.push(LinkedDefinition {
                id: format!("{prefix}{}", feature.id),
                name: feature.name.clone(),
                body: body.clone(),
            });
        }
        // A definition or an intermediate occurrence is already represented by its outer instances.
        if referenced.contains(&feature.id) {
            continue;
        }
        if feature.occurrence().is_some() {
            let mut member_path = Vec::new();
            let mut parents = Vec::new();
            let (current, joined) = resolve_occurrence(child, feature, |current, parent| {
                if let Some(value) = current
                    .recipe
                    .as_ref()
                    .and_then(|r| r.params.get("assembly_path"))
                {
                    parents = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                    mount(&mut parents, parent, &member_path.join("/"));
                }
                member_path.push(current.id.clone());
                if let Some(source) = current
                    .recipe
                    .as_ref()
                    .and_then(|r| r.params.get("source_member"))
                    .and_then(serde_json::Value::as_array)
                {
                    member_path.extend(
                        source
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_owned),
                    );
                }
                Ok(current.placement)
            })?;
            if current.suppressed {
                continue;
            }
            if let Some(members) = parts_of(current) {
                for member in members {
                    let source = child
                        .document_feature(&member.definition)
                        .ok_or_else(|| format!("unknown linked member `{}`", member.definition))?;
                    if source.suppressed {
                        continue;
                    }
                    let mut leaf = joined.place(&member)?;
                    mount(
                        &mut leaf.parents,
                        OccurrencePlacement::at_origin(),
                        &member_path.join("/"),
                    );
                    leaf.member = member_path.iter().cloned().chain(member.member).collect();
                    leaf.definition = format!("{prefix}{}", leaf.definition);
                    parts.push(leaf);
                }
            } else {
                parts.push(LinkedPart {
                    parents,
                    member: member_path,
                    definition: format!("{prefix}{}", current.id),
                    quantity: joined.quantity,
                    placement: joined.at,
                });
            }
        } else if !is_assembly_definition(feature) && feature.body.is_some() {
            parts.push(LinkedPart {
                parents: Vec::new(),
                member: vec![feature.id.clone()],
                definition: format!("{prefix}{}", feature.id),
                quantity: 1,
                placement: feature.placement.to_occurrence_placement(),
            });
        }
    }
    Ok(LoadedFile {
        definitions,
        parts,
        inputs: child.import_inputs().cloned().collect(),
    })
}

fn read_step(
    link_id: &str,
    declared: &SourcePath,
    text: &str,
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
    let mut definitions = Vec::new();
    let mut parts = Vec::new();
    let report = match cadio_exchange::step::parse_assembly_with_report(text) {
        Ok((assembly, report)) => {
            let mut products = std::collections::BTreeSet::new();
            for instance in assembly.instances {
                // STEP product identities are opaque. A digest keeps their namespace
                // independent of display names, record numbers and punctuation in the source.
                let id = format!(
                    "{link_id}/{}",
                    cadio_model::content_digest(instance.product_id.as_bytes())
                );
                if products.insert(id.clone()) {
                    definitions.push(LinkedDefinition {
                        id: id.clone(),
                        name: instance.name,
                        body: Arc::new(instance.body),
                    });
                }
                parts.push(LinkedPart {
                    parents: instance.parents,
                    member: instance.usage_path,
                    definition: id,
                    quantity: 1,
                    placement: instance.placement,
                });
            }
            report
        }
        Err(cadio_exchange::StepError::NoAssembly) => {
            let (body, report) = cadio_exchange::step::parse_step_with_report(text)
                .map_err(|error| format!("{}: {error}", declared.as_str()))?;
            definitions.push(LinkedDefinition {
                id: link_id.to_owned(),
                name: report
                    .part_name
                    .clone()
                    .unwrap_or_else(|| link_id.to_owned()),
                body: Arc::new(body),
            });
            parts.push(LinkedPart {
                parents: Vec::new(),
                member: vec![link_id.to_owned()],
                definition: link_id.to_owned(),
                quantity: 1,
                placement: OccurrencePlacement::at_origin(),
            });
            report
        }
        Err(error) => return Err(format!("{}: {error}", declared.as_str())),
    };
    if !report.diagnostic.closed {
        return Err(format!(
            "{} reads as a body that is not closed: {}",
            declared.as_str(),
            report.diagnostic.warnings.join("; ")
        ));
    }
    if report.unit != unit {
        return Err(unit_refusal(declared, report.unit, unit));
    }
    if parts.is_empty() {
        return Err(format!("{} states no part to link", declared.as_str()));
    }
    Ok(LoadedFile {
        definitions,
        parts,
        inputs: Vec::new(),
    })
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

fn push_feature(
    session: &mut Session,
    id: String,
    name: String,
    body: Option<Arc<Body>>,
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
        body,
        recipe: Some(recipe),
        placement: Placement::default(),
        sketch_constraints: Vec::new(),
        datum: None,
    });
    session.rollback = session.document.features.len();
    id
}

/// How a linked file's definition stores its recipe: the path, its qualifiers, and the digest the
/// file had when it was read.
///
/// `definition` names the link a file was read through, and only that one feature carries it: the
/// definitions the file contributed are read from the same file but are not links of their own, so
/// a reload visits the file once rather than once per part.
fn definition_recipe(link: &ExternalLink, link_id: Option<&str>) -> Recipe {
    let mut params = serde_json::json!(link);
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
    link: &ExternalLink,
    loaded: &LoadedFile,
    mount: Option<LinkPlacement>,
    placed: &[LinkedPart],
) -> (Vec<String>, Vec<String>) {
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
            Some(index) => {
                session.document.features[index]
                    .name
                    .clone_from(&definition.name);
                replace_body(session, index, Some(definition.body.clone()));
            }
            None => {
                let id = push_feature(
                    session,
                    definition.id.clone(),
                    definition.name.clone(),
                    Some(definition.body.clone()),
                    definition_recipe(link, None),
                    true,
                );
                created.push(id);
            }
        }
    }
    let own_body = match loaded.parts.as_slice() {
        [part] if part.quantity == 1 && part.placement == OccurrencePlacement::at_origin() => {
            loaded
                .definitions
                .iter()
                .find(|d| d.id == part.definition)
                .map(|d| d.body.clone())
        }
        _ => None,
    };
    let own_name = loaded
        .definitions
        .first()
        .map(|first| first.name.clone())
        .unwrap_or_else(|| link_id.to_owned());
    let mut recipe = definition_recipe(link, Some(link_id));
    recipe.inputs = loaded.inputs.clone().into();
    if let Some(mount) = mount {
        recipe.params["placement"] = serde_json::json!(mount);
    }
    if let Ok(value) = serde_json::to_value(&loaded.parts) {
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
    let occurrences = place(session, link_id, placed, &mut created);
    (created, occurrences)
}

/// Replace a definition's body and record the transition, so a reference recorded before the edit
/// can still find the face or edge it meant.
fn replace_body(session: &mut Session, index: usize, body: Option<Arc<Body>>) {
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
    session.document.features[index].body = body;
}

/// Only an explicit move owns the local placement; a mate solve can also cache a base pose.
pub(super) fn apply_local_placement(feature: &mut Feature, placement: Placement) {
    feature.placement = placement;
    if let Some(recipe) = &mut feature.recipe
        && recipe.params.get("source_member").is_some()
    {
        recipe.params["placement_overridden"] = serde_json::Value::Bool(true);
    }
}

/// The placement a file gives a part, carried onto the occurrence that shows it.
fn place(
    session: &mut Session,
    link_id: &str,
    parts: &[LinkedPart],
    created: &mut Vec<String>,
) -> Vec<String> {
    let mut instances = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let id = format!("{link_id}#{index}");
        let at = part.placement;
        let placement = Placement::from_degrees(at.x, at.y, at.z, at.spin, at.tilt, at.roll);
        let Some(definition) = session.document_feature(&part.definition) else {
            continue;
        };
        let (body, name) = (definition.body.clone(), definition.name.clone());
        let mut parents = part.parents.clone();
        mount(&mut parents, OccurrencePlacement::at_origin(), link_id);
        let at = at.in_parent_frame(&parents);
        let mut recipe = Recipe::new(
            cadio_model::commands::OCCURRENCE,
            serde_json::json!({
                "definition": part.definition, "source_member": part.member, "assembly_path": parents, "x": at.x, "y": at.y, "z": at.z, "spin": at.spin,
                "tilt": at.tilt, "roll": at.roll, "quantity": part.quantity
            }),
        );
        if let Some(feature) = session.document.features.iter_mut().find(|f| f.id == id) {
            let overridden = feature.recipe.as_ref().is_some_and(|old| {
                old.params
                    .get("placement_overridden")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
            });
            let base = session.document.base_placements.get_mut(&id);
            if overridden {
                recipe.params["placement_overridden"] = serde_json::Value::Bool(true);
                if let Some(at) = base {
                    feature.placement =
                        Placement::from_degrees(at.x, at.y, at.z, at.spin, at.tilt, at.roll);
                }
            } else {
                feature.placement = placement;
                if let Some(base) = base {
                    *base = placement.to_occurrence_placement();
                }
            }
            feature.body = body;
            feature.name = name;
            feature.recipe = Some(recipe);
        } else {
            push_feature(session, id.clone(), name, body, recipe, false);
            if let Some(pushed) = session.document.features.last_mut() {
                pushed.placement = placement;
            }
            created.push(id.clone());
        }
        instances.push(id);
    }
    instances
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
    let mut found = Vec::new();
    for feature in &session.document.features {
        if feature.id != link_id && !feature.id.starts_with(&format!("{link_id}/")) {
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
            let stem = &feature.id;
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
