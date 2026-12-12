//! Document projections and interaction state shared by the desktop drawing workspaces.
use crate::session::{SectionAxis, Session};
use cadio_exchange::svg::DrawingGdtOverlay;
use cadio_kernel::hlr::{
    EngineeringDrawing, ProjectionView, ResolvedSheet, SectionPlane, build_engineering_drawing,
};
use cadio_model::{Body, Tolerance};

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 8.0;
const ZOOM_STEP: f32 = 1.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DrawingCacheKey {
    revision: u64,
    include_section: bool,
    section_axis: SectionAxis,
    section_offset_bits: Option<u64>,
}

/// What one revision of the document resolved to, kept between frames.
#[derive(Clone, Debug, Default)]
struct DrawingCaches {
    quick_key: Option<DrawingCacheKey>,
    quick: Option<EngineeringDrawing>,
    /// The revision and sheet the resolution below belongs to.
    sheet_revision: u64,
    sheet: Option<ResolvedSheetCache>,
}

/// One production sheet as the view last resolved it.
#[derive(Clone, Debug)]
struct ResolvedSheetCache {
    name: String,
    /// The last sheet that resolved. Kept when a later resolution refuses, so one stale
    /// association cannot wipe the drawing a person is reading: the refusal is stated beside it.
    sheet: Option<ResolvedSheet>,
    /// Why the latest resolution refused, when it did.
    refusal: Option<String>,
}

/// Interactive view state and cached [`EngineeringDrawing`] for the 2D drawing sheet preview.
#[derive(Clone, Debug)]
pub struct DrawingViewState {
    pub zoom: f32,
    pub pan: [f32; 2],
    pub include_section: bool,
    pub section_offset: Option<f64>,
    pub section_axis: SectionAxis,
    pub drag_last: Option<[f32; 2]>,
    pub gdt_overlay: DrawingGdtOverlay,
    /// The production sheet this view draws, when the document states one. `None` keeps the
    /// quick four-view drawing a document with no authored sheet still gets.
    sheet: Option<String>,
    /// The drawings resolved for one revision, boxed: a resolved sheet and a projected drawing
    /// are large values, and `Shell` carries this state in every frame it builds, so keeping them
    /// inline would grow the window's own stack footprint per frame for no gain.
    cached: Option<Box<DrawingCaches>>,
}

impl Default for DrawingViewState {
    fn default() -> Self {
        Self::new()
    }
}

impl DrawingViewState {
    /// Construct default drawing view state (`zoom = 1.0`, centered pan, section off).
    pub fn new() -> Self {
        Self {
            zoom: 1.0,
            pan: [0.0, 0.0],
            include_section: false,
            section_offset: None,
            section_axis: SectionAxis::Y,
            drag_last: None,
            gdt_overlay: DrawingGdtOverlay::default(),
            sheet: None,
            cached: None,
        }
    }

    /// The production sheet this view draws, when one is chosen.
    pub fn sheet(&self) -> Option<&str> {
        self.sheet.as_deref()
    }

    /// Draw a stated production sheet, or `None` to fall back to the quick drawing.
    pub fn set_sheet(&mut self, sheet: Option<String>) {
        if self.sheet != sheet {
            self.sheet = sheet;
            self.invalidate_cache();
        }
    }

    /// Why the chosen sheet could not be resolved just now, in the kernel's own words.
    ///
    /// The view keeps drawing the last sheet it could resolve, so this is what tells a person the
    /// picture is one edit behind rather than the current state of the model.
    pub fn refusal(&self) -> Option<&str> {
        self.cached
            .as_deref()
            .and_then(|cached| cached.sheet.as_ref())
            .and_then(|sheet| sheet.refusal.as_deref())
    }

    /// Resolve the chosen production sheet against the live model, or `None` when the document
    /// states none.
    ///
    /// The resolution is cached against the document's revision, so panning and zooming do not
    /// re-project every view on every frame; an edit bumps the revision and the next frame
    /// re-measures every associative annotation from the model behind it.
    pub fn resolved_sheet(&mut self, session: &Session) -> Option<&ResolvedSheet> {
        // A document with exactly one sheet shows it without anyone choosing; the choice stays
        // stated so a sheet added later does not silently replace what is on screen.
        let name = match self.sheet.clone() {
            Some(name) => name,
            None => {
                let name = session.drawing_sheets().keys().next()?.clone();
                self.sheet = Some(name.clone());
                name
            }
        };
        let revision = session.revision();
        let cached_revision = self.cached.as_deref().map(|cached| cached.sheet_revision);
        let cached_name = self
            .cached
            .as_deref()
            .and_then(|cached| cached.sheet.as_ref())
            .map(|sheet| sheet.name.as_str());
        if cached_revision != Some(revision) || cached_name != Some(name.as_str()) {
            // The sheet the view last drew, kept only when it is the sheet being drawn now: a
            // refusal must not resurrect a different sheet's geometry.
            let previous = self
                .cached
                .as_deref()
                .and_then(|cached| cached.sheet.as_ref())
                .filter(|sheet| sheet.name == name)
                .and_then(|sheet| sheet.sheet.clone());
            let resolved = session.resolve_drawing_sheet(&name, false);
            let cache = self.cached.get_or_insert_with(Box::default);
            cache.sheet_revision = revision;
            cache.sheet = Some(match resolved {
                Ok(resolved) => ResolvedSheetCache {
                    name: name.clone(),
                    sheet: Some(resolved.sheet),
                    refusal: None,
                },
                Err(error) => ResolvedSheetCache {
                    name: name.clone(),
                    sheet: previous,
                    refusal: Some(error.to_string()),
                },
            });
        }
        self.cached
            .as_deref()
            .and_then(|cached| cached.sheet.as_ref())
            .filter(|sheet| sheet.name == name)
            .and_then(|sheet| sheet.sheet.as_ref())
    }

    /// Replace the active tolerance & GD&T annotation overlay rendered on the drawing sheet.
    #[allow(dead_code)]
    pub fn set_gdt_overlay(&mut self, overlay: DrawingGdtOverlay) {
        self.gdt_overlay = overlay;
    }

    /// Clear any tolerance & GD&T annotation overlay on the drawing sheet.
    #[allow(dead_code)]
    pub fn clear_gdt_overlay(&mut self) {
        self.gdt_overlay = DrawingGdtOverlay::default();
    }

    /// Zoom in by one step.
    pub fn zoom_in(&mut self) {
        self.zoom_by(ZOOM_STEP);
    }

    /// Zoom out by one step.
    pub fn zoom_out(&mut self) {
        self.zoom_by(1.0 / ZOOM_STEP);
    }

    /// Multiply zoom by `factor`, clamped to `[MIN_ZOOM, MAX_ZOOM]`.
    pub fn zoom_by(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        }
    }

    /// Reset zoom and pan to fit the drawing sheet cleanly in the viewport.
    pub fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.pan = [0.0, 0.0];
        self.drag_last = None;
    }

    /// Pan the drawing sheet by `(dx, dy)` logical pixels.
    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() && dy.is_finite() {
            self.pan[0] += dx;
            self.pan[1] += dy;
        }
    }

    /// Toggle whether the planar section view is included on the sheet.
    pub fn toggle_section(&mut self) {
        self.include_section = !self.include_section;
        self.invalidate_cache();
    }

    /// Select which world axis the section cut plane is normal to.
    pub fn set_section_axis(&mut self, axis: SectionAxis) {
        if self.section_axis != axis {
            self.section_axis = axis;
            self.invalidate_cache();
        }
    }

    /// Override the section cut coordinate along `section_axis`, or pass `None` for mid-plane.
    pub fn set_section_offset(&mut self, offset: Option<f64>) {
        self.section_offset = offset.filter(|v| v.is_finite());
        self.invalidate_cache();
    }

    /// Drop the cached drawings so the next render rebuilds from `Session`.
    pub fn invalidate_cache(&mut self) {
        self.cached = None;
    }

    /// Return the cached [`EngineeringDrawing`] for `session`, rebuilding when the document
    /// revision or section settings change.
    pub fn drawing_for_session(&mut self, session: &Session) -> &EngineeringDrawing {
        let key = DrawingCacheKey {
            revision: session.revision(),
            include_section: self.include_section,
            section_axis: self.section_axis,
            section_offset_bits: self.section_offset.map(f64::to_bits),
        };
        let stale = self
            .cached
            .as_deref()
            .is_none_or(|cached| cached.quick_key != Some(key) || cached.quick.is_none());
        if stale {
            let drawing = build_drawing_from_session(
                session,
                self.include_section,
                self.section_axis,
                self.section_offset,
            );
            let cache = self.cached.get_or_insert_with(Box::default);
            cache.quick_key = Some(key);
            cache.quick = Some(drawing);
        }
        self.cached
            .as_deref()
            .and_then(|cached| cached.quick.as_ref())
            .expect("drawing populated immediately above")
    }
}

/// Build an [`EngineeringDrawing`] from the active session's visible built bodies, placements,
/// and [`cadio_kernel::hlr::TitleBlock`].
pub fn build_drawing_from_session(
    session: &Session,
    include_section: bool,
    section_axis: SectionAxis,
    section_offset: Option<f64>,
) -> EngineeringDrawing {
    let placed = session.drawing_scene();
    let refs: Vec<(&str, &Body)> = placed
        .iter()
        .map(|(id, body)| (id.as_str(), body.as_ref()))
        .collect();

    let section = if include_section {
        Some(resolve_section_spec(&refs, section_axis, section_offset))
    } else {
        None
    };

    build_engineering_drawing(&refs, session.title_block(), section, Tolerance::default())
}

fn resolve_section_spec(
    refs: &[(&str, &Body)],
    axis: SectionAxis,
    explicit_offset: Option<f64>,
) -> (SectionPlane, ProjectionView) {
    let coord = explicit_offset.unwrap_or_else(|| {
        let mut min_c = f64::INFINITY;
        let mut max_c = f64::NEG_INFINITY;
        for (_, body) in refs {
            for v in &body.vertices {
                let c = match axis {
                    SectionAxis::X => v.point.x,
                    SectionAxis::Y => v.point.y,
                    SectionAxis::Z => v.point.z,
                };
                min_c = min_c.min(c);
                max_c = max_c.max(c);
            }
        }
        if min_c.is_finite() && max_c.is_finite() {
            0.5 * (min_c + max_c)
        } else {
            0.0
        }
    });

    match axis {
        SectionAxis::X => (SectionPlane::yz(coord), ProjectionView::Right),
        SectionAxis::Y => (SectionPlane::xz(coord), ProjectionView::Front),
        SectionAxis::Z => (SectionPlane::xy(coord), ProjectionView::Top),
    }
}

#[cfg(feature = "nsh-workbench")]
impl DrawingViewState {
    /// Update the window-owned drawing after the command registry validates the request.
    pub(crate) fn update(
        &mut self,
        open: &mut bool,
        session: &Session,
        params: &serde_json::Value,
        result: &mut serde_json::Value,
    ) {
        use serde_json::{Value, json};
        if params.get("reset").and_then(Value::as_bool) == Some(true) {
            self.reset_view();
        }
        if let Some(zoom) = params.get("zoom").and_then(Value::as_f64) {
            self.zoom = (zoom as f32).clamp(0.25, 8.0);
        }
        if let Some(pan) = params.get("pan").and_then(Value::as_array)
            && let (Some(x), Some(y)) = (
                pan.first().and_then(Value::as_f64),
                pan.get(1).and_then(Value::as_f64),
            )
        {
            self.pan = [x as f32, y as f32];
        }
        if let Some(inc) = params.get("include_section").and_then(Value::as_bool)
            && inc != self.include_section
        {
            self.toggle_section();
        }
        if let Some(axis_val) = params.get("section_axis")
            && let Ok(axis) =
                serde_json::from_value::<crate::session::SectionAxis>(axis_val.clone())
        {
            self.set_section_axis(axis);
        }
        if let Some(offset) = params.get("section_offset").and_then(Value::as_f64) {
            self.set_section_offset(Some(offset));
        }
        if let Some(sheet) = params.get("sheet").and_then(Value::as_str) {
            self.set_sheet(Some(sheet.trim().to_owned()));
        }
        let explicit_open = params.get("open").and_then(Value::as_bool);
        let has_config = params.get("zoom").is_some_and(|v| !v.is_null())
            || params.get("pan").is_some_and(|v| !v.is_null())
            || params.get("reset").is_some_and(|v| !v.is_null())
            || params.get("include_section").is_some_and(|v| !v.is_null())
            || params.get("section_axis").is_some_and(|v| !v.is_null())
            || params.get("section_offset").is_some_and(|v| !v.is_null());
        *open = match explicit_open {
            Some(open) => open,
            None if has_config => true,
            None => !*open,
        };
        let (view_count, linear_annotations, diameter_annotations) = if *open {
            let drawing = self.drawing_for_session(session);
            let mut linear = 0usize;
            let mut diameter = 0usize;
            for ann in [
                Some(&drawing.top_annotations),
                Some(&drawing.front_annotations),
                Some(&drawing.right_annotations),
                drawing.section_annotations.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                for dim in &ann.dimensions {
                    match dim {
                        cadio_kernel::hlr::DrawingDimension::Linear { .. } => linear += 1,
                        cadio_kernel::hlr::DrawingDimension::Diameter { .. } => diameter += 1,
                        cadio_kernel::hlr::DrawingDimension::Centerline { .. } => {}
                    }
                }
            }
            let views = 4 + usize::from(drawing.section.is_some());
            (views, linear, diameter)
        } else {
            (if self.include_section { 5 } else { 4 }, 0, 0)
        };
        result["open"] = json!(*open);
        result["zoom"] = json!(self.zoom);
        result["pan"] = json!(self.pan);
        result["include_section"] = json!(self.include_section);
        result["section_axis"] = json!(self.section_axis);
        result["section_offset"] = json!(self.section_offset);
        result["view_count"] = json!(view_count);
        result["linear_annotations"] = json!(linear_annotations);
        result["diameter_annotations"] = json!(diameter_annotations);
        if *open && let Some(sheet) = self.resolved_sheet(session) {
            result["views"] = json!(
                sheet
                    .views
                    .iter()
                    .map(|view| view.name.clone())
                    .collect::<Vec<_>>()
            );
            result["curves"] = json!(
                sheet
                    .views
                    .iter()
                    .map(|view| view.curves.len())
                    .sum::<usize>()
            );
            result["annotations"] = json!(
                sheet
                    .views
                    .iter()
                    .map(|view| view.annotations.len())
                    .sum::<usize>()
            );
            result["callouts"] = json!(
                sheet
                    .views
                    .iter()
                    .map(|view| view.callouts.len())
                    .sum::<usize>()
            );
            result["sheet"] = json!(self.sheet());
        }
        if let Some(refusal) = self.refusal() {
            result["stale"] = json!(refusal);
        }
    }
}
