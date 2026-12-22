use super::*;

/// Which drawn outline to report; none means all of them.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchReportParams {
    #[serde(default)]
    pub id: Option<String>,
}

/// Constraint telemetry summary reported by `observe.sketch`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstraintTelemetry {
    pub kind: String,
    pub label: String,
}

/// The outlines the document has, read-only, plus optional active sketch telemetry.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchReportResult {
    pub sketches: Vec<crate::session::SketchReport>,
    #[serde(default)]
    pub constraints: Vec<SketchConstraintTelemetry>,
    #[serde(default)]
    pub construction: usize,
    #[serde(default)]
    pub projected: usize,
    #[serde(default)]
    pub edit_target: Option<String>,
    #[serde(default)]
    pub constraint_status: Option<String>,
    #[serde(default)]
    pub dof: Option<usize>,
    /// The minimal conflicting constraint subset the kernel named, when the system is inconsistent.
    #[serde(default)]
    pub conflicting_constraints: Vec<usize>,
    /// Redundant constraint indices when the system is over-constrained.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redundant_constraints: Vec<usize>,
}

/// The sketch being drawn, as the shell reports it back.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchInfo {
    /// Whether an outline is being drawn.
    pub open: bool,
    /// The plane it is drawn on.
    pub plane: String,
    /// How deep it will be extruded.
    pub depth: f64,
    /// How many points it has.
    pub points: usize,
    /// Active drawing tool (`line`, `rect`, or `circle`).
    pub tool: String,
    /// Signed offset of the active plane along its canonical normal.
    pub at: f64,
    /// Host face reference when started on an existing planar face (`<entity>/face/<index>`).
    pub face: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchBeginParams {
    /// The plane to draw on: `xy` (the default), `xz` or `yz`.
    #[serde(default)]
    pub plane: Option<String>,
    /// Start on the currently selected cardinal planar face (`true` requires one; absent auto-detects).
    #[serde(default)]
    pub on_face: Option<bool>,
    /// Initial sketch tool: `line` (default), `rect`, or `circle`.
    #[serde(default)]
    pub tool: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchDepthParams {
    /// The depth the outline will be extruded by.
    #[serde(default = "default_sketch_depth")]
    #[schemars(title = "Depth", range(min = 0.1, max = 200.0))]
    pub depth: f64,
}

pub(super) fn default_sketch_depth() -> f64 {
    10.0
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchArcInfo {
    /// Whether the next click is an arc's through point.
    pub arm: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchSnapInfo {
    /// Whether sketch grid snapping should toggle.
    pub toggle: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchToolParams {
    /// Active drawing tool: `line`, `rect`, `circle`, `center_rect`, or `slot`.
    pub tool: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchToolInfo {
    pub tool: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchEditParams {
    /// Existing `doc.create_profile` feature ID to re-enter in sketch mode.
    pub id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchEditInfo {
    pub open: bool,
    pub id: String,
    pub plane: String,
    pub at: f64,
    pub depth: f64,
    pub points: Vec<[f64; 2]>,
    pub arcs: Vec<SketchArc>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchMoveVertexParams {
    /// Index of the vertex to move in the active sketch loop.
    pub index: usize,
    /// Target 2D coordinate along the sketch plane U axis.
    pub x: f64,
    /// Target 2D coordinate along the sketch plane V axis.
    pub y: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchMoveVertexInfo {
    pub index: usize,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstructionParams {
    /// Explicit construction-line mode toggle; omitted flips the active mode.
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstructionInfo {
    pub enabled: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchOffsetParams {
    /// Signed parallel offset distance in document units (positive outward, negative inward).
    pub distance: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchOffsetInfo {
    pub distance: f64,
    pub applied: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectParams {
    /// Optional visible feature ID to project edges from; omitted projects all visible bodies.
    #[serde(default)]
    pub entity: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectInfo {
    pub entity: Option<String>,
    pub projected: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchTrimParams {
    /// 0-based segment index in the active sketch (or construction line when `construction: true`); defaults to the selected segment.
    #[serde(default)]
    pub segment: Option<usize>,
    /// Optional 2D pick point `[u, v]` on the sketch plane choosing which sub-span between intersections to trim away.
    #[serde(default)]
    pub pick: Option<[f64; 2]>,
    /// When `true`, `segment` targets `construction_lines` instead of the active contour.
    #[serde(default)]
    pub construction: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchTrimInfo {
    pub segment: usize,
    pub construction: bool,
    pub surviving: usize,
    pub points: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchMirrorParams {
    /// 0-based contour segment index to use as the mirror axis.
    #[serde(default)]
    pub axis_segment: Option<usize>,
    /// 0-based construction segment index to use as the mirror axis.
    #[serde(default)]
    pub axis_construction: Option<usize>,
    /// 0-based projected edge index to use as the mirror axis.
    #[serde(default)]
    pub axis_projected: Option<usize>,
    /// Explicit 0-based vertex indices to mirror; omitted mirrors selected segments or the active contour.
    #[serde(default)]
    pub points: Option<Vec<usize>>,
    /// Explicit 0-based segment indices whose endpoints are mirrored (when `points` is omitted).
    #[serde(default)]
    pub segments: Option<Vec<usize>>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchMirrorInfo {
    pub mirrored: usize,
    pub points: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchExtendParams {
    /// 0-based contour segment index whose end is extended; defaults to the selected segment.
    #[serde(default)]
    pub segment: Option<usize>,
    /// Which end moves: `true` extends the end (`to`), `false` the start; omitted picks the end
    /// nearer to an existing neighbour.
    #[serde(default)]
    pub end: Option<bool>,
    /// When `true`, `segment` targets `construction_lines` instead of the active contour.
    #[serde(default)]
    pub construction: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchExtendInfo {
    /// The segment whose end moved.
    pub segment: usize,
    /// Whether the construction lines were edited instead of the contour.
    pub construction: bool,
    /// The end that moved, as sketch-plane `[u, v]`.
    pub from: [f64; 2],
    /// Where it moved to, on the neighbour it now meets.
    pub to: [f64; 2],
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchFilletParams {
    /// 0-based index of the first segment meeting at the corner.
    pub segment: usize,
    /// 0-based index of the second segment meeting at the same corner.
    pub other_segment: usize,
    /// The radius of the tangent arc, which must be positive.
    pub radius: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchFilletInfo {
    pub segment: usize,
    pub other_segment: usize,
    pub radius: f64,
    /// How far each segment was cut back from the corner.
    pub tangent_length: f64,
    pub points: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchChamferParams {
    /// 0-based index of the first segment meeting at the corner.
    pub segment: usize,
    /// 0-based index of the second segment meeting at the same corner.
    pub other_segment: usize,
    /// How far the bevel cuts back along `segment`.
    pub distance1: f64,
    /// How far it cuts back along `other_segment`; omitted uses `distance1`.
    #[serde(default)]
    pub distance2: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchChamferInfo {
    pub segment: usize,
    pub other_segment: usize,
    pub distance1: f64,
    pub distance2: f64,
    pub points: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectPickedParams {
    /// Visible feature ID to project a picked face or edge from; omitted uses the active viewport pick.
    #[serde(default)]
    pub entity: Option<String>,
    /// 0-based B-Rep face index on `entity` whose boundary loops are projected.
    #[serde(default)]
    pub face: Option<usize>,
    /// 0-based edge index on `entity` to project.
    #[serde(default)]
    pub edge: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectPickedInfo {
    pub entity: Option<String>,
    pub face: Option<usize>,
    pub edge: Option<usize>,
    pub projected: usize,
    pub circles: usize,
    pub references: Vec<crate::session::sketch_constraints::ProjectedReference>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectReferenceParams {
    /// Visible feature ID to project edges from; omitted projects all visible non-target bodies.
    #[serde(default)]
    pub entity: Option<String>,
    /// Optional 0-based edge index on `entity` to project a single linear or circular edge.
    #[serde(default)]
    pub edge: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectReferenceInfo {
    pub entity: Option<String>,
    pub edge: Option<usize>,
    pub projected: usize,
    pub circles: usize,
    pub references: Vec<crate::session::sketch_constraints::ProjectedReference>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSelectSegmentParams {
    /// Segment or arc index to select/toggle in the active sketch.
    #[serde(default)]
    pub segment: Option<usize>,
    /// Clear active sketch segment selection.
    #[serde(default)]
    pub clear: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSelectSegmentInfo {
    pub segment: Option<usize>,
    pub clear: bool,
}

/// Supported 2D geometric constraint kinds in the sketch layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SketchConstraintKind {
    Horizontal,
    Vertical,
    Equal,
    Concentric,
    Distance,
    Parallel,
    Perpendicular,
    Fixed,
    Tangent,
    Radius,
    Coincident,
    Angle,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstrainParams {
    /// Constraint kind: `horizontal`, `vertical`, `equal`, `concentric`, `distance`,
    /// `parallel`, `perpendicular`, `fixed`, `tangent`, or `radius`.
    pub kind: SketchConstraintKind,
    /// Primary segment or arc index.
    #[serde(default)]
    pub segment: Option<usize>,
    /// Secondary segment or arc index (`equal`, `concentric`, `parallel`, `perpendicular`, or `tangent`).
    #[serde(default)]
    pub other_segment: Option<usize>,
    /// Vertex index pair `[a, b]` for `distance`.
    #[serde(default)]
    pub points: Option<[usize; 2]>,
    /// Projected circle index for `concentric`.
    #[serde(default)]
    pub projected_index: Option<usize>,
    /// Positive target distance or radius (`distance` or `radius`).
    #[serde(default)]
    pub value: Option<f64>,
    /// Target vertex index for `fixed`.
    #[serde(default)]
    pub vertex: Option<usize>,
    /// Target X coordinate for `fixed`.
    #[serde(default)]
    pub x: Option<f64>,
    /// Target Y coordinate for `fixed`.
    #[serde(default)]
    pub y: Option<f64>,
    /// Straight line segment index for `tangent`.
    #[serde(default)]
    pub line: Option<usize>,
    /// Circular arc segment index (`tangent` or `radius`).
    #[serde(default)]
    pub arc: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchConstrainInfo {
    pub count: usize,
    pub status: String,
    pub dof: usize,
    pub residual: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPlaneParams {
    /// Target canonical plane: `xy`, `xz`, or `yz`.
    pub plane: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchPlaneInfo {
    pub plane: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchUndoInfo {
    pub undone: bool,
}

fn default_sketch_input_commit() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchInputParams {
    /// Length/radius, XY (`12, 8`), or dimensions (`8x4`, `8X4`, `8×4`).
    pub value: String,
    /// Commit immediately (`true` by default), or update `sketch:typed` preview only (`false`).
    #[serde(default = "default_sketch_input_commit")]
    pub commit: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchInputInfo {
    pub accepted: bool,
    pub value: String,
    pub commit: bool,
}

/// Circle primitive input for `sketch.solve`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSolveCircle {
    pub center: [f64; 2],
    pub radius: f64,
}

/// Parameters for `sketch.solve`: solve active sketch or explicit mixed 2D sketch geometry via `SketchSystem2`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSolveParams {
    #[serde(default)]
    pub max_iterations: Option<usize>,
    #[serde(default)]
    pub tolerance: Option<f64>,
    #[serde(default)]
    pub points: Option<Vec<[f64; 2]>>,
    #[serde(default)]
    pub arcs: Option<Vec<ProfileArc>>,
    #[serde(default)]
    pub circles: Option<Vec<SketchSolveCircle>>,
    #[serde(default)]
    pub lines: Option<Vec<[usize; 2]>>,
    #[serde(default)]
    pub constraints: Option<Vec<crate::session::sketch_constraints::SketchConstraint>>,
}

/// Result returned by `sketch.solve`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSolveInfo {
    pub status: String,
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub iterations: usize,
}

/// Parameters for `sketch.add_spline`: add a 2D NURBS / B-spline curve to the active sketch.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchAddSplineParams {
    pub control_points: Vec<[f64; 2]>,
    #[serde(default)]
    pub degree: Option<usize>,
    #[serde(default)]
    pub weights: Option<Vec<f64>>,
    #[serde(default)]
    pub knots: Option<Vec<f64>>,
    #[serde(default)]
    pub id: Option<String>,
}

/// Result returned by `sketch.add_spline`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchAddSplineInfo {
    pub index: usize,
    pub degree: usize,
    pub control_points: usize,
    pub sampled_points: usize,
}

/// Parameters for `sketch.pattern_linear`: duplicate sketch entities linearly within the active sketch.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPatternLinearParams {
    pub direction: [f64; 2],
    pub count: usize,
    pub spacing: f64,
    #[serde(default)]
    pub segments: Option<Vec<usize>>,
}

/// Result returned by `sketch.pattern_linear`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPatternLinearInfo {
    pub copies: usize,
    pub total_contours: usize,
    pub total_splines: usize,
    pub total_construction: usize,
}

fn default_sketch_pattern_angle() -> f64 {
    360.0
}

/// Parameters for `sketch.pattern_circular`: duplicate sketch entities circularly around `center`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPatternCircularParams {
    pub center: [f64; 2],
    pub count: usize,
    #[serde(default = "default_sketch_pattern_angle")]
    pub angle_degrees: f64,
    #[serde(default)]
    pub segments: Option<Vec<usize>>,
}

/// Result returned by `sketch.pattern_circular`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchPatternCircularInfo {
    pub copies: usize,
    pub total_contours: usize,
    pub total_splines: usize,
    pub total_construction: usize,
}

/// Parameters for `sketch.project_edge`: project a specific 3D `(entity, edge)` onto the active sketch plane.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectEdgeParams {
    pub entity: String,
    pub edge: usize,
    /// The workplane for a headless query, defaulting to XY.
    #[serde(default)]
    pub plane: Option<String>,
}

/// Result returned by `sketch.project_edge`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchProjectEdgeInfo {
    pub entity: String,
    pub edge: usize,
    pub projected: usize,
    pub circles: usize,
    pub link: cadio_model::ProjectedEdgeLink,
}

pub(crate) fn build_validated_sketch_spline(
    params: &SketchAddSplineParams,
) -> Result<cadio_model::SketchSpline, String> {
    if params.control_points.len() < 2 {
        return Err("sketch.add_spline requires at least 2 control points".to_owned());
    }
    let mut pts = Vec::with_capacity(params.control_points.len());
    for (idx, &[x, y]) in params.control_points.iter().enumerate() {
        if !x.is_finite() || !y.is_finite() {
            return Err(format!(
                "control point {idx} contains non-finite coordinates"
            ));
        }
        pts.push(cadio_model::Point2::new(x, y));
    }
    let degree = params
        .degree
        .unwrap_or_else(|| (pts.len() - 1).min(3))
        .max(1);
    if !(1..=3).contains(&degree) {
        return Err(format!(
            "spline degree {degree} is outside supported range 1..=3"
        ));
    }
    if pts.len() <= degree {
        return Err(format!(
            "degree-{degree} spline requires at least {} control points, got {}",
            degree + 1,
            pts.len()
        ));
    }
    let spline = if params.weights.is_some() || params.knots.is_some() {
        let weights = params
            .weights
            .clone()
            .unwrap_or_else(|| vec![1.0; pts.len()]);
        let knots = match &params.knots {
            Some(k) => k.clone(),
            None => {
                cadio_model::SketchSpline::uniform(None, degree, pts.clone())
                    .map_err(|e| e.to_string())?
                    .knots
            }
        };
        cadio_model::SketchSpline::new(params.id.clone(), degree, pts, weights, knots)
            .map_err(|e| e.to_string())?
    } else {
        cadio_model::SketchSpline::uniform(params.id.clone(), degree, pts)
            .map_err(|e| e.to_string())?
    };
    spline.validate()?;
    Ok(spline)
}

pub(super) fn canonical_sketch_tool(word: Option<&str>) -> Result<&'static str, String> {
    let Some(raw) = word else {
        return Ok("line");
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "line" | "polyline" => Ok("line"),
        "rect" | "rectangle" => Ok("rect"),
        "circle" => Ok("circle"),
        "center_rect" | "center-rect" | "centerrect" | "center_rectangle" => Ok("center_rect"),
        "slot" => Ok("slot"),
        "trim" => Ok("trim"),
        "mirror" => Ok("mirror"),
        other => Err(format!(
            "`{other}` is not a sketch tool; write line, rect, circle, center_rect, slot, trim or mirror"
        )),
    }
}

pub(super) fn validate_sketch_input_syntax(raw: &str) -> Result<(), String> {
    let parts: Vec<&str> = raw
        .trim()
        .split(crate::session::sketch_constraints::input_separator)
        .filter(|s| !s.is_empty())
        .collect();
    if !(1..=2).contains(&parts.len()) {
        return Err("expected a number like `12` or pair like `12, 8` or `8x4`".to_owned());
    }
    for part in parts {
        let parsed: f64 = part.parse().map_err(|_| {
            format!("`{part}` is not a finite number; write `12`, `12, 8` or `8x4`")
        })?;
        if !parsed.is_finite() {
            return Err(format!("`{part}` must be a finite number"));
        }
    }
    Ok(())
}
