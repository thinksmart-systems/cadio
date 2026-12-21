use super::*;

/// Rendering backend selector for `view.capture`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptureBackend {
    /// Use GPU rendering when available and fall back to pure-Rust software rendering.
    #[default]
    Auto,
    /// Pure-Rust deterministic zero-GPU software rasterizer.
    Software,
    /// Require the GPU rendering adapter.
    Gpu,
}

/// Camera view preset for `view.capture`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptureView {
    #[default]
    Current,
    Front,
    Back,
    Right,
    Left,
    Top,
    Iso,
    Quad,
}

impl CaptureView {
    fn to_software_view(self) -> cadio_viewer::SoftwareView {
        match self {
            Self::Current => cadio_viewer::SoftwareView::Current,
            Self::Front => cadio_viewer::SoftwareView::Front,
            Self::Back => cadio_viewer::SoftwareView::Back,
            Self::Right => cadio_viewer::SoftwareView::Right,
            Self::Left => cadio_viewer::SoftwareView::Left,
            Self::Top => cadio_viewer::SoftwareView::Top,
            Self::Iso => cadio_viewer::SoftwareView::Iso,
            Self::Quad => cadio_viewer::SoftwareView::Quad,
        }
    }
}

/// Viewport rendering mode name for `view.render_mode` and `view.capture`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RenderModeName {
    Interactive,
    #[serde(alias = "rt")]
    StudioRt,
}

impl RenderModeName {
    fn to_render_mode(self) -> cadio_viewer::RenderMode {
        match self {
            Self::Interactive => cadio_viewer::RenderMode::Interactive,
            Self::StudioRt => cadio_viewer::RenderMode::StudioRt,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderModeParams {
    /// Rendering mode (`interactive`, `studio_rt`, or `rt`); absent toggles between modes.
    #[serde(default)]
    pub mode: Option<RenderModeName>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RenderModeResult {
    pub mode: String,
    pub changed: bool,
}

/// What a picture of the viewport is asked for.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptureParams {
    /// Device pixels across. Between 16 and 4096: a picture nobody can look at is not a picture.
    #[serde(default = "capture_width")]
    #[schemars(title = "Width", range(min = 16, max = 4096))]
    pub width: u32,
    /// Device pixels down.
    #[serde(default = "capture_height")]
    #[schemars(title = "Height", range(min = 16, max = 4096))]
    pub height: u32,
    /// How many picture pixels to one requested pixel. `2.0` doubles both sides, which is how a caller
    /// asks for a sharper picture of the same framing.
    #[serde(default)]
    #[schemars(title = "Scale", range(min = 0.25, max = 4.0))]
    pub scale: Option<f32>,
    /// The colour beneath the model, as `[r, g, b]`. Absent means the sheet's own dark ground, so a
    /// picture handed to a client has an opaque background rather than transparency.
    #[serde(default)]
    pub background: Option<[u8; 3]>,
    /// Rendering backend (`auto`, `software`, or `gpu`). Defaults to `auto`.
    #[serde(default)]
    pub backend: Option<CaptureBackend>,
    /// Camera preset (`current`, `front`, `back`, `right`, `left`, `top`, `iso`, or `quad`).
    #[serde(default)]
    pub view: Option<CaptureView>,
    /// Optional rendering mode override (`interactive`, `studio_rt`, or `rt`).
    #[serde(default)]
    pub render_mode: Option<RenderModeName>,
    /// Samples per pixel for deterministic `studio_rt` / `rt` convergence (`1..=512`, default `16`).
    #[serde(default)]
    #[schemars(title = "SPP", range(min = 1, max = 512))]
    pub spp: Option<u32>,
}

fn capture_width() -> u32 {
    800
}

fn capture_height() -> u32 {
    600
}

/// One frame, as a result carries it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CaptureInfo {
    /// Base64 of a PNG. An MCP client receives it as an image block, not as this string.
    pub data: String,
    /// The image's media type, always `image/png`.
    pub mime: String,
    pub width: u32,
    pub height: u32,
}

/// Marquee selection mode: full containment (`window`) or intersect (`crossing`).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarqueeModeName {
    Window,
    Crossing,
}

/// Select every visible face or edge matched by a viewport rectangle.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoxSelectParams {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// Override containment direction (`window` vs `crossing`); inferred from drag direction if omitted.
    #[serde(default)]
    pub mode: Option<MarqueeModeName>,
    #[serde(default)]
    pub additive: bool,
}

/// Toggle or explicitly enable viewport left-drag marquee box selection mode.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoxSelectModeParams {
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IsolateInfo {
    pub isolated: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExplodeParams {
    /// Display-only radial assembly explode percentage (`0.0..=100.0`).
    #[serde(default)]
    pub factor: Option<f32>,
    /// Optional explicit explode HUD open state.
    #[serde(default)]
    pub open: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExplodeResult {
    pub factor: f32,
    pub open: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SectionInfo {
    pub enabled: bool,
    pub axis: String,
    pub offset: f32,
    pub flip: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CameraInfo {
    pub target: [f32; 3],
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewInfo {
    pub target: [f32; 3],
    /// Distance from the eye to the target, in world units.
    pub distance: f32,
    /// Orbit angles in radians.
    pub yaw: f32,
    pub pitch: f32,
    /// Projection mode (`perspective` or `orthographic`).
    pub projection: String,
    /// The viewport the host last painted, in logical window points.
    pub viewport: [f32; 2],
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrbitParams {
    /// Horizontal angle in radians; positive turns the model to the left.
    pub yaw: f32,
    /// Vertical angle in radians, clamped short of the poles.
    pub pitch: f32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PanParams {
    /// Pointer movement in logical window points, positive to the right.
    pub dx: f32,
    /// Pointer movement in logical window points, positive downwards.
    pub dy: f32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoomParams {
    /// Multiplies the eye distance; below one moves closer. Clamped to the range
    /// the camera can express.
    pub factor: f32,
    /// Optional viewport cursor x coordinate in logical window points for zoom-to-cursor.
    #[serde(default)]
    pub x: Option<f32>,
    /// Optional viewport cursor y coordinate in logical window points for zoom-to-cursor.
    #[serde(default)]
    pub y: Option<f32>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionName {
    Perspective,
    Orthographic,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectionParams {
    /// Target projection; absent toggles between perspective and orthographic.
    #[serde(default)]
    pub projection: Option<ProjectionName>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NormalToParams {
    /// Optional feature id carrying the planar face; absent uses selected planar face.
    #[serde(default)]
    pub entity: Option<String>,
    /// Optional face index within `entity`.
    #[serde(default)]
    pub index: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SectionParams {
    /// Enable or disable the section plane; when omitted and no other field is given, toggles.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// World axis normal (`x`, `y`, `z`).
    #[serde(default)]
    pub axis: Option<SectionAxis>,
    /// Position of the section plane along its active axis, in world units.
    #[serde(default)]
    pub offset: Option<f32>,
    /// Reverse which half-space is clipped away.
    #[serde(default)]
    pub flip: Option<bool>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MeasurePanelInfo {
    pub open: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewportMenuParams {
    /// Optional viewport x coordinate in window pixels.
    #[serde(default)]
    pub x: Option<f32>,
    /// Optional viewport y coordinate in window pixels.
    #[serde(default)]
    pub y: Option<f32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ViewportMenuInfo {
    pub open: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewName {
    Front,
    Top,
    Right,
    Iso,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NamedViewParams {
    pub name: ViewName,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PickFilterName {
    Faces,
    Edges,
    Both,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PickInfo {
    pub entity: String,
    /// `entity`, `face` or `edge`.
    pub kind: String,
    /// Scene index for a face or edge. Whole entities have no index.
    pub index: Option<usize>,
    /// Mean depth in world units; larger is farther.
    pub depth: f32,
}

/// One face, named by the entity it belongs to and its index there.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectFaceParams {
    pub entity: String,
    pub index: usize,
    #[serde(default)]
    pub additive: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectionInfo {
    /// `faces`, `edges` or `both`.
    pub filter: String,
    /// What the pointer is over, not yet committed.
    pub preselect: Option<PickInfo>,
    pub picks: Vec<PickInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointParams {
    /// Position in the viewport, in logical window points from its top-left corner.
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClickParams {
    /// Position in the viewport, in logical window points from its top-left corner.
    pub x: f32,
    pub y: f32,
    /// Shift-style click: add the pick, or remove it when already selected.
    pub additive: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoverEntityParams {
    /// The body to preselect. Absent clears the preselect.
    #[serde(default)]
    pub entity: Option<String>,
    /// Whether to add to the selection instead of replacing it.
    #[serde(default)]
    pub additive: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilterParams {
    pub filter: PickFilterName,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StyleName {
    Shaded,
    ShadedEdges,
    Wireframe,
    /// Translucent faces with every edge, including the ones a solid body hides.
    SeeThrough,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StyleParams {
    /// How the model is presented.
    pub style: StyleName,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StyleResult {
    /// The style the sheet now uses.
    pub style: String,
    /// What a pointer may pick while the sheet looks like this.
    pub pick_filter: String,
    /// Whether the style changed; setting the style it already had changes
    /// nothing.
    pub changed: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialParams {
    /// Viewport studio material preset or loaded PBR pack name (`clay`, `aluminum`, `slate`,
    /// `acrylic`, `brushed_aluminum`, `anodized_black`, `carbon_fiber`, `matte_abs`,
    /// `knurled_steel`, `rubber_grip`, or a custom loaded pack name).
    pub material: String,
    /// Optional entity id to assign the material to (omit to set the global viewport preset).
    #[serde(default)]
    pub entity: Option<String>,
    /// Optional local directory containing PBR texture maps (`albedo`, `normal`, `roughness`, `ao`)
    /// to load and register under `material` before applying it.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub pack_dir: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialResult {
    /// Active studio material preset after the call.
    pub material: String,
    /// Whether the material preset changed; selecting the active preset changes nothing.
    pub changed: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GridResult {
    /// Whether the sheet now draws its grid.
    pub grid: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EscapeResult {
    /// Whether a feature being built was dropped.
    pub cancelled: bool,
    /// Whether the escape was consumed; `false` means nothing was open.
    pub consumed: bool,
    pub selection: SelectionInfo,
}

fn pick_info(pick: &cadio_viewer::Pick) -> PickInfo {
    PickInfo {
        entity: pick.entity.to_string(),
        kind: pick.kind.as_str().to_owned(),
        index: (pick.kind != cadio_viewer::PickKind::Entity).then_some(pick.index),
        depth: pick.depth,
    }
}

fn filter_name(filter: cadio_viewer::PickFilter) -> &'static str {
    match filter {
        cadio_viewer::PickFilter::Faces => "faces",
        cadio_viewer::PickFilter::Edges => "edges",
        cadio_viewer::PickFilter::Both => "both",
    }
}

pub(super) fn selection_info(session: &Session) -> SelectionInfo {
    let selection = session.view().selection();
    SelectionInfo {
        filter: filter_name(selection.filter()).to_owned(),
        preselect: selection.preselect().map(pick_info),
        picks: selection.picks().iter().map(pick_info).collect(),
    }
}

pub(super) fn projection_label(projection: Projection) -> &'static str {
    match projection {
        Projection::Perspective => "perspective",
        Projection::Orthographic => "orthographic",
    }
}

pub(super) fn section_info(session: &Session) -> SectionInfo {
    let section = session.view().section();
    SectionInfo {
        enabled: section.enabled,
        axis: section.axis.as_str().to_owned(),
        offset: section.offset,
        flip: section.flip,
    }
}

fn view_info(session: &Session) -> ViewInfo {
    let view = session.view();
    let camera = view.camera();
    ViewInfo {
        target: [camera.target().x, camera.target().y, camera.target().z],
        distance: camera.distance(),
        yaw: camera.yaw(),
        pitch: camera.pitch(),
        projection: projection_label(camera.projection()).to_owned(),
        viewport: [view.viewport().width, view.viewport().height],
    }
}

pub(super) fn navigation(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, ViewInfo>(
            "view.fit",
            "Fit view to the model",
            "Fit",
            Group::Orient,
            Some("f"),
            |ctx, _| {
                let viewport = ctx.session.view().viewport();
                let Some(bounds) = ctx.session.scene_bounds() else {
                    return Err(CommandError::Refused(
                        "the document has no geometry to frame".to_owned(),
                    ));
                };
                ctx.session.view_mut().camera_mut().fit(bounds, viewport);
                Ok(view_info(ctx.session))
            },
        ),
        command::<OptionalFeatureIdParams, ViewInfo>(
            "view.zoom_feature",
            "Frame the camera onto a single feature's world bounds",
            "Zoom feature",
            Group::Orient,
            None,
            |ctx, params| {
                let id = match params.id {
                    Some(id) => id,
                    None => {
                        let selected = ctx.session.selected_feature_ids();
                        if selected.len() > 1 {
                            return Err(CommandError::Refused(
                                "select a single feature to zoom to".to_owned(),
                            ));
                        }
                        selected.into_iter().next().ok_or_else(|| {
                            CommandError::Refused(
                                "select a feature or pass `id` to zoom to".to_owned(),
                            )
                        })?
                    }
                };
                let Some(feature) = ctx.session.features().iter().find(|f| f.id == id) else {
                    return Err(CommandError::Refused(format!("no feature `{id}`")));
                };
                if !ctx.session.computed_features().iter().any(|f| f.id == id) {
                    return Err(CommandError::Refused(format!("`{id}` is rolled back")));
                }
                if !feature.geometry {
                    return Err(CommandError::Refused(format!(
                        "`{id}` has no geometry to frame"
                    )));
                }
                if feature.suppressed {
                    return Err(CommandError::Refused(format!("`{id}` is suppressed")));
                }
                if feature.hidden {
                    return Err(CommandError::Refused(format!("`{id}` is hidden")));
                }
                let Some(bounds) = ctx.session.entity_bounds(&id) else {
                    return Err(CommandError::Refused(format!(
                        "`{id}` has no visible geometry to frame"
                    )));
                };
                let viewport = ctx.session.view().viewport();
                ctx.session.view_mut().camera_mut().fit(bounds, viewport);
                Ok(view_info(ctx.session))
            },
        )
        .on_selection("id")
        .off_tile(),
        command::<OrbitParams, ViewInfo>(
            "view.orbit",
            "Orbit the view",
            "Orbit",
            Group::View,
            None,
            |ctx, params| {
                ctx.session
                    .view_mut()
                    .camera_mut()
                    .orbit(params.yaw, params.pitch);
                Ok(view_info(ctx.session))
            },
        )
        .off_tile(),
        command::<PanParams, ViewInfo>(
            "view.pan",
            "Pan the view",
            "Pan",
            Group::View,
            None,
            |ctx, params| {
                let viewport = ctx.session.view().viewport();
                ctx.session
                    .view_mut()
                    .camera_mut()
                    .pan(params.dx, params.dy, viewport);
                Ok(view_info(ctx.session))
            },
        )
        .off_tile(),
        command::<ZoomParams, ViewInfo>(
            "view.zoom",
            "Zoom the view",
            "Zoom",
            Group::View,
            None,
            |ctx, params| {
                let viewport = ctx.session.view().viewport();
                if let (Some(x), Some(y)) = (params.x, params.y) {
                    ctx.session.view_mut().camera_mut().dolly_at(
                        params.factor,
                        cadio_viewer::Point2::new(x, y),
                        viewport,
                    );
                } else {
                    ctx.session.view_mut().camera_mut().dolly(params.factor);
                }
                Ok(view_info(ctx.session))
            },
        )
        .off_tile(),
        command::<ProjectionParams, ViewInfo>(
            "view.projection",
            "Switch between perspective and orthographic projection",
            "Ortho",
            Group::Orient,
            Some("p"),
            |ctx, params| {
                let camera = ctx.session.view_mut().camera_mut();
                match params.projection {
                    Some(ProjectionName::Perspective) => {
                        camera.set_projection(Projection::Perspective)
                    }
                    Some(ProjectionName::Orthographic) => {
                        camera.set_projection(Projection::Orthographic)
                    }
                    None => {
                        camera.toggle_projection();
                    }
                }
                Ok(view_info(ctx.session))
            },
        ),
        command::<NormalToParams, ViewInfo>(
            "view.normal_to",
            "Align the view perpendicular to the selected planar face",
            "Normal",
            Group::Orient,
            None,
            |ctx, params| {
                let explicit = match (params.entity.as_deref(), params.index) {
                    (Some(entity), Some(index)) => Some((entity, index)),
                    (None, None) => None,
                    _ => {
                        return Err(CommandError::Refused(
                            "specify both entity and face index".to_owned(),
                        ));
                    }
                };
                let Some(frame) = ctx.session.selected_planar_face(explicit) else {
                    return Err(CommandError::Refused(
                        "select a planar face to look normal to".to_owned(),
                    ));
                };
                let target = cadio_viewer::Vec3::new(
                    frame.centroid.x as f32,
                    frame.centroid.y as f32,
                    frame.centroid.z as f32,
                );
                let normal = cadio_viewer::Vec3::new(
                    frame.normal.x as f32,
                    frame.normal.y as f32,
                    frame.normal.z as f32,
                );
                let viewport = ctx.session.view().viewport();
                if !ctx
                    .session
                    .view_mut()
                    .camera_mut()
                    .look_normal_to(target, normal)
                {
                    return Err(CommandError::Refused(
                        "selected face has a degenerate normal".to_owned(),
                    ));
                }
                if let Some(bounds) = ctx.session.scene_bounds() {
                    ctx.session.view_mut().camera_mut().fit(bounds, viewport);
                }
                Ok(view_info(ctx.session))
            },
        ),
        command::<SectionParams, SectionInfo>(
            "view.section",
            "Toggle or configure the live 3D section clipping plane",
            "Section",
            Group::Display,
            Some("x"),
            |ctx, params| {
                let mut section = ctx.session.view().section();
                let was_enabled = section.enabled;
                let prev_axis = section.axis;
                let all_none = params.enabled.is_none()
                    && params.axis.is_none()
                    && params.offset.is_none()
                    && params.flip.is_none();
                if all_none {
                    section.enabled = !section.enabled;
                } else {
                    if let Some(axis) = params.axis {
                        section.axis = axis;
                    }
                    if let Some(flip) = params.flip {
                        section.flip = flip;
                    }
                    if let Some(offset) = params.offset {
                        if !offset.is_finite() {
                            return Err(CommandError::Refused(
                                "section offset must be finite".to_owned(),
                            ));
                        }
                        section.offset = offset;
                    }
                    section.enabled = params.enabled.unwrap_or(true);
                }
                if section.enabled
                    && params.offset.is_none()
                    && (!was_enabled || section.axis != prev_axis)
                {
                    section.offset = ctx
                        .session
                        .scene_bounds()
                        .map(|bounds| match section.axis {
                            SectionAxis::X => (bounds.min.x + bounds.max.x) * 0.5,
                            SectionAxis::Y => (bounds.min.y + bounds.max.y) * 0.5,
                            SectionAxis::Z => (bounds.min.z + bounds.max.z) * 0.5,
                        })
                        .unwrap_or(0.0);
                }
                ctx.session.view_mut().set_section(section);
                Ok(section_info(ctx.session))
            },
        ),
        command::<NamedViewParams, ViewInfo>(
            "view.named",
            "Take a named view",
            "Views",
            Group::Orient,
            None,
            |ctx, params| {
                let view = match params.name {
                    ViewName::Front => NamedView::Front,
                    ViewName::Top => NamedView::Top,
                    ViewName::Right => NamedView::Right,
                    ViewName::Iso => NamedView::Iso,
                };
                ctx.session.view_mut().set_named_view(view);
                // A named view is a view *of the model*: the eye moves to the geometry's centre
                // and frames it. Without this the target stays wherever the last orbit or pan
                // left it, and a body off the screen centre shows its sides and a keystone —
                // which reads as a deformation of a shape that is being projected correctly.
                if let Some(bounds) = ctx.session.scene_bounds() {
                    let viewport = ctx.session.view().viewport();
                    ctx.session.view_mut().camera_mut().fit(bounds, viewport);
                }
                if std::env::var_os("CADIO_TRACE_VIEW").is_some() {
                    let camera = ctx.session.view().camera();
                    eprintln!(
                        "VIEW {view:?} yaw {:.4} pitch {:.4} distance {:.3} target {:?}",
                        camera.yaw(),
                        camera.pitch(),
                        camera.distance(),
                        camera.target()
                    );
                }
                Ok(view_info(ctx.session))
            },
        )
        .preset("Front", "name", "front")
        .preset("Top", "name", "top")
        .preset("Right", "name", "right")
        .preset("Iso", "name", "iso"),
        command::<NoParams, GridResult>(
            "view.toggle_grid",
            "Show or hide the grid",
            "Grid",
            Group::Display,
            None,
            |ctx, _| {
                let visible = !ctx.session.view().grid();
                ctx.session.view_mut().set_grid(visible);
                Ok(GridResult { grid: visible })
            },
        ),
        command::<StyleParams, StyleResult>(
            "view.style",
            "How the model is drawn",
            "Style",
            Group::Display,
            None,
            |ctx, params| {
                let style = match params.style {
                    StyleName::Shaded => DisplayStyle::Shaded,
                    StyleName::ShadedEdges => DisplayStyle::ShadedEdges,
                    StyleName::Wireframe => DisplayStyle::Wireframe,
                    StyleName::SeeThrough => DisplayStyle::SeeThrough,
                };
                let changed = ctx.session.view().display() != style;
                ctx.session.view_mut().set_display(style);
                Ok(StyleResult {
                    style: style.label().to_owned(),
                    pick_filter: filter_name(ctx.session.view().selection().filter()).to_owned(),
                    changed,
                })
            },
        )
        .preset("Shaded", "style", "shaded")
        .preset("Edges", "style", "shaded_edges")
        .preset("Wireframe", "style", "wireframe")
        .preset("See through", "style", "see_through"),
        command::<MaterialParams, MaterialResult>(
            "view.material",
            "Switch viewport studio material preset",
            "Material",
            Group::Display,
            None,
            |ctx, params| {
                let raw_name = params.material.trim().to_ascii_lowercase();
                if let Some(ref entity) = params.entity
                    && !cadio_model::document::is_valid_anchor_feature_id(entity)
                {
                    return Err(CommandError::InvalidParams(format!(
                        "invalid entity id `{entity}`"
                    )));
                }
                if params.pack_dir.is_none()
                    && matches!(raw_name.as_str(), "" | "default")
                    && let Some(entity) = params.entity
                {
                    let changed = ctx.session.set_entity_material(entity, None);
                    return Ok(MaterialResult {
                        material: ctx.session.view().material_name().to_owned(),
                        changed,
                    });
                }
                if let Some(ref pack_dir) = params.pack_dir {
                    let dir = std::path::PathBuf::from(pack_dir);
                    let pack = crate::gpu::load_pbr_pack_from_dir(
                        &dir,
                        (!raw_name.is_empty()).then_some(raw_name.as_str()),
                    )
                    .map_err(CommandError::InvalidParams)?;
                    let canonical = pack.name.clone();
                    if !cadio_model::document::is_valid_material_name(&canonical) {
                        return Err(CommandError::InvalidParams(format!(
                            "invalid material name `{canonical}` (use ASCII letters, digits, `_`, or `-`)"
                        )));
                    }
                    if MaterialPreset::parse(&canonical).is_some()
                        || crate::gpu::MaterialPreset::parse(&canonical).is_some()
                        || canonical == "default"
                    {
                        return Err(CommandError::InvalidParams(format!(
                            "cannot overwrite built-in material preset `{canonical}`"
                        )));
                    }
                    if !ctx.session.view().pbr_packs().contains_key(&canonical)
                        && ctx.session.view().pbr_packs().len()
                            >= crate::gpu::pbr::PBR_MAX_DYNAMIC_PACKS
                    {
                        return Err(CommandError::Refused(format!(
                            "PBR texture pack capacity ({}) reached",
                            crate::gpu::pbr::PBR_MAX_DYNAMIC_PACKS
                        )));
                    }
                    ctx.session
                        .view_mut()
                        .register_pbr_pack(canonical.clone(), std::sync::Arc::new(pack));
                    let changed = if let Some(entity) = params.entity {
                        ctx.session
                            .set_entity_material(entity, Some(canonical.clone()))
                    } else {
                        ctx.session
                            .view_mut()
                            .set_material_override(canonical.clone())
                    };
                    return Ok(MaterialResult {
                        material: canonical,
                        changed,
                    });
                }

                if let Some(preset) = MaterialPreset::parse(&raw_name) {
                    let label = preset.label().to_owned();
                    let changed = if let Some(entity) = params.entity {
                        ctx.session.set_entity_material(entity, Some(label.clone()))
                    } else {
                        ctx.session.view_mut().set_material(preset)
                    };
                    return Ok(MaterialResult {
                        material: label,
                        changed,
                    });
                }

                let override_name = crate::gpu::MaterialPreset::parse(&raw_name)
                    .map(|p| p.as_str().to_owned())
                    .or_else(|| {
                        ctx.session
                            .view()
                            .pbr_packs()
                            .contains_key(&raw_name)
                            .then_some(raw_name)
                    });
                if let Some(material) = override_name {
                    let changed = match params.entity {
                        Some(entity) => {
                            ctx.session.set_entity_material(entity, Some(material.clone()))
                        }
                        None => ctx.session.view_mut().set_material_override(material.clone()),
                    };
                    return Ok(MaterialResult { material, changed });
                }

                Err(CommandError::InvalidParams(format!(
                    "unknown material preset `{}`",
                    params.material
                )))
            },
        )
        .preset("Clay", "material", "clay")
        .preset("Aluminum", "material", "aluminum")
        .preset("Slate", "material", "slate")
        .preset("Acrylic", "material", "acrylic"),
        command::<RenderModeParams, RenderModeResult>(
            "view.render_mode",
            "Switch viewport between interactive rasterizer and Studio RT path tracer",
            "Render mode",
            Group::Display,
            None,
            |ctx, params| {
                let target = match params.mode {
                    Some(name) => name.to_render_mode(),
                    None => match ctx.session.view().render_mode() {
                        cadio_viewer::RenderMode::Interactive => cadio_viewer::RenderMode::StudioRt,
                        cadio_viewer::RenderMode::StudioRt => cadio_viewer::RenderMode::Interactive,
                    },
                };
                let changed = ctx.session.view_mut().set_render_mode(target);
                Ok(RenderModeResult {
                    mode: target.label().to_owned(),
                    changed,
                })
            },
        )
        .preset("Interactive", "mode", "interactive")
        .preset("Studio RT", "mode", "studio_rt"),
        command::<ExplodeParams, ExplodeResult>(
            "view.explode",
            "Set display-only radial assembly explode factor (0..=100%) or toggle the explode HUD",
            "Explode",
            Group::Display,
            None,
            |ctx, params| {
                if let Some(factor) = params.factor {
                    if !factor.is_finite() || !(0.0..=100.0).contains(&factor) {
                        return Err(CommandError::InvalidParams(format!(
                            "explode factor must be finite and within 0.0..=100.0, got {factor}"
                        )));
                    }
                    ctx.session.view_mut().set_explode(factor);
                }
                Ok(ExplodeResult {
                    factor: ctx.session.view().explode(),
                    open: params.open.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<FeatureIdParams, IsolateInfo>(
            "ui.isolate",
            "Isolate one geometry feature in the viewport without mutating document visibility",
            "Isolate",
            Group::View,
            None,
            |ctx, params| {
                let Some(feature) = ctx
                    .session
                    .features()
                    .iter()
                    .find(|feature| feature.id == params.id)
                else {
                    return Err(CommandError::Refused(format!("no feature `{}`", params.id)));
                };
                if !ctx
                    .session
                    .computed_features()
                    .iter()
                    .any(|f| f.id == params.id)
                {
                    return Err(CommandError::Refused(format!(
                        "`{}` is rolled back and cannot be isolated",
                        params.id
                    )));
                }
                if !feature.geometry {
                    return Err(CommandError::Refused(format!(
                        "`{}` has no geometry to isolate",
                        params.id
                    )));
                }
                if feature.suppressed {
                    return Err(CommandError::Refused(format!(
                        "`{}` is suppressed and cannot be isolated",
                        params.id
                    )));
                }
                ctx.session.view_mut().set_isolated(Some(params.id.clone()));
                Ok(IsolateInfo {
                    isolated: ctx.session.view().isolated().map(str::to_owned),
                })
            },
        )
        .off_tile(),
        command::<NoParams, IsolateInfo>(
            "ui.unisolate",
            "Exit isolate mode and restore prior feature visibility",
            "Unisolate",
            Group::View,
            None,
            |ctx, _| {
                ctx.session.view_mut().set_isolated(None);
                Ok(IsolateInfo { isolated: None })
            },
        )
        .off_tile(),
        // A display mode a person can reach without a menu: the presets are click targets, and a
        // keyboard is what a person has when their hand is not on the pointer.
        command::<NoParams, StyleResult>(
            "view.style_next",
            "Cycle shaded, edges, wireframe, see-through",
            "Style",
            Group::Display,
            // A display mode is a view, not geometry, and one key is enough: `v` cycles
            // shaded, edges, wireframe and see-through. (`shift-d` worked once and then did
            // not — a single letter that can be pressed repeatedly is the honest binding.)
            Some("v"),
            |ctx, _| {
                let next = match ctx.session.view().display() {
                    DisplayStyle::Shaded => DisplayStyle::ShadedEdges,
                    DisplayStyle::ShadedEdges => DisplayStyle::Wireframe,
                    DisplayStyle::Wireframe => DisplayStyle::SeeThrough,
                    DisplayStyle::SeeThrough => DisplayStyle::Shaded,
                };
                let changed = ctx.session.view().display() != next;
                ctx.session.view_mut().set_display(next);
                Ok(StyleResult {
                    changed,
                    style: next.label().to_owned(),
                    pick_filter: match next.pick_filter() {
                        cadio_viewer::PickFilter::Faces => "faces".to_owned(),
                        cadio_viewer::PickFilter::Edges => "edges".to_owned(),
                        cadio_viewer::PickFilter::Both => "both".to_owned(),
                    },
                })
            },
        )
        .off_tile(),
    ]);
}

pub(super) fn selection(commands: &mut Vec<Command>) {
    commands.extend([
        command::<PointParams, SelectionInfo>(
            "select.hover",
            "Preselect what the pointer is over",
            "Hover",
            Group::View,
            None,
            |ctx, params| {
                let pick = ctx.session.pick_at(params.x, params.y);
                ctx.session.view_mut().selection_mut().hover(pick);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<ClickParams, SelectionInfo>(
            "select.at",
            "Select what the pointer is over",
            "Select",
            Group::View,
            None,
            |ctx, params| {
                let pick = ctx.session.pick_at(params.x, params.y);
                let selection = ctx.session.view_mut().selection_mut();
                selection.hover(pick);
                selection.click(params.additive);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<HoverEntityParams, SelectionInfo>(
            "select.hover_entity",
            "Preselect a body by name",
            "Preselect",
            Group::View,
            None,
            |ctx, params| {
                let pick = params
                    .entity
                    .as_deref()
                    .and_then(|id| ctx.session.pick_entity(id));
                ctx.session.view_mut().selection_mut().hover(pick);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<HoverEntityParams, SelectionInfo>(
            "select.entity",
            "Select a body by name",
            "Select body",
            Group::View,
            None,
            |ctx, params| {
                // Selecting by identity rather than by pixel: a caller that knows
                // what it wants should not have to compute screen coordinates.
                let pick = params
                    .entity
                    .as_deref()
                    .and_then(|id| ctx.session.select_by_id(id));
                let selection = ctx.session.view_mut().selection_mut();
                selection.hover(pick);
                selection.click(params.additive.unwrap_or(false));
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<NoParams, SelectionInfo>(
            "select.next",
            "Select the next body",
            "Next body",
            Group::View,
            Some("tab"),
            |ctx, _| {
                // Cycling is how a keyboard reaches a body at all: without it,
                // choosing one needs the pointer to land on its geometry.
                let features = ctx.session.features();
                let current = ctx.session.selected_feature_id().map(str::to_owned);
                let next = features
                    .iter()
                    .map(|feature| feature.id.clone())
                    .skip_while(|id| current.as_deref() != Some(id.as_str()))
                    .nth(usize::from(current.is_some()))
                    .or_else(|| features.first().map(|feature| feature.id.clone()));
                let pick = next.as_deref().and_then(|id| ctx.session.pick_entity(id));
                let selection = ctx.session.view_mut().selection_mut();
                selection.hover(pick);
                selection.click(false);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<SelectFaceParams, SelectionInfo>(
            "select.hover_face",
            "Preselect one face by identity",
            "Preselect face",
            Group::View,
            None,
            |ctx, params| {
                // Hovering and clicking take the same answer from the identity pass, so what
                // is highlighted is what a click would select.
                ctx.session.select_face(&params.entity, params.index);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<SelectFaceParams, SelectionInfo>(
            "select.face",
            "Select one face by identity",
            "Select face",
            Group::View,
            None,
            |ctx, params| {
                // The GPU's identity pass answers with an entity and a face; the selection
                // takes a pick, so the shell hands the answer over here.
                ctx.session.select_face(&params.entity, params.index);
                let selection = ctx.session.view_mut().selection_mut();
                selection.click(params.additive);
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<NoParams, SelectionInfo>(
            "select.clear",
            "Clear the selection",
            "Clear",
            Group::View,
            None,
            |ctx, _| {
                let selection = ctx.session.view_mut().selection_mut();
                selection.hover(None);
                selection.click(false);
                Ok(selection_info(ctx.session))
            },
        ),
        command::<NoParams, EscapeResult>(
            "ui.escape",
            "Back out of what is open",
            "Back",
            Group::View,
            Some("escape"),
            |ctx, _| {
                // Escape backs out of the innermost thing: the feature being
                // built, then the selection under the pointer, then the picks.
                let cancelled = ctx.session.cancel_pending();
                let consumed = if cancelled {
                    true
                } else {
                    ctx.session.view_mut().selection_mut().escape()
                };
                Ok(EscapeResult {
                    cancelled,
                    consumed,
                    selection: selection_info(ctx.session),
                })
            },
        ),
        command::<FilterParams, SelectionInfo>(
            "select.filter",
            "Restrict picking to faces or edges",
            "Filter",
            Group::View,
            None,
            |ctx, params| {
                let filter = match params.filter {
                    PickFilterName::Faces => PickFilter::Faces,
                    PickFilterName::Edges => PickFilter::Edges,
                    PickFilterName::Both => PickFilter::Both,
                };
                ctx.session.view_mut().selection_mut().set_filter(filter);
                Ok(selection_info(ctx.session))
            },
        )
        .preset("All", "filter", "both")
        .preset("Faces", "filter", "faces")
        .preset("Edges", "filter", "edges"),
        command::<BoxSelectParams, SelectionInfo>(
            "select.box",
            "Select visible geometry inside or crossing a viewport rectangle",
            "Box select",
            Group::View,
            None,
            |ctx, params| {
                if !params.x0.is_finite()
                    || !params.y0.is_finite()
                    || !params.x1.is_finite()
                    || !params.y1.is_finite()
                {
                    return Err(CommandError::InvalidParams(
                        "marquee rectangle coordinates must be finite numbers".to_owned(),
                    ));
                }
                let mode = params.mode.map(|m| match m {
                    MarqueeModeName::Window => cadio_viewer::MarqueeMode::Window,
                    MarqueeModeName::Crossing => cadio_viewer::MarqueeMode::Crossing,
                });
                ctx.session.box_select(
                    params.x0,
                    params.y0,
                    params.x1,
                    params.y1,
                    mode,
                    params.additive,
                );
                Ok(selection_info(ctx.session))
            },
        )
        .off_tile(),
        command::<BoxSelectModeParams, ToggleInfo>(
            "select.box_mode",
            "Toggle viewport Window/Crossing marquee drag selection mode",
            "Box",
            Group::View,
            Some("w"),
            |_, params| {
                Ok(ToggleInfo {
                    open: params.enabled.unwrap_or(true),
                })
            },
        ),
    ]);
}

pub(super) fn capture(commands: &mut Vec<Command>) {
    commands.push(
        // Off the ribbon: a sweep needs an outline and a path, so it is not something a tile can
        // run on its own. The palette and a caller reach it, and the refusal names what to draw.
        // A picture of the viewport, rendered by this process rather than captured from the screen:
        // the session asks for one through the snapshot's hook, so this module names no graphics API.
        command::<CaptureParams, CaptureInfo>(
            "view.capture",
            "A picture of what the viewport shows, rendered by this process",
            "Capture",
            Group::View,
            None,
            |ctx, params| {
                let scale = params.scale.unwrap_or(1.0).clamp(0.25, 4.0);
                let width = ((params.width as f32 * scale).round() as u32).clamp(16, 4096);
                let height = ((params.height as f32 * scale).round() as u32).clamp(16, 4096);
                let background = params.background.unwrap_or([18, 18, 20]);
                let backend = params.backend.unwrap_or(CaptureBackend::Auto);
                let requested_view = params.view.unwrap_or(CaptureView::Current);
                let software_view = requested_view.to_software_view();

                let scene = ctx.session.scene();
                let viewport = cadio_viewer::Viewport::new(width as f32, height as f32);
                let mut camera = *ctx.session.view().camera();
                match requested_view {
                    CaptureView::Current | CaptureView::Quad => {}
                    CaptureView::Front => {
                        camera.set_projection(Projection::Orthographic);
                        camera.set_named_view(NamedView::Front);
                    }
                    CaptureView::Back => {
                        camera.set_projection(Projection::Orthographic);
                        camera.set_orbit(std::f32::consts::PI, 0.0);
                    }
                    CaptureView::Right => {
                        camera.set_projection(Projection::Orthographic);
                        camera.set_named_view(NamedView::Right);
                    }
                    CaptureView::Left => {
                        camera.set_projection(Projection::Orthographic);
                        camera.set_orbit(3.0 * std::f32::consts::FRAC_PI_2, 0.0);
                    }
                    CaptureView::Top => {
                        camera.set_projection(Projection::Orthographic);
                        camera.set_named_view(NamedView::Top);
                    }
                    CaptureView::Iso => {
                        camera.set_projection(Projection::Perspective);
                        camera.set_named_view(NamedView::Iso);
                    }
                }
                // A session no window has painted has a camera nobody framed — a default one sits
                // *inside* a twenty-millimetre body, so every face is behind the eye and the picture
                // is the background. A windowed session states the size it painted, and there the
                // capture is exactly what that viewport shows.
                let painted = ctx.session.view().viewport();
                let framed = painted.width > 1.0 && painted.height > 1.0;
                if let Some(bounds) = ctx.session.scene_bounds()
                    && (requested_view != CaptureView::Current
                        || !framed
                        || !crate::session::camera_shows(&camera, bounds, viewport))
                {
                    camera.fit(bounds, viewport);
                }
                let view = ctx.session.view();
                let section = view.section();
                let style = crate::session::CaptureStyle {
                    display: view.display(),
                    material: view.material(),
                    material_override: view.material_override().map(str::to_owned),
                    entity_materials: ctx.session.entity_materials().clone(),
                    pbr_packs: view.pbr_packs().clone(),
                    unit_scale_mm: ctx.session.unit().millimetres_per_unit() as f32,
                    section_plane: section.clip_plane_equation(),
                    ground_shadow: view.display().paints_faces()
                        && !view.display().see_through()
                        && !section.enabled,
                    dark_theme: match ctx.ui.theme {
                        "dark" => Some(true),
                        "light" => Some(false),
                        _ => None,
                    },
                    render_mode: params
                        .render_mode
                        .map(RenderModeName::to_render_mode)
                        .unwrap_or_else(|| view.render_mode()),
                    spp: params.spp.unwrap_or(16).clamp(1, 512),
                };

                let capture = match backend {
                    CaptureBackend::Software => crate::session::software_capture(
                        &scene,
                        &camera,
                        width,
                        height,
                        background,
                        software_view,
                        style,
                    )
                    .ok_or_else(|| {
                        CommandError::Refused(format!(
                            "software renderer could not render {width} by {height}"
                        ))
                    })?,
                    CaptureBackend::Gpu => {
                        if requested_view == CaptureView::Quad {
                            return Err(CommandError::Refused(
                                "`view: \"quad\"` requires `backend: \"software\"` or `\"auto\"`"
                                    .to_owned(),
                            ));
                        }
                        let render = ctx.ui.capture.ok_or_else(|| {
                            CommandError::Refused(
                                "this build cannot render a GPU picture: no capture hook was provided"
                                    .to_owned(),
                            )
                        })?;
                        crate::session::with_capture_style(style, || {
                            render(&scene, &camera, width, height, background)
                        })
                        .ok_or_else(|| {
                            CommandError::Refused(format!(
                                "no GPU adapter here can render {width} by {height}; try `backend: \"software\"`"
                            ))
                        })?
                    }
                    CaptureBackend::Auto => {
                        if requested_view == CaptureView::Quad {
                            crate::session::software_capture(
                                &scene,
                                &camera,
                                width,
                                height,
                                background,
                                software_view,
                                style,
                            )
                            .ok_or_else(|| {
                                CommandError::Refused(format!(
                                    "software renderer could not render {width} by {height}"
                                ))
                            })?
                        } else if let Some(render) = ctx.ui.capture
                            && let Some(gpu_cap) = crate::session::with_capture_style(style.clone(), || {
                                render(&scene, &camera, width, height, background)
                            })
                        {
                            gpu_cap
                        } else {
                            crate::session::software_capture(
                                &scene,
                                &camera,
                                width,
                                height,
                                background,
                                software_view,
                                style,
                            )
                            .ok_or_else(|| {
                                CommandError::Refused(format!(
                                    "no adapter here can render {width} by {height}; ask for a smaller picture"
                                ))
                            })?
                        }
                    }
                };
                Ok(CaptureInfo {
                    data: crate::session::base64(&capture.png),
                    mime: "image/png".to_owned(),
                    width: capture.width,
                    height: capture.height,
                })
            },
        )
        .off_tile(),
    );
}
