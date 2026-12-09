//! Interactive 2D engineering drawing sheet preview for the desktop shell.
//!
//! Renders [`cadio_kernel::hlr::EngineeringDrawing`] (four third-angle views `Top`, `Front`,
//! `Right`, `Iso`, optional hatched `Section` view, `Linear` and `Ø` `Diameter` dimensions,
//! centerlines, and bordered `TitleBlock`) inside the center viewport pane using strictly
//! [`Tokens`] colors, [`Tokens`] type-scale sizes, and curated [`CadioIcon`] glyphs.

use std::borrow::Cow;
use std::f64::consts::TAU;
use std::rc::Rc;

use cadio_exchange::svg as gdt_types;
#[allow(unused_imports)]
pub use cadio_exchange::svg::{
    DatumSymbol, DimensionalTolerance, DrawingGdtOverlay, FeatureControlFrame, GdtCharacteristic,
    TolerancedDimension, ViewGdtAnnotations,
};
use cadio_kernel::hlr::{
    DrawingAnnotations, DrawingDimension, DrawingProjection, EngineeringDrawing, ProjectedCurve2D,
    ProjectedEdgeKind, ProjectionView, ResolvedSheet, SectionPlane, TitleBlock,
    build_engineering_drawing,
};
use cadio_model::drawing::{AnnotationGeometry, LinetypeSemantic};
use cadio_model::{Body, Tolerance};
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    App, Context, FontWeight, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, Pixels, Point, Rgba, ScrollDelta, ScrollWheelEvent, SharedString,
    TextAlign, TextRun, Window, canvas, div, fill, prelude::*, px,
};
use serde_json::json;

use crate::handles::{named, named_command, named_disabled, named_div, pane};
use crate::session::{SectionAxis, Session};
use crate::theme::Tokens;

use super::Shell;
use super::icons::{CadioIcon, icon};

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 8.0;
const ZOOM_STEP: f32 = 1.25;
const SHEET_VIRTUAL_W: f32 = 1189.0;
const SHEET_VIRTUAL_H: f32 = 841.0;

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
/// and [`TitleBlock`].
pub fn build_drawing_from_session(
    session: &Session,
    include_section: bool,
    section_axis: SectionAxis,
    section_offset: Option<f64>,
) -> EngineeringDrawing {
    let placed: Vec<(String, Cow<'_, Body>)> = session
        .computed_features()
        .iter()
        .filter(|feature| !feature.suppressed && !feature.hidden)
        .filter_map(|feature| {
            let body = feature.body.as_ref()?;
            Some((feature.id.clone(), feature.placement.apply_body(body)))
        })
        .collect();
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

/// Callback invoked on a drawing toolbar or canvas action.
pub type DrawingCallback = Rc<dyn Fn(&mut Shell, &mut Context<Shell>)>;
/// Callback invoked on scroll-wheel zoom with the multiplicative zoom factor.
pub type DrawingZoomCallback = Rc<dyn Fn(&mut Shell, f32, &mut Context<Shell>)>;
/// Callback invoked on pointer pan start/move with `[x, y]` window coordinates.
pub type DrawingPointCallback = Rc<dyn Fn(&mut Shell, [f32; 2], &mut Context<Shell>)>;

/// Callbacks wired by [`Shell`] to drive interactive drawing view state mutations cleanly.
#[derive(Clone)]
pub struct DrawingViewActions {
    pub on_zoom_in: DrawingCallback,
    pub on_zoom_out: DrawingCallback,
    pub on_zoom_fit: DrawingCallback,
    pub on_toggle_section: DrawingCallback,
    pub on_scroll_zoom: DrawingZoomCallback,
    pub on_pan_start: DrawingPointCallback,
    pub on_pan_move: DrawingPointCallback,
    pub on_pan_end: DrawingCallback,
    pub on_close: DrawingCallback,
}

/// Render the interactive 2D engineering drawing sheet component for the center viewport pane.
#[allow(clippy::too_many_arguments)]
pub fn render_drawing_view(
    state: &DrawingViewState,
    drawing: &EngineeringDrawing,
    resolved: Option<&ResolvedSheet>,
    refusal: Option<String>,
    export_path: Option<String>,
    t: &Tokens,
    actions: DrawingViewActions,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let toolbar = render_drawing_toolbar(state, refusal, export_path, t, &actions, cx);
    let canvas_area =
        render_drawing_canvas(state, drawing.clone(), resolved.cloned(), t, actions, cx);

    pane(
        "drawing:view",
        div()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(t.viewport)
            .child(toolbar)
            .child(canvas_area),
    )
}

fn render_drawing_toolbar(
    state: &DrawingViewState,
    refusal: Option<String>,
    export_path: Option<String>,
    t: &Tokens,
    actions: &DrawingViewActions,
    cx: &mut Context<Shell>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let zoom_pct = format!("{:.0}%", state.zoom * 100.0);
    let section_on = state.include_section;

    let action_btn = |name: &'static str,
                      glyph: Option<CadioIcon>,
                      label: &'static str,
                      active: bool,
                      cb: DrawingCallback| {
        let fg = if active { t.accent_ink } else { t.ink };
        let bg = if active { t.accent_soft } else { t.chip };
        let mut el = div()
            .id(name)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .h(px(t.control_height))
            .px(px(7.))
            .rounded(px(t.radius_control))
            .bg(bg)
            .border_1()
            .border_color(if active { t.accent } else { t.card_border })
            .text_size(px(t.text_micro))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(fg)
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(|s| s.bg(t.hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cb(this, cx);
                cx.notify();
            }));
        if let Some(g) = glyph {
            el = el.child(icon(g).xsmall().text_color(fg));
        }
        named(name, el.child(label))
    };

    let export_btn = |name: &'static str,
                      glyph: CadioIcon,
                      label: &'static str,
                      cmd: &'static str,
                      params: serde_json::Value| {
        let click_params = params.clone();
        named_command(
            name,
            cmd,
            params,
            div()
                .id(name)
                .flex()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .h(px(t.control_height))
                .px(px(7.))
                .rounded(px(t.radius_control))
                .bg(t.chip)
                .border_1()
                .border_color(t.card_border)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.ink)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.call(cmd, click_params.clone(), cx);
                    cx.notify();
                }))
                .child(icon(glyph).xsmall().text_color(t.dim))
                .child(label),
        )
    };

    named_div(
        "drawing:toolbar",
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .w_full()
            .px(px(t.card_padding))
            .py(px(4.))
            .bg(t.card)
            .border_b_1()
            .border_color(t.card_border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pr(px(6.))
                    .child(
                        icon(CadioIcon::InspectDocument)
                            .small()
                            .text_color(t.accent_ink),
                    )
                    .child(
                        div()
                            .text_size(px(t.text_caption))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .whitespace_nowrap()
                            .child("2D Drawing"),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.chip)
                            .text_size(px(t.text_micro))
                            .text_color(t.dim)
                            .child(zoom_pct),
                    ),
            )
            .child(action_btn(
                "drawing:zoom_in",
                Some(CadioIcon::ZoomIn),
                "+",
                false,
                actions.on_zoom_in.clone(),
            ))
            .child(action_btn(
                "drawing:zoom_out",
                None,
                "-",
                false,
                actions.on_zoom_out.clone(),
            ))
            .child(action_btn(
                "drawing:zoom_fit",
                Some(CadioIcon::ZoomFit),
                "Fit",
                false,
                actions.on_zoom_fit.clone(),
            ))
            .child(action_btn(
                "drawing:toggle_section",
                Some(CadioIcon::SectionPlane),
                "Section",
                section_on,
                actions.on_toggle_section.clone(),
            ))
            .children(state.sheet.as_ref().map(|sheet| {
                div()
                    .px(px(5.))
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .text_size(px(t.text_micro))
                    .text_color(t.accent_ink)
                    .whitespace_nowrap()
                    .child(format!("Sheet: {sheet}"))
            }))
            .children(refusal.map(|refusal| {
                div()
                    .px(px(5.))
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .text_size(px(t.text_micro))
                    .text_color(t.warning)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .max_w(px(240.))
                    .child(format!("Stale: {refusal}"))
            }))
            .child(div().w(px(1.)).h(px(14.)).bg(t.rule))
            .child(export_btn(
                "drawing:export_pdf",
                CadioIcon::InspectDocument,
                "PDF",
                "doc.export_pdf",
                json!({ "include_section": section_on }),
            ))
            .child(export_btn(
                "drawing:export_svg",
                CadioIcon::SourceCode,
                "SVG",
                "doc.export_svg",
                json!({ "sheet": true }),
            ))
            .child(export_btn(
                "drawing:export_dxf",
                CadioIcon::Projection,
                "DXF",
                "doc.export_dxf",
                json!({ "sheet": true }),
            ))
            .children(state.sheet.as_ref().map(|sheet| {
                match export_path.as_deref() {
                    Some(path) => export_btn(
                        "drawing:export_sheet",
                        CadioIcon::InspectDocument,
                        "Resolved",
                        "doc.export_drawing_sheet",
                        json!({ "sheet": sheet, "path": path }),
                    ),
                    // The export writes beside the document, so a document with no folder yet says
                    // what it needs instead of a button that would fail with a missing path.
                    None => named_disabled(
                        "drawing:export_sheet",
                        "doc.export_drawing_sheet",
                        json!({ "sheet": sheet }),
                        div()
                            .id("drawing-export-sheet")
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .h(px(t.control_height))
                            .px(px(7.))
                            .rounded(px(t.radius_control))
                            .bg(t.chip)
                            .border_1()
                            .border_color(t.card_border)
                            .text_size(px(t.text_micro))
                            .text_color(t.muted)
                            .whitespace_nowrap()
                            .child("Save first"),
                    ),
                }
            }))
            .child(div().flex_1())
            .child(action_btn(
                "drawing:close",
                Some(CadioIcon::Cancel),
                "Close",
                false,
                actions.on_close.clone(),
            )),
    )
}

fn render_drawing_canvas(
    state: &DrawingViewState,
    drawing: EngineeringDrawing,
    resolved: Option<ResolvedSheet>,
    t: &Tokens,
    actions: DrawingViewActions,
    cx: &mut Context<Shell>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let zoom = state.zoom;
    let pan = state.pan;
    let overlay = state.gdt_overlay.clone();
    let tokens = *t;
    let on_scroll_zoom = actions.on_scroll_zoom.clone();
    let on_pan_start = actions.on_pan_start.clone();
    let on_pan_start_mid = actions.on_pan_start.clone();
    let on_pan_move = actions.on_pan_move.clone();
    let on_pan_end = actions.on_pan_end.clone();
    let on_pan_end_up = actions.on_pan_end.clone();

    let sheet_canvas = canvas(
        move |bounds, _window, _cx| bounds,
        move |bounds, _, window, cx| match &resolved {
            Some(sheet) => paint_resolved_sheet(bounds, sheet, zoom, pan, &tokens, window, cx),
            None => paint_drawing_sheet(bounds, &drawing, &overlay, zoom, pan, &tokens, window, cx),
        },
    )
    .size_full();

    pane(
        "drawing:canvas",
        div()
            .id("drawing-canvas-surface")
            .relative()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(t.viewport)
            .on_scroll_wheel(cx.listener(move |this, event: &ScrollWheelEvent, _, cx| {
                let delta = match event.delta {
                    ScrollDelta::Lines(pt) => pt.y,
                    ScrollDelta::Pixels(pt) => f32::from(pt.y) / 24.0,
                };
                if delta.abs() > f32::EPSILON {
                    let factor = if delta > 0.0 { 1.12 } else { 1.0 / 1.12 };
                    on_scroll_zoom(this, factor, cx);
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    on_pan_start(
                        this,
                        [f32::from(event.position.x), f32::from(event.position.y)],
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    on_pan_start_mid(
                        this,
                        [f32::from(event.position.x), f32::from(event.position.y)],
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                on_pan_move(
                    this,
                    [f32::from(event.position.x), f32::from(event.position.y)],
                    cx,
                );
                cx.stop_propagation();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseUpEvent, _, cx| {
                    on_pan_end(this, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, _: &MouseUpEvent, _, cx| {
                    on_pan_end_up(this, cx);
                    cx.stop_propagation();
                }),
            )
            .child(sheet_canvas),
    )
}

#[derive(Clone, Copy, Debug)]
struct ViewFrameRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl ViewFrameRect {
    fn inset(self, pad: f32) -> Self {
        Self {
            x: self.x + pad,
            y: self.y + pad,
            w: (self.w - 2.0 * pad).max(8.0),
            h: (self.h - 2.0 * pad).max(8.0),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_drawing_sheet(
    bounds: gpui_kit::Bounds<Pixels>,
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    zoom: f32,
    pan: [f32; 2],
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    let avail_w = f32::from(bounds.size.width).max(120.0);
    let avail_h = f32::from(bounds.size.height).max(90.0);
    let pad = 20.0_f32;

    let base_scale = ((avail_w - 2.0 * pad) / SHEET_VIRTUAL_W)
        .min((avail_h - 2.0 * pad) / SHEET_VIRTUAL_H)
        .max(0.1);
    let scale = base_scale * zoom;
    let sheet_w = SHEET_VIRTUAL_W * scale;
    let sheet_h = SHEET_VIRTUAL_H * scale;
    let sheet_x = f32::from(bounds.origin.x) + (avail_w - sheet_w) * 0.5 + pan[0];
    let sheet_y = f32::from(bounds.origin.y) + (avail_h - sheet_h) * 0.5 + pan[1];

    // Paper sheet fill + border.
    window.paint_quad(fill(
        gpui_kit::Bounds {
            origin: gpui_kit::point(px(sheet_x), px(sheet_y)),
            size: gpui_kit::size(px(sheet_w), px(sheet_h)),
        },
        t.card,
    ));
    paint_rect_stroke(
        window,
        sheet_x,
        sheet_y,
        sheet_w,
        sheet_h,
        1.25,
        t.card_border,
    );

    let border_inset = 18.0 * scale;
    let inner = ViewFrameRect {
        x: sheet_x + border_inset,
        y: sheet_y + border_inset,
        w: (sheet_w - 2.0 * border_inset).max(40.0),
        h: (sheet_h - 2.0 * border_inset).max(40.0),
    };
    paint_rect_stroke(window, inner.x, inner.y, inner.w, inner.h, 1.25, t.ink);

    let view_gap = 14.0 * scale;
    let tb_w = (320.0 * scale).min(inner.w * 0.44);
    let tb_h = (96.0 * scale).min(inner.h * 0.24);
    let tb_rect = ViewFrameRect {
        x: inner.x + inner.w - tb_w,
        y: inner.y + inner.h - tb_h,
        w: tb_w,
        h: tb_h,
    };

    if let Some(section_proj) = &drawing.section {
        let cell_w = ((inner.w - 4.0 * view_gap) / 3.0).max(24.0);
        let top_h = ((inner.h - tb_h - 3.0 * view_gap) * 0.52).max(24.0);
        let bot_h = (inner.h - top_h - 3.0 * view_gap).max(24.0);
        let row0_y = inner.y + view_gap;
        let row1_y = row0_y + top_h + view_gap;
        let col0_x = inner.x + view_gap;
        let col1_x = col0_x + cell_w + view_gap;
        let col2_x = col1_x + cell_w + view_gap;

        let frames = [
            (
                "TOP",
                &drawing.sheet.top,
                Some(&drawing.top_annotations),
                Some(&overlay.top),
                ViewFrameRect {
                    x: col0_x,
                    y: row0_y,
                    w: cell_w,
                    h: top_h,
                },
            ),
            (
                "ISO",
                &drawing.sheet.iso,
                None,
                None,
                ViewFrameRect {
                    x: col1_x,
                    y: row0_y,
                    w: cell_w,
                    h: top_h,
                },
            ),
            (
                "SECTION",
                section_proj,
                drawing.section_annotations.as_ref(),
                Some(&overlay.section),
                ViewFrameRect {
                    x: col2_x,
                    y: row0_y,
                    w: cell_w,
                    h: top_h,
                },
            ),
            (
                "FRONT",
                &drawing.sheet.front,
                Some(&drawing.front_annotations),
                Some(&overlay.front),
                ViewFrameRect {
                    x: col0_x,
                    y: row1_y,
                    w: cell_w,
                    h: bot_h,
                },
            ),
            (
                "RIGHT",
                &drawing.sheet.right,
                Some(&drawing.right_annotations),
                Some(&overlay.right),
                ViewFrameRect {
                    x: col1_x,
                    y: row1_y,
                    w: cell_w,
                    h: bot_h,
                },
            ),
        ];
        for (label, proj, ann, gdt, rect) in frames {
            paint_view_frame(label, proj, ann, gdt, rect, t, window, cx);
        }
    } else {
        let cell_w = ((inner.w - 3.0 * view_gap) * 0.5).max(24.0);
        let views_h = (inner.h - tb_h - 3.0 * view_gap).max(48.0);
        let cell_h = (views_h * 0.5).max(24.0);
        let col0_x = inner.x + view_gap;
        let col1_x = col0_x + cell_w + view_gap;
        let row0_y = inner.y + view_gap;
        let row1_y = row0_y + cell_h + view_gap;

        let frames = [
            (
                "TOP",
                &drawing.sheet.top,
                Some(&drawing.top_annotations),
                Some(&overlay.top),
                ViewFrameRect {
                    x: col0_x,
                    y: row0_y,
                    w: cell_w,
                    h: cell_h,
                },
            ),
            (
                "ISO",
                &drawing.sheet.iso,
                None,
                None,
                ViewFrameRect {
                    x: col1_x,
                    y: row0_y,
                    w: cell_w,
                    h: cell_h,
                },
            ),
            (
                "FRONT",
                &drawing.sheet.front,
                Some(&drawing.front_annotations),
                Some(&overlay.front),
                ViewFrameRect {
                    x: col0_x,
                    y: row1_y,
                    w: cell_w,
                    h: cell_h,
                },
            ),
            (
                "RIGHT",
                &drawing.sheet.right,
                Some(&drawing.right_annotations),
                Some(&overlay.right),
                ViewFrameRect {
                    x: col1_x,
                    y: row1_y,
                    w: cell_w,
                    h: cell_h,
                },
            ),
        ];
        for (label, proj, ann, gdt, rect) in frames {
            paint_view_frame(label, proj, ann, gdt, rect, t, window, cx);
        }
    }

    paint_title_block(&drawing.title_block, tb_rect, t, window, cx);
}

#[allow(clippy::too_many_arguments)]
fn paint_view_frame(
    label: &str,
    proj: &DrawingProjection,
    annotations: Option<&DrawingAnnotations>,
    gdt: Option<&ViewGdtAnnotations>,
    rect: ViewFrameRect,
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    paint_rect_stroke(window, rect.x, rect.y, rect.w, rect.h, 1.0, t.rule);
    paint_canvas_text(
        label,
        gpui_kit::point(px(rect.x + 6.0), px(rect.y + 4.0)),
        t.text_micro,
        t.dim,
        window,
        cx,
    );

    if proj.is_empty() {
        paint_canvas_text(
            "Empty",
            gpui_kit::point(
                px(rect.x + rect.w * 0.5 - 14.0),
                px(rect.y + rect.h * 0.5 - 6.0),
            ),
            t.text_micro,
            t.muted,
            window,
            cx,
        );
        return;
    }

    let (min_u, max_u, min_v, max_v) = projection_bounds_with_annotations(proj, annotations, gdt);
    let span_u = (max_u - min_u).max(1e-4);
    let span_v = (max_v - min_v).max(1e-4);
    let content = rect.inset(16.0);
    let fit = ((content.w as f64) / span_u).min((content.h as f64) / span_v);
    let draw_w = span_u * fit;
    let draw_h = span_v * fit;
    let ox = content.x as f64 + ((content.w as f64) - draw_w) * 0.5;
    let oy = content.y as f64 + ((content.h as f64) - draw_h) * 0.5;

    let map_pt = |u: f64, v: f64| -> Point<Pixels> {
        let sx = ox + (u - min_u) * fit;
        let sy = oy + draw_h - (v - min_v) * fit;
        gpui_kit::point(px(sx as f32), px(sy as f32))
    };

    let mut hatch_path = PathBuilder::stroke(px(0.75));
    let mut hidden_path = PathBuilder::stroke(px(0.9));
    let mut center_path = PathBuilder::stroke(px(0.9));
    let mut visible_path = PathBuilder::stroke(px(1.5));
    let mut silhouette_path = PathBuilder::stroke(px(1.35));

    for seg in &proj.segments {
        match seg.kind {
            ProjectedEdgeKind::Hatch => append_curve(&mut hatch_path, seg.curve, &map_pt, None),
            ProjectedEdgeKind::Hidden => {
                append_curve(&mut hidden_path, seg.curve, &map_pt, Some((4.0, 3.0)))
            }
            ProjectedEdgeKind::Centerline => {
                append_curve(&mut center_path, seg.curve, &map_pt, Some((7.0, 4.0)))
            }
            ProjectedEdgeKind::Visible => append_curve(&mut visible_path, seg.curve, &map_pt, None),
            ProjectedEdgeKind::Silhouette => {
                append_curve(&mut silhouette_path, seg.curve, &map_pt, None)
            }
        }
    }

    let default_gdt = gdt_types::ViewGdtAnnotations::default();
    let gdt_ref = gdt.unwrap_or(&default_gdt);
    let effective_dims = gdt_ref.effective_dimensions(annotations);

    for tdim in &effective_dims {
        if let DrawingDimension::Centerline { start, end } = &tdim.dimension {
            let p0 = map_pt(start[0], start[1]);
            let p1 = map_pt(end[0], end[1]);
            append_dash_dot_segment(&mut center_path, p0, p1);
        }
    }

    for (path, color) in [
        (hatch_path, t.muted),
        (hidden_path, t.muted),
        (center_path, t.axis_x),
        (silhouette_path, t.ink),
        (visible_path, t.ink),
    ] {
        if let Ok(built) = path.build() {
            window.paint_path(built, color);
        }
    }

    let mut dim_path = PathBuilder::stroke(px(1.0));
    for tdim in &effective_dims {
        let dim_label = tdim.display_label().unwrap_or_default();
        match &tdim.dimension {
            DrawingDimension::Linear {
                start,
                end,
                offset_pos,
                ..
            } => {
                let s = map_pt(start[0], start[1]);
                let e = map_pt(end[0], end[1]);
                let o = map_pt(offset_pos[0], offset_pos[1]);
                paint_linear_dimension(&mut dim_path, s, e, o, &dim_label, t, window, cx);
            }
            DrawingDimension::Diameter {
                center,
                radius,
                leader_angle,
                ..
            } => {
                let c = map_pt(center[0], center[1]);
                let r_px = (*radius * fit) as f32;
                paint_diameter_dimension(
                    &mut dim_path,
                    c,
                    r_px,
                    *leader_angle as f32,
                    &dim_label,
                    t,
                    window,
                    cx,
                );
            }
            DrawingDimension::Centerline { .. } => {}
        }
    }
    for fcf in &gdt_ref.feature_control_frames {
        let anchor = map_pt(fcf.anchor[0], fcf.anchor[1]);
        let frame_pt = map_pt(fcf.frame_pos[0], fcf.frame_pos[1]);
        paint_feature_control_frame(&mut dim_path, fcf, anchor, frame_pt, t, window, cx);
    }
    for datum in &gdt_ref.datums {
        let anchor = map_pt(datum.anchor[0], datum.anchor[1]);
        let tag_pt = map_pt(datum.tag_pos[0], datum.tag_pos[1]);
        paint_datum_symbol(&mut dim_path, datum, anchor, tag_pt, t, window, cx);
    }
    if let Ok(built) = dim_path.build() {
        window.paint_path(built, t.accent_ink);
    }
}

/// A resolved production sheet, drawn in exact sheet millimetres.
///
/// Every view arrives already placed, so this paints the sheet border and title block once and
/// then draws each view where the model put it. Nothing here decides a linetype or measures a
/// dimension: a curve says what it means and an annotation states its own value, which is what
/// makes a stale association visible instead of silently drawn at its old length.
struct SheetFrame {
    x: f32,
    y: f32,
    /// Pixels per sheet millimetre.
    fit: f32,
    sheet_h_mm: f64,
}

impl SheetFrame {
    fn point(&self, mm: [f64; 2]) -> Point<Pixels> {
        gpui_kit::point(
            px(self.x + (mm[0] as f32) * self.fit),
            px(self.y + (self.sheet_h_mm - mm[1]) as f32 * self.fit),
        )
    }
}

fn sheet_stroke(linetype: LinetypeSemantic) -> (f32, Option<(f32, f32)>) {
    match linetype {
        LinetypeSemantic::VisibleThick => (1.5, None),
        LinetypeSemantic::HiddenDashed => (0.9, Some((4.0, 3.0))),
        LinetypeSemantic::Centerline => (0.9, Some((6.0, 4.0))),
        LinetypeSemantic::Hatch => (0.75, None),
        LinetypeSemantic::Dimension => (1.0, None),
        LinetypeSemantic::Callout => (0.9, None),
    }
}

fn paint_resolved_sheet(
    bounds: gpui_kit::Bounds<Pixels>,
    sheet: &ResolvedSheet,
    zoom: f32,
    pan: [f32; 2],
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    let avail_w = f32::from(bounds.size.width).max(120.0);
    let avail_h = f32::from(bounds.size.height).max(90.0);
    let pad = 20.0_f32;
    let [sheet_w_mm, sheet_h_mm] = sheet.size_mm;
    if !(sheet_w_mm.is_finite() && sheet_h_mm.is_finite() && sheet_w_mm > 0.0 && sheet_h_mm > 0.0) {
        return;
    }
    let base = ((avail_w - 2.0 * pad) / sheet_w_mm as f32)
        .min((avail_h - 2.0 * pad) / sheet_h_mm as f32)
        .max(0.02);
    let fit = base * zoom;
    let paper_w = sheet_w_mm as f32 * fit;
    let paper_h = sheet_h_mm as f32 * fit;
    let x = f32::from(bounds.origin.x) + (avail_w - paper_w) * 0.5 + pan[0];
    let y = f32::from(bounds.origin.y) + (avail_h - paper_h) * 0.5 + pan[1];

    window.paint_quad(fill(
        gpui_kit::Bounds {
            origin: gpui_kit::point(px(x), px(y)),
            size: gpui_kit::size(px(paper_w), px(paper_h)),
        },
        t.card,
    ));
    paint_rect_stroke(window, x, y, paper_w, paper_h, 1.25, t.card_border);

    let frame = SheetFrame {
        x,
        y,
        fit,
        sheet_h_mm,
    };

    // The sheet border: the trim edge, inset the way a printed frame is.
    let inset = 8.0;
    let mut border = PathBuilder::stroke(px(1.0));
    border.move_to(frame.point([inset, inset]));
    border.line_to(frame.point([sheet_w_mm - inset, inset]));
    border.line_to(frame.point([sheet_w_mm - inset, sheet_h_mm - inset]));
    border.line_to(frame.point([inset, sheet_h_mm - inset]));
    border.close();
    if let Ok(built) = border.build() {
        window.paint_path(built, t.ink);
    }

    for view in &sheet.views {
        let mut paths: [PathBuilder; 6] = [
            PathBuilder::stroke(px(1.5)),
            PathBuilder::stroke(px(0.9)),
            PathBuilder::stroke(px(0.9)),
            PathBuilder::stroke(px(0.75)),
            PathBuilder::stroke(px(1.0)),
            PathBuilder::stroke(px(0.9)),
        ];
        for curve in &view.curves {
            let (_, dash) = sheet_stroke(curve.linetype);
            let index = match curve.linetype {
                LinetypeSemantic::VisibleThick => 0,
                LinetypeSemantic::HiddenDashed => 1,
                LinetypeSemantic::Centerline => 2,
                LinetypeSemantic::Hatch => 3,
                LinetypeSemantic::Dimension => 4,
                LinetypeSemantic::Callout => 5,
            };
            append_curve(
                &mut paths[index],
                curve.curve,
                &|u, v| frame.point([u, v]),
                dash,
            );
        }
        for callout in &view.callouts {
            for curve in &callout.boundary {
                append_curve(&mut paths[5], *curve, &|u, v| frame.point([u, v]), None);
            }
            paths[5].move_to(frame.point(callout.attach));
            paths[5].line_to(frame.point(callout.label_anchor));
        }
        for (index, color) in [t.ink, t.ink, t.axis_x, t.muted, t.accent_ink, t.accent_ink]
            .into_iter()
            .enumerate()
        {
            if let Ok(built) =
                std::mem::replace(&mut paths[index], PathBuilder::stroke(px(1.0))).build()
            {
                window.paint_path(built, color);
            }
        }

        // The view's caption, above its own footprint.
        let label_at = frame.point([
            view.bounds_mm.0[0],
            view.bounds_mm.1[1] + view.size_mm()[1].max(1.0) * 0.08 + 2.0,
        ]);
        paint_canvas_text(&view.label, label_at, t.text_micro, t.dim, window, cx);

        for callout in &view.callouts {
            paint_canvas_text(
                &callout.label,
                frame.point(callout.label_anchor),
                t.text_micro,
                t.accent_ink,
                window,
                cx,
            );
        }

        let mut dimension_path = PathBuilder::stroke(px(1.0));
        for annotation in &view.annotations {
            let label = cadio_kernel::hlr::annotation_label(
                &annotation.geometry,
                annotation.tolerance,
                true,
            );
            match &annotation.geometry {
                AnnotationGeometry::Linear {
                    start_mm,
                    end_mm,
                    offset_mm,
                    ..
                } => paint_linear_dimension(
                    &mut dimension_path,
                    frame.point(*start_mm),
                    frame.point(*end_mm),
                    frame.point(*offset_mm),
                    &label,
                    t,
                    window,
                    cx,
                ),
                AnnotationGeometry::Diameter {
                    center_mm,
                    radius_mm,
                    leader_angle,
                    ..
                } => paint_diameter_dimension(
                    &mut dimension_path,
                    frame.point(*center_mm),
                    (*radius_mm as f32) * fit,
                    *leader_angle as f32,
                    &label,
                    t,
                    window,
                    cx,
                ),
                AnnotationGeometry::Radius {
                    center_mm,
                    radius_mm,
                    leader_angle,
                    ..
                } => paint_diameter_dimension(
                    &mut dimension_path,
                    frame.point(*center_mm),
                    (*radius_mm as f32) * fit,
                    *leader_angle as f32,
                    &label,
                    t,
                    window,
                    cx,
                ),
                AnnotationGeometry::CenterMark {
                    center_mm,
                    radius_mm,
                } => {
                    let center = frame.point(*center_mm);
                    let r = (*radius_mm as f32) * fit;
                    let (cxp, cyp) = (f32::from(center.x), f32::from(center.y));
                    dimension_path.move_to(gpui_kit::point(px(cxp - r), px(cyp)));
                    dimension_path.line_to(gpui_kit::point(px(cxp + r), px(cyp)));
                    dimension_path.move_to(gpui_kit::point(px(cxp), px(cyp - r)));
                    dimension_path.line_to(gpui_kit::point(px(cxp), px(cyp + r)));
                }
                AnnotationGeometry::LeaderNote {
                    anchor_mm,
                    knee_mm,
                    text,
                } => {
                    let anchor = frame.point(*anchor_mm);
                    let knee = frame.point(*knee_mm);
                    dimension_path.move_to(anchor);
                    dimension_path.line_to(knee);
                    paint_canvas_text(
                        text,
                        gpui_kit::point(px(f32::from(knee.x) + 3.0), px(f32::from(knee.y) - 4.0)),
                        t.text_micro,
                        t.accent_ink,
                        window,
                        cx,
                    );
                }
                AnnotationGeometry::Angular {
                    vertex_mm,
                    start_mm,
                    end_mm,
                    ..
                } => {
                    let vertex = frame.point(*vertex_mm);
                    dimension_path.move_to(vertex);
                    dimension_path.line_to(frame.point(*start_mm));
                    dimension_path.move_to(vertex);
                    dimension_path.line_to(frame.point(*end_mm));
                    paint_canvas_text(
                        &label,
                        gpui_kit::point(
                            px(f32::from(vertex.x) + 4.0),
                            px(f32::from(vertex.y) - 10.0),
                        ),
                        t.text_micro,
                        t.accent_ink,
                        window,
                        cx,
                    );
                }
                AnnotationGeometry::Chamfer {
                    start_mm, end_mm, ..
                } => {
                    dimension_path.move_to(frame.point(*start_mm));
                    dimension_path.line_to(frame.point(*end_mm));
                    paint_canvas_text(
                        &label,
                        frame.point(*end_mm),
                        t.text_micro,
                        t.accent_ink,
                        window,
                        cx,
                    );
                }
            }
            for datum in &annotation.datums {
                paint_sheet_datum(
                    &mut dimension_path,
                    datum,
                    frame.point(datum.anchor_mm),
                    frame.point(datum.tag_mm),
                    t,
                    window,
                    cx,
                );
            }
        }
        if let Ok(built) = dimension_path.build() {
            window.paint_path(built, t.accent_ink);
        }
    }

    // The title block sits in the sheet's lower-right corner, above the frame line.
    let block = frame.point([sheet_w_mm - 104.0, 30.0]);
    paint_resolved_title_block(
        sheet,
        ViewFrameRect {
            x: f32::from(block.x),
            y: f32::from(block.y),
            w: 96.0 * fit,
            h: 26.0 * fit,
        },
        t,
        window,
        cx,
    );
}

/// A datum feature symbol in sheet millimetres: a filled tag box, its leader, and the letter.
fn paint_sheet_datum(
    path: &mut PathBuilder,
    datum: &cadio_kernel::hlr::ResolvedDatum,
    anchor: Point<Pixels>,
    tag: Point<Pixels>,
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    let box_s = 11.0_f32;
    let tx = f32::from(tag.x);
    let ty = f32::from(tag.y);
    path.move_to(anchor);
    path.line_to(tag);
    let bx = tx - box_s * 0.5;
    let by = ty - box_s * 0.5;
    paint_rect_stroke(window, bx, by, box_s, box_s, 0.9, t.accent_ink);
    paint_canvas_text(
        &datum.label.to_string(),
        gpui_kit::point(px(bx + box_s * 0.3), px(by + 1.0)),
        t.text_micro,
        t.ink,
        window,
        cx,
    );
}

/// The title block a resolved sheet states, drawn at the sheet's own corner.
fn paint_resolved_title_block(
    sheet: &ResolvedSheet,
    rect: ViewFrameRect,
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    if rect.w < 40.0 || rect.h < 12.0 {
        return;
    }
    paint_title_block(&sheet.title_block, rect, t, window, cx);
    paint_canvas_text(
        &format!("{:.0} x {:.0} mm", sheet.size_mm[0], sheet.size_mm[1]),
        gpui_kit::point(px(rect.x), px(rect.y - 12.0)),
        t.text_micro,
        t.muted,
        window,
        cx,
    );
}

fn projection_bounds_with_annotations(
    proj: &DrawingProjection,
    annotations: Option<&DrawingAnnotations>,
    gdt: Option<&ViewGdtAnnotations>,
) -> (f64, f64, f64, f64) {
    let mut min_u = proj.bounds_min[0];
    let mut max_u = proj.bounds_max[0];
    let mut min_v = proj.bounds_min[1];
    let mut max_v = proj.bounds_max[1];
    let default_gdt = ViewGdtAnnotations::default();
    let gdt_ref = gdt.unwrap_or(&default_gdt);
    for tdim in gdt_ref.effective_dimensions(annotations) {
        match &tdim.dimension {
            DrawingDimension::Linear {
                start,
                end,
                offset_pos,
                ..
            } => {
                for p in [start, end, offset_pos] {
                    min_u = min_u.min(p[0]);
                    max_u = max_u.max(p[0]);
                    min_v = min_v.min(p[1]);
                    max_v = max_v.max(p[1]);
                }
            }
            DrawingDimension::Diameter { center, radius, .. } => {
                min_u = min_u.min(center[0] - radius * 1.4);
                max_u = max_u.max(center[0] + radius * 1.4);
                min_v = min_v.min(center[1] - radius * 1.4);
                max_v = max_v.max(center[1] + radius * 1.4);
            }
            DrawingDimension::Centerline { start, end } => {
                for p in [start, end] {
                    min_u = min_u.min(p[0]);
                    max_u = max_u.max(p[0]);
                    min_v = min_v.min(p[1]);
                    max_v = max_v.max(p[1]);
                }
            }
        }
    }
    for fcf in &gdt_ref.feature_control_frames {
        min_u = min_u.min(fcf.anchor[0]).min(fcf.frame_pos[0]);
        max_u = max_u.max(fcf.anchor[0]).max(fcf.frame_pos[0] + 12.0);
        min_v = min_v.min(fcf.anchor[1]).min(fcf.frame_pos[1] - 4.0);
        max_v = max_v.max(fcf.anchor[1]).max(fcf.frame_pos[1] + 4.0);
    }
    for datum in &gdt_ref.datums {
        min_u = min_u.min(datum.anchor[0]).min(datum.tag_pos[0] - 4.0);
        max_u = max_u.max(datum.anchor[0]).max(datum.tag_pos[0] + 4.0);
        min_v = min_v.min(datum.anchor[1]).min(datum.tag_pos[1] - 4.0);
        max_v = max_v.max(datum.anchor[1]).max(datum.tag_pos[1] + 4.0);
    }
    (min_u, max_u, min_v, max_v)
}

fn append_curve(
    path: &mut PathBuilder,
    curve: ProjectedCurve2D,
    map_pt: &dyn Fn(f64, f64) -> Point<Pixels>,
    dashed: Option<(f32, f32)>,
) {
    match curve {
        ProjectedCurve2D::Line { start, end } => {
            let p0 = map_pt(start[0], start[1]);
            let p1 = map_pt(end[0], end[1]);
            if let Some((dash, gap)) = dashed {
                append_dashed_segment(path, p0, p1, dash, dash + gap);
            } else {
                path.move_to(p0);
                path.line_to(p1);
            }
        }
        ProjectedCurve2D::Circle { center, radius } => {
            let steps = 48usize;
            let mut prev = map_pt(center[0] + radius, center[1]);
            for i in 1..=steps {
                let a = (i as f64) * TAU / (steps as f64);
                let next = map_pt(center[0] + radius * a.cos(), center[1] + radius * a.sin());
                if let Some((dash, gap)) = dashed {
                    append_dashed_segment(path, prev, next, dash, dash + gap);
                } else {
                    if i == 1 {
                        path.move_to(prev);
                    }
                    path.line_to(next);
                }
                prev = next;
            }
        }
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let sweep = if ccw {
                (end_angle - start_angle).rem_euclid(TAU)
            } else {
                -(start_angle - end_angle).rem_euclid(TAU)
            };
            let sweep = if sweep.abs() <= 1e-9 { TAU } else { sweep };
            let steps = ((sweep.abs() / TAU) * 48.0).ceil().clamp(4.0, 48.0) as usize;
            let mut prev = map_pt(
                center[0] + radius * start_angle.cos(),
                center[1] + radius * start_angle.sin(),
            );
            for i in 1..=steps {
                let a = start_angle + sweep * (i as f64) / (steps as f64);
                let next = map_pt(center[0] + radius * a.cos(), center[1] + radius * a.sin());
                if let Some((dash, gap)) = dashed {
                    append_dashed_segment(path, prev, next, dash, dash + gap);
                } else {
                    if i == 1 {
                        path.move_to(prev);
                    }
                    path.line_to(next);
                }
                prev = next;
            }
        }
    }
}

fn append_dashed_segment(
    path: &mut PathBuilder,
    p0: Point<Pixels>,
    p1: Point<Pixels>,
    dash: f32,
    stride: f32,
) {
    let (x0, y0) = (f32::from(p0.x), f32::from(p0.y));
    let (x1, y1) = (f32::from(p1.x), f32::from(p1.y));
    let len = (x1 - x0).hypot(y1 - y0);
    if len < 0.75 {
        return;
    }
    let (ux, uy) = ((x1 - x0) / len, (y1 - y0) / len);
    let mut d = 0.0_f32;
    while d < len {
        let end = (d + dash).min(len);
        path.move_to(gpui_kit::point(px(x0 + ux * d), px(y0 + uy * d)));
        path.line_to(gpui_kit::point(px(x0 + ux * end), px(y0 + uy * end)));
        d += stride;
    }
}

fn append_dash_dot_segment(path: &mut PathBuilder, p0: Point<Pixels>, p1: Point<Pixels>) {
    let (x0, y0) = (f32::from(p0.x), f32::from(p0.y));
    let (x1, y1) = (f32::from(p1.x), f32::from(p1.y));
    let len = (x1 - x0).hypot(y1 - y0);
    if len < 0.75 {
        return;
    }
    let (ux, uy) = ((x1 - x0) / len, (y1 - y0) / len);
    let mut d = 0.0_f32;
    let mut long = true;
    while d < len {
        let seg = if long { 8.0 } else { 2.0 };
        let end = (d + seg).min(len);
        path.move_to(gpui_kit::point(px(x0 + ux * d), px(y0 + uy * d)));
        path.line_to(gpui_kit::point(px(x0 + ux * end), px(y0 + uy * end)));
        d = end + 2.5;
        long = !long;
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_linear_dimension(
    path: &mut PathBuilder,
    start: Point<Pixels>,
    end: Point<Pixels>,
    offset_pos: Point<Pixels>,
    label: &str,
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    let (sx, sy) = (f32::from(start.x), f32::from(start.y));
    let (ex, ey) = (f32::from(end.x), f32::from(end.y));
    let (ox, oy) = (f32::from(offset_pos.x), f32::from(offset_pos.y));
    let dx = ex - sx;
    let dy = ey - sy;
    let len = dx.hypot(dy);
    if len <= 1.0 {
        return;
    }
    let nx = -dy / len;
    let ny = dx / len;
    let signed_dist = (ox - sx) * nx + (oy - sy) * ny;
    let p1 = gpui_kit::point(px(sx + nx * signed_dist), px(sy + ny * signed_dist));
    let p2 = gpui_kit::point(px(ex + nx * signed_dist), px(ey + ny * signed_dist));
    let sign = if signed_dist >= 0.0 { 1.0 } else { -1.0 };

    // Extension lines + dimension line.
    path.move_to(gpui_kit::point(
        px(sx + nx * sign * 2.0),
        px(sy + ny * sign * 2.0),
    ));
    path.line_to(gpui_kit::point(
        px(f32::from(p1.x) + nx * sign * 3.5),
        px(f32::from(p1.y) + ny * sign * 3.5),
    ));
    path.move_to(gpui_kit::point(
        px(ex + nx * sign * 2.0),
        px(ey + ny * sign * 2.0),
    ));
    path.line_to(gpui_kit::point(
        px(f32::from(p2.x) + nx * sign * 3.5),
        px(f32::from(p2.y) + ny * sign * 3.5),
    ));
    path.move_to(p1);
    path.line_to(p2);

    // Arrowheads.
    let (tx, ty) = (dx / len, dy / len);
    paint_arrowhead(path, p1, tx, ty, 4.5, 1.8);
    paint_arrowhead(path, p2, -tx, -ty, 4.5, 1.8);

    let mid_x = 0.5 * (f32::from(p1.x) + f32::from(p2.x));
    let mid_y = 0.5 * (f32::from(p1.y) + f32::from(p2.y));
    let text_pos = gpui_kit::point(px(mid_x - 10.0), px(mid_y - 10.0));
    paint_canvas_text(label, text_pos, t.text_micro, t.accent_ink, window, cx);
}

#[allow(clippy::too_many_arguments)]
fn paint_diameter_dimension(
    path: &mut PathBuilder,
    center: Point<Pixels>,
    radius_px: f32,
    leader_angle: f32,
    label: &str,
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    if radius_px <= 1.0 {
        return;
    }
    let (cx_px, cy_px) = (f32::from(center.x), f32::from(center.y));
    // Screen Y increases downward, so negate sin(angle) relative to 2D drawing Y-up.
    let dir_x = leader_angle.cos();
    let dir_y = -leader_angle.sin();
    let rim = gpui_kit::point(px(cx_px + radius_px * dir_x), px(cy_px + radius_px * dir_y));
    let knee_r = radius_px + 12.0;
    let knee = gpui_kit::point(px(cx_px + knee_r * dir_x), px(cy_px + knee_r * dir_y));
    let shelf_dir = if dir_x >= 0.0 { 1.0 } else { -1.0 };
    let shelf_end = gpui_kit::point(px(f32::from(knee.x) + shelf_dir * 26.0), knee.y);

    path.move_to(rim);
    path.line_to(knee);
    path.line_to(shelf_end);
    paint_arrowhead(path, rim, dir_x, dir_y, 4.5, 1.8);

    let text_x = f32::from(knee.x).min(f32::from(shelf_end.x)) + 2.0;
    let text_y = f32::from(knee.y) - 11.0;
    paint_canvas_text(
        label,
        gpui_kit::point(px(text_x), px(text_y)),
        t.text_micro,
        t.accent_ink,
        window,
        cx,
    );
}

fn paint_arrowhead(
    path: &mut PathBuilder,
    tip: Point<Pixels>,
    ux: f32,
    uy: f32,
    len: f32,
    half_w: f32,
) {
    let (tx, ty) = (f32::from(tip.x), f32::from(tip.y));
    let px_n = -uy;
    let py_n = ux;
    let b1 = gpui_kit::point(
        px(tx + ux * len + px_n * half_w),
        px(ty + uy * len + py_n * half_w),
    );
    let b2 = gpui_kit::point(
        px(tx + ux * len - px_n * half_w),
        px(ty + uy * len - py_n * half_w),
    );
    path.move_to(b1);
    path.line_to(tip);
    path.line_to(b2);
}

fn paint_gdt_symbol(
    path: &mut PathBuilder,
    characteristic: GdtCharacteristic,
    cx: f32,
    cy: f32,
    cell: f32,
) {
    let r = cell * 0.28;
    match characteristic {
        GdtCharacteristic::Flatness => {
            let slant = r * 0.45;
            path.move_to(gpui_kit::point(px(cx - r - slant * 0.5), px(cy + r * 0.6)));
            path.line_to(gpui_kit::point(px(cx + r - slant * 0.5), px(cy + r * 0.6)));
            path.line_to(gpui_kit::point(px(cx + r + slant * 0.5), px(cy - r * 0.6)));
            path.line_to(gpui_kit::point(px(cx - r + slant * 0.5), px(cy - r * 0.6)));
            path.close();
        }
        GdtCharacteristic::Perpendicularity => {
            path.move_to(gpui_kit::point(px(cx - r), px(cy + r * 0.8)));
            path.line_to(gpui_kit::point(px(cx + r), px(cy + r * 0.8)));
            path.move_to(gpui_kit::point(px(cx), px(cy + r * 0.8)));
            path.line_to(gpui_kit::point(px(cx), px(cy - r * 0.9)));
        }
        GdtCharacteristic::Concentricity => {
            for scale in [1.0_f32, 0.5] {
                let rad = r * scale;
                let steps = 20usize;
                for i in 0..=steps {
                    let a = (i as f32) * std::f32::consts::TAU / (steps as f32);
                    let pt = gpui_kit::point(px(cx + rad * a.cos()), px(cy + rad * a.sin()));
                    if i == 0 {
                        path.move_to(pt);
                    } else {
                        path.line_to(pt);
                    }
                }
            }
        }
        GdtCharacteristic::Position => {
            let rad = r * 0.72;
            let steps = 20usize;
            for i in 0..=steps {
                let a = (i as f32) * std::f32::consts::TAU / (steps as f32);
                let pt = gpui_kit::point(px(cx + rad * a.cos()), px(cy + rad * a.sin()));
                if i == 0 {
                    path.move_to(pt);
                } else {
                    path.line_to(pt);
                }
            }
            path.move_to(gpui_kit::point(px(cx - r), px(cy)));
            path.line_to(gpui_kit::point(px(cx + r), px(cy)));
            path.move_to(gpui_kit::point(px(cx), px(cy - r)));
            path.line_to(gpui_kit::point(px(cx), px(cy + r)));
        }
        GdtCharacteristic::Parallelism => {
            path.move_to(gpui_kit::point(px(cx - r * 0.65), px(cy + r * 0.8)));
            path.line_to(gpui_kit::point(px(cx - r * 0.15), px(cy - r * 0.8)));
            path.move_to(gpui_kit::point(px(cx + r * 0.15), px(cy + r * 0.8)));
            path.line_to(gpui_kit::point(px(cx + r * 0.65), px(cy - r * 0.8)));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_feature_control_frame(
    path: &mut PathBuilder,
    fcf: &FeatureControlFrame,
    anchor: Point<Pixels>,
    frame_pos: Point<Pixels>,
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    let box_h = 16.0_f32;
    let sym_w = box_h;
    let zone_text = fcf.zone_label_utf8();
    let zone_w = (zone_text.chars().count() as f32 * 5.8 + 10.0).max(26.0);
    let datum_w = box_h;
    let total_w = sym_w + zone_w + (fcf.datums.len() as f32) * datum_w;
    let bx = f32::from(frame_pos.x);
    let by = f32::from(frame_pos.y) - box_h * 0.5;

    let ax = f32::from(anchor.x);
    let ay = f32::from(anchor.y);
    let attach_x = if ax < bx { bx } else { bx + total_w };
    let attach_y = by + box_h * 0.5;
    let dx = attach_x - ax;
    let dy = attach_y - ay;
    let len = dx.hypot(dy);
    path.move_to(anchor);
    path.line_to(gpui_kit::point(px(attach_x), px(attach_y)));
    if len > 1.0 {
        paint_arrowhead(path, anchor, dx / len, dy / len, 4.5, 1.8);
    }

    window.paint_quad(fill(
        gpui_kit::Bounds {
            origin: gpui_kit::point(px(bx), px(by)),
            size: gpui_kit::size(px(total_w), px(box_h)),
        },
        t.card,
    ));
    path.move_to(gpui_kit::point(px(bx), px(by)));
    path.line_to(gpui_kit::point(px(bx + total_w), px(by)));
    path.line_to(gpui_kit::point(px(bx + total_w), px(by + box_h)));
    path.line_to(gpui_kit::point(px(bx), px(by + box_h)));
    path.close();

    paint_gdt_symbol(
        path,
        fcf.characteristic,
        bx + sym_w * 0.5,
        by + box_h * 0.5,
        box_h,
    );

    let mut cur_x = bx + sym_w;
    path.move_to(gpui_kit::point(px(cur_x), px(by)));
    path.line_to(gpui_kit::point(px(cur_x), px(by + box_h)));
    paint_canvas_text(
        &zone_text,
        gpui_kit::point(px(cur_x + 4.0), px(by + 3.0)),
        t.text_micro,
        t.accent_ink,
        window,
        cx,
    );
    cur_x += zone_w;

    for datum in &fcf.datums {
        path.move_to(gpui_kit::point(px(cur_x), px(by)));
        path.line_to(gpui_kit::point(px(cur_x), px(by + box_h)));
        paint_canvas_text(
            datum.trim(),
            gpui_kit::point(px(cur_x + datum_w * 0.32), px(by + 3.0)),
            t.text_micro,
            t.ink,
            window,
            cx,
        );
        cur_x += datum_w;
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_datum_symbol(
    path: &mut PathBuilder,
    datum: &DatumSymbol,
    anchor: Point<Pixels>,
    tag_pos: Point<Pixels>,
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    let box_s = 14.0_f32;
    let tx = f32::from(tag_pos.x);
    let ty = f32::from(tag_pos.y);
    let ax = f32::from(anchor.x);
    let ay = f32::from(anchor.y);
    let dx = tx - ax;
    let dy = ty - ay;
    let len = dx.hypot(dy);
    if len > 1.0 {
        paint_arrowhead(path, anchor, dx / len, dy / len, 5.0, 2.4);
    }
    path.move_to(anchor);
    path.line_to(tag_pos);

    let bx = tx - box_s * 0.5;
    let by = ty - box_s * 0.5;
    window.paint_quad(fill(
        gpui_kit::Bounds {
            origin: gpui_kit::point(px(bx), px(by)),
            size: gpui_kit::size(px(box_s), px(box_s)),
        },
        t.card,
    ));
    path.move_to(gpui_kit::point(px(bx), px(by)));
    path.line_to(gpui_kit::point(px(bx + box_s), px(by)));
    path.line_to(gpui_kit::point(px(bx + box_s), px(by + box_s)));
    path.line_to(gpui_kit::point(px(bx), px(by + box_s)));
    path.close();

    paint_canvas_text(
        datum.label.trim(),
        gpui_kit::point(px(bx + box_s * 0.3), px(by + 2.0)),
        t.text_micro,
        t.ink,
        window,
        cx,
    );
}

fn paint_title_block(
    tb: &TitleBlock,
    rect: ViewFrameRect,
    t: &Tokens,
    window: &mut Window,
    cx: &mut App,
) {
    window.paint_quad(fill(
        gpui_kit::Bounds {
            origin: gpui_kit::point(px(rect.x), px(rect.y)),
            size: gpui_kit::size(px(rect.w), px(rect.h)),
        },
        t.card_header,
    ));
    paint_rect_stroke(window, rect.x, rect.y, rect.w, rect.h, 1.25, t.ink);

    let r1 = rect.y + rect.h * 0.36;
    let r2 = rect.y + rect.h * 0.68;
    let c_rev = rect.x + rect.w * 0.72;
    let c_unit = rect.x + rect.w * 0.48;
    let c_scale = rect.x + rect.w * 0.72;

    let mut dividers = PathBuilder::stroke(px(0.9));
    dividers.move_to(gpui_kit::point(px(rect.x), px(r1)));
    dividers.line_to(gpui_kit::point(px(rect.x + rect.w), px(r1)));
    dividers.move_to(gpui_kit::point(px(rect.x), px(r2)));
    dividers.line_to(gpui_kit::point(px(rect.x + rect.w), px(r2)));
    dividers.move_to(gpui_kit::point(px(c_rev), px(r1)));
    dividers.line_to(gpui_kit::point(px(c_rev), px(r2)));
    dividers.move_to(gpui_kit::point(px(c_unit), px(r2)));
    dividers.line_to(gpui_kit::point(px(c_unit), px(rect.y + rect.h)));
    dividers.move_to(gpui_kit::point(px(c_scale), px(r2)));
    dividers.line_to(gpui_kit::point(px(c_scale), px(rect.y + rect.h)));
    if let Ok(built) = dividers.build() {
        window.paint_path(built, t.card_border);
    }

    let pad_x = 6.0;
    let pad_y = 4.0;
    paint_canvas_text(
        &format!("TITLE: {}", fallback(&tb.title, "Engineering Drawing")),
        gpui_kit::point(px(rect.x + pad_x), px(rect.y + pad_y)),
        t.text_caption,
        t.ink,
        window,
        cx,
    );
    paint_canvas_text(
        &format!("PART: {}", fallback(&tb.part_number, "-")),
        gpui_kit::point(px(rect.x + pad_x), px(r1 + pad_y)),
        t.text_micro,
        t.ink,
        window,
        cx,
    );
    paint_canvas_text(
        &format!("REV: {}", fallback(&tb.revision, "-")),
        gpui_kit::point(px(c_rev + pad_x), px(r1 + pad_y)),
        t.text_micro,
        t.dim,
        window,
        cx,
    );
    paint_canvas_text(
        &format!("AUTHOR: {}", fallback(&tb.author, "-")),
        gpui_kit::point(px(rect.x + pad_x), px(r2 + pad_y)),
        t.text_micro,
        t.dim,
        window,
        cx,
    );
    paint_canvas_text(
        &format!("UNIT: {}", fallback(&tb.unit_label, "mm")),
        gpui_kit::point(px(c_unit + pad_x), px(r2 + pad_y)),
        t.text_micro,
        t.dim,
        window,
        cx,
    );
    paint_canvas_text(
        &format!("SCALE: {}", fallback(&tb.scale_label, "1:1")),
        gpui_kit::point(px(c_scale + pad_x), px(r2 + pad_y)),
        t.text_micro,
        t.dim,
        window,
        cx,
    );
}

fn fallback<'a>(value: &'a str, default: &'a str) -> &'a str {
    let trimmed = value.trim();
    if trimmed.is_empty() { default } else { trimmed }
}

fn paint_rect_stroke(
    window: &mut Window,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    stroke_w: f32,
    color: Rgba,
) {
    let mut path = PathBuilder::stroke(px(stroke_w));
    path.move_to(gpui_kit::point(px(x), px(y)));
    path.line_to(gpui_kit::point(px(x + w), px(y)));
    path.line_to(gpui_kit::point(px(x + w), px(y + h)));
    path.line_to(gpui_kit::point(px(x), px(y + h)));
    path.close();
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}

fn paint_canvas_text(
    text: &str,
    origin: Point<Pixels>,
    font_size: f32,
    color: Rgba,
    window: &mut Window,
    cx: &mut App,
) {
    let clean: String = text
        .chars()
        .map(|ch| if ch == '\n' { ' ' } else { ch })
        .collect();
    if clean.is_empty() {
        return;
    }
    let font = window.text_style().font();
    let run = TextRun {
        len: clean.len(),
        font,
        color: color.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped =
        window
            .text_system()
            .shape_line(SharedString::from(clean), px(font_size), &[run], None);
    let _ = shaped.paint(
        origin,
        px(font_size * 1.25),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_view_state_zoom_pan_and_section_helpers_work() {
        let mut state = DrawingViewState::new();
        assert_eq!(state.zoom, 1.0);
        assert_eq!(state.pan, [0.0, 0.0]);
        assert!(!state.include_section);

        state.zoom_in();
        assert!(state.zoom > 1.0);
        for _ in 0..30 {
            state.zoom_in();
        }
        assert!(state.zoom <= MAX_ZOOM);

        for _ in 0..40 {
            state.zoom_out();
        }
        assert!(state.zoom >= MIN_ZOOM);

        state.pan_by(24.0, -12.0);
        assert_eq!(state.pan, [24.0, -12.0]);

        state.toggle_section();
        assert!(state.include_section);

        state.reset_view();
        assert_eq!(state.zoom, 1.0);
        assert_eq!(state.pan, [0.0, 0.0]);
    }

    #[test]
    fn drawing_for_session_caches_and_rebuilds_on_section_or_revision_change() {
        let mut session = Session::new();
        session
            .create_body(20.0, 10.0, 3.0, 6.0, Some("xy".to_owned()), None)
            .unwrap();
        let mut state = DrawingViewState::new();

        let drawing_no_sec = state.drawing_for_session(&session).clone();
        assert!(drawing_no_sec.section.is_none());
        assert!(!drawing_no_sec.sheet.front.is_empty());
        assert!(!drawing_no_sec.sheet.top.is_empty());
        assert!(!drawing_no_sec.sheet.right.is_empty());
        assert!(!drawing_no_sec.sheet.iso.is_empty());

        state.toggle_section();
        let drawing_with_sec = state.drawing_for_session(&session).clone();
        assert!(drawing_with_sec.section.is_some());
    }

    #[test]
    fn drawing_view_gdt_overlay_expands_bounds_and_formats_tolerances() {
        let mut session = Session::new();
        session
            .create_body(30.0, 20.0, 4.0, 4.0, Some("xy".to_owned()), None)
            .unwrap();
        let mut state = DrawingViewState::new();
        let mut overlay = DrawingGdtOverlay::default();
        overlay
            .front
            .dimension_tolerances
            .push((0, DimensionalTolerance::Symmetric(0.05)));
        overlay
            .front
            .feature_control_frames
            .push(FeatureControlFrame {
                characteristic: GdtCharacteristic::Perpendicularity,
                diameter_zone: false,
                tolerance: 0.05,
                datums: vec!["A".to_owned()],
                anchor: [15.0, 0.0],
                frame_pos: [22.0, 6.0],
            });
        overlay.front.datums.push(DatumSymbol {
            label: "A".to_owned(),
            anchor: [0.0, -4.0],
            tag_pos: [0.0, -10.0],
        });
        state.set_gdt_overlay(overlay);
        let drawing = state.drawing_for_session(&session).clone();
        let (min_u, max_u, min_v, max_v) = projection_bounds_with_annotations(
            &drawing.sheet.front,
            Some(&drawing.front_annotations),
            Some(&state.gdt_overlay.front),
        );
        assert!(max_u >= 34.0);
        assert!(min_v <= -14.0);
        assert!(min_u <= drawing.sheet.front.bounds_min[0]);
        assert!(max_v >= drawing.sheet.front.bounds_max[1]);
        state.clear_gdt_overlay();
        assert!(state.gdt_overlay.is_empty());
    }
}
