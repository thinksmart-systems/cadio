//! Drawing sheet, view, annotation, and export command parameters.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::drawing::{BreakOrientation, BreakStyle, SheetSize, ToleranceSpec};

/// The sheet sizes a production drawing states, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SheetSizeSpec {
    /// 297 x 210 mm.
    A4,
    /// 420 x 297 mm.
    #[default]
    A3,
    /// 594 x 420 mm.
    A2,
    /// A trim size the document states.
    Custom,
}

/// Creating a named production drawing sheet (`doc.create_drawing_sheet`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CreateDrawingSheetParams {
    /// The name the sheet is held under, and what a later command names.
    pub name: String,
    /// The standard trim size; absent means `a3`.
    #[serde(default)]
    pub size: Option<SheetSizeSpec>,
    /// A custom sheet width in millimetres, required with `size: "custom"`.
    #[serde(default)]
    #[schemars(range(min = 0.05, max = 5000.0))]
    pub width_mm: Option<f64>,
    /// A custom sheet height in millimetres, required with `size: "custom"`.
    #[serde(default)]
    #[schemars(range(min = 0.05, max = 5000.0))]
    pub height_mm: Option<f64>,
    /// Where the sheet sits in the document, along x in millimetres.
    #[serde(default)]
    pub origin_x_mm: Option<f64>,
    /// Where the sheet sits in the document, along y in millimetres.
    #[serde(default)]
    pub origin_y_mm: Option<f64>,
    /// The drawing scale the sheet states in its title block.
    #[serde(default)]
    #[schemars(range(min = 0.01, max = 100.0))]
    pub scale: Option<f64>,
}

impl CreateDrawingSheetParams {
    /// The trim size this sheet states.
    pub fn sheet_size(&self) -> Result<SheetSize, String> {
        match self.size.unwrap_or_default() {
            SheetSizeSpec::A4 => Ok(SheetSize::A4),
            SheetSizeSpec::A3 => Ok(SheetSize::A3),
            SheetSizeSpec::A2 => Ok(SheetSize::A2),
            SheetSizeSpec::Custom => match (self.width_mm, self.height_mm) {
                (Some(width_mm), Some(height_mm)) => Ok(SheetSize::Custom {
                    width_mm,
                    height_mm,
                }),
                _ => Err(
                    "a `custom` sheet states `width_mm` and `height_mm`, both in millimetres"
                        .to_owned(),
                ),
            },
        }
    }

    /// Validate the name, the size and the placement before anything is created.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a drawing sheet needs a non-empty `name`".to_owned());
        }
        self.sheet_size()?
            .validate()
            .map_err(|error| error.to_string())?;
        for (label, value) in [
            ("origin_x_mm", self.origin_x_mm),
            ("origin_y_mm", self.origin_y_mm),
        ] {
            if let Some(value) = value
                && !value.is_finite()
            {
                return Err(format!("`{label}` must be finite"));
            }
        }
        if let Some(scale) = self.scale
            && (!scale.is_finite() || scale <= 0.0)
        {
            return Err("a sheet `scale` must be finite and greater than zero".to_owned());
        }
        Ok(())
    }
}

/// The kind of view a drawing states, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DrawingViewKind {
    /// One of the six principal directions.
    #[default]
    Orthographic,
    /// A pictorial view along the isometric direction.
    Isometric,
    /// A cut through the model with a stated plane.
    Section,
    /// A region of a parent view, cropped and scaled on its own.
    Detail,
    /// A projection along an arbitrary normal.
    Auxiliary,
}

/// Adding a view to a production drawing sheet (`doc.add_drawing_view`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AddDrawingViewParams {
    /// The sheet the view is stated on.
    pub sheet: String,
    /// The name the view is held under, and what a detail or annotation names.
    pub view: String,
    /// Which kind of view it is; absent means `orthographic`.
    #[serde(default)]
    pub kind: DrawingViewKind,
    /// For an orthographic view: `front`, `back`, `top`, `bottom`, `left` or `right`.
    #[serde(default)]
    pub direction: Option<String>,
    /// For a section view: a point on the cutting plane, in model millimetres.
    #[serde(default)]
    pub plane_origin_mm: Option<[f64; 3]>,
    /// For a section view: the cutting plane's normal.
    #[serde(default)]
    pub plane_normal_mm: Option<[f64; 3]>,
    /// For a section or auxiliary view: the direction the viewer looks along.
    #[serde(default)]
    pub view_direction_mm: Option<[f64; 3]>,
    /// For a section or auxiliary view: the view's up axis.
    #[serde(default)]
    pub up_mm: Option<[f64; 3]>,
    /// For a detail view: the view it crops.
    #[serde(default)]
    pub parent: Option<String>,
    /// For a detail view: the crop's centre along x, in the parent's millimetres.
    #[serde(default)]
    pub crop_center_mm: Option<[f64; 2]>,
    /// For a detail view: a circular crop's radius, in the parent's millimetres.
    #[serde(default)]
    pub crop_radius_mm: Option<f64>,
    /// For a detail view: a rectangular crop's lower-left corner.
    #[serde(default)]
    pub crop_min_mm: Option<[f64; 2]>,
    /// For a detail view: a rectangular crop's upper-right corner.
    #[serde(default)]
    pub crop_max_mm: Option<[f64; 2]>,
    /// Where the view's lower-left corner sits on the sheet, in millimetres.
    #[serde(default)]
    pub origin_mm: Option<[f64; 2]>,
    /// The view's own drawing scale; absent means 1:1.
    #[serde(default)]
    #[schemars(range(min = 0.01, max = 100.0))]
    pub scale: Option<f64>,
    /// The view's caption on the sheet; absent means the kind's own word.
    #[serde(default)]
    pub label: Option<String>,
}

/// The tolerance a drawing annotation states, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToleranceKind {
    /// A basic dimension: the value stands alone.
    #[default]
    None,
    /// A symmetric band, `±0.05`.
    Symmetric,
    /// Explicit limits, `9.98 MIN / 10.05 MAX`.
    Limits,
}

/// The shape a drawing annotation states, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    /// A measured distance between two points.
    #[default]
    Linear,
    /// A diameter with a leader.
    Diameter,
    /// A radius with a leader.
    Radius,
    /// A center mark at a hole's centre.
    CenterMark,
    /// A note with a leader and a knee.
    LeaderNote,
}

/// Adding an associative dimension or annotation to a drawing view (`doc.add_drawing_annotation`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AddDrawingAnnotationParams {
    /// The sheet the view is stated on.
    pub sheet: String,
    /// The view the annotation is drawn on.
    pub view: String,
    /// Which shape the annotation states; absent means `linear`.
    #[serde(default)]
    pub kind: AnnotationKind,
    /// The body it measures, by the name the document gives it. This is what makes it associative.
    pub body: String,
    /// The edge to measure. An implicit diameter requires one unambiguous circular rim or cylinder.
    #[serde(default)]
    pub entity_id: Option<u64>,
    /// For a linear dimension: the axis start, in view millimetres.
    #[serde(default)]
    pub start_mm: Option<[f64; 2]>,
    /// For a linear dimension: the axis end, in view millimetres.
    #[serde(default)]
    pub end_mm: Option<[f64; 2]>,
    /// For a linear dimension: where the dimension line stands off, in view millimetres.
    #[serde(default)]
    pub offset_mm: Option<[f64; 2]>,
    /// For a diameter, radius or center mark: what it is measured from, in view millimetres.
    #[serde(default)]
    pub center_mm: Option<[f64; 2]>,
    /// For a diameter or radius: the leader's angle in radians; absent means 45 degrees.
    #[serde(default)]
    pub leader_angle: Option<f64>,
    /// For a center mark: its radius in view millimetres; absent means 3.
    #[serde(default)]
    pub radius_mm: Option<f64>,
    /// For a leader note: where the leader touches, and where it knees.
    #[serde(default)]
    pub anchor_mm: Option<[f64; 2]>,
    /// For a leader note: where the leader knees.
    #[serde(default)]
    pub knee_mm: Option<[f64; 2]>,
    /// For a leader note: what it says.
    #[serde(default)]
    pub text: Option<String>,
    /// The tolerance the value is stated with; absent means `none`.
    #[serde(default)]
    pub tolerance: ToleranceKind,
    /// A symmetric tolerance's half band, required with `tolerance: "symmetric"`.
    #[serde(default)]
    pub plus_minus: Option<f64>,
    /// Explicit limits' upper value, required with `tolerance: "limits"`.
    #[serde(default)]
    pub upper: Option<f64>,
    /// Explicit limits' lower value, required with `tolerance: "limits"`.
    #[serde(default)]
    pub lower: Option<f64>,
    /// The datum letters this annotation references, `A`..`Z`.
    #[serde(default)]
    pub datums: Vec<String>,
}

impl AddDrawingAnnotationParams {
    /// The tolerance this annotation states.
    pub fn tolerance_spec(&self) -> Result<ToleranceSpec, String> {
        match self.tolerance {
            ToleranceKind::None => Ok(ToleranceSpec::None),
            ToleranceKind::Symmetric => {
                let plus_minus = self
                    .plus_minus
                    .ok_or_else(|| "a `symmetric` tolerance states `plus_minus`".to_owned())?;
                Ok(ToleranceSpec::Symmetric { plus_minus })
            }
            ToleranceKind::Limits => match (self.upper, self.lower) {
                (Some(upper), Some(lower)) => Ok(ToleranceSpec::Limits { upper, lower }),
                _ => Err("a `limits` tolerance states `upper` and `lower`".to_owned()),
            },
        }
    }
}

/// Writing a resolved production drawing sheet out as a vector file (`doc.export_drawing_sheet`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExportDrawingSheetParams {
    /// The sheet to resolve and write.
    pub sheet: String,
    /// The file to write. Its extension decides the format: `.dxf`, `.svg` or `.pdf`.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// Whether to lay the views out in a deterministic grid instead of honouring their placements.
    #[serde(default)]
    pub laid_out: Option<bool>,
}

/// Axis shortened by an orthographic break view, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BreakOrientationSpec {
    /// Shortens horizontal span along X (vertical break lines).
    #[default]
    Horizontal,
    /// Shortens vertical span along Y (horizontal break lines).
    Vertical,
}

impl From<BreakOrientationSpec> for BreakOrientation {
    fn from(spec: BreakOrientationSpec) -> Self {
        match spec {
            BreakOrientationSpec::Horizontal => Self::Horizontal,
            BreakOrientationSpec::Vertical => Self::Vertical,
        }
    }
}

/// Visual break-line stroke style, written as a word.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BreakStyleSpec {
    /// ISO 128 long-break polyline with a central triangular jog.
    #[default]
    Zigzag,
    /// Tubular / cylindrical shaft S-curve break strokes.
    #[serde(alias = "scurve")]
    SCurve,
}

impl From<BreakStyleSpec> for BreakStyle {
    fn from(spec: BreakStyleSpec) -> Self {
        match spec {
            BreakStyleSpec::Zigzag => Self::Zigzag,
            BreakStyleSpec::SCurve => Self::SCurve,
        }
    }
}

/// Attaching an orthographic break interval to a drawing view (`doc.add_drawing_break`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AddDrawingBreakParams {
    /// The sheet the orthographic view is stated on.
    pub sheet: String,
    /// The orthographic view to shorten.
    pub view: String,
    /// Break orientation (`horizontal` shortens X, `vertical` shortens Y); absent means `horizontal`.
    #[serde(default)]
    pub orientation: BreakOrientationSpec,
    /// Start of the removed span along the break axis, in unshortened view millimetres.
    pub start_mm: f64,
    /// End of the removed span along the break axis, in unshortened view millimetres.
    pub end_mm: f64,
    /// Residual paper gap between the break boundaries, in view millimetres (`> 0`).
    #[schemars(range(min = 0.05, max = 500.0))]
    pub gap_mm: f64,
    /// Break-line style (`zigzag` or `s_curve`); absent means `zigzag`.
    #[serde(default)]
    pub style: BreakStyleSpec,
}

/// Attaching associative BOM callout balloons to a drawing view (`doc.add_drawing_balloons`).
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AddDrawingBalloonsParams {
    /// The sheet the view is stated on.
    pub sheet: String,
    /// The view to attach BOM callout balloons to.
    pub view: String,
    /// Optional list of occurrence/body IDs to balloon. Absent balloons every visible BOM occurrence in the view.
    #[serde(default)]
    pub occurrences: Option<Vec<String>>,
    /// Balloon circle radius in sheet millimetres; absent means `4.5`.
    #[serde(default)]
    #[schemars(range(min = 1.0, max = 25.0))]
    pub radius_mm: Option<f64>,
    /// Minimum edge-to-edge clearance between adjacent balloons in sheet millimetres; absent means `2.5`.
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 50.0))]
    pub min_clearance_mm: Option<f64>,
}
