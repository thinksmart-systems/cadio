//! The persisted form of an engineering document.
//!
//! A document is an ordered program of typed commands plus the identities each
//! command resolved to. The text form defined here is canonical: the same
//! document always produces the same bytes, so a digest names a version and a
//! patch can be bound to one. See
//! `openspec/changes/deliver-document-program/design.md`.
//!
//! This module owns the artifact, not its evaluation: it records intent and
//! resolution, and it refuses what it cannot represent. A model report is
//! derived elsewhere and never parsed from here.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Value, json};

use crate::custom_feature::{
    CustomFeatureInstance, is_valid_custom_feature_id, is_valid_custom_feature_type_id,
};
use crate::expression::{
    ExpressionError, apply_binding, evaluate_expression, is_valid_binding_path,
    is_valid_identifier, parse_binding_target, validate_syntax,
};
use crate::occurrence::{DocumentLink, ExternalLink, SourcePath};

/// The document schema this reader and writer implement.
pub const SCHEMA: u32 = 2;

const HEADER_PREFIX: &str = "# cadio-document ";

/// A document identity: what a file, a patch and a review comment refer to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentId(String);

impl DocumentId {
    pub fn new(value: impl Into<String>) -> Result<Self, DocumentError> {
        let value = value.into();
        if value.is_empty() {
            return Err(DocumentError::InvalidValue {
                what: "document id",
                line: 0,
            });
        }
        if !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(DocumentError::InvalidValue {
                what: "document id",
                line: 0,
            });
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DocumentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The length unit a document's parameters are expressed in.
///
/// Declared once per document rather than carried on every value: a parameter
/// that names its own unit cannot be compared without reading it, and a document
/// that mixes units by accident is a modelling error we refuse to guess about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Millimetre,
    Centimetre,
    Metre,
    Inch,
}

impl Unit {
    pub fn as_str(self) -> &'static str {
        match self {
            Unit::Millimetre => "mm",
            Unit::Centimetre => "cm",
            Unit::Metre => "m",
            Unit::Inch => "in",
        }
    }

    /// Millimetres per coordinate unit.
    pub fn millimetres_per_unit(self) -> f64 {
        match self {
            Self::Millimetre => 1.0,
            Self::Centimetre => 10.0,
            Self::Metre => 1000.0,
            Self::Inch => 25.4,
        }
    }

    /// Convert a length field to this document's unit. An omitted unit
    /// means the field is already expressed in document coordinates.
    pub fn length_scale_from(self, unit: Option<&str>) -> Result<f64, String> {
        let Some(raw) = unit else { return Ok(1.0) };
        let stated = Self::parse(raw)
            .ok_or_else(|| format!("`{raw}` is not a unit; write mm, cm, m or in"))?;
        Ok(stated.millimetres_per_unit() / self.millimetres_per_unit())
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "mm" => Some(Unit::Millimetre),
            "cm" => Some(Unit::Centimetre),
            "m" => Some(Unit::Metre),
            "in" => Some(Unit::Inch),
            _ => None,
        }
    }
}

/// Where a record came from: the design source statement that produced it.
///
/// A design is authored as a Rust source, so a record names the statement it lowers from.
/// The window opens that line, and a finding quotes it, which is what keeps an identity and
/// its origin in one place.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceLocation {
    pub file: String,
    pub line: u32,
}

impl SourceLocation {
    pub fn new(file: impl Into<String>, line: u32) -> Self {
        Self {
            file: file.into(),
            line,
        }
    }

    /// Parse `file:line`, which is how a record writes it.
    pub fn parse(text: &str) -> Option<Self> {
        let (file, line) = text.rsplit_once(':')?;
        if file.is_empty() {
            return None;
        }
        let line: u32 = line.parse().ok()?;
        if line == 0 {
            return None;
        }
        Some(Self::new(file, line))
    }
}

impl std::fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

/// One command in a document program.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// Stable for the life of this command; a diff compares by it.
    pub id: String,
    /// The registry command this record names.
    pub command: String,
    /// The command's typed parameters, as the driver already accepts them.
    pub params: Value,
    /// What this command's selection actually hit, by entity identity.
    ///
    /// A filter tells a reader nothing about the result; this does. It is also
    /// what makes a retargeted selection visible after a rebuild.
    pub resolved: BTreeMap<String, Vec<String>>,
    /// The design source statement this record lowers from, when it has one.
    pub at: Option<SourceLocation>,
}

impl Record {
    pub(crate) fn deletes_features(&self) -> bool {
        matches!(
            self.command.as_str(),
            "doc.delete_feature" | "doc.delete_features"
        )
    }

    /// Whether a statement without an explicit result could add a feature.
    /// Drawings, assembly constraints and deletions never add modelling targets.
    pub fn may_create_feature(&self) -> bool {
        use crate::commands;
        !self.deletes_features()
            && !self.command.starts_with("doc.export_")
            && !matches!(
                self.command.as_str(),
                "doc.set_title_block"
                    | commands::CREATE_DRAWING_SHEET
                    | commands::ADD_DRAWING_VIEW
                    | commands::ADD_DRAWING_ANNOTATION
                    | commands::ADD_DRAWING_BREAK
                    | commands::ADD_DRAWING_BALLOONS
                    | commands::MATE
                    | commands::REMOVE_MATE
                    | commands::SET_MATE_VALUE
                    | commands::DRAG_DOF
                    | commands::TRIM_MEMBER
                    | commands::COPE_MEMBER
                    | commands::WELD_CALLOUT
                    | commands::SHEET_EDGE_FLANGE
                    | commands::SHEET_CORNER_RELIEF
                    | commands::ADD_DATUM_FEATURE
                    | commands::ADD_FCF
                    | commands::IMPORT_DRAWING
            )
    }

    /// Free primitives can be laid out beside another body. Projected and
    /// face-based sketches already have their own coordinate frame.
    pub fn can_arrange(command: &str, params: &Value) -> bool {
        match command {
            "doc.create_body"
            | "doc.create_cylinder"
            | "doc.create_slot"
            | "doc.revolve"
            | crate::commands::TORUS
            | crate::commands::CREATE_COIL_SPRING => true,
            "doc.create_profile" => {
                params["at"].as_f64().unwrap_or_default().abs() <= 1e-9
                    && !params["projections"]
                        .as_array()
                        .is_some_and(|links| !links.is_empty())
            }
            _ => false,
        }
    }

    /// A command that selected nothing.
    pub fn new(id: impl Into<String>, command: impl Into<String>, params: Value) -> Self {
        Self {
            id: id.into(),
            command: command.into(),
            params,
            resolved: BTreeMap::new(),
            at: None,
        }
    }

    /// State where this record came from.
    pub fn at(mut self, location: SourceLocation) -> Self {
        self.at = Some(location);
        self
    }

    pub fn resolving(mut self, kind: &str, identities: impl IntoIterator<Item = String>) -> Self {
        self.resolved
            .insert(kind.to_owned(), identities.into_iter().collect());
        self
    }
}

/// The window arrangement a document remembers: how wide its two docks were.
///
/// It is document data because the requirement is that a document reopens the way it was
/// left; see `docs/adr/0013-a-document-remembers-its-window.md` for the trade-off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub browser: f32,
    pub properties: f32,
}

/// The analytic or free-form surface a face signature anchor lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnchorSurfaceKind {
    Plane,
    Cylinder,
    Cone,
    Sphere,
    Extrusion,
    Torus,
    Revolution,
    FreeForm,
    Offset,
}

/// The curve an edge signature anchor lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnchorCurveKind {
    Line,
    Circle,
    Ellipse,
    Seam,
    FreeForm,
}

/// Topological cell classification for a persisted [`SignatureAnchor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnchorKind {
    Face(AnchorSurfaceKind),
    Edge(AnchorCurveKind),
    Vertex,
}

impl AnchorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Face(AnchorSurfaceKind::Plane) => "face:plane",
            Self::Face(AnchorSurfaceKind::Cylinder) => "face:cylinder",
            Self::Face(AnchorSurfaceKind::Cone) => "face:cone",
            Self::Face(AnchorSurfaceKind::Sphere) => "face:sphere",
            Self::Face(AnchorSurfaceKind::Extrusion) => "face:extrusion",
            Self::Face(AnchorSurfaceKind::Torus) => "face:torus",
            Self::Face(AnchorSurfaceKind::Revolution) => "face:revolution",
            Self::Face(AnchorSurfaceKind::FreeForm) => "face:free_form",
            Self::Face(AnchorSurfaceKind::Offset) => "face:offset",
            Self::Edge(AnchorCurveKind::Line) => "edge:line",
            Self::Edge(AnchorCurveKind::Circle) => "edge:circle",
            Self::Edge(AnchorCurveKind::Ellipse) => "edge:ellipse",
            Self::Edge(AnchorCurveKind::Seam) => "edge:seam",
            Self::Edge(AnchorCurveKind::FreeForm) => "edge:free_form",
            Self::Vertex => "vertex",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "face:plane" => Some(Self::Face(AnchorSurfaceKind::Plane)),
            "face:cylinder" => Some(Self::Face(AnchorSurfaceKind::Cylinder)),
            "face:cone" => Some(Self::Face(AnchorSurfaceKind::Cone)),
            "face:sphere" => Some(Self::Face(AnchorSurfaceKind::Sphere)),
            "face:extrusion" => Some(Self::Face(AnchorSurfaceKind::Extrusion)),
            "face:torus" => Some(Self::Face(AnchorSurfaceKind::Torus)),
            "face:revolution" => Some(Self::Face(AnchorSurfaceKind::Revolution)),
            "face:free_form" => Some(Self::Face(AnchorSurfaceKind::FreeForm)),
            "face:offset" => Some(Self::Face(AnchorSurfaceKind::Offset)),
            "edge:line" => Some(Self::Edge(AnchorCurveKind::Line)),
            "edge:circle" => Some(Self::Edge(AnchorCurveKind::Circle)),
            "edge:ellipse" => Some(Self::Edge(AnchorCurveKind::Ellipse)),
            "edge:seam" => Some(Self::Edge(AnchorCurveKind::Seam)),
            "edge:free_form" => Some(Self::Edge(AnchorCurveKind::FreeForm)),
            "vertex" => Some(Self::Vertex),
            _ => None,
        }
    }
}

/// Persistent geometric signature anchor for a referenced topological entity.
///
/// Stores quantised independent cell geometry so an externally edited `.cadio`
/// document can re-attach downstream entity references via geometric fallback
/// when upstream edits shift entity identifiers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SignatureAnchor {
    pub feature_id: String,
    pub entity_id: u64,
    pub kind: AnchorKind,
    pub normal: [i64; 3],
    pub at: [i64; 3],
    pub size: i64,
}

/// A named set of overrides on the document's declared scalar inputs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Configuration {
    pub parameters: BTreeMap<String, f64>,
    pub description: Option<String>,
}

impl Configuration {
    pub fn validate(
        &self,
        name: &str,
        declared: &BTreeMap<String, String>,
    ) -> Result<(), ExpressionError> {
        if !is_valid_config_name(name) {
            return Err(ExpressionError::InvalidTarget {
                target: name.to_owned(),
                reason: "invalid configuration name".to_owned(),
            });
        }
        for (key, value) in &self.parameters {
            if !declared.contains_key(key) {
                return Err(ExpressionError::InvalidTarget {
                    target: name.to_owned(),
                    reason: format!(
                        "configuration `{name}` overrides undeclared parameter `{key}`"
                    ),
                });
            }
            if !value.is_finite() {
                return Err(ExpressionError::NonFiniteResult);
            }
        }
        Ok(())
    }
}

/// A document: identity, declared units, window layout, and an ordered program.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub id: DocumentId,
    pub name: String,
    pub units: Unit,
    /// How wide the docks were, when the document was last saved.
    pub layout: Option<Layout>,
    /// Named scalar parameters as expression strings, emitted in sorted order when non-empty.
    pub parameters: BTreeMap<String, String>,
    /// Bindings from `<record_id>.<field_path>` to expressions, emitted in sorted order when non-empty.
    pub bindings: BTreeMap<String, String>,
    /// Named parameter configurations mapping parameter names to finite scalar overrides,
    /// emitted in sorted order when non-empty.
    pub configurations: BTreeMap<String, Configuration>,
    /// Active configuration name whose overrides apply during parameter evaluation, if any.
    pub active_configuration: Option<String>,
    /// Persistent geometric signature anchors for entity IDs referenced by program records,
    /// emitted in sorted `(feature_id, entity_id)` order only when non-empty.
    pub anchors: Vec<SignatureAnchor>,
    /// External component files this document defines definitions from,
    /// emitted in sorted `definition` order only when non-empty.
    pub links: Vec<DocumentLink>,
    /// Custom feature instances persisted alongside their lowered program records,
    /// emitted in sorted `id` order only when non-empty.
    pub custom_features: Vec<CustomFeatureInstance>,
    /// Per-entity display material names (`entity_id -> material_name`),
    /// emitted in sorted `entity_id` order only when non-empty.
    pub entity_materials: BTreeMap<String, String>,
    pub program: Vec<Record>,
}

/// A content digest of a document's canonical text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Digest(String);

impl Digest {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a document could not be built or read.
///
/// Loading is a trust boundary: a document from a newer schema, an unknown
/// record kind and a malformed record are refused with a line number, because
/// silently skipping one makes a corrupt document look like a smaller valid one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentError {
    MissingHeader,
    UnsupportedSchema {
        declared: String,
        supported: u32,
        line: usize,
    },
    InvalidValue {
        what: &'static str,
        line: usize,
    },
    Malformed {
        line: usize,
        reason: &'static str,
    },
    UnknownRecord {
        kind: String,
        line: usize,
    },
    DuplicateRecordId {
        id: String,
        line: usize,
    },
    MissingMetadata {
        key: &'static str,
    },
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DocumentError::MissingHeader => {
                write!(f, "line 1: expected a {HEADER_PREFIX} header")
            }
            DocumentError::UnsupportedSchema {
                declared,
                supported,
                line,
            } => write!(
                f,
                "line {line}: document schema {declared} is not supported (this build reads {supported})"
            ),
            DocumentError::InvalidValue { what, line } => {
                write!(f, "line {line}: invalid {what}")
            }
            DocumentError::Malformed { line, reason } => write!(f, "line {line}: {reason}"),
            DocumentError::UnknownRecord { kind, line } => {
                write!(f, "line {line}: unknown record {kind:?}")
            }
            DocumentError::DuplicateRecordId { id, line } => {
                write!(f, "line {line}: record id {id:?} is already used")
            }
            DocumentError::MissingMetadata { key } => {
                write!(f, "missing document metadata {key:?}")
            }
        }
    }
}

impl std::error::Error for DocumentError {}

impl Document {
    pub fn new(id: DocumentId, name: impl Into<String>, units: Unit) -> Self {
        Self {
            id,
            name: name.into(),
            units,
            layout: None,
            parameters: BTreeMap::new(),
            bindings: BTreeMap::new(),
            configurations: BTreeMap::new(),
            active_configuration: None,
            anchors: Vec::new(),
            links: Vec::new(),
            custom_features: Vec::new(),
            entity_materials: BTreeMap::new(),
            program: Vec::new(),
        }
    }

    pub fn push(&mut self, record: Record) -> &mut Self {
        self.program.push(record);
        self
    }

    /// Evaluate all declared document parameters in topological dependency order, applying
    /// overrides from [`Self::active_configuration`] when one is active.
    pub fn evaluate_parameters(&self) -> Result<BTreeMap<String, f64>, ExpressionError> {
        // Validate every row, including inactive overrides. A selected value must
        // never mask a cycle or an unknown name in the base parameter graph.
        let base = crate::expression::evaluate_parameters(&self.parameters)?;
        for (name, config) in &self.configurations {
            config.validate(name, &self.parameters)?;
        }
        let Some(active) = &self.active_configuration else {
            return Ok(base);
        };
        let overrides =
            self.configurations
                .get(active)
                .ok_or_else(|| ExpressionError::InvalidTarget {
                    target: active.clone(),
                    reason: format!("unknown active configuration {active:?}"),
                })?;
        let mut merged = self.parameters.clone();
        for (name, value) in &overrides.parameters {
            let clean = if *value == 0.0 { 0.0 } else { *value };
            merged.insert(name.clone(), clean.to_string());
        }
        crate::expression::evaluate_parameters(&merged)
    }

    /// Evaluate parameters and bindings, applying each resolved finite value into the
    /// matching `Record` in `self.program`.
    pub fn resolve_bindings(&mut self) -> Result<BTreeMap<String, f64>, ExpressionError> {
        let evaluated_params = self.evaluate_parameters()?;
        if self.bindings.is_empty() {
            return Ok(BTreeMap::new());
        }

        let mut updated_program = self.program.clone();
        let mut resolved = BTreeMap::new();

        for (target, expr) in &self.bindings {
            let (record_id, field_path) =
                parse_binding_target(target).ok_or_else(|| ExpressionError::InvalidTarget {
                    target: target.clone(),
                    reason: "binding target must be written <record_id>.<field_path>".to_owned(),
                })?;
            let value = evaluate_expression(expr, &evaluated_params)?;
            let record = updated_program
                .iter_mut()
                .find(|record| record.id == record_id)
                .ok_or_else(|| ExpressionError::InvalidTarget {
                    target: target.clone(),
                    reason: format!("no record with id {record_id:?}"),
                })?;
            apply_binding(record, field_path, value)?;
            resolved.insert(target.clone(), value);
        }

        self.program = updated_program;
        Ok(resolved)
    }

    /// The canonical text form. Metadata is written in a fixed order and
    /// parameters are serialised from a sorted map, so equal documents always
    /// produce equal bytes.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str(HEADER_PREFIX);
        out.push_str(&SCHEMA.to_string());
        out.push('\n');
        out.push_str(&format!("! id {}\n", self.id));
        out.push_str(&format!("! name {}\n", self.name));
        out.push_str(&format!("! units {}\n", self.units.as_str()));
        if let Some(layout) = self.layout {
            // Two numbers of the window the document was left in. Written as data, so a
            // document reopens the way its author left it.
            out.push_str(&format!(
                "! layout {} {}\n",
                layout.browser, layout.properties
            ));
        }
        for (name, expr) in &self.parameters {
            out.push_str(&format!("! param {name} = {expr}\n"));
        }
        for (target, expr) in &self.bindings {
            out.push_str(&format!("! bind {target} = {expr}\n"));
        }
        for (cfg_name, overrides) in &self.configurations {
            out.push_str(&format!("! config {cfg_name}"));
            for (param_name, value) in &overrides.parameters {
                let clean = if *value == 0.0 { 0.0 } else { *value };
                out.push_str(&format!(" {param_name}={clean}"));
            }
            if let Some(description) = &overrides.description {
                out.push_str(" | ");
                out.push_str(&serde_json::Value::String(description.clone()).to_string());
            }
            out.push('\n');
        }
        if let Some(active) = &self.active_configuration {
            out.push_str(&format!("! active_config {active}\n"));
        }
        if !self.links.is_empty() {
            let mut sorted: Vec<&DocumentLink> = self.links.iter().collect();
            sorted.sort_by(|a, b| a.definition.cmp(&b.definition));
            for link in sorted {
                out.push_str(&format!(
                    "! link {} {}\n",
                    link.definition,
                    canonical_json_string(&link_payload(&link.source))
                ));
            }
        }
        if !self.anchors.is_empty() {
            let mut sorted: Vec<&SignatureAnchor> = self.anchors.iter().collect();
            sorted.sort_by(|a, b| (&a.feature_id, a.entity_id).cmp(&(&b.feature_id, b.entity_id)));
            for anchor in sorted {
                let payload = json!({
                    "at": anchor.at,
                    "kind": anchor.kind.as_str(),
                    "normal": anchor.normal,
                    "size": anchor.size,
                });
                out.push_str(&format!(
                    "! anchor {} {} {}\n",
                    anchor.feature_id,
                    anchor.entity_id,
                    canonical_json_string(&payload)
                ));
            }
        }
        if !self.custom_features.is_empty() {
            let mut sorted: Vec<&CustomFeatureInstance> = self.custom_features.iter().collect();
            sorted.sort_by(|a, b| a.id.cmp(&b.id));
            for instance in sorted {
                let payload = json!({
                    "display_name": instance.display_name,
                    "member_records": instance.member_records,
                    "params": instance.params,
                    "suppressed": instance.suppressed,
                    "type_id": instance.type_id,
                    "version": instance.version,
                });
                out.push_str(&format!(
                    "! custom_feature {} {}\n",
                    instance.id,
                    canonical_json_string(&payload)
                ));
            }
        }
        for (entity_id, material) in &self.entity_materials {
            out.push_str(&format!("! material {entity_id} {material}\n"));
        }
        for record in &self.program {
            out.push_str(&format!(
                "+ {} {} {}",
                record.id,
                record.command,
                canonical_json_string(&record.params)
            ));
            if !record.resolved.is_empty() {
                let resolved = json!(record.resolved);
                out.push_str(" -> ");
                out.push_str(&canonical_json_string(&resolved));
            }
            if let Some(location) = &record.at {
                out.push_str(" @ ");
                out.push_str(&location.to_string());
            }
            out.push('\n');
        }
        out
    }

    /// The digest of the canonical text: what a patch is bound to.
    pub fn digest(&self) -> Digest {
        use sha2::{Digest as _, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(self.to_text().as_bytes());
        Digest(format!("{:x}", hasher.finalize()))
    }

    /// Read a document, refusing anything this build does not understand.
    pub fn parse(text: &str) -> Result<Self, DocumentError> {
        let mut id = None;
        let mut name = None;
        let mut units = None;
        let mut layout = None;
        let mut parameters = BTreeMap::new();
        let mut bindings = BTreeMap::new();
        let mut configurations: BTreeMap<String, Configuration> = BTreeMap::new();
        let mut active_configuration: Option<(String, usize)> = None;
        let mut anchors: Vec<SignatureAnchor> = Vec::new();
        let mut seen_anchors: BTreeSet<(String, u64)> = BTreeSet::new();
        let mut links: Vec<DocumentLink> = Vec::new();
        let mut seen_links: BTreeSet<String> = BTreeSet::new();
        let mut custom_features: Vec<CustomFeatureInstance> = Vec::new();
        let mut seen_custom_features: BTreeSet<String> = BTreeSet::new();
        let mut entity_materials: BTreeMap<String, String> = BTreeMap::new();
        let mut program: Vec<Record> = Vec::new();
        let mut seen: Vec<String> = Vec::new();

        for (index, line) in text.lines().enumerate() {
            let number = index + 1;
            if index == 0 {
                let declared = line
                    .strip_prefix(HEADER_PREFIX)
                    .ok_or(DocumentError::MissingHeader)?;
                if declared != SCHEMA.to_string() {
                    return Err(DocumentError::UnsupportedSchema {
                        declared: declared.to_owned(),
                        supported: SCHEMA,
                        line: number,
                    });
                }
                continue;
            }
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("! ") {
                let (key, value) = rest.split_once(' ').ok_or(DocumentError::Malformed {
                    line: number,
                    reason: "metadata needs a key and a value",
                })?;
                match key {
                    "id" => {
                        id = Some(DocumentId::new(value).map_err(|_| {
                            DocumentError::InvalidValue {
                                what: "document id",
                                line: number,
                            }
                        })?);
                    }
                    "name" => name = Some(value.to_owned()),
                    "layout" => {
                        let parts: Vec<&str> = value.split_whitespace().collect();
                        let parsed = match parts.as_slice() {
                            [browser, properties] => {
                                Some((browser.parse::<f32>(), properties.parse::<f32>()))
                            }
                            _ => None,
                        };
                        layout = match parsed {
                            Some((Ok(browser), Ok(properties)))
                                if browser > 0.0 && properties > 0.0 =>
                            {
                                Some(Layout {
                                    browser,
                                    properties,
                                })
                            }
                            // A layout is a preference: an unreadable one is dropped, not
                            // refused, because it is not worth failing a document over.
                            _ => None,
                        };
                    }
                    "units" => {
                        units = Some(Unit::parse(value).ok_or(DocumentError::InvalidValue {
                            what: "unit",
                            line: number,
                        })?);
                    }
                    "param" => {
                        let (lhs, rhs) = value.split_once('=').ok_or(DocumentError::Malformed {
                            line: number,
                            reason: "a parameter declaration is written <name> = <expr>",
                        })?;
                        let param_name = lhs.trim();
                        let expr = rhs.trim();
                        if !is_valid_identifier(param_name) {
                            return Err(DocumentError::InvalidValue {
                                what: "parameter name",
                                line: number,
                            });
                        }
                        if expr.is_empty() || validate_syntax(expr).is_err() {
                            return Err(DocumentError::Malformed {
                                line: number,
                                reason: "parameter expression is malformed",
                            });
                        }
                        parameters.insert(param_name.to_owned(), expr.to_owned());
                    }
                    "bind" => {
                        let (lhs, rhs) = value.split_once('=').ok_or(DocumentError::Malformed {
                            line: number,
                            reason: "a binding declaration is written <target> = <expr>",
                        })?;
                        let target = lhs.trim();
                        let expr = rhs.trim();
                        let Some((_, field_path)) = parse_binding_target(target) else {
                            return Err(DocumentError::InvalidValue {
                                what: "binding target",
                                line: number,
                            });
                        };
                        if !is_valid_binding_path(field_path) {
                            return Err(DocumentError::InvalidValue {
                                what: "binding target",
                                line: number,
                            });
                        }
                        if expr.is_empty() || validate_syntax(expr).is_err() {
                            return Err(DocumentError::Malformed {
                                line: number,
                                reason: "binding expression is malformed",
                            });
                        }
                        bindings.insert(target.to_owned(), expr.to_owned());
                    }
                    "config" => {
                        let (value, description) = match value.split_once(" | ") {
                            Some((row, text)) => {
                                let label = serde_json::from_str::<String>(text).map_err(|_| {
                                    DocumentError::InvalidValue {
                                        what: "configuration description",
                                        line: number,
                                    }
                                })?;
                                (row, Some(label))
                            }
                            None => (value, None),
                        };
                        let mut parts = value.split_whitespace();
                        let cfg_name = parts.next().ok_or(DocumentError::InvalidValue {
                            what: "configuration name",
                            line: number,
                        })?;
                        if !is_valid_config_name(cfg_name) {
                            return Err(DocumentError::InvalidValue {
                                what: "configuration name",
                                line: number,
                            });
                        }
                        if configurations.contains_key(cfg_name) {
                            return Err(DocumentError::Malformed {
                                line: number,
                                reason: "duplicate configuration declaration",
                            });
                        }
                        let mut overrides = BTreeMap::new();
                        for pair in parts {
                            let (k, v) = pair.split_once('=').ok_or(DocumentError::Malformed {
                                line: number,
                                reason: "configuration override must be written <name>=<value>",
                            })?;
                            if !is_valid_identifier(k) {
                                return Err(DocumentError::InvalidValue {
                                    what: "configuration parameter name",
                                    line: number,
                                });
                            }
                            let num: f64 = v.parse().map_err(|_| DocumentError::InvalidValue {
                                what: "configuration parameter value",
                                line: number,
                            })?;
                            if !num.is_finite() {
                                return Err(DocumentError::InvalidValue {
                                    what: "configuration parameter value",
                                    line: number,
                                });
                            }
                            let clean = if num == 0.0 { 0.0 } else { num };
                            if overrides.insert(k.to_owned(), clean).is_some() {
                                return Err(DocumentError::Malformed {
                                    line: number,
                                    reason: "duplicate configuration parameter override",
                                });
                            }
                        }
                        configurations.insert(
                            cfg_name.to_owned(),
                            Configuration {
                                parameters: overrides,
                                description,
                            },
                        );
                    }
                    "active_config" => {
                        let active = value.trim();
                        if !is_valid_config_name(active) {
                            return Err(DocumentError::InvalidValue {
                                what: "active configuration name",
                                line: number,
                            });
                        }
                        if active_configuration.is_some() {
                            return Err(DocumentError::Malformed {
                                line: number,
                                reason: "duplicate active configuration declaration",
                            });
                        }
                        active_configuration = Some((active.to_owned(), number));
                    }
                    "link" => {
                        let mut parts = value.splitn(2, ' ');
                        let definition = parts.next().unwrap_or_default();
                        let json_str = parts.next().ok_or(DocumentError::Malformed {
                            line: number,
                            reason: "a link declaration is written <definition> <json>",
                        })?;
                        if DocumentLink::validate_definition(definition).is_err() {
                            return Err(DocumentError::InvalidValue {
                                what: "link definition",
                                line: number,
                            });
                        }
                        if !seen_links.insert(definition.to_owned()) {
                            return Err(DocumentError::Malformed {
                                line: number,
                                reason: "duplicate link declaration",
                            });
                        }
                        links.push(parse_document_link(definition, json_str, number)?);
                    }
                    "anchor" => {
                        let mut parts = value.splitn(3, ' ');
                        let feature_id = parts.next().unwrap_or_default();
                        let entity_id_str = parts.next().unwrap_or_default();
                        let json_str = parts.next().ok_or(DocumentError::Malformed {
                            line: number,
                            reason: "an anchor declaration is written <feature_id> <entity_id> <json>",
                        })?;
                        if !is_valid_anchor_feature_id(feature_id) {
                            return Err(DocumentError::InvalidValue {
                                what: "anchor feature id",
                                line: number,
                            });
                        }
                        let entity_id: u64 =
                            entity_id_str
                                .parse()
                                .map_err(|_| DocumentError::InvalidValue {
                                    what: "anchor entity id",
                                    line: number,
                                })?;
                        if !seen_anchors.insert((feature_id.to_owned(), entity_id)) {
                            return Err(DocumentError::Malformed {
                                line: number,
                                reason: "duplicate signature anchor",
                            });
                        }
                        anchors.push(parse_signature_anchor(
                            feature_id, entity_id, json_str, number,
                        )?);
                    }
                    "custom_feature" => {
                        let mut parts = value.splitn(2, ' ');
                        let instance_id = parts.next().unwrap_or_default();
                        let json_str = parts.next().ok_or(DocumentError::Malformed {
                            line: number,
                            reason: "a custom_feature declaration is written <id> <json>",
                        })?;
                        if !is_valid_custom_feature_id(instance_id) {
                            return Err(DocumentError::InvalidValue {
                                what: "custom feature id",
                                line: number,
                            });
                        }
                        if !seen_custom_features.insert(instance_id.to_owned()) {
                            return Err(DocumentError::Malformed {
                                line: number,
                                reason: "duplicate custom feature declaration",
                            });
                        }
                        custom_features.push(parse_custom_feature(instance_id, json_str, number)?);
                    }
                    "material" => {
                        let parts: Vec<&str> = value.split_whitespace().collect();
                        let [entity_id, mat_name] = parts.as_slice() else {
                            return Err(DocumentError::Malformed {
                                line: number,
                                reason: "a material declaration is written <entity> <material>",
                            });
                        };
                        if !is_valid_anchor_feature_id(entity_id) {
                            return Err(DocumentError::InvalidValue {
                                what: "material entity id",
                                line: number,
                            });
                        }
                        if !is_valid_material_name(mat_name) {
                            return Err(DocumentError::InvalidValue {
                                what: "material name",
                                line: number,
                            });
                        }
                        if entity_materials
                            .insert((*entity_id).to_owned(), (*mat_name).to_owned())
                            .is_some()
                        {
                            return Err(DocumentError::Malformed {
                                line: number,
                                reason: "duplicate material declaration for entity",
                            });
                        }
                    }
                    other => {
                        return Err(DocumentError::UnknownRecord {
                            kind: format!("! {other}"),
                            line: number,
                        });
                    }
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("+ ") {
                let (rest, at) = match rest.rsplit_once(" @ ") {
                    Some((rest, location)) => (
                        rest,
                        Some(
                            SourceLocation::parse(location).ok_or(DocumentError::Malformed {
                                line: number,
                                reason: "a source location is written file:line",
                            })?,
                        ),
                    ),
                    None => (rest, None),
                };
                let (head, resolved) = match rest.rsplit_once(" -> ") {
                    Some((head, resolved)) => (head, Some((resolved, number))),
                    None => (rest, None),
                };
                let mut parts = head.splitn(3, ' ');
                let record_id = parts.next().unwrap_or_default().to_owned();
                let command = parts.next().unwrap_or_default().to_owned();
                let params = parts.next().ok_or(DocumentError::Malformed {
                    line: number,
                    reason: "a record needs an id, a command and parameters",
                })?;
                if record_id.is_empty() || command.is_empty() {
                    return Err(DocumentError::Malformed {
                        line: number,
                        reason: "a record needs an id, a command and parameters",
                    });
                }
                if seen.contains(&record_id) {
                    return Err(DocumentError::DuplicateRecordId {
                        id: record_id,
                        line: number,
                    });
                }
                seen.push(record_id.clone());
                let params: Value =
                    serde_json::from_str(params).map_err(|_| DocumentError::Malformed {
                        line: number,
                        reason: "parameters are not valid JSON",
                    })?;
                if !params.is_object() {
                    return Err(DocumentError::Malformed {
                        line: number,
                        reason: "parameters must be a JSON object",
                    });
                }
                let resolved = match resolved {
                    None => BTreeMap::new(),
                    Some((text, line)) => parse_resolved(text, line)?,
                };
                program.push(Record {
                    id: record_id,
                    command,
                    params,
                    resolved,
                    at,
                });
                continue;
            }
            let kind: String = line.split(' ').next().unwrap_or_default().to_owned();
            return Err(DocumentError::UnknownRecord { kind, line: number });
        }

        let active_configuration = match active_configuration {
            Some((active_name, active_line)) => {
                if !configurations.contains_key(&active_name) {
                    return Err(DocumentError::Malformed {
                        line: active_line,
                        reason: "active configuration references an undeclared configuration",
                    });
                }
                Some(active_name)
            }
            None => None,
        };

        Ok(Self {
            id: id.ok_or(DocumentError::MissingMetadata { key: "id" })?,
            name: name.ok_or(DocumentError::MissingMetadata { key: "name" })?,
            units: units.ok_or(DocumentError::MissingMetadata { key: "units" })?,
            layout,
            parameters,
            bindings,
            configurations,
            active_configuration,
            anchors,
            links,
            custom_features,
            entity_materials,
            program,
        })
    }
}

/// Variant names are also output directory components during batch export.
pub fn is_valid_config_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// One component of a qualified design identity. Document fields are tokens:
/// whitespace separates fields and a slash separates path components.
/// A hash can introduce a generated name (sketch#constraints) or an occurrence
/// (stock#1). Anchors preserve the whole name without interpreting the suffix.
pub fn is_valid_feature_component(name: &str) -> bool {
    !matches!(name, "." | "..")
        && !name
            .chars()
            .any(|c| c == '/' || c.is_whitespace() || c.is_control())
        && name.split('#').all(|piece| !piece.is_empty())
}

pub fn is_valid_anchor_feature_id(name: &str) -> bool {
    name.split('/').all(is_valid_feature_component)
}

pub fn is_valid_material_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn parse_i64_triple(
    value: &Value,
    what: &'static str,
    line: usize,
) -> Result<[i64; 3], DocumentError> {
    let list = value
        .as_array()
        .ok_or(DocumentError::InvalidValue { what, line })?;
    if list.len() != 3 {
        return Err(DocumentError::InvalidValue { what, line });
    }
    let mut out = [0_i64; 3];
    for (idx, item) in list.iter().enumerate() {
        out[idx] = item
            .as_i64()
            .ok_or(DocumentError::InvalidValue { what, line })?;
    }
    Ok(out)
}

/// The payload of an `! link` line: the file, and the two optional qualifiers when they exist.
///
/// Written by hand rather than through `serde` so a link with neither a configuration nor a
/// digest emits exactly the path — the same "nothing optional, nothing written" rule the
/// anchor and metadata lines follow.
fn link_payload(source: &ExternalLink) -> Value {
    let mut payload = json!({ "path": source.path.as_str() });
    if let Some(configuration) = &source.configuration {
        payload["configuration"] = Value::from(configuration.clone());
    }
    if let Some(digest) = &source.digest {
        payload["digest"] = Value::from(digest.clone());
    }
    payload
}

fn parse_document_link(
    definition: &str,
    text: &str,
    line: usize,
) -> Result<DocumentLink, DocumentError> {
    let value: Value = serde_json::from_str(text).map_err(|_| DocumentError::Malformed {
        line,
        reason: "link payload is not valid JSON",
    })?;
    let object = value.as_object().ok_or(DocumentError::Malformed {
        line,
        reason: "link payload must be a JSON object",
    })?;
    for key in object.keys() {
        if !matches!(key.as_str(), "path" | "configuration" | "digest") {
            return Err(DocumentError::Malformed {
                line,
                reason: "link payload contains an unknown field",
            });
        }
    }
    let path = object
        .get("path")
        .and_then(Value::as_str)
        .ok_or(DocumentError::InvalidValue {
            what: "link path",
            line,
        })?;
    let configuration = match object.get("configuration") {
        None => None,
        Some(value) => Some(value.as_str().ok_or(DocumentError::InvalidValue {
            what: "link configuration",
            line,
        })?),
    };
    let digest = match object.get("digest") {
        None => None,
        Some(value) => Some(value.as_str().ok_or(DocumentError::InvalidValue {
            what: "link digest",
            line,
        })?),
    };
    let source = SourcePath::parse(path)
        .map(ExternalLink::new)
        .map(|link| link.with_configuration(configuration).with_digest(digest))
        .map_err(|_| DocumentError::InvalidValue {
            what: "link path",
            line,
        })?;
    source.validate().map_err(|_| DocumentError::InvalidValue {
        what: "link declaration",
        line,
    })?;
    DocumentLink::new(definition, source).map_err(|_| DocumentError::InvalidValue {
        what: "link declaration",
        line,
    })
}

fn parse_signature_anchor(
    feature_id: &str,
    entity_id: u64,
    text: &str,
    line: usize,
) -> Result<SignatureAnchor, DocumentError> {
    let value: Value = serde_json::from_str(text).map_err(|_| DocumentError::Malformed {
        line,
        reason: "anchor payload is not valid JSON",
    })?;
    let object = value.as_object().ok_or(DocumentError::Malformed {
        line,
        reason: "anchor payload must be a JSON object",
    })?;
    for key in object.keys() {
        if !matches!(key.as_str(), "kind" | "normal" | "at" | "size") {
            return Err(DocumentError::Malformed {
                line,
                reason: "anchor payload contains an unknown field",
            });
        }
    }
    let kind_str =
        object
            .get("kind")
            .and_then(Value::as_str)
            .ok_or(DocumentError::InvalidValue {
                what: "anchor kind",
                line,
            })?;
    let kind = AnchorKind::parse(kind_str).ok_or(DocumentError::InvalidValue {
        what: "anchor kind",
        line,
    })?;
    let normal = object
        .get("normal")
        .ok_or(DocumentError::InvalidValue {
            what: "anchor normal",
            line,
        })
        .and_then(|v| parse_i64_triple(v, "anchor normal", line))?;
    let at = object
        .get("at")
        .ok_or(DocumentError::InvalidValue {
            what: "anchor position",
            line,
        })
        .and_then(|v| parse_i64_triple(v, "anchor position", line))?;
    let size = object
        .get("size")
        .and_then(Value::as_i64)
        .ok_or(DocumentError::InvalidValue {
            what: "anchor size",
            line,
        })?;
    Ok(SignatureAnchor {
        feature_id: feature_id.to_owned(),
        entity_id,
        kind,
        normal,
        at,
        size,
    })
}

fn parse_resolved(text: &str, line: usize) -> Result<BTreeMap<String, Vec<String>>, DocumentError> {
    let value: Value = serde_json::from_str(text).map_err(|_| DocumentError::Malformed {
        line,
        reason: "resolved identities are not valid JSON",
    })?;
    let object = value.as_object().ok_or(DocumentError::Malformed {
        line,
        reason: "resolved identities must be a JSON object",
    })?;
    let mut resolved = BTreeMap::new();
    for (kind, identities) in object {
        let list = identities.as_array().ok_or(DocumentError::Malformed {
            line,
            reason: "resolved identities must be arrays of strings",
        })?;
        let mut ids = Vec::with_capacity(list.len());
        for identity in list {
            match identity.as_str() {
                Some(identity) => ids.push(identity.to_owned()),
                None => {
                    return Err(DocumentError::Malformed {
                        line,
                        reason: "resolved identities must be arrays of strings",
                    });
                }
            }
        }
        resolved.insert(kind.clone(), ids);
    }
    Ok(resolved)
}

/// Serialize a JSON value with object keys sorted deterministically regardless of `serde_json/preserve_order`.
fn canonical_json_string(value: &Value) -> String {
    let mut out = String::new();
    write_canonical_json(value, &mut out);
    out
}

fn write_canonical_json(value: &Value, out: &mut String) {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            out.push_str(&serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned()));
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut entries: Vec<(&str, &Value)> =
                map.iter().map(|(k, v)| (k.as_str(), v)).collect();
            entries.sort_by_key(|(a, _)| *a);
            out.push('{');
            for (index, (key, val)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_owned()));
                out.push(':');
                write_canonical_json(val, out);
            }
            out.push('}');
        }
    }
}

fn parse_custom_feature(
    instance_id: &str,
    json_str: &str,
    line: usize,
) -> Result<CustomFeatureInstance, DocumentError> {
    let value: Value = serde_json::from_str(json_str).map_err(|_| DocumentError::Malformed {
        line,
        reason: "custom_feature payload is not valid JSON",
    })?;
    let obj = value.as_object().ok_or(DocumentError::Malformed {
        line,
        reason: "custom_feature payload must be a JSON object",
    })?;
    let type_id = obj
        .get("type_id")
        .and_then(Value::as_str)
        .filter(|s| is_valid_custom_feature_type_id(s))
        .ok_or(DocumentError::InvalidValue {
            what: "custom feature type_id",
            line,
        })?
        .to_owned();
    let version = obj
        .get("version")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(DocumentError::InvalidValue {
            what: "custom feature version",
            line,
        })?
        .to_owned();
    let display_name = obj
        .get("display_name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(DocumentError::InvalidValue {
            what: "custom feature display_name",
            line,
        })?
        .to_owned();
    let params_obj =
        obj.get("params")
            .and_then(Value::as_object)
            .ok_or(DocumentError::Malformed {
                line,
                reason: "custom_feature params must be a JSON object",
            })?;
    let params: BTreeMap<String, Value> = params_obj
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let member_arr =
        obj.get("member_records")
            .and_then(Value::as_array)
            .ok_or(DocumentError::Malformed {
                line,
                reason: "custom_feature member_records must be an array",
            })?;
    let mut member_records = Vec::with_capacity(member_arr.len());
    for item in member_arr {
        let Some(rec_id) = item.as_str().filter(|s| !s.is_empty()) else {
            return Err(DocumentError::InvalidValue {
                what: "custom feature member record id",
                line,
            });
        };
        member_records.push(rec_id.to_owned());
    }
    let suppressed = match obj.get("suppressed") {
        None => false,
        Some(v) => v.as_bool().ok_or(DocumentError::InvalidValue {
            what: "custom feature suppressed flag",
            line,
        })?,
    };
    Ok(CustomFeatureInstance {
        id: instance_id.to_owned(),
        type_id,
        version,
        display_name,
        params,
        member_records,
        suppressed,
    })
}
