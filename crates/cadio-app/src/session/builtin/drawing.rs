use super::*;

/// Named orthographic or isometric projection view for 2D HLR export and observation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionViewStr {
    #[default]
    Front,
    Top,
    Right,
    Back,
    Bottom,
    Left,
    Iso,
}

impl ProjectionViewStr {
    fn to_hlr(self) -> cadio_kernel::hlr::ProjectionView {
        match self {
            Self::Front => cadio_kernel::hlr::ProjectionView::Front,
            Self::Top => cadio_kernel::hlr::ProjectionView::Top,
            Self::Right => cadio_kernel::hlr::ProjectionView::Right,
            Self::Back => cadio_kernel::hlr::ProjectionView::Back,
            Self::Bottom => cadio_kernel::hlr::ProjectionView::Bottom,
            Self::Left => cadio_kernel::hlr::ProjectionView::Left,
            Self::Iso => cadio_kernel::hlr::ProjectionView::Iso,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Top => "top",
            Self::Right => "right",
            Self::Back => "back",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Iso => "iso",
        }
    }
}

/// Writing a 2D HLR projection or 4-view orthographic sheet out as DXF or SVG.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export2dParams {
    /// Where to write. Absent means the document's own name with the format suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Named projection view (`front`, `top`, `right`, `back`, `bottom`, `left`, `iso`).
    #[serde(default)]
    pub view: Option<ProjectionViewStr>,
    /// Target body or occurrence ID; absent projects all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// When `true`, emit a 4-view third-angle orthographic sheet (`front`, `top`, `right`, `iso`).
    #[serde(default)]
    pub sheet: Option<bool>,
}

/// Typed summary returned by `doc.export_dxf` and `doc.export_svg`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Export2dResult {
    /// The file that was written.
    pub path: String,
    /// Projection view name (`front`..`iso`, or `sheet`).
    pub view: String,
    /// Total projected 2D segments written.
    pub segments: usize,
    /// Visible B-Rep edge segments.
    pub visible: usize,
    /// Hidden B-Rep edge or occluded silhouette segments.
    pub hidden: usize,
    /// Unoccluded analytic silhouette segments.
    pub silhouette: usize,
    /// Centerline axis or crosshair segments.
    pub centerline: usize,
    /// Planar section 45-degree hatch segments.
    pub hatch: usize,
}

/// Engineering drawing title-block metadata returned by `doc.set_title_block`,
/// `observe.drawing_sheet`, and `doc.export_pdf`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleBlockInfo {
    pub title: String,
    pub part_number: String,
    pub author: String,
    pub revision: String,
    pub unit_label: String,
    pub scale_label: String,
}

impl From<cadio_kernel::hlr::TitleBlock> for TitleBlockInfo {
    fn from(tb: cadio_kernel::hlr::TitleBlock) -> Self {
        Self {
            title: tb.title,
            part_number: tb.part_number,
            author: tb.author,
            revision: tb.revision,
            unit_label: tb.unit_label,
            scale_label: tb.scale_label,
        }
    }
}

/// Updating active document engineering drawing title-block metadata (`doc.set_title_block`).
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTitleBlockParams {
    /// Document or part drawing title.
    #[serde(default)]
    pub title: Option<String>,
    /// Drawing / part number.
    #[serde(default)]
    pub part_number: Option<String>,
    /// Drawing author.
    #[serde(default)]
    pub author: Option<String>,
    /// Drawing revision label.
    #[serde(default)]
    pub revision: Option<String>,
}

/// Writing a complete 2D engineering drawing sheet out as a vector `%PDF-1.4` file (`doc.export_pdf`).
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPdfParams {
    /// Where to write. Absent means the document's own name with a `.pdf` suffix.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Target body or occurrence ID; absent exports all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// Optional title override for the title block.
    #[serde(default)]
    pub title: Option<String>,
    /// Optional part number override for the title block.
    #[serde(default)]
    pub part_number: Option<String>,
    /// Optional author override for the title block.
    #[serde(default)]
    pub author: Option<String>,
    /// Optional revision override for the title block.
    #[serde(default)]
    pub revision: Option<String>,
    /// When `true`, include a center planar section view with 45-degree hatching.
    #[serde(default)]
    pub include_section: Option<bool>,
}

/// Typed summary returned by `doc.export_pdf`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportPdfResult {
    /// The file that was written.
    pub path: String,
    /// File size on disk in bytes.
    pub bytes: usize,
    /// Total projected 2D segments rendered across views.
    pub segments: usize,
    /// Whether a planar section view was included on the sheet.
    pub section_included: bool,
    /// Title block metadata rendered on the sheet.
    pub title_block: TitleBlockInfo,
}

/// Read-only query parameters for `observe.drawing_sheet`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingSheetParams {
    /// Target body or occurrence ID; absent inspects all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// When `true`, include a center planar section view with 45-degree hatching.
    #[serde(default)]
    pub include_section: Option<bool>,
}

/// Per-view summary inside [`DrawingSheetResult`].
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingViewSummary {
    pub view: String,
    pub segments: usize,
    pub visible: usize,
    pub hidden: usize,
    pub silhouette: usize,
    pub centerline: usize,
    pub hatch: usize,
    pub linear_dimensions: usize,
    pub diameter_dimensions: usize,
    pub centerline_annotations: usize,
}

/// Engineering drawing sheet summary returned by `observe.drawing_sheet`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingSheetResult {
    pub views: Vec<DrawingViewSummary>,
    pub linear_annotations: usize,
    pub diameter_annotations: usize,
    pub centerline_annotations: usize,
    pub section_included: bool,
    pub title_block: TitleBlockInfo,
}

/// A production drawing sheet, as the document states it, returned by the drawing commands.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingSheetInfo {
    /// The name the sheet is held under.
    pub name: String,
    /// The sheet's trim size, width then height, in millimetres.
    pub size_mm: [f64; 2],
    /// Where the sheet sits in the document, along x and y in millimetres.
    pub origin_mm: [f64; 2],
    /// The views stated on it, in the sheet's own name order.
    pub views: Vec<DrawingViewInfo2>,
}

/// One view of a production drawing sheet, as the document states it.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingViewInfo2 {
    pub name: String,
    /// The kind the view states (`orthographic`, `isometric`, `section`, `detail`, `auxiliary`).
    pub kind: String,
    /// The view's caption on the sheet.
    pub label: String,
    /// The view's own drawing scale.
    pub scale: f64,
    /// Where the view's lower-left corner sits on the sheet, in millimetres.
    pub origin_mm: [f64; 2],
    /// The view it crops, for a detail view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// How many annotations the sheet states on it.
    pub annotations: usize,
}

/// The annotation a drawing command stated, as the kernel measured it against the live model.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingAnnotationInfo {
    /// The sheet and view it was stated on.
    pub sheet: String,
    pub view: String,
    /// Its position in the view's own list.
    pub index: usize,
    /// What it measures, re-derived from the body and entity it follows.
    pub label: String,
    /// The value it reads now, in view millimetres.
    pub value_mm: f64,
    /// The tolerance it is stated with, as it reads on the sheet.
    pub tolerance: String,
    /// The datum letters it references.
    pub datums: Vec<String>,
    /// The body it follows.
    pub body: String,
    /// The edge it follows, when it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<u64>,
}

/// What writing a resolved production sheet out reported (`doc.export_drawing_sheet`).
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportDrawingSheetInfo {
    pub path: String,
    /// The format the file's extension named: `dxf`, `svg` or `pdf`.
    pub format: String,
    /// The file's size on disk in bytes.
    pub bytes: usize,
    /// The views drawn, in the sheet's own order.
    pub views: Vec<String>,
    /// Every curve drawn across those views.
    pub curves: usize,
    /// Every annotation re-measured from the live model.
    pub annotations: usize,
    /// Every detail or auxiliary callout the sheet draws.
    pub callouts: usize,
    /// The sheet's trim size, width then height, in millimetres.
    pub size_mm: [f64; 2],
}

/// Summary returned by `doc.add_drawing_break`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingBreakInfo {
    pub sheet: String,
    pub view: String,
    pub orientation: String,
    pub style: String,
    pub start_mm: f64,
    pub end_mm: f64,
    pub gap_mm: f64,
    pub break_count: usize,
    pub shortened_width_mm: f64,
    pub shortened_height_mm: f64,
}

/// One placed associative BOM callout balloon inside [`DrawingBalloonsInfo`].
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingBalloonItemInfo {
    pub occurrence_id: String,
    pub definition_id: String,
    pub item_number: u32,
    pub anchor_mm: [f64; 2],
    pub center_mm: [f64; 2],
    pub radius_mm: f64,
}

/// Summary returned by `doc.add_drawing_balloons`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingBalloonsInfo {
    pub sheet: String,
    pub view: String,
    pub balloons: Vec<DrawingBalloonItemInfo>,
}

/// Describe one stated drawing sheet.
fn describe_drawing_sheet(
    name: &str,
    sheet: &cadio_model::drawing::DrawingSheet,
) -> DrawingSheetInfo {
    use cadio_model::drawing::DrawingViewSpec;
    let views = sheet
        .views
        .iter()
        .map(|(view, spec)| {
            let kind = match spec {
                DrawingViewSpec::Orthographic { .. } => "orthographic",
                DrawingViewSpec::Isometric { .. } => "isometric",
                DrawingViewSpec::Section { .. } => "section",
                DrawingViewSpec::Detail { .. } => "detail",
                DrawingViewSpec::Auxiliary { .. } => "auxiliary",
            };
            let placement = spec.placement();
            DrawingViewInfo2 {
                name: view.clone(),
                kind: kind.to_owned(),
                label: spec.label(),
                scale: placement.scale,
                origin_mm: placement.origin_mm,
                parent: spec.detail_parent().map(str::to_owned),
                annotations: sheet.annotations_of(view).len(),
            }
        })
        .collect();
    DrawingSheetInfo {
        name: name.to_owned(),
        size_mm: sheet.size_mm(),
        origin_mm: sheet.placement.origin_mm,
        views,
    }
}

/// The tolerance a measured annotation is stated with, as it reads on a sheet.
fn tolerance_label(tolerance: cadio_model::drawing::ToleranceSpec) -> String {
    cadio_kernel::hlr::format_toleranced_value(0.0, tolerance, true)
        .trim_start_matches("0.00 ")
        .to_owned()
}

/// Read-only query parameters for `observe.hlr_projection`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HlrProjectionParams {
    /// Named projection view (`front`, `top`, `right`, `back`, `bottom`, `left`, `iso`).
    #[serde(default)]
    pub view: Option<ProjectionViewStr>,
    /// Target body or occurrence ID; absent projects all visible built bodies and occurrences.
    #[serde(default)]
    pub id: Option<String>,
    /// When `true`, compute a 4-view third-angle orthographic sheet (`front`, `top`, `right`, `iso`).
    #[serde(default)]
    pub sheet: Option<bool>,
}

/// Deterministic HLR projection summary and SVG markup returned by `observe.hlr_projection`.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HlrProjectionResult {
    /// Projection view name (`front`..`iso`, or `sheet`).
    pub view: String,
    /// Minimum 2D projection bounds `[u_min, v_min]` in document units.
    pub bounds_min: [f64; 2],
    /// Maximum 2D projection bounds `[u_max, v_max]` in document units.
    pub bounds_max: [f64; 2],
    /// Total projected 2D segments.
    pub segment_count: usize,
    /// Visible B-Rep edge segments.
    pub visible: usize,
    /// Hidden B-Rep edge or occluded silhouette segments.
    pub hidden: usize,
    /// Unoccluded analytic silhouette segments.
    pub silhouette: usize,
    /// Centerline axis or crosshair segments.
    pub centerline: usize,
    /// Planar section 45-degree hatch segments.
    pub hatch: usize,
    /// Rendered SVG 1.1 markup in physical millimetres.
    pub svg: String,
}

/// Parameters for `ui.drawing_view`: toggle or configure the interactive 2D drawing sheet preview.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingViewParams {
    #[serde(default)]
    pub open: Option<bool>,
    #[serde(default)]
    pub zoom: Option<f32>,
    #[serde(default)]
    pub pan: Option<[f32; 2]>,
    #[serde(default)]
    pub reset: Option<bool>,
    #[serde(default)]
    pub include_section: Option<bool>,
    #[serde(default)]
    pub section_axis: Option<SectionAxis>,
    #[serde(default)]
    pub section_offset: Option<f64>,
    /// The production drawing sheet to show. Absent keeps whichever sheet is already active.
    #[serde(default)]
    pub sheet: Option<String>,
}

/// State summary returned by `ui.drawing_view`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingViewInfo {
    pub open: bool,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub include_section: bool,
    pub section_axis: SectionAxis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_offset: Option<f64>,
    pub view_count: usize,
    pub linear_annotations: usize,
    pub diameter_annotations: usize,
    /// The production sheet the view draws, when the document states one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// The views on that sheet, in the sheet's own order.
    #[serde(default)]
    pub views: Vec<String>,
    /// Every curve the resolved sheet draws.
    #[serde(default)]
    pub curves: usize,
    /// Every annotation the resolved sheet re-measured from the live model.
    #[serde(default)]
    pub annotations: usize,
    /// Every detail or auxiliary callout the sheet draws.
    #[serde(default)]
    pub callouts: usize,
}

enum HlrOutput {
    Single(cadio_kernel::hlr::DrawingProjection),
    Sheet(Box<cadio_kernel::hlr::OrthographicSheet>),
}

fn count_hlr_segments(
    segments: &[cadio_kernel::hlr::ProjectedSegment],
) -> (usize, usize, usize, usize, usize) {
    let mut visible = 0usize;
    let mut hidden = 0usize;
    let mut silhouette = 0usize;
    let mut centerline = 0usize;
    let mut hatch = 0usize;
    for seg in segments {
        match seg.kind {
            cadio_kernel::hlr::ProjectedEdgeKind::Visible => visible += 1,
            cadio_kernel::hlr::ProjectedEdgeKind::Hidden => hidden += 1,
            cadio_kernel::hlr::ProjectedEdgeKind::Silhouette => silhouette += 1,
            cadio_kernel::hlr::ProjectedEdgeKind::Centerline => centerline += 1,
            cadio_kernel::hlr::ProjectedEdgeKind::Hatch => hatch += 1,
        }
    }
    (visible, hidden, silhouette, centerline, hatch)
}

struct HlrSummaryCounts {
    bounds_min: [f64; 2],
    bounds_max: [f64; 2],
    total: usize,
    visible: usize,
    hidden: usize,
    silhouette: usize,
    centerline: usize,
    hatch: usize,
}

fn hlr_summary(output: &HlrOutput) -> HlrSummaryCounts {
    match output {
        HlrOutput::Single(proj) => {
            let (visible, hidden, silhouette, centerline, hatch) =
                count_hlr_segments(&proj.segments);
            HlrSummaryCounts {
                bounds_min: proj.bounds_min,
                bounds_max: proj.bounds_max,
                total: proj.segments.len(),
                visible,
                hidden,
                silhouette,
                centerline,
                hatch,
            }
        }
        HlrOutput::Sheet(sheet) => {
            let mut total = 0usize;
            let mut visible = 0usize;
            let mut hidden = 0usize;
            let mut silhouette = 0usize;
            let mut centerline = 0usize;
            let mut hatch = 0usize;
            let mut min_u = f64::INFINITY;
            let mut min_v = f64::INFINITY;
            let mut max_u = f64::NEG_INFINITY;
            let mut max_v = f64::NEG_INFINITY;
            let mut any = false;
            for proj in [&sheet.front, &sheet.top, &sheet.right, &sheet.iso] {
                let (v, h, s, c, ht) = count_hlr_segments(&proj.segments);
                total += proj.segments.len();
                visible += v;
                hidden += h;
                silhouette += s;
                centerline += c;
                hatch += ht;
                if !proj.is_empty() {
                    min_u = min_u.min(proj.bounds_min[0]);
                    min_v = min_v.min(proj.bounds_min[1]);
                    max_u = max_u.max(proj.bounds_max[0]);
                    max_v = max_v.max(proj.bounds_max[1]);
                    any = true;
                }
            }
            let (bounds_min, bounds_max) = if any {
                ([min_u, min_v], [max_u, max_v])
            } else {
                ([0.0, 0.0], [0.0, 0.0])
            };
            HlrSummaryCounts {
                bounds_min,
                bounds_max,
                total,
                visible,
                hidden,
                silhouette,
                centerline,
                hatch,
            }
        }
    }
}

fn compute_hlr(
    ctx: &CallCtx<'_>,
    id: Option<&str>,
    view: Option<ProjectionViewStr>,
    sheet: Option<bool>,
    allow_empty: bool,
) -> Result<(String, HlrOutput), CommandError> {
    let targets = match resolve_export_targets(ctx, id) {
        Ok(targets) => targets,
        Err(_) if allow_empty && id.is_none() => Vec::new(),
        Err(error) => return Err(error),
    };
    let placed: Vec<(String, Cow<'_, Body>)> = targets
        .iter()
        .map(|target| (target.id.clone(), target.placement.apply_body(&target.body)))
        .collect();
    let refs: Vec<(&str, &Body)> = placed
        .iter()
        .map(|(id, body)| (id.as_str(), body.as_ref()))
        .collect();
    let tol = cadio_model::Tolerance::default();

    if sheet == Some(true) {
        let sheet_hlr = cadio_kernel::hlr::orthographic_sheet(&refs, tol);
        return Ok(("sheet".to_owned(), HlrOutput::Sheet(Box::new(sheet_hlr))));
    }
    let view = view.unwrap_or_default();
    let proj = if refs.len() == 1 && id.is_some() {
        cadio_kernel::hlr::project_body(refs[0].1, refs[0].0, view.to_hlr(), tol)
    } else {
        cadio_kernel::hlr::project_scene(&refs, view.to_hlr(), tol)
    };
    Ok((view.as_str().to_owned(), HlrOutput::Single(proj)))
}

fn run_export_dxf(
    ctx: &mut CallCtx<'_>,
    params: Export2dParams,
) -> Result<Export2dResult, CommandError> {
    let (view, output) = compute_hlr(ctx, params.id.as_deref(), params.view, params.sheet, false)?;
    let path = resolve_export_path(ctx, params.path, "dxf")?;
    let unit = ctx.session.unit();
    match &output {
        HlrOutput::Single(proj) => {
            cadio_exchange::write_dxf_projection(proj, unit, std::path::Path::new(&path))
                .map_err(|error| CommandError::Refused(error.to_string()))?;
        }
        HlrOutput::Sheet(sheet) => {
            cadio_exchange::write_dxf_sheet(sheet, unit, std::path::Path::new(&path))
                .map_err(|error| CommandError::Refused(error.to_string()))?;
        }
    }
    let summary = hlr_summary(&output);
    Ok(Export2dResult {
        path,
        view,
        segments: summary.total,
        visible: summary.visible,
        hidden: summary.hidden,
        silhouette: summary.silhouette,
        centerline: summary.centerline,
        hatch: summary.hatch,
    })
}

fn run_export_svg(
    ctx: &mut CallCtx<'_>,
    params: Export2dParams,
) -> Result<Export2dResult, CommandError> {
    let (view, output) = compute_hlr(ctx, params.id.as_deref(), params.view, params.sheet, false)?;
    let path = resolve_export_path(ctx, params.path, "svg")?;
    let unit = ctx.session.unit();
    match &output {
        HlrOutput::Single(proj) => {
            let welds = ctx
                .session
                .placed_weld_symbols_for_projection(proj, params.id.as_deref());
            cadio_exchange::write_svg_projection_with_welds(
                proj,
                &welds,
                unit,
                std::path::Path::new(&path),
            )
            .map_err(|error| CommandError::Refused(error.to_string()))?;
        }
        HlrOutput::Sheet(sheet) => {
            let welds = ctx
                .session
                .placed_weld_symbols_for_projection(&sheet.front, params.id.as_deref());
            cadio_exchange::write_svg_sheet_with_welds(
                sheet,
                ctx.session.name(),
                &welds,
                unit,
                std::path::Path::new(&path),
            )
            .map_err(|error| CommandError::Refused(error.to_string()))?;
        }
    }
    let summary = hlr_summary(&output);
    Ok(Export2dResult {
        path,
        view,
        segments: summary.total,
        visible: summary.visible,
        hidden: summary.hidden,
        silhouette: summary.silhouette,
        centerline: summary.centerline,
        hatch: summary.hatch,
    })
}

fn build_session_engineering_drawing(
    ctx: &CallCtx<'_>,
    id: Option<&str>,
    title_block: cadio_kernel::hlr::TitleBlock,
    include_section: bool,
    allow_empty: bool,
) -> Result<cadio_kernel::hlr::EngineeringDrawing, CommandError> {
    let targets = match resolve_export_targets(ctx, id) {
        Ok(targets) => targets,
        Err(_) if allow_empty && id.is_none() => Vec::new(),
        Err(error) => return Err(error),
    };
    let placed: Vec<(String, Cow<'_, Body>)> = targets
        .iter()
        .map(|target| (target.id.clone(), target.placement.apply_body(&target.body)))
        .collect();
    let refs: Vec<(&str, &Body)> = placed
        .iter()
        .map(|(id, body)| (id.as_str(), body.as_ref()))
        .collect();
    let section = if include_section {
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for (_, body) in &refs {
            for v in &body.vertices {
                min_y = min_y.min(v.point.y);
                max_y = max_y.max(v.point.y);
            }
        }
        let center_y = if min_y.is_finite() && max_y.is_finite() {
            0.5 * (min_y + max_y)
        } else {
            0.0
        };
        Some((
            cadio_kernel::hlr::SectionPlane::xz(center_y),
            cadio_kernel::hlr::ProjectionView::Front,
        ))
    } else {
        None
    };
    let tol = cadio_model::Tolerance::default();
    Ok(cadio_kernel::hlr::build_engineering_drawing(
        &refs,
        title_block,
        section,
        tol,
    ))
}

fn count_annotation_kinds(ann: &cadio_kernel::hlr::DrawingAnnotations) -> (usize, usize, usize) {
    let mut linear = 0usize;
    let mut diameter = 0usize;
    let mut centerline = 0usize;
    for dim in &ann.dimensions {
        match dim {
            cadio_kernel::hlr::DrawingDimension::Linear { .. } => linear += 1,
            cadio_kernel::hlr::DrawingDimension::Diameter { .. } => diameter += 1,
            cadio_kernel::hlr::DrawingDimension::Centerline { .. } => centerline += 1,
        }
    }
    (linear, diameter, centerline)
}

fn summarize_drawing_view(
    view: &str,
    proj: &cadio_kernel::hlr::DrawingProjection,
    ann: Option<&cadio_kernel::hlr::DrawingAnnotations>,
) -> DrawingViewSummary {
    let (visible, hidden, silhouette, centerline, hatch) = count_hlr_segments(&proj.segments);
    let (linear_dimensions, diameter_dimensions, centerline_annotations) =
        ann.map_or((0, 0, 0), count_annotation_kinds);
    DrawingViewSummary {
        view: view.to_owned(),
        segments: proj.segments.len(),
        visible,
        hidden,
        silhouette,
        centerline,
        hatch,
        linear_dimensions,
        diameter_dimensions,
        centerline_annotations,
    }
}

fn run_export_pdf(
    ctx: &mut CallCtx<'_>,
    params: ExportPdfParams,
) -> Result<ExportPdfResult, CommandError> {
    let tol = cadio_model::Tolerance::default();
    let _closed = prepare_closed_export_scene(ctx, params.id.as_deref(), tol)?;

    let mut tb = ctx.session.title_block();
    for (label, override_val, slot) in [
        ("title", params.title.as_deref(), &mut tb.title),
        (
            "part_number",
            params.part_number.as_deref(),
            &mut tb.part_number,
        ),
        ("author", params.author.as_deref(), &mut tb.author),
        ("revision", params.revision.as_deref(), &mut tb.revision),
    ] {
        if let Some(raw) = override_val {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(CommandError::Refused(format!(
                    "title block `{label}` cannot be empty"
                )));
            }
            *slot = trimmed.to_owned();
        }
    }

    let path = resolve_export_path(ctx, params.path, "pdf")?;
    let include_section = params.include_section.unwrap_or(false);
    let drawing = build_session_engineering_drawing(
        ctx,
        params.id.as_deref(),
        tb.clone(),
        include_section,
        false,
    )?;
    let unit = ctx.session.unit();
    let mut overlay = cadio_exchange::pdf::DrawingGdtOverlay::default();
    overlay.front.weld_symbols = ctx
        .session
        .placed_weld_symbols_for_projection(&drawing.sheet.front, params.id.as_deref());
    let bytes = cadio_exchange::pdf_drawing_annotated_bytes(&drawing, &overlay, unit)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    cadio_exchange::write_pdf_drawing_annotated(
        &drawing,
        &overlay,
        unit,
        std::path::Path::new(&path),
    )
    .map_err(|error| CommandError::Refused(error.to_string()))?;

    let mut segments = drawing.sheet.front.segments.len()
        + drawing.sheet.top.segments.len()
        + drawing.sheet.right.segments.len()
        + drawing.sheet.iso.segments.len();
    if let Some(sec) = &drawing.section {
        segments += sec.segments.len();
    }

    Ok(ExportPdfResult {
        path,
        bytes: bytes.len(),
        segments,
        section_included: drawing.section.is_some(),
        title_block: TitleBlockInfo::from(tb),
    })
}

fn run_observe_drawing_sheet(
    ctx: &mut CallCtx<'_>,
    params: DrawingSheetParams,
) -> Result<DrawingSheetResult, CommandError> {
    let tb = ctx.session.title_block();
    let include_section = params.include_section.unwrap_or(false);
    let drawing = build_session_engineering_drawing(
        ctx,
        params.id.as_deref(),
        tb.clone(),
        include_section,
        true,
    )?;

    let mut views = vec![
        summarize_drawing_view(
            "front",
            &drawing.sheet.front,
            Some(&drawing.front_annotations),
        ),
        summarize_drawing_view("top", &drawing.sheet.top, Some(&drawing.top_annotations)),
        summarize_drawing_view(
            "right",
            &drawing.sheet.right,
            Some(&drawing.right_annotations),
        ),
        summarize_drawing_view("iso", &drawing.sheet.iso, None),
    ];
    if let Some(sec) = &drawing.section {
        views.push(summarize_drawing_view(
            "section",
            sec,
            drawing.section_annotations.as_ref(),
        ));
    }

    let linear_annotations = views.iter().map(|v| v.linear_dimensions).sum();
    let diameter_annotations = views.iter().map(|v| v.diameter_dimensions).sum();
    let centerline_annotations = views.iter().map(|v| v.centerline_annotations).sum();

    Ok(DrawingSheetResult {
        views,
        linear_annotations,
        diameter_annotations,
        centerline_annotations,
        section_included: drawing.section.is_some(),
        title_block: TitleBlockInfo::from(tb),
    })
}

fn run_observe_hlr_projection(
    ctx: &mut CallCtx<'_>,
    params: HlrProjectionParams,
) -> Result<HlrProjectionResult, CommandError> {
    let (view, output) = compute_hlr(ctx, params.id.as_deref(), params.view, params.sheet, true)?;
    let unit = ctx.session.unit();
    let svg = match &output {
        HlrOutput::Single(proj) => {
            let welds = ctx
                .session
                .placed_weld_symbols_for_projection(proj, params.id.as_deref());
            cadio_exchange::svg_projection_with_welds(proj, &welds, unit)
        }
        HlrOutput::Sheet(sheet) => {
            let welds = ctx
                .session
                .placed_weld_symbols_for_projection(&sheet.front, params.id.as_deref());
            cadio_exchange::svg_sheet_with_welds(sheet, ctx.session.name(), &welds, unit)
        }
    };
    let summary = hlr_summary(&output);
    Ok(HlrProjectionResult {
        view,
        bounds_min: summary.bounds_min,
        bounds_max: summary.bounds_max,
        segment_count: summary.total,
        visible: summary.visible,
        hidden: summary.hidden,
        silhouette: summary.silhouette,
        centerline: summary.centerline,
        hatch: summary.hatch,
        svg,
    })
}

pub(super) fn observe(commands: &mut Vec<Command>) {
    commands.extend([
        command::<HlrProjectionParams, HlrProjectionResult>(
            "observe.hlr_projection",
            "Observe deterministic 2D hidden-line removal projection and SVG",
            "HLR",
            Group::Observe,
            None,
            run_observe_hlr_projection,
        )
        .off_tile(),
        command::<DrawingSheetParams, DrawingSheetResult>(
            "observe.drawing_sheet",
            "Observe 2D engineering drawing sheet views, automatic annotations, and title block",
            "Drawing sheet",
            Group::Observe,
            None,
            run_observe_drawing_sheet,
        )
        .off_tile(),
    ]);
}

pub(super) fn viewport(commands: &mut Vec<Command>) {
    commands.push(
        command::<DrawingViewParams, DrawingViewInfo>(
            "ui.drawing_view",
            "Toggle or configure the interactive 2D engineering drawing sheet preview",
            "Drawing",
            Group::View,
            None,
            |_, params| {
                if let Some(zoom) = params.zoom
                    && (!zoom.is_finite() || zoom <= 0.0)
                {
                    return Err(CommandError::InvalidParams(
                        "drawing view `zoom` must be finite and > 0".to_owned(),
                    ));
                }
                if let Some(pan) = params.pan
                    && (!pan[0].is_finite() || !pan[1].is_finite())
                {
                    return Err(CommandError::InvalidParams(
                        "drawing view `pan` must be finite".to_owned(),
                    ));
                }
                if let Some(offset) = params.section_offset
                    && !offset.is_finite()
                {
                    return Err(CommandError::InvalidParams(
                        "drawing view `section_offset` must be finite".to_owned(),
                    ));
                }
                let open = params.open.unwrap_or(true);
                let zoom = if params.reset == Some(true) {
                    1.0
                } else {
                    params.zoom.unwrap_or(1.0).clamp(0.25, 8.0)
                };
                let pan = if params.reset == Some(true) {
                    [0.0, 0.0]
                } else {
                    params.pan.unwrap_or([0.0, 0.0])
                };
                let include_section = params.include_section.unwrap_or(false);
                let section_axis = params.section_axis.unwrap_or(SectionAxis::Y);
                Ok(DrawingViewInfo {
                    open,
                    zoom,
                    pan,
                    include_section,
                    section_axis,
                    section_offset: params.section_offset,
                    view_count: if include_section { 5 } else { 4 },
                    linear_annotations: 0,
                    diameter_annotations: 0,
                    sheet: None,
                    views: Vec::new(),
                    curves: 0,
                    annotations: 0,
                    callouts: 0,
                })
            },
        )
        .off_tile(),
    );
}

pub(super) fn sheets(commands: &mut Vec<Command>) {
    commands.extend([
        command::<Export2dParams, Export2dResult>(
            "doc.export_dxf",
            "Write a 2D HLR projection or orthographic sheet out as a DXF R12 file",
            "DXF",
            Group::Document,
            None,
            run_export_dxf,
        )
        .recorded(),
        command::<Export2dParams, Export2dResult>(
            "doc.export_svg",
            "Write a 2D HLR projection or orthographic sheet out as an SVG file",
            "SVG",
            Group::Document,
            None,
            run_export_svg,
        )
        .recorded(),
        command::<ExportPdfParams, ExportPdfResult>(
            "doc.export_pdf",
            "Write a complete 2D engineering drawing sheet out as a vector PDF 1.4 file",
            "PDF",
            Group::Document,
            None,
            run_export_pdf,
        )
        .recorded(),
        command::<cadio_model::commands::CreateDrawingSheetParams, DrawingSheetInfo>(
            cadio_model::commands::CREATE_DRAWING_SHEET,
            "State a named production drawing sheet on the document",
            "Drawing sheet",
            Group::Document,
            None,
            |ctx, params| {
                params.validate().map_err(CommandError::Refused)?;
                let size = params.sheet_size().map_err(CommandError::Refused)?;
                let placement = cadio_model::drawing::Placement::new(
                    [
                        params.origin_x_mm.unwrap_or(0.0),
                        params.origin_y_mm.unwrap_or(0.0),
                    ],
                    params.scale.unwrap_or(1.0),
                );
                ctx.session
                    .create_drawing_sheet(&params.name, size, placement)?;
                let name = params.name.trim();
                let sheet = ctx
                    .session
                    .drawing_sheet(name)
                    .ok_or_else(|| CommandError::Refused(format!("drawing sheet `{name}` not found")))?;
                Ok(describe_drawing_sheet(name, sheet))
            },
        )
        .off_tile()
        .recorded(),
        command::<cadio_model::commands::AddDrawingViewParams, DrawingSheetInfo>(
            cadio_model::commands::ADD_DRAWING_VIEW,
            "State an orthographic, isometric, section, detail or auxiliary view on a drawing sheet",
            "Drawing view",
            Group::Document,
            None,
            |ctx, params| {
                ctx.session.add_drawing_view(&params)?;
                let name = params.sheet.trim();
                let sheet = ctx
                    .session
                    .drawing_sheet(name)
                    .ok_or_else(|| CommandError::Refused(format!("drawing sheet `{name}` not found")))?;
                Ok(describe_drawing_sheet(name, sheet))
            },
        )
        .off_tile()
        .recorded(),
        command::<cadio_model::commands::AddDrawingAnnotationParams, DrawingAnnotationInfo>(
            cadio_model::commands::ADD_DRAWING_ANNOTATION,
            "State an associative, toleranced dimension or datum on a drawing view",
            "Drawing annotation",
            Group::Document,
            None,
            |ctx, params| {
                let (index, annotation) = ctx.session.add_drawing_annotation(&params)?;
                let target = annotation
                    .associative
                    .as_ref()
                    .ok_or_else(|| {
                        CommandError::Refused(
                            "drawing annotation is missing associative target".to_owned(),
                        )
                    })?;
                let label = cadio_kernel::hlr::annotation_label(
                    &annotation.geometry,
                    annotation.tolerance,
                    true,
                );
                let value_mm = match &annotation.geometry {
                    cadio_model::drawing::AnnotationGeometry::Linear { value_mm, .. }
                    | cadio_model::drawing::AnnotationGeometry::Diameter { value_mm, .. }
                    | cadio_model::drawing::AnnotationGeometry::Radius { value_mm, .. } => {
                        *value_mm
                    }
                    cadio_model::drawing::AnnotationGeometry::Angular { value_radians, .. } => {
                        value_radians.to_degrees()
                    }
                    cadio_model::drawing::AnnotationGeometry::Chamfer { length_mm, .. } => {
                        *length_mm
                    }
                    cadio_model::drawing::AnnotationGeometry::CenterMark { radius_mm, .. } => {
                        *radius_mm
                    }
                    cadio_model::drawing::AnnotationGeometry::LeaderNote { .. } => 0.0,
                    cadio_model::drawing::AnnotationGeometry::BomBalloon {
                        item_number, ..
                    } => f64::from(*item_number),
                };
                Ok(DrawingAnnotationInfo {
                    sheet: params.sheet.trim().to_owned(),
                    view: params.view.trim().to_owned(),
                    index,
                    label,
                    value_mm,
                    tolerance: tolerance_label(annotation.tolerance),
                    datums: annotation
                        .datums
                        .iter()
                        .map(|datum| datum.label.to_string())
                        .collect(),
                    body: target.body.clone(),
                    entity_id: target.entity_id.map(cadio_model::EntityId::value),
                })
            },
        )
        .off_tile()
        .recorded(),
        command::<cadio_model::commands::AddDrawingBreakParams, DrawingBreakInfo>(
            cadio_model::commands::ADD_DRAWING_BREAK,
            "Attach an orthographic break interval to shorten a drawing view while keeping true B-Rep dimensions",
            "Break view",
            Group::Document,
            None,
            |ctx, params| {
                let added = ctx.session.add_drawing_break(&params)?;
                Ok(DrawingBreakInfo {
                    sheet: added.sheet,
                    view: added.view,
                    orientation: added.orientation,
                    style: added.style,
                    start_mm: added.start_mm,
                    end_mm: added.end_mm,
                    gap_mm: added.gap_mm,
                    break_count: added.break_count,
                    shortened_width_mm: added.shortened_width_mm,
                    shortened_height_mm: added.shortened_height_mm,
                })
            },
        )
        .off_tile()
        .recorded(),
        command::<cadio_model::commands::AddDrawingBalloonsParams, DrawingBalloonsInfo>(
            cadio_model::commands::ADD_DRAWING_BALLOONS,
            "Attach associative BOM callout balloons synchronized with observe.bom to a drawing view",
            "BOM balloons",
            Group::Document,
            None,
            |ctx, params| {
                let placed = ctx.session.add_drawing_balloons(&params)?;
                Ok(DrawingBalloonsInfo {
                    sheet: params.sheet.trim().to_owned(),
                    view: params.view.trim().to_owned(),
                    balloons: placed
                        .into_iter()
                        .map(|item| DrawingBalloonItemInfo {
                            occurrence_id: item.occurrence_id,
                            definition_id: item.definition_id,
                            item_number: item.item_number,
                            anchor_mm: item.anchor_mm,
                            center_mm: item.center_mm,
                            radius_mm: item.radius_mm,
                        })
                        .collect(),
                })
            },
        )
        .off_tile()
        .recorded(),
        command::<cadio_model::commands::ExportDrawingSheetParams, ExportDrawingSheetInfo>(
            cadio_model::commands::EXPORT_DRAWING_SHEET,
            "Resolve a production drawing sheet and write it out as DXF, SVG or vector PDF",
            "Drawing export",
            Group::Document,
            None,
            |ctx, params| {
                let out = ctx.session.export_drawing_sheet(
                    params.sheet.trim(),
                    &params.path,
                    params.laid_out.unwrap_or(false),
                )?;
                Ok(ExportDrawingSheetInfo {
                    path: out.path,
                    format: out.format,
                    bytes: out.bytes,
                    views: out.views,
                    curves: out.curves,
                    annotations: out.annotations,
                    callouts: out.callouts,
                    size_mm: out.size_mm,
                })
            },
        )
        .off_tile(),
        command::<SetTitleBlockParams, TitleBlockInfo>(
            "doc.set_title_block",
            "Update active document engineering drawing title-block metadata",
            "Title block",
            Group::Document,
            None,
            |ctx, params| {
                let tb = ctx
                    .session
                    .set_title_block(
                        params.title.as_deref(),
                        params.part_number.as_deref(),
                        params.author.as_deref(),
                        params.revision.as_deref(),
                    )
                    .map_err(CommandError::Refused)?;
                Ok(TitleBlockInfo::from(tb))
            },
        )
        .off_tile()
        .recorded(),
    ]);
}
