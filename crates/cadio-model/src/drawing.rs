//! Formal neutral drawing model: sheets, views, linetypes, tolerances, datums and annotations.
//!
//! A drawing states **what** is drawn, never display geometry: the kernel derives the
//! projection behind each view (HLR, section, detail, auxiliary) and re-evaluates an
//! associative dimension against the live B-Rep, and an exchange writer renders the
//! resolved sheet. Every collection here is ordered, so two runs state the same sheet.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::drawing_polish::validate_bom_balloon;
pub use crate::drawing_polish::{
    BreakInterval, BreakOrientation, BreakStyle, BreakViewSpec, DimensionBox2D,
    annotation_label_box, insert_break_interval, resolve_diameter_leader_angle,
    resolve_linear_dimension_offset, select_non_overlapping_view_origin, validate_break_intervals,
};
use crate::topology::EntityId;

/// Why a drawing statement was refused.
///
/// Each variant names the condition that occurred, and carries the static phrase the
/// kernel forwards when it refuses to project the same statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrawingError {
    /// A coordinate or value is NaN or infinite.
    NonFinite { what: &'static str },
    /// A size, radius or scale is zero or negative.
    NotPositive { what: &'static str },
    /// A crop region carries no extent.
    Degenerate { what: &'static str },
    /// A tolerance's lower limit stands above its upper limit.
    InvertedLimits { what: &'static str },
    /// A viewing or section normal is zero, non-finite, or parallel to its up hint.
    InvalidDirection { what: &'static str },
    /// A datum letter outside `A..=Z`.
    InvalidDatumLabel { label: char },
    /// An annotation or detail view names a view the sheet does not state.
    UnknownView { view: String },
    /// An associative annotation names no body, entity or feature.
    MissingTarget { what: &'static str },
    /// Text that must say something is empty.
    EmptyText { what: &'static str },
    /// An association names a body the scene does not state.
    UnknownBody { name: String },
    /// An association names an entity its body no longer carries.
    DanglingAssociation { body: String, entity: EntityId },
    /// An association names only a design feature, which holds no projected geometry.
    FeatureOnlyAssociation { body: String },
    /// The annotation's shape cannot be derived from the entity it follows.
    NotMeasurable { what: &'static str },
    /// A break interval is invalid, overlaps another, removes an entire view, or targets a non-orthographic view.
    InvalidBreak { view: String, reason: String },
    /// A BOM callout balloon targets an unknown, deleted, or completely occluded occurrence.
    InvalidBalloonTarget { occurrence: String, reason: String },
}

impl fmt::Display for DrawingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite { what } => write!(f, "{what} must be finite"),
            Self::NotPositive { what } => write!(f, "{what} must be greater than zero"),
            Self::Degenerate { what } => write!(f, "{what} states no extent"),
            Self::InvertedLimits { what } => {
                write!(f, "{what} lower limit is above its upper limit")
            }
            Self::InvalidDirection { what } => write!(f, "{what} is not a usable direction"),
            Self::InvalidDatumLabel { label } => {
                write!(f, "datum label `{label}` is not a letter A..Z")
            }
            Self::UnknownView { view } => write!(f, "view `{view}` is not stated on this sheet"),
            Self::MissingTarget { what } => write!(f, "{what} names no body, entity or feature"),
            Self::EmptyText { what } => write!(f, "{what} cannot be empty"),
            Self::UnknownBody { name } => write!(f, "the model states no body named `{name}`"),
            Self::DanglingAssociation { body, entity } => write!(
                f,
                "body `{body}` no longer carries entity `{entity}`; the association is stale"
            ),
            Self::FeatureOnlyAssociation { body } => write!(
                f,
                "the association on body `{body}` names only a design feature, which states no projected geometry"
            ),
            Self::NotMeasurable { what } => write!(f, "{what}"),
            Self::InvalidBreak { view, reason } => {
                write!(f, "invalid break on view `{view}`: {reason}")
            }
            Self::InvalidBalloonTarget { occurrence, reason } => {
                write!(f, "invalid BOM balloon target `{occurrence}`: {reason}")
            }
        }
    }
}

impl std::error::Error for DrawingError {}

fn require_finite(values: &[f64], what: &'static str) -> Result<(), DrawingError> {
    if values.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(DrawingError::NonFinite { what })
    }
}

fn require_positive(value: f64, what: &'static str) -> Result<(), DrawingError> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(DrawingError::NotPositive { what })
    }
}

fn require_direction(direction: [f64; 3], what: &'static str) -> Result<(), DrawingError> {
    require_finite(&direction, what)?;
    if direction[0].hypot(direction[1]).hypot(direction[2]) <= 1e-12 {
        return Err(DrawingError::InvalidDirection { what });
    }
    Ok(())
}

/// A standard sheet size, in millimetres.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq)]
pub enum SheetSize {
    A4,
    A3,
    A2,
    Custom { width_mm: f64, height_mm: f64 },
}

impl SheetSize {
    /// The sheet's trim size, landscape: width then height, in millimetres.
    pub fn dimensions_mm(self) -> [f64; 2] {
        match self {
            Self::A4 => [297.0, 210.0],
            Self::A3 => [420.0, 297.0],
            Self::A2 => [594.0, 420.0],
            Self::Custom {
                width_mm,
                height_mm,
            } => [width_mm, height_mm],
        }
    }

    /// Refuse a custom size that states no extent.
    pub fn validate(self) -> Result<(), DrawingError> {
        match self {
            Self::A4 | Self::A3 | Self::A2 => Ok(()),
            Self::Custom {
                width_mm,
                height_mm,
            } => {
                require_positive(width_mm, "sheet width")?;
                require_positive(height_mm, "sheet height")
            }
        }
    }
}

/// Where something sits on a sheet, and how large it is drawn there.
///
/// A view's `origin_mm` is the sheet position of the **lower-left corner** of the view's
/// own content box, and `scale` is that view's independent drawing scale, so two views can
/// share a sheet without sharing a scale and a caller can place them without overlap.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub origin_mm: [f64; 2],
    pub scale: f64,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            origin_mm: [0.0, 0.0],
            scale: 1.0,
        }
    }
}

impl Placement {
    /// A placement at a sheet position and scale.
    pub fn new(origin_mm: [f64; 2], scale: f64) -> Self {
        Self { origin_mm, scale }
    }

    pub fn validate(&self) -> Result<(), DrawingError> {
        require_finite(&self.origin_mm, "placement origin")?;
        require_positive(self.scale, "placement scale")
    }
}

/// The six principal orthographic viewing directions.
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum StandardView {
    Front,
    Back,
    Top,
    Bottom,
    Left,
    Right,
}

impl StandardView {
    /// The view's caption on a sheet.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Front => "FRONT",
            Self::Back => "BACK",
            Self::Top => "TOP",
            Self::Bottom => "BOTTOM",
            Self::Left => "LEFT",
            Self::Right => "RIGHT",
        }
    }
}

/// A detail view's crop on its parent view, in the parent's projected millimetres.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq)]
pub enum DetailCrop {
    Circular { center_mm: [f64; 2], radius_mm: f64 },
    Rectangular { min_mm: [f64; 2], max_mm: [f64; 2] },
}

impl DetailCrop {
    /// The crop's centre.
    pub fn center_mm(self) -> [f64; 2] {
        match self {
            Self::Circular { center_mm, .. } => center_mm,
            Self::Rectangular { min_mm, max_mm } => {
                [0.5 * (min_mm[0] + max_mm[0]), 0.5 * (min_mm[1] + max_mm[1])]
            }
        }
    }

    /// The crop's full extent, width then height.
    pub fn extent_mm(self) -> [f64; 2] {
        match self {
            Self::Circular { radius_mm, .. } => [2.0 * radius_mm, 2.0 * radius_mm],
            Self::Rectangular { min_mm, max_mm } => [max_mm[0] - min_mm[0], max_mm[1] - min_mm[1]],
        }
    }

    /// Whether a parent-view point lies inside the crop.
    pub fn contains(self, point: [f64; 2]) -> bool {
        match self {
            Self::Circular {
                center_mm,
                radius_mm,
            } => {
                let dx = point[0] - center_mm[0];
                let dy = point[1] - center_mm[1];
                (dx * dx + dy * dy).sqrt() <= radius_mm
            }
            Self::Rectangular { min_mm, max_mm } => {
                point[0] >= min_mm[0]
                    && point[0] <= max_mm[0]
                    && point[1] >= min_mm[1]
                    && point[1] <= max_mm[1]
            }
        }
    }

    pub fn validate(self) -> Result<(), DrawingError> {
        match self {
            Self::Circular {
                center_mm,
                radius_mm,
            } => {
                require_finite(&center_mm, "detail crop center")?;
                require_positive(radius_mm, "detail crop radius")
            }
            Self::Rectangular { min_mm, max_mm } => {
                require_finite(&min_mm, "detail crop minimum")?;
                require_finite(&max_mm, "detail crop maximum")?;
                if max_mm[0] <= min_mm[0] || max_mm[1] <= min_mm[1] {
                    return Err(DrawingError::Degenerate {
                        what: "detail crop rectangle",
                    });
                }
                Ok(())
            }
        }
    }
}

/// One view stated on a drawing sheet.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq)]
pub enum DrawingViewSpec {
    Orthographic {
        view: StandardView,
        placement: Placement,
        /// Optional break intervals removing redundant spans while preserving true B-Rep dimensions.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        breaks: Vec<BreakInterval>,
    },
    Isometric {
        placement: Placement,
    },
    Section {
        plane_origin_mm: [f64; 3],
        plane_normal: [f64; 3],
        direction: [f64; 3],
        up: [f64; 3],
        placement: Placement,
        label: String,
    },
    Detail {
        parent: String,
        crop: DetailCrop,
        placement: Placement,
        label: String,
    },
    Auxiliary {
        direction: [f64; 3],
        up: Option<[f64; 3]>,
        placement: Placement,
        label: String,
    },
}

impl DrawingViewSpec {
    /// Construct an unbroken orthographic view at `placement`.
    pub fn orthographic(view: StandardView, placement: Placement) -> Self {
        Self::Orthographic {
            view,
            placement,
            breaks: Vec::new(),
        }
    }

    /// Break intervals declared on this view (non-empty only for orthographic views).
    pub fn breaks(&self) -> &[BreakInterval] {
        match self {
            Self::Orthographic { breaks, .. } => breaks.as_slice(),
            _ => &[],
        }
    }

    pub fn placement(&self) -> Placement {
        match self {
            Self::Orthographic { placement, .. }
            | Self::Isometric { placement }
            | Self::Section { placement, .. }
            | Self::Detail { placement, .. }
            | Self::Auxiliary { placement, .. } => *placement,
        }
    }

    /// The view's caption on the sheet.
    pub fn label(&self) -> String {
        match self {
            Self::Orthographic { view, .. } => view.label().to_owned(),
            Self::Isometric { .. } => "ISOMETRIC".to_owned(),
            Self::Section { label, .. }
            | Self::Detail { label, .. }
            | Self::Auxiliary { label, .. } => label.clone(),
        }
    }

    /// The view a detail crops, if this is a detail view.
    pub fn detail_parent(&self) -> Option<&str> {
        match self {
            Self::Detail { parent, .. } => Some(parent),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<(), DrawingError> {
        self.placement().validate()?;
        match self {
            Self::Orthographic { view, breaks, .. } => {
                validate_break_intervals(view.label(), breaks)
            }
            Self::Isometric { .. } => Ok(()),
            Self::Section {
                plane_origin_mm,
                plane_normal,
                direction,
                up,
                label,
                ..
            } => {
                require_finite(plane_origin_mm, "section plane origin")?;
                require_direction(*plane_normal, "section plane normal")?;
                require_direction(*direction, "section view direction")?;
                require_up_hint(*direction, *up)?;
                require_label(label, "section view label")
            }
            Self::Detail { crop, label, .. } => {
                crop.validate()?;
                require_label(label, "detail view label")
            }
            Self::Auxiliary {
                direction,
                up,
                label,
                ..
            } => {
                require_direction(*direction, "auxiliary view normal")?;
                if let Some(up) = up {
                    require_up_hint(*direction, *up)?;
                }
                require_label(label, "auxiliary view label")
            }
        }
    }
}

fn require_up_hint(direction: [f64; 3], up: [f64; 3]) -> Result<(), DrawingError> {
    require_direction(up, "view up axis")?;
    let cross = [
        direction[1] * up[2] - direction[2] * up[1],
        direction[2] * up[0] - direction[0] * up[2],
        direction[0] * up[1] - direction[1] * up[0],
    ];
    if cross[0].hypot(cross[1]).hypot(cross[2]) <= 1e-12 {
        return Err(DrawingError::InvalidDirection {
            what: "view up axis",
        });
    }
    Ok(())
}

fn require_label(label: &str, what: &'static str) -> Result<(), DrawingError> {
    if label.trim().is_empty() {
        Err(DrawingError::EmptyText { what })
    } else {
        Ok(())
    }
}

/// What a drawn line means, which decides its layer, linetype and weight on a sheet.
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum LinetypeSemantic {
    /// A visible edge: thick continuous.
    VisibleThick,
    /// A hidden edge: thin dashed.
    HiddenDashed,
    /// A centreline or symmetry axis: thin dash-dot.
    Centerline,
    /// A section hatch or cross-section fill line: thin continuous.
    Hatch,
    /// A dimension or leader: thin continuous.
    Dimension,
    /// A detail or auxiliary view callout boundary and its label: thin continuous.
    Callout,
}

/// The dimensional tolerance a dimension is stated with.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, Default, PartialEq)]
pub enum ToleranceSpec {
    /// A basic dimension: the value stands alone.
    #[default]
    None,
    /// A symmetric band, `±0.05`.
    Symmetric { plus_minus: f64 },
    /// Explicit limits, `9.98 MIN / 10.05 MAX`.
    Limits { upper: f64, lower: f64 },
}

impl ToleranceSpec {
    pub fn validate(self) -> Result<(), DrawingError> {
        match self {
            Self::None => Ok(()),
            Self::Symmetric { plus_minus } => {
                if !plus_minus.is_finite() || plus_minus < 0.0 {
                    return Err(DrawingError::NotPositive {
                        what: "symmetric tolerance",
                    });
                }
                Ok(())
            }
            Self::Limits { upper, lower } => {
                require_finite(&[upper, lower], "tolerance limits")?;
                if lower > upper {
                    return Err(DrawingError::InvertedLimits {
                        what: "tolerance spec",
                    });
                }
                Ok(())
            }
        }
    }
}

/// A datum feature symbol, `[A]`, anchored on the edge it establishes.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq)]
pub struct DatumSymbol {
    /// The datum letter, `A`..`Z`.
    pub label: char,
    /// The anchor point on the datum feature, in view millimetres.
    pub anchor_mm: [f64; 2],
}

impl DatumSymbol {
    pub fn validate(self) -> Result<(), DrawingError> {
        if !self.label.is_ascii_uppercase() {
            return Err(DrawingError::InvalidDatumLabel { label: self.label });
        }
        require_finite(&self.anchor_mm, "datum anchor")
    }
}

/// The identity of the document feature an associative annotation measures.
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct FeatureId(String);

impl FeatureId {
    /// An identity from its written name.
    pub fn new(value: impl Into<String>) -> Result<Self, DrawingError> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(DrawingError::EmptyText { what: "feature id" });
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FeatureId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What an associative annotation follows in the model it was drawn from.
///
/// The association is stated rather than inferred from position: a drawing that names its
/// body and the entity (or the design feature) it measures can be re-evaluated after a
/// rebuild, and one that names nothing cannot.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct AssociativeTarget {
    /// The body the dimension measures, by the name the scene gave it.
    pub body: String,
    /// The topological entity it measures, when it names one.
    pub entity_id: Option<EntityId>,
    /// The design feature it measures, when it names one.
    pub feature_id: Option<FeatureId>,
}

impl AssociativeTarget {
    /// An association to one body's topological entity.
    pub fn entity(body: impl Into<String>, entity_id: EntityId) -> Self {
        Self {
            body: body.into(),
            entity_id: Some(entity_id),
            feature_id: None,
        }
    }

    /// An association to one design feature.
    pub fn feature(body: impl Into<String>, feature_id: FeatureId) -> Self {
        Self {
            body: body.into(),
            entity_id: None,
            feature_id: Some(feature_id),
        }
    }

    pub fn validate(&self) -> Result<(), DrawingError> {
        if self.body.trim().is_empty() {
            return Err(DrawingError::MissingTarget {
                what: "associative annotation",
            });
        }
        if self.entity_id.is_none() && self.feature_id.is_none() {
            return Err(DrawingError::MissingTarget {
                what: "associative annotation",
            });
        }
        Ok(())
    }
}

/// The shape and value an annotation states, in view millimetres.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq)]
pub enum AnnotationGeometry {
    Linear {
        start_mm: [f64; 2],
        end_mm: [f64; 2],
        offset_mm: [f64; 2],
        value_mm: f64,
        label: String,
    },
    Diameter {
        center_mm: [f64; 2],
        radius_mm: f64,
        leader_angle: f64,
        value_mm: f64,
        label: String,
    },
    Radius {
        center_mm: [f64; 2],
        radius_mm: f64,
        leader_angle: f64,
        value_mm: f64,
        label: String,
    },
    Angular {
        vertex_mm: [f64; 2],
        start_mm: [f64; 2],
        end_mm: [f64; 2],
        value_radians: f64,
        label: String,
    },
    Chamfer {
        start_mm: [f64; 2],
        end_mm: [f64; 2],
        length_mm: f64,
        angle_radians: f64,
        label: String,
    },
    CenterMark {
        center_mm: [f64; 2],
        radius_mm: f64,
    },
    LeaderNote {
        anchor_mm: [f64; 2],
        knee_mm: [f64; 2],
        text: String,
    },
    /// Associative assembly BOM callout balloon synchronized with canonical `observe.bom` item numbers.
    BomBalloon {
        anchor_mm: [f64; 2],
        center_mm: [f64; 2],
        radius_mm: f64,
        item_number: u32,
        occurrence_id: String,
        definition_id: String,
    },
}

impl AnnotationGeometry {
    /// The same annotation with every point mapped and every radius scaled.
    ///
    /// Angles are preserved: a sheet placement translates and uniformly scales a view, and a
    /// uniform scale leaves an angle alone.
    pub fn map_points(&self, map: impl Fn([f64; 2]) -> [f64; 2], scale: f64) -> Self {
        let p = &map;
        match self.clone() {
            Self::Linear {
                start_mm,
                end_mm,
                offset_mm,
                value_mm,
                label,
            } => Self::Linear {
                start_mm: p(start_mm),
                end_mm: p(end_mm),
                offset_mm: p(offset_mm),
                value_mm,
                label,
            },
            Self::Diameter {
                center_mm,
                radius_mm,
                leader_angle,
                value_mm,
                label,
            } => Self::Diameter {
                center_mm: p(center_mm),
                radius_mm: radius_mm * scale,
                leader_angle,
                value_mm,
                label,
            },
            Self::Radius {
                center_mm,
                radius_mm,
                leader_angle,
                value_mm,
                label,
            } => Self::Radius {
                center_mm: p(center_mm),
                radius_mm: radius_mm * scale,
                leader_angle,
                value_mm,
                label,
            },
            Self::Angular {
                vertex_mm,
                start_mm,
                end_mm,
                value_radians,
                label,
            } => Self::Angular {
                vertex_mm: p(vertex_mm),
                start_mm: p(start_mm),
                end_mm: p(end_mm),
                value_radians,
                label,
            },
            Self::Chamfer {
                start_mm,
                end_mm,
                length_mm,
                angle_radians,
                label,
            } => Self::Chamfer {
                start_mm: p(start_mm),
                end_mm: p(end_mm),
                length_mm,
                angle_radians,
                label,
            },
            Self::CenterMark {
                center_mm,
                radius_mm,
            } => Self::CenterMark {
                center_mm: p(center_mm),
                radius_mm: radius_mm * scale,
            },
            Self::LeaderNote {
                anchor_mm,
                knee_mm,
                text,
            } => Self::LeaderNote {
                anchor_mm: p(anchor_mm),
                knee_mm: p(knee_mm),
                text,
            },
            Self::BomBalloon {
                anchor_mm,
                center_mm,
                radius_mm,
                item_number,
                occurrence_id,
                definition_id,
            } => Self::BomBalloon {
                anchor_mm: p(anchor_mm),
                center_mm: p(center_mm),
                radius_mm: radius_mm * scale,
                item_number,
                occurrence_id,
                definition_id,
            },
        }
    }

    /// The semantic a renderer draws this geometry with.
    pub fn linetype(&self) -> LinetypeSemantic {
        match self {
            Self::CenterMark { .. } => LinetypeSemantic::Centerline,
            Self::LeaderNote { .. } | Self::BomBalloon { .. } => LinetypeSemantic::Callout,
            _ => LinetypeSemantic::Dimension,
        }
    }

    pub fn validate(&self) -> Result<(), DrawingError> {
        match self {
            Self::Linear {
                start_mm,
                end_mm,
                offset_mm,
                value_mm,
                ..
            } => {
                require_finite(start_mm, "linear dimension start")?;
                require_finite(end_mm, "linear dimension end")?;
                require_finite(offset_mm, "linear dimension offset")?;
                require_measure(*value_mm, "linear dimension value")
            }
            Self::Diameter {
                center_mm,
                radius_mm,
                leader_angle,
                value_mm,
                ..
            }
            | Self::Radius {
                center_mm,
                radius_mm,
                leader_angle,
                value_mm,
                ..
            } => {
                require_finite(center_mm, "diameter dimension center")?;
                require_finite(&[*leader_angle], "leader angle")?;
                require_positive(*radius_mm, "dimension radius")?;
                require_measure(*value_mm, "diameter dimension value")
            }
            Self::Angular {
                vertex_mm,
                start_mm,
                end_mm,
                value_radians,
                ..
            } => {
                require_finite(vertex_mm, "angular dimension vertex")?;
                require_finite(start_mm, "angular dimension start")?;
                require_finite(end_mm, "angular dimension end")?;
                require_finite(&[*value_radians], "angular dimension value")
            }
            Self::Chamfer {
                start_mm,
                end_mm,
                length_mm,
                angle_radians,
                ..
            } => {
                require_finite(start_mm, "chamfer start")?;
                require_finite(end_mm, "chamfer end")?;
                require_measure(*length_mm, "chamfer length")?;
                require_finite(&[*angle_radians], "chamfer angle")
            }
            Self::CenterMark {
                center_mm,
                radius_mm,
            } => {
                require_finite(center_mm, "center mark center")?;
                require_positive(*radius_mm, "center mark radius")
            }
            Self::LeaderNote {
                anchor_mm,
                knee_mm,
                text,
            } => {
                require_finite(anchor_mm, "leader note anchor")?;
                require_finite(knee_mm, "leader note knee")?;
                require_label(text, "leader note text")
            }
            Self::BomBalloon {
                anchor_mm,
                center_mm,
                radius_mm,
                item_number,
                occurrence_id,
                definition_id,
            } => validate_bom_balloon(
                *anchor_mm,
                *center_mm,
                *radius_mm,
                *item_number,
                occurrence_id,
                definition_id,
            ),
        }
    }
}

fn require_measure(value: f64, what: &'static str) -> Result<(), DrawingError> {
    if !value.is_finite() || value < 0.0 {
        return Err(DrawingError::NonFinite { what });
    }
    Ok(())
}

/// One annotation on a view: what it states, how it is toleranced, which datums it
/// references, and which model entity it follows.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq)]
pub struct DrawingAnnotation {
    pub geometry: AnnotationGeometry,
    pub tolerance: ToleranceSpec,
    pub datums: Vec<DatumSymbol>,
    pub associative: Option<AssociativeTarget>,
    /// Optional explicit caption override (e.g. imported DXF `DIMENSION` group-1 text such as
    /// `"4X Ø10 THRU"`). When absent, renderers format the measured value and tolerance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_override: Option<String>,
}

impl DrawingAnnotation {
    /// An annotation with no tolerance, no datum references and no model association.
    pub fn new(geometry: AnnotationGeometry) -> Self {
        Self {
            geometry,
            tolerance: ToleranceSpec::None,
            datums: Vec::new(),
            associative: None,
            label_override: None,
        }
    }

    pub fn with_tolerance(mut self, tolerance: ToleranceSpec) -> Self {
        self.tolerance = tolerance;
        self
    }

    pub fn with_datums(mut self, datums: impl IntoIterator<Item = DatumSymbol>) -> Self {
        self.datums = datums.into_iter().collect();
        self
    }

    pub fn following(mut self, target: AssociativeTarget) -> Self {
        self.associative = Some(target);
        self
    }

    pub fn with_label_override(mut self, label: impl Into<String>) -> Self {
        let trimmed = label.into().trim().to_owned();
        self.label_override = (!trimmed.is_empty()).then_some(trimmed);
        self
    }

    pub fn validate(&self) -> Result<(), DrawingError> {
        self.geometry.validate()?;
        self.tolerance.validate()?;
        for datum in &self.datums {
            datum.validate()?;
        }
        if let Some(target) = &self.associative {
            target.validate()?;
        }
        Ok(())
    }
}

/// A drawing sheet: its size and placement, the views stated on it, and their annotations.
///
/// Views and annotations are keyed by view name — the same name a detail view states as
/// its parent — so both are ordered and a detail can never outlive the view it crops.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq)]
pub struct DrawingSheet {
    pub size: SheetSize,
    pub placement: Placement,
    pub views: BTreeMap<String, DrawingViewSpec>,
    pub annotations: BTreeMap<String, Vec<DrawingAnnotation>>,
    /// Imported 2D drawing geometry, layers, dimensions, callouts, and title block when loaded
    /// from an external DXF or SVG engineering drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<crate::drawing_import::ImportedDrawingContent>,
}

impl DrawingSheet {
    /// An empty sheet of a standard size.
    pub fn new(size: SheetSize) -> Self {
        Self {
            size,
            placement: Placement::default(),
            views: BTreeMap::new(),
            annotations: BTreeMap::new(),
            imported: None,
        }
    }

    /// State a named view.
    pub fn with_view(mut self, name: impl Into<String>, view: DrawingViewSpec) -> Self {
        self.views.insert(name.into(), view);
        self
    }

    /// State annotations on an already named view.
    pub fn with_annotations(
        mut self,
        view: impl Into<String>,
        annotations: impl IntoIterator<Item = DrawingAnnotation>,
    ) -> Self {
        self.annotations
            .entry(view.into())
            .or_default()
            .extend(annotations);
        self
    }

    /// The annotations stated on a view, or nothing.
    pub fn annotations_of(&self, view: &str) -> &[DrawingAnnotation] {
        self.annotations.get(view).map_or(&[], Vec::as_slice)
    }

    /// The sheet's trim size in millimetres.
    pub fn size_mm(&self) -> [f64; 2] {
        self.size.dimensions_mm()
    }

    /// Refuse a sheet any renderer would have to guess at.
    pub fn validate(&self) -> Result<(), DrawingError> {
        self.size.validate()?;
        self.placement.validate()?;
        for (name, view) in &self.views {
            if name.trim().is_empty() {
                return Err(DrawingError::EmptyText { what: "view name" });
            }
            view.validate()?;
            if let DrawingViewSpec::Orthographic { breaks, .. } = view {
                validate_break_intervals(name, breaks)?;
            }
        }
        for view in self.views.values() {
            if let Some(parent) = view.detail_parent() {
                let Some(parent_spec) = self.views.get(parent) else {
                    return Err(DrawingError::UnknownView {
                        view: parent.to_owned(),
                    });
                };
                if parent_spec.detail_parent().is_some() {
                    return Err(DrawingError::UnknownView {
                        view: parent.to_owned(),
                    });
                }
            }
        }
        for (name, annotations) in &self.annotations {
            if !self.views.contains_key(name) {
                return Err(DrawingError::UnknownView { view: name.clone() });
            }
            for annotation in annotations {
                annotation.validate()?;
            }
        }
        Ok(())
    }
}
