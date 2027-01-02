use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct HandleInfo {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// The command the control runs, or nothing when it is furniture.
    pub command: Option<String>,
    /// The parameters that control would send, so a caller presses it exactly
    /// as a click would.
    pub params: Option<serde_json::Value>,
    /// Whether the control can be pressed right now.
    pub enabled: bool,
}

/// One rendered frame, in the renderer's own bytes.
///
/// The command layer never renders: it asks the process for a picture through this type, so the
/// session keeps no dependency on a graphics API and `just ui-layering` keeps passing.
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    /// PNG bytes.
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Whether this camera puts any part of `bounds` inside the viewport.
///
/// A capture that shows nothing is a picture of the background, and an agent that asks for a picture
/// wants the model: when the camera has never been framed (a headless session has no window to frame
/// it), the capture frames it first.
pub fn camera_shows(
    camera: &cadio_viewer::CameraState,
    bounds: cadio_viewer::Bounds,
    viewport: cadio_viewer::Viewport,
) -> bool {
    let (min, max) = (bounds.min, bounds.max);
    let mut corners = Vec::with_capacity(8);
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                corners.push(cadio_viewer::Vec3::new(x, y, z));
            }
        }
    }
    let (width, height) = (viewport.width, viewport.height);
    corners.iter().any(|corner| {
        camera
            .project(*corner, viewport)
            .map(|projected| {
                projected.depth > 0.0
                    && projected.screen.x >= 0.0
                    && projected.screen.y >= 0.0
                    && projected.screen.x <= width
                    && projected.screen.y <= height
            })
            .unwrap_or(false)
    })
}

/// Base64 of bytes, for the one place a result must carry a picture as text.
///
/// Hand-rolled because the alternative is a dependency for twenty lines, and the alphabet is fixed by
/// RFC 4648.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let three = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let packed = (u32::from(three[0]) << 16) | (u32::from(three[1]) << 8) | u32::from(three[2]);
        out.push(ALPHABET[(packed >> 18) as usize & 63] as char);
        out.push(ALPHABET[(packed >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(packed >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[packed as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// How a process renders one frame of what the session describes.
pub type CaptureFn = fn(
    &[cadio_viewer::SceneEntity],
    &cadio_viewer::CameraState,
    u32,
    u32,
    [u8; 3],
) -> Option<Capture>;

/// How a process renders one frustum-culled, shared-definition instanced frame.
pub type InstancedCaptureFn = fn(
    &cadio_viewer::InstancedScene,
    &cadio_viewer::CameraState,
    u32,
    u32,
    [u8; 3],
) -> Option<Capture>;

/// Render a deterministic zero-GPU software preview frame and encode it as PNG.
pub fn software_capture(
    scene: &[cadio_viewer::SceneEntity],
    camera: &cadio_viewer::CameraState,
    width: u32,
    height: u32,
    background: [u8; 3],
    view: cadio_viewer::SoftwareView,
    style: CaptureStyle,
) -> Option<Capture> {
    let options = cadio_viewer::SoftwareRenderOptions {
        width,
        height,
        background,
        view,
        draw_faces: style.display.paints_faces(),
        draw_edges: style.display.paints_edges(),
        section_plane: style.section_plane,
        see_through: style.display.see_through(),
        ..cadio_viewer::SoftwareRenderOptions::default()
    };
    let rendered = cadio_viewer::render_scene(scene, camera, options)?;
    let image = image::RgbaImage::from_raw(rendered.width, rendered.height, rendered.rgba)?;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(Capture {
        png,
        width: rendered.width,
        height: rendered.height,
    })
}

/// Studio rendering options active during a `view.capture` call.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptureStyle {
    pub display: DisplayStyle,
    pub material: MaterialPreset,
    pub material_override: Option<String>,
    pub entity_materials: std::collections::BTreeMap<String, String>,
    pub pbr_packs: std::collections::BTreeMap<String, super::LoadedPbrPack>,
    pub unit_scale_mm: f32,
    pub section_plane: [f32; 4],
    pub ground_shadow: bool,
    pub dark_theme: Option<bool>,
    pub render_mode: cadio_viewer::RenderMode,
    pub spp: u32,
}

impl Default for CaptureStyle {
    fn default() -> Self {
        Self {
            display: DisplayStyle::default(),
            material: MaterialPreset::default(),
            material_override: None,
            entity_materials: std::collections::BTreeMap::new(),
            pbr_packs: std::collections::BTreeMap::new(),
            unit_scale_mm: 1.0,
            section_plane: [0.0; 4],
            ground_shadow: true,
            dark_theme: None,
            render_mode: cadio_viewer::RenderMode::Interactive,
            spp: 16,
        }
    }
}

// The legacy capture hook accepts flattened display geometry. Keep the matching
// local definitions and occurrence placements in the same scoped request as style.
pub(crate) type CaptureInstances = std::sync::Arc<crate::gpu::pathtrace_instancing::RtScene>;
type CaptureInput = (CaptureStyle, Option<CaptureInstances>);

std::thread_local! {
    static CAPTURE_INPUT: std::cell::RefCell<Option<CaptureInput>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` with `style` scoped as the active headless `view.capture` configuration on this thread.
pub fn with_capture_style<R>(style: CaptureStyle, f: impl FnOnce() -> R) -> R {
    with_capture_input(style, None, f)
}

pub(crate) fn with_capture_input<R>(
    style: CaptureStyle,
    instances: Option<CaptureInstances>,
    f: impl FnOnce() -> R,
) -> R {
    struct Reset(Option<CaptureInput>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CAPTURE_INPUT.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let previous = CAPTURE_INPUT.with(|slot| slot.borrow_mut().replace((style, instances)));
    let _reset = Reset(previous);
    f()
}

/// Active [`CaptureStyle`] for the in-progress `view.capture` call on this thread, if any.
pub fn active_capture_style() -> Option<CaptureStyle> {
    CAPTURE_INPUT.with(|slot| slot.borrow().as_ref().map(|(style, _)| style.clone()))
}

pub(crate) fn active_capture_instances() -> Option<CaptureInstances> {
    CAPTURE_INPUT.with(|slot| slot.borrow().as_ref()?.1.clone())
}

/// Interface state at the moment of a call. Read-only for commands, and empty in
/// a headless session, which is what makes observation testable without a window.
///
/// Not `PartialEq`: it carries the process's capture hook, and two function pointers compare by
/// address, which is not a meaningful answer to "are these the same interface state".
#[derive(Clone, Debug, Default)]
pub struct UiSnapshot {
    pub theme: &'static str,
    pub handles: Vec<HandleInfo>,
    /// Where the viewport was painted, in logical window points, as `[x, y, width, height]`.
    pub viewport: Option<[f32; 4]>,
    /// The camera the view commands move, so an observer can read back the view.
    pub camera: Option<CameraView>,
    /// Whether the sheet draws its grid.
    pub grid: bool,
    /// How the sheet presents the model.
    pub display: DisplayStyle,
    /// Whether the document text is open beside the model.
    pub text_open: bool,
    /// What the text pane currently holds. A command that runs the pane's text
    /// reads it here, so the pane and the command cannot disagree about the
    /// source.
    pub text_source: String,
    /// Whether the bill of materials is open beside the model.
    pub bom_open: bool,
    /// Whether the version comparison is open beside the model.
    pub diff_open: bool,
    /// Whether the agent journal is open beside the model.
    pub agent_open: bool,
    /// Whether the floating B-Rep measure readout is open.
    pub measure_open: bool,
    /// What the agent channel is doing: whether it is listening, what it has carried. A window fills
    /// this from its own channel; a headless session has none, and says so.
    pub agent: crate::agent::AgentState,
    /// How this process renders a frame, when it can. A plain function pointer rather than a closure,
    /// so the snapshot stays `Clone`, `Debug` and `PartialEq` and a headless host can point at the
    /// same renderer a window does.
    pub capture: Option<CaptureFn>,
    /// Instanced capture hook used for large-assembly [`crate::session::streaming_cache::StreamingSessionCache`] frames.
    pub capture_instanced: Option<InstancedCaptureFn>,
    /// Active or latest background document rebuild progress reported by `observe.ui`.
    pub rebuild: Option<RebuildProgress>,
    /// Whether viewport Pin-to-Agent annotation mode is active.
    pub pin_mode: bool,
    /// Active GPU-picked topology face target awaiting a user comment in Pin mode.
    pub active_pin: Option<crate::agent::PinTarget>,
    /// Structured viewport pin annotations dispatched to the Agent channel.
    pub pin_annotations: Vec<crate::agent::PinAnnotation>,
}

/// The camera as an observer sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub target: [f32; 3],
    pub distance: f32,
    /// Orbit angles in radians.
    pub yaw: f32,
    pub pitch: f32,
}
