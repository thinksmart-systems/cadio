//! Neutral imported 2D engineering drawing model and provenance diagnostics.
//!
//! Represents existing 2D DXF R12 (`AC1009`), DXF R2010 (`AC1024`), and SVG 1.1 sheets
//! imported into a Cadio [`crate::drawing::DrawingSheet`], together with a deterministic
//! [`DrawingImportReport`] accounting for every preserved, approximated, and unmapped entity.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::drawing::LinetypeSemantic;

/// Open 2D drawing source format supported by `cadio-exchange::drawing_import`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ImportedDrawingFormat {
    #[default]
    DxfR12,
    DxfR2010,
    Svg11,
}

impl ImportedDrawingFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DxfR12 => "dxf_r12",
            Self::DxfR2010 => "dxf_r2010",
            Self::Svg11 => "svg_1_1",
        }
    }
}

/// One imported 2D layer definition with resolved linetype semantics and color metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportedLayer {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_rgb: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aci_color: Option<i32>,
    pub linetype_name: String,
    pub semantic: LinetypeSemantic,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub frozen: bool,
}

fn default_true() -> bool {
    true
}

/// One 2D curve primitive stored inside an imported [`crate::drawing::DrawingSheet`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ImportedCurve2D {
    Line {
        start: [f64; 2],
        end: [f64; 2],
    },
    Arc {
        center: [f64; 2],
        radius: f64,
        start_angle_rad: f64,
        end_angle_rad: f64,
        ccw: bool,
    },
    Circle {
        center: [f64; 2],
        radius: f64,
    },
    Polyline {
        points: Vec<[f64; 2]>,
        closed: bool,
    },
}

/// One imported 2D geometric entity preserving its source layer and linetype semantic.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportedDrawingEntity {
    pub layer: String,
    pub linetype: LinetypeSemantic,
    pub curve: ImportedCurve2D,
    #[serde(default = "default_true")]
    pub visible: bool,
}

/// One imported 2D text note (`TEXT` / `MTEXT` / `<text>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportedTextNote {
    pub layer: String,
    pub position_mm: [f64; 2],
    pub height_mm: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_anchor: Option<String>,
    pub text: String,
    #[serde(default = "default_true")]
    pub visible: bool,
}

/// One imported 2D engineering dimension (`DIMENSION` / SVG dimension callout).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportedDimension {
    pub layer: String,
    pub kind: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measurement_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub def_points_mm: Vec<[f64; 2]>,
}

/// One imported 2D leader or balloon callout (`LEADER` / `MLEADER` / SVG callout).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportedCallout {
    pub layer: String,
    pub vertices_mm: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default = "default_true")]
    pub visible: bool,
}

/// Title-block metadata extracted from DXF `INSERT`/`ATTRIB` blocks, sheet text, or SVG metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportedTitleBlock {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_size: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra_fields: BTreeMap<String, String>,
}

impl ImportedTitleBlock {
    pub fn is_empty(&self) -> bool {
        self.drawing_number.is_none()
            && self.title.is_none()
            && self.revision.is_none()
            && self.scale.is_none()
            && self.author.is_none()
            && self.material.is_none()
            && self.sheet_size.is_none()
            && self.unit.is_none()
            && self.extra_fields.is_empty()
    }

    /// Assign a recognized title-block field tag (case-insensitive) or record it in `extra_fields`.
    pub fn insert_tag(&mut self, tag: &str, value: String) {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return;
        }
        let val = trimmed.to_owned();
        let norm = tag
            .trim()
            .to_ascii_lowercase()
            .replace(['-', ' ', '.'], "_");
        match norm.as_str() {
            "drawing_number" | "drawing_no" | "dwg_no" | "dwg_num" | "part_number" | "part_no" => {
                self.drawing_number = Some(val);
            }
            "title" | "drawing_title" | "part_name" | "name" => {
                self.title = Some(val);
            }
            "revision" | "rev" => {
                self.revision = Some(val);
            }
            "scale" | "drawing_scale" => {
                self.scale = Some(val);
            }
            "author" | "drawn_by" | "designer" => {
                self.author = Some(val);
            }
            "material" | "matl" => {
                self.material = Some(val);
            }
            "sheet_size" | "size" | "paper_size" => {
                self.sheet_size = Some(val);
            }
            "unit" | "units" => {
                self.unit = Some(val);
            }
            _ => {
                self.extra_fields.insert(norm, val);
            }
        }
    }
}

/// Complete imported 2D sheet content preserved inside [`crate::drawing::DrawingSheet`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportedDrawingContent {
    pub format: ImportedDrawingFormat,
    pub source_version: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<String, ImportedLayer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<ImportedDrawingEntity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<ImportedTextNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dimensions: Vec<ImportedDimension>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callouts: Vec<ImportedCallout>,
    #[serde(default)]
    pub title_block: ImportedTitleBlock,
}

/// One entity encountered during 2D drawing import that could not be mapped into Cadio's sheet model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnmappedDrawingEntity {
    pub entity_type: String,
    pub layer: String,
    pub location: String,
    pub reason: String,
}

/// Explicit provenance report returned alongside every imported 2D [`crate::drawing::DrawingSheet`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingImportReport {
    pub format: ImportedDrawingFormat,
    pub source_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_unit: Option<String>,
    pub target_unit: String,
    pub layer_count: usize,
    #[serde(default)]
    pub preserved_counts: BTreeMap<String, usize>,
    #[serde(default)]
    pub approximated_counts: BTreeMap<String, usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approximation_tolerance_mm: Option<f64>,
    #[serde(default)]
    pub unmapped_entities: Vec<UnmappedDrawingEntity>,
}

impl DrawingImportReport {
    /// Increment preserved entity count for `entity_type`.
    pub fn record_preserved(&mut self, entity_type: &str) {
        *self
            .preserved_counts
            .entry(entity_type.to_owned())
            .or_insert(0) += 1;
    }

    /// Increment approximated entity count for `entity_type` and track the worst-case chord error.
    pub fn record_approximated(&mut self, entity_type: &str, chord_tol_mm: f64) {
        *self
            .approximated_counts
            .entry(entity_type.to_owned())
            .or_insert(0) += 1;
        self.approximation_tolerance_mm = Some(match self.approximation_tolerance_mm {
            Some(prev) => prev.max(chord_tol_mm),
            None => chord_tol_mm,
        });
    }

    /// Record an explicitly unmapped entity with zero silent drops.
    pub fn record_unmapped(
        &mut self,
        entity_type: impl Into<String>,
        layer: impl Into<String>,
        location: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.unmapped_entities.push(UnmappedDrawingEntity {
            entity_type: entity_type.into(),
            layer: layer.into(),
            location: location.into(),
            reason: reason.into(),
        });
    }

    /// Total preserved entity count across all entity kinds.
    pub fn total_preserved(&self) -> usize {
        self.preserved_counts.values().sum()
    }

    /// Total approximated entity count across all entity kinds.
    pub fn total_approximated(&self) -> usize {
        self.approximated_counts.values().sum()
    }
}

/// Why an existing 2D drawing file could not be imported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrawingImportError {
    /// Filesystem read error.
    Io(String),
    /// Proprietary or unsupported format refused upfront by name (e.g. `"DWG"`).
    UnsupportedFormat(String),
    /// Syntactically malformed or truncated DXF or SVG stream.
    Malformed { line: usize, what: String },
    /// Valid syntax but contains no importable geometry, dimensions, or callouts.
    EmptyDrawing(String),
    /// Constructed sheet failed model validation.
    InvalidSheet(String),
}

impl fmt::Display for DrawingImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what) | Self::EmptyDrawing(what) | Self::InvalidSheet(what) => {
                f.write_str(what)
            }
            Self::UnsupportedFormat(fmt_name) => write!(
                f,
                "unsupported 2D drawing format `{fmt_name}`: proprietary or unsupported formats are refused (supported: DXF R12/R2010 and SVG 1.1)"
            ),
            Self::Malformed { line, what } => {
                if *line > 0 {
                    write!(f, "line {line}: {what}")
                } else {
                    f.write_str(what)
                }
            }
        }
    }
}

impl std::error::Error for DrawingImportError {}
