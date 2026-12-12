//! Session commands that observe an engineering drawing or publish it as PDF.

use std::borrow::Cow;

use cadio_model::Body;

use super::{
    CallCtx, CommandError, DrawingSheetParams, DrawingSheetResult, DrawingViewSummary,
    ExportPdfParams, ExportPdfResult, TitleBlockInfo, count_hlr_segments,
    prepare_closed_export_scene, resolve_export_path, resolve_export_targets,
};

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

pub(super) fn run_export_pdf(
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
    let bytes = cadio_exchange::pdf_drawing_bytes(&drawing, unit)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    cadio_exchange::write_pdf_drawing(&drawing, unit, std::path::Path::new(&path))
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

pub(super) fn run_observe_drawing_sheet(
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
