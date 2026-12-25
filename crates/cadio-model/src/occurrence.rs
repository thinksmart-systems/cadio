//! An occurrence: a part seen in a position, as the model states it.
//!
//! The document records an occurrence as a command and the session reads it back into this
//! type, so the model owns what an occurrence *is* while the session owns what it is placed
//! by. Nothing here carries geometry: an occurrence shows its definition's body, and copying
//! geometry per instance is what turns a bill of materials into a list someone maintains.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

/// Where an occurrence sits, and how many of the part are there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OccurrencePlacement {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Degrees about z, applied first.
    pub spin: f64,
    /// Degrees about x, applied after the spin.
    pub tilt: f64,
    /// Degrees about y, applied last.
    pub roll: f64,
}

impl OccurrencePlacement {
    /// Store the leaf in the same local coordinates as each mount in the path.
    pub fn in_parent_frame(self, path: &[AssemblyFrame]) -> Self {
        if path.is_empty() {
            self
        } else {
            self.relative_to(AssemblyFrame::parent_pose(path))
        }
    }

    pub fn at_origin() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            spin: 0.0,
            tilt: 0.0,
            roll: 0.0,
        }
    }

    /// Extract (spin, tilt, roll) in degrees from a proper row-major rotation
    /// `Ry(roll) * Rx(tilt) * Rz(spin)`. At either gimbal limit the roll is zero.
    pub fn angles_from_rotation_matrix(r: [[f64; 3]; 3]) -> (f64, f64, f64) {
        let cos_tilt = r[1][0].hypot(r[1][1]);
        let tilt = (-r[1][2]).atan2(cos_tilt);
        if cos_tilt <= 4.0 * f64::EPSILON {
            return (
                (-r[0][1]).atan2(r[0][0]).to_degrees(),
                tilt.to_degrees(),
                0.0,
            );
        }
        let spin = r[1][0].atan2(r[1][1]);
        // Undo spin so roll uses unit-scale entries even near gimbal lock.
        let (s, c) = spin.sin_cos();
        let roll = (s * r[2][1] - c * r[2][0]).atan2(c * r[0][0] - s * r[0][1]);
        (spin.to_degrees(), tilt.to_degrees(), roll.to_degrees())
    }

    pub fn is_finite(self) -> bool {
        [self.x, self.y, self.z, self.spin, self.tilt, self.roll]
            .iter()
            .all(|value| value.is_finite())
    }
}

/// One assembly on the path from a product root to an occurrence.
/// Its usage distinguishes siblings of the same product. The placement is parent-local.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssemblyFrame {
    pub product: String,
    pub name: String,
    pub usage: String,
    /// Copies of the whole product at this mount, included in each leaf's total.
    pub quantity: i64,
    pub placement: OccurrencePlacement,
}

impl AssemblyFrame {
    /// World placement of the immediate parent of a leaf.
    pub fn parent_pose(path: &[Self]) -> OccurrencePlacement {
        path.iter()
            .fold(OccurrencePlacement::at_origin(), |p, frame| {
                p.compose(frame.placement)
            })
    }
}

/// A path to an external component file, written relative to the document that declares it.
///
/// A saved document is a file someone shares, so it names its neighbours the way it finds them:
/// relatively, inside the project. An absolute path would describe one machine's disk, and a
/// `..` that climbs out of the project would make a document read files its author never put
/// beside it, so both are refused where the path is written rather than where it is read.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct SourcePath(String);

impl SourcePath {
    /// Read a source path, refusing what is not a relative path inside a project.
    pub fn parse(text: impl Into<String>) -> Result<Self, SourceError> {
        let text = text.into();
        if text.trim().is_empty() {
            return Err(SourceError::Empty);
        }
        if text.contains('\0') {
            return Err(SourceError::Malformed { path: text });
        }
        if text.starts_with('/') || text.starts_with('\\') || has_drive_prefix(&text) {
            return Err(SourceError::Absolute { path: text });
        }
        // `..` is a step up, not a traversal: a sub-assembly beside its parts links
        // `../parts/pin.cadio`, and that has to be spellable. What makes a path safe is where it
        // lands, so the project boundary is enforced when the path meets the filesystem, in the
        // session that resolves it — this parse keeps only one spelling per file.
        let mut parts: Vec<&str> = Vec::new();
        for part in text.split(['/', '\\']) {
            match part {
                "" | "." => {}
                ".." => match parts.last() {
                    Some(previous) if *previous != ".." => {
                        parts.pop();
                    }
                    _ => parts.push(".."),
                },
                other => parts.push(other),
            }
        }
        // A path of nothing but steps up names no file anywhere.
        if parts.iter().all(|part| *part == "..") {
            return Err(SourceError::Escapes { path: text });
        }
        Ok(Self(parts.join("/")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The lowercase extension, when the path names one.
    pub fn extension(&self) -> Option<String> {
        let name = self.0.rsplit('/').next()?;
        let (stem, extension) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        Some(extension.to_ascii_lowercase())
    }
}

fn has_drive_prefix(text: &str) -> bool {
    let mut characters = text.chars();
    matches!(
        (characters.next(), characters.next()),
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic()
    )
}

impl fmt::Display for SourcePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Why an external component reference was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceError {
    /// No path was written.
    Empty,
    /// The path starts at a filesystem root rather than beside its document.
    Absolute { path: String },
    /// The path climbs out of the project it belongs to.
    Escapes { path: String },
    /// The path is not a path a document can hold (a NUL byte).
    Malformed { path: String },
    /// A link definition cannot use the separator reserved for its member identities.
    BadDefinition { definition: String },
    /// The file is outside the project the document belongs to.
    OutsideProject { path: String },
    /// The file's extension is not one a linked component can be read from.
    Unsupported { path: String, extension: String },
    /// The link graph returns to a document it already contains.
    Cycle { cycle: Vec<String> },
    /// A recorded content digest is not a SHA-256 written in lowercase hex.
    BadDigest { digest: String },
    /// A named configuration does not exist in the linked document.
    UnknownConfiguration { configuration: String, path: String },
}

impl fmt::Display for SourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceError::Empty => formatter
                .write_str("an external component needs a path, and this reference names none"),
            SourceError::Absolute { path } => write!(
                formatter,
                "`{path}` is an absolute path: a document names an external component relative to \
                 the file that declares it, so the project can move"
            ),
            SourceError::Escapes { path } => write!(
                formatter,
                "`{path}` climbs out of the project with `..`: a linked component has to live \
                 beside the document that names it"
            ),
            SourceError::Malformed { path } => {
                write!(formatter, "`{path}` is not a path a document can hold")
            }
            SourceError::BadDefinition { definition } => write!(
                formatter,
                "`{definition}` is not a definition identity: use letters, digits, `-`, `_` or `.`"
            ),
            SourceError::OutsideProject { path } => write!(
                formatter,
                "`{path}` is outside this project: a linked component is read from a file beside \
                 the document that names it"
            ),
            SourceError::Unsupported { path, extension } => write!(
                formatter,
                "`{path}` has unsupported extension `{extension}`; a linked component is a \
                 .cadio, .step or .stp file"
            ),
            SourceError::Cycle { cycle } => write!(
                formatter,
                "the external component links form a cycle: {}",
                cycle.join(" -> ")
            ),
            SourceError::BadDigest { digest } => write!(
                formatter,
                "`{digest}` is not a content digest: a digest is a SHA-256 written in lowercase hex"
            ),
            SourceError::UnknownConfiguration {
                configuration,
                path,
            } => write!(
                formatter,
                "`{path}` states no configuration `{configuration}`"
            ),
        }
    }
}

impl std::error::Error for SourceError {}

/// A read-only reference to an external component file: where it is, which configuration of it
/// is read, and the content digest the reference was last checked against.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct ExternalLink {
    /// The file, written relative to the document that declares the link.
    pub path: SourcePath,
    /// The named configuration the link reads, when it reads one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration: Option<String>,
    /// The SHA-256 of the file when the link was last checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

impl ExternalLink {
    pub fn new(path: SourcePath) -> Self {
        Self {
            path,
            configuration: None,
            digest: None,
        }
    }

    /// Read a link out of the parameters a record carries: `{ path, configuration?, digest? }`.
    pub fn from_value(value: &Value) -> Result<Self, SourceError> {
        let link: ExternalLink =
            serde_json::from_value(value.clone()).map_err(|_| SourceError::Malformed {
                path: value.to_string(),
            })?;
        link.validate()?;
        Ok(link)
    }

    pub fn with_configuration(mut self, configuration: Option<&str>) -> Self {
        self.configuration = configuration
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        self
    }

    pub fn with_digest(mut self, digest: Option<&str>) -> Self {
        self.digest = digest
            .map(str::trim)
            .filter(|digest| !digest.is_empty())
            .map(|digest| digest.to_ascii_lowercase());
        self
    }

    /// Check the path, the configuration name, and a recorded digest.
    pub fn validate(&self) -> Result<(), SourceError> {
        SourcePath::parse(self.path.as_str())?;
        if let Some(configuration) = &self.configuration
            && (configuration.trim().is_empty()
                || !configuration
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
        {
            return Err(SourceError::Malformed {
                path: configuration.clone(),
            });
        }
        if let Some(digest) = &self.digest
            && !is_content_digest(digest)
        {
            return Err(SourceError::BadDigest {
                digest: digest.clone(),
            });
        }
        Ok(())
    }

    /// The file form: `.cadio`, `.step`, or `.stp`, when the link names one of them.
    pub fn file_kind(&self) -> Result<SourceFileKind, SourceError> {
        let extension = self.path.extension().unwrap_or_default();
        match extension.as_str() {
            "cadio" => Ok(SourceFileKind::Cadio),
            "step" | "stp" => Ok(SourceFileKind::Step),
            _ => Err(SourceError::Unsupported {
                path: self.path.as_str().to_owned(),
                extension,
            }),
        }
    }
}

/// The two external component formats a link can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceFileKind {
    /// A Cadio document, replayed for its definitions and occurrences.
    Cadio,
    /// A STEP part or assembly, read for its bodies.
    Step,
}

/// The digest of a file's bytes: a SHA-256 written in lowercase hex.
///
/// One function for the whole workspace, so the digest a link records and the digest a reload
/// compares are computed the same way and a document can be checked outside Cadio.
pub fn content_digest(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    let mut hasher = sha2::Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// A content digest is a SHA-256 in lowercase hex: 64 characters, no more, no less.
pub fn is_content_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .chars()
            .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character))
}

/// One declaration that a document's definition of `definition` is an external file.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct DocumentLink {
    /// The definition identity the link creates inside this document.
    pub definition: String,
    pub source: ExternalLink,
}

impl DocumentLink {
    pub fn new(definition: impl Into<String>, source: ExternalLink) -> Result<Self, SourceError> {
        let value = Self {
            definition: definition.into(),
            source,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn validate(&self) -> Result<(), SourceError> {
        Self::validate_definition(&self.definition)?;
        self.source.validate()
    }

    pub(crate) fn validate_definition(definition: &str) -> Result<(), SourceError> {
        if definition.is_empty()
            || !definition
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        {
            return Err(SourceError::BadDefinition {
                definition: definition.to_owned(),
            });
        }
        Ok(())
    }
}

/// The first cycle in a directed link graph, named from the node it returns to.
///
/// `edges` maps one document to the documents it links. Both keys and neighbours are visited in
/// order, so two runs over the same graph name the same cycle — which is what makes the refusal
/// reproducible rather than whichever branch happened to be walked first.
pub fn external_cycle(edges: &BTreeMap<String, Vec<String>>) -> Option<Vec<String>> {
    let mut visiting: Vec<String> = Vec::new();
    let mut done: Vec<String> = Vec::new();
    for start in edges.keys() {
        if done.contains(start) {
            continue;
        }
        if let Some(cycle) = walk_for_cycle(edges, start, &mut visiting, &mut done) {
            return Some(cycle);
        }
    }
    None
}

fn walk_for_cycle(
    edges: &BTreeMap<String, Vec<String>>,
    node: &str,
    visiting: &mut Vec<String>,
    done: &mut Vec<String>,
) -> Option<Vec<String>> {
    if let Some(position) = visiting.iter().position(|seen| seen == node) {
        let mut cycle: Vec<String> = visiting[position..].to_vec();
        cycle.push(node.to_owned());
        return Some(cycle);
    }
    visiting.push(node.to_owned());
    if let Some(neighbours) = edges.get(node) {
        for neighbour in neighbours {
            if let Some(cycle) = walk_for_cycle(edges, neighbour, visiting, done) {
                return Some(cycle);
            }
        }
    }
    visiting.pop();
    done.push(node.to_owned());
    None
}

/// A reference to a definition, a placement, and how many of it are there.
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    /// The identity of the feature whose body this occurrence shows.
    pub definition: String,
    pub placement: OccurrencePlacement,
    /// At least one: a part that is not there is not an occurrence.
    pub quantity: u32,
    /// The external file the definition is read from, when it is not this document's own.
    pub source: Option<ExternalLink>,
    /// When `true`, internal unconstrained mates of a sub-assembly occurrence are promoted
    /// into the parent coupled solver rather than frozen rigidly (`false` default).
    pub flexible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OccurrenceError {
    /// No definition was named.
    NoDefinition,
    /// The quantity is not a whole number of one or more.
    BadQuantity { quantity: i64 },
    /// A placement value is not a finite number.
    NotFinite { x: f64, y: f64, z: f64 },
    /// The external component reference is not one a document can hold.
    Source(SourceError),
}

impl From<SourceError> for OccurrenceError {
    fn from(value: SourceError) -> Self {
        Self::Source(value)
    }
}

impl fmt::Display for OccurrenceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OccurrenceError::NoDefinition => formatter.write_str(
                "an occurrence has to name the part it shows, and no definition was given",
            ),
            OccurrenceError::BadQuantity { quantity } => write!(
                formatter,
                "{quantity} is not a whole number of one or more: a quantity is one or more"
            ),
            OccurrenceError::NotFinite { .. } => formatter
                .write_str("an occurrence's placement has to be a finite position and turn"),
            OccurrenceError::Source(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for OccurrenceError {}

impl Occurrence {
    pub fn new(
        definition: impl Into<String>,
        placement: OccurrencePlacement,
        quantity: u32,
    ) -> Result<Self, OccurrenceError> {
        let definition = definition.into();
        if definition.trim().is_empty() {
            return Err(OccurrenceError::NoDefinition);
        }
        if quantity == 0 {
            return Err(OccurrenceError::BadQuantity { quantity: 0 });
        }
        if !placement.is_finite() {
            return Err(OccurrenceError::NotFinite {
                x: placement.x,
                y: placement.y,
                z: placement.z,
            });
        }
        Ok(Self {
            definition,
            placement,
            quantity,
            source: None,
            flexible: false,
        })
    }

    /// Mark this occurrence as flexible (`true`) or rigid (`false`, default).
    pub fn with_flexible(mut self, flexible: bool) -> Self {
        self.flexible = flexible;
        self
    }

    /// The same occurrence, of a definition that is read from an external file.
    pub fn with_source(mut self, source: ExternalLink) -> Self {
        self.source = Some(source);
        self
    }

    /// Read an occurrence out of the parameters a document record carries.
    ///
    /// A record is how an occurrence persists, so this is the one place the record's shape is
    /// interpreted: absent placement values are the origin and an absent quantity is one,
    /// while anything present and wrong is refused rather than defaulted.
    pub fn from_params(params: &Value) -> Result<Self, OccurrenceError> {
        let number = |key: &str| -> f64 { params.get(key).and_then(Value::as_f64).unwrap_or(0.0) };
        let definition = params
            .get("definition")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let quantity = match params.get("quantity") {
            None => 1,
            Some(value) => match value.as_i64() {
                Some(number) if number >= 0 && number <= i64::from(u32::MAX) => number as u32,
                _ => {
                    return Err(OccurrenceError::BadQuantity {
                        quantity: value.as_i64().unwrap_or_default(),
                    });
                }
            },
        };
        let source = match params.get("source") {
            Some(value) => Some(ExternalLink::from_value(value)?),
            None => None,
        };
        let flexible = params
            .get("flexible")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Self::new(
            definition,
            OccurrencePlacement {
                x: number("x"),
                y: number("y"),
                z: number("z"),
                spin: number("spin"),
                tilt: number("tilt"),
                roll: number("roll"),
            },
            quantity,
        )?
        .with_optional_source(source)
        .with_flexible(flexible))
    }

    fn with_optional_source(mut self, source: Option<ExternalLink>) -> Self {
        self.source = source;
        self
    }

    /// The quantity as the number the bill adds up.
    pub fn count(&self) -> i64 {
        i64::from(self.quantity)
    }
}

/// Provenance of the source used for one sub-assembly import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubassemblyRef {
    /// Source metadata identifier shared by imports of the same declared path.
    pub id: String,
    /// Human-readable sub-assembly name.
    pub name: String,
    /// Source file provenance recorded at import time.
    pub source_path: String,
    /// Physical leaf count, including the quantity of each placed occurrence.
    pub occurrence_count: usize,
    /// Canonical unit string (`mm`, `cm`, `m`, or `in`).
    pub unit: String,
    /// When `true`, internal sub-assembly mates remain flexible in the parent coupled solver.
    #[serde(default, skip_serializing_if = "crate::mate_advanced::is_false")]
    pub flexible: bool,
}

impl SubassemblyRef {
    fn source_id(path: &str) -> String {
        format!("subassembly:{}", content_digest(path.as_bytes()))
    }

    /// Construct and validate a sub-assembly provenance descriptor.
    pub fn new(
        name: impl Into<String>,
        source_path: impl Into<String>,
        occurrence_count: usize,
        unit: impl Into<String>,
    ) -> Result<Self, String> {
        let source_path = source_path.into();
        let value = Self {
            id: Self::source_id(&source_path),
            name: name.into(),
            source_path,
            occurrence_count,
            unit: unit.into(),
            flexible: false,
        };
        value.validate()?;
        Ok(value)
    }

    /// Validate identity, provenance path, occurrence count, and unit string.
    pub fn validate(&self) -> Result<(), String> {
        if self.id != Self::source_id(&self.source_path) {
            return Err("subassembly `id` must identify its declared source path".to_owned());
        }
        if self.name.trim().is_empty() {
            return Err("subassembly `name` must not be empty".to_owned());
        }
        if self.source_path.trim().is_empty() {
            return Err("subassembly `source_path` must not be empty".to_owned());
        }
        if self.occurrence_count == 0 {
            return Err("subassembly `occurrence_count` must be at least 1".to_owned());
        }
        if crate::Unit::parse(&self.unit).is_none() {
            return Err(format!(
                "`{}` is not a unit; write mm, cm, m or in",
                self.unit
            ));
        }
        Ok(())
    }

    /// Parse the unit string into [`crate::Unit`].
    pub fn parsed_unit(&self) -> Option<crate::Unit> {
        crate::Unit::parse(&self.unit)
    }
}
