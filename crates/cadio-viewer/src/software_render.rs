//! Deterministic zero-GPU software preview rasterizer.
//!
//! Renders [`SceneEntity`] collections directly to RGBA pixel buffers in pure safe Rust,
//! with zero graphics-API or windowing dependencies. Supports single orthographic/isometric
//! views (`front`, `back`, `right`, `left`, `top`, `iso`, `current`) and 2x2 `quad` studio
//! contact sheets with view-space Z-buffering and depth-occluded B-Rep feature edges.

use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::LazyLock;

use crate::EntityId;
use crate::camera::{CameraState, NamedView, Projection, Viewport};
use crate::frame::{SceneBand, SceneEntity};
use crate::maths::{self, Bounds, Vec3};

/// Subpixel fixed-point snapping factor (1/16 pixel).
const SUBPIXEL_SCALE: f32 = 16.0;
const SUBPIXEL_HALF: i64 = 8;
/// Near-pole pitch limit matching `camera.rs`.
const TOP_PITCH: f32 = FRAC_PI_2 - 1e-3;

/// Camera view preset for software preview rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoftwareView {
    /// Use the caller's existing camera orientation and projection.
    #[default]
    Current,
    Front,
    Back,
    Right,
    Left,
    Top,
    Iso,
    /// 2x2 studio contact sheet: Front (TL), Right (TR), Top (BL), Iso (BR).
    Quad,
}

impl SoftwareView {
    /// Parse a canonical view name (`current`, `front`, `back`, `right`, `left`, `top`, `iso`, `quad`).
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "current" => Some(Self::Current),
            "front" => Some(Self::Front),
            "back" => Some(Self::Back),
            "right" => Some(Self::Right),
            "left" => Some(Self::Left),
            "top" => Some(Self::Top),
            "iso" => Some(Self::Iso),
            "quad" => Some(Self::Quad),
            _ => None,
        }
    }

    /// Canonical lowercase name of this view.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Front => "front",
            Self::Back => "back",
            Self::Right => "right",
            Self::Left => "left",
            Self::Top => "top",
            Self::Iso => "iso",
            Self::Quad => "quad",
        }
    }
}

/// Configuration for [`render_scene`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftwareRenderOptions {
    pub width: u32,
    pub height: u32,
    pub background: [u8; 3],
    pub view: SoftwareView,
    pub draw_faces: bool,
    pub draw_edges: bool,
    pub surface_color: [u8; 3],
    pub edge_color: [u8; 3],
    /// Optional 3D section clip plane `[nx, ny, nz, d]`: points with `dot(p, n) + d > 0`
    /// are clipped away (matching the GPU viewport convention). Disabled when `n == [0, 0, 0]`.
    pub section_plane: [f32; 4],
    /// Ghosted translucent face rendering that keeps internal/back edges visible.
    pub see_through: bool,
}

impl Default for SoftwareRenderOptions {
    fn default() -> Self {
        Self {
            width: 512,
            height: 512,
            background: [24, 26, 30],
            view: SoftwareView::Current,
            draw_faces: true,
            draw_edges: true,
            surface_color: [186, 194, 206],
            edge_color: [26, 30, 38],
            section_plane: [0.0; 4],
            see_through: false,
        }
    }
}

/// Per-entity, per-face, and per-edge visual overrides for interactive software rendering.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SoftwareStyleOverrides {
    /// Leave pixels without geometry fully transparent (`[0, 0, 0, 0]`) instead of filling with
    /// [`SoftwareRenderOptions::background`], letting an underlying viewport grid shine through.
    pub transparent_background: bool,
    /// Per-entity surface color overrides (`entity_id -> sRGB`).
    pub entity_colors: BTreeMap<EntityId, [u8; 3]>,
    /// Per-face surface color overrides (`(entity_id, face_index) -> sRGB`), taking precedence
    /// over [`Self::entity_colors`].
    pub face_colors: BTreeMap<(EntityId, usize), [u8; 3]>,
    /// Per-edge color overrides (`(entity_id, edge_index) -> sRGB`), rendered with crisp 2px
    /// depth-tested emphasis when present.
    pub edge_colors: BTreeMap<(EntityId, usize), [u8; 3]>,
    /// Per-entity default edge color overrides (`entity_id -> sRGB`), used when an edge has
    /// no entry in [`Self::edge_colors`].
    pub entity_edge_colors: BTreeMap<EntityId, [u8; 3]>,
}

/// Rendered RGBA8 image produced by [`render_scene`] or [`render_scene_styled`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoftwareImage {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA8 pixels (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

impl SoftwareImage {
    /// Read the RGBA pixel at `(x, y)`, or `None` if out of bounds.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        Some([
            self.rgba[idx],
            self.rgba[idx + 1],
            self.rgba[idx + 2],
            self.rgba[idx + 3],
        ])
    }
}

/// Axis-aligned world bounds of all visible entities in `scene`.
pub fn scene_bounds(scene: &[SceneEntity]) -> Option<Bounds> {
    let mut combined: Option<Bounds> = None;
    for entity in scene.iter().filter(|e| e.visible) {
        if let Some(bounds) = entity.bounds() {
            combined = Some(match combined {
                None => bounds,
                Some(acc) => acc.union(bounds),
            });
        }
    }
    combined
}

/// Render `scene` with pure-Rust software rasterization.
///
/// Returns `None` when `width` or `height` is zero.
pub fn render_scene(
    scene: &[SceneEntity],
    camera: &CameraState,
    options: SoftwareRenderOptions,
) -> Option<SoftwareImage> {
    render_scene_styled(scene, camera, options, None)
}

/// Render `scene` with pure-Rust software rasterization and optional per-entity/face/edge
/// style overrides (selection accent, diagnostics, transparent background).
///
/// Returns `None` when `width` or `height` is zero.
pub fn render_scene_styled(
    scene: &[SceneEntity],
    camera: &CameraState,
    options: SoftwareRenderOptions,
    styles: Option<&SoftwareStyleOverrides>,
) -> Option<SoftwareImage> {
    if options.width == 0 || options.height == 0 {
        return None;
    }
    let bounds = scene_bounds(scene);

    if options.view == SoftwareView::Quad {
        return render_quad(scene, camera, bounds, options, styles);
    }

    let viewport = Viewport::new(options.width as f32, options.height as f32);
    let view_camera = prepare_camera(*camera, options.view, bounds, viewport);
    Some(render_single(scene, &view_camera, bounds, options, styles))
}

fn render_quad(
    scene: &[SceneEntity],
    base_camera: &CameraState,
    bounds: Option<Bounds>,
    options: SoftwareRenderOptions,
    styles: Option<&SoftwareStyleOverrides>,
) -> Option<SoftwareImage> {
    let w = options.width;
    let h = options.height;
    let left_w = (w / 2).max(1);
    let right_w = w.saturating_sub(left_w).max(1);
    let top_h = (h / 2).max(1);
    let bottom_h = h.saturating_sub(top_h).max(1);

    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    if !styles.is_some_and(|s| s.transparent_background) {
        fill_background(&mut out, options.background);
    }

    let tiles = [
        (SoftwareView::Front, 0, 0, left_w, top_h),
        (SoftwareView::Right, left_w, 0, right_w, top_h),
        (SoftwareView::Top, 0, top_h, left_w, bottom_h),
        (SoftwareView::Iso, left_w, top_h, right_w, bottom_h),
    ];

    for (tile_view, ox, oy, tw, th) in tiles {
        if ox >= w || oy >= h {
            continue;
        }
        let tile_w = tw.min(w - ox);
        let tile_h = th.min(h - oy);
        let tile_opts = SoftwareRenderOptions {
            width: tile_w,
            height: tile_h,
            view: tile_view,
            ..options
        };
        let viewport = Viewport::new(tile_w as f32, tile_h as f32);
        let tile_cam = prepare_camera(*base_camera, tile_view, bounds, viewport);
        let tile = render_single(scene, &tile_cam, bounds, tile_opts, styles);
        blit(&mut out, w, &tile, ox, oy);
    }

    // Subtle 1px divider crosshair separating the four contact-sheet panels.
    let divider = divider_color(options.background);
    if left_w < w {
        for y in 0..h {
            set_pixel(&mut out, w, left_w, y, divider);
        }
    }
    if top_h < h {
        for x in 0..w {
            set_pixel(&mut out, w, x, top_h, divider);
        }
    }

    Some(SoftwareImage {
        width: w,
        height: h,
        rgba: out,
    })
}

fn prepare_camera(
    mut camera: CameraState,
    view: SoftwareView,
    bounds: Option<Bounds>,
    viewport: Viewport,
) -> CameraState {
    match view {
        SoftwareView::Current => {}
        SoftwareView::Front => {
            camera.set_projection(Projection::Orthographic);
            camera.set_named_view(NamedView::Front);
        }
        SoftwareView::Back => {
            camera.set_projection(Projection::Orthographic);
            camera.set_orbit(PI, 0.0);
        }
        SoftwareView::Right => {
            camera.set_projection(Projection::Orthographic);
            camera.set_named_view(NamedView::Right);
        }
        SoftwareView::Left => {
            camera.set_projection(Projection::Orthographic);
            camera.set_orbit(3.0 * FRAC_PI_2, 0.0);
        }
        SoftwareView::Top => {
            camera.set_projection(Projection::Orthographic);
            camera.set_orbit(0.0, TOP_PITCH);
        }
        SoftwareView::Iso => {
            camera.set_projection(Projection::Perspective);
            camera.set_named_view(NamedView::Iso);
        }
        SoftwareView::Quad => {}
    }

    if view != SoftwareView::Current
        && let Some(bounds) = bounds
    {
        camera.fit(bounds, viewport);
    }
    camera
}

#[derive(Clone, Copy, Debug)]
struct LightRig {
    eye_dir: Vec3,
    key_dir: Vec3,
    rim_dir: Vec3,
    cam_up: Vec3,
}

impl LightRig {
    fn from_camera(camera: &CameraState) -> Self {
        let (forward, right, up) = camera.basis();
        let eye_dir = (forward * -1.0)
            .normalize()
            .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
        let cam_right = right.normalize().unwrap_or(Vec3::new(1.0, 0.0, 0.0));
        let cam_up = up.normalize().unwrap_or(Vec3::new(0.0, 1.0, 0.0));
        let key_dir = (eye_dir * 0.72 + cam_right * 0.45 + cam_up * 0.52)
            .normalize()
            .unwrap_or(eye_dir);
        let rim_dir = (eye_dir * -0.25 - cam_right * 0.65 + cam_up * 0.70)
            .normalize()
            .unwrap_or(cam_up);
        Self {
            eye_dir,
            key_dir,
            rim_dir,
            cam_up,
        }
    }
}

#[derive(Clone, Copy)]
struct TranslucentFrag {
    depth: f32,
    color: [u8; 3],
    next: u32,
}

struct TranslucentBuffer {
    head: Vec<u32>,
    nodes: Vec<TranslucentFrag>,
}

impl TranslucentBuffer {
    fn new(pixel_count: usize) -> Self {
        Self {
            head: vec![u32::MAX; pixel_count],
            nodes: Vec::new(),
        }
    }

    #[inline]
    fn push(&mut self, idx: usize, depth: f32, color: [u8; 3]) {
        if let Ok(node_idx) = u32::try_from(self.nodes.len()) {
            let next = self.head[idx];
            self.nodes.push(TranslucentFrag { depth, color, next });
            self.head[idx] = node_idx;
        }
    }

    fn resolve_into(&self, rgba: &mut [u8], alpha: f32) {
        let mut scratch: Vec<(f32, [u8; 3])> = Vec::with_capacity(8);
        for (idx, &first) in self.head.iter().enumerate() {
            if first == u32::MAX {
                continue;
            }
            scratch.clear();
            let mut cur = first;
            while cur != u32::MAX {
                let node = self.nodes[cur as usize];
                scratch.push((node.depth, node.color));
                cur = node.next;
            }
            // Back-to-front depth sort with deterministic color tie-break so translucent
            // compositing is invariant to scene submission order.
            scratch.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let dst = &mut rgba[idx * 4..idx * 4 + 4];
            for &(_, color) in &scratch {
                blend_over(dst, color, alpha);
            }
        }
    }
}

fn render_single(
    scene: &[SceneEntity],
    camera: &CameraState,
    bounds: Option<Bounds>,
    options: SoftwareRenderOptions,
    styles: Option<&SoftwareStyleOverrides>,
) -> SoftwareImage {
    let w = options.width as usize;
    let h = options.height as usize;
    let mut rgba = vec![0u8; w * h * 4];
    if !styles.is_some_and(|s| s.transparent_background) {
        fill_background(&mut rgba, options.background);
    }
    let mut zbuf = vec![f32::INFINITY; w * h];
    let mut translucent = options.see_through.then(|| TranslucentBuffer::new(w * h));

    let viewport = Viewport::new(options.width as f32, options.height as f32);
    let diag = bounds
        .map(|b| (b.max - b.min).length())
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(10.0);
    let default_linear = srgb_to_linear_rgb(options.surface_color);
    let is_ortho = camera.projection() == Projection::Orthographic;
    let light = LightRig::from_camera(camera);

    let section_active = {
        let sp = options.section_plane;
        sp[0] * sp[0] + sp[1] * sp[1] + sp[2] * sp[2] > 1e-12
    };

    if options.draw_faces {
        let mut triangles = Vec::new();
        let mut clipped = Vec::new();
        let mut cap_winding = if section_active {
            vec![0i32; w * h]
        } else {
            Vec::new()
        };
        let has_face_overrides = styles.is_some_and(|s| !s.face_colors.is_empty());
        for entity in scene.iter().filter(|e| e.visible) {
            triangles.clear();
            collect_entity_triangles(entity, camera, viewport, &mut triangles);
            let entity_linear = styles
                .and_then(|s| s.entity_colors.get(&entity.id).copied())
                .map(srgb_to_linear_rgb)
                .unwrap_or(default_linear);
            let mut cached_face: Option<(usize, [f32; 3])> = None;
            if section_active && entity.closed {
                cap_winding.fill(0);
            }
            for tri in &triangles {
                let tri_linear = if has_face_overrides {
                    if let Some((fi, lin)) = cached_face
                        && fi == tri.face_index
                    {
                        lin
                    } else {
                        let lin = styles
                            .and_then(|s| s.face_colors.get(&(entity.id.clone(), tri.face_index)))
                            .copied()
                            .map(srgb_to_linear_rgb)
                            .unwrap_or(entity_linear);
                        cached_face = Some((tri.face_index, lin));
                        lin
                    }
                } else {
                    entity_linear
                };
                if section_active {
                    clipped.clear();
                    clip_triangle_to_section(*tri, options.section_plane, &mut clipped);
                    for ctri in &clipped {
                        if entity.closed {
                            accumulate_section_winding(
                                ctri,
                                camera,
                                viewport,
                                is_ortho,
                                &mut cap_winding,
                                options.width,
                                options.height,
                            );
                        }
                        rasterize_triangle(
                            ctri,
                            entity.closed,
                            camera,
                            viewport,
                            is_ortho,
                            light,
                            tri_linear,
                            &mut rgba,
                            &mut zbuf,
                            translucent.as_mut(),
                            options.width,
                            options.height,
                        );
                    }
                } else {
                    rasterize_triangle(
                        tri,
                        entity.closed,
                        camera,
                        viewport,
                        is_ortho,
                        light,
                        tri_linear,
                        &mut rgba,
                        &mut zbuf,
                        translucent.as_mut(),
                        options.width,
                        options.height,
                    );
                }
            }
            if section_active && entity.closed {
                fill_section_cap(
                    &cap_winding,
                    options.section_plane,
                    camera,
                    viewport,
                    light,
                    entity_linear,
                    &mut rgba,
                    &mut zbuf,
                    translucent.as_mut(),
                    options.width,
                    options.height,
                );
            }
        }
        if let Some(buf) = translucent.as_ref() {
            buf.resolve_into(&mut rgba, 0.35);
        }
    }

    if options.draw_edges {
        // Scale-invariant view-space depth bias keeps front B-Rep edges crisp while
        // keeping back/hidden edges strictly occluded by closer faces.
        let depth_bias = (diag * 2.5e-3).max(1e-4);
        let has_edge_overrides = styles.is_some_and(|s| !s.edge_colors.is_empty());
        for entity in scene.iter().filter(|e| e.visible) {
            let entity_edge_color = styles
                .and_then(|s| s.entity_edge_colors.get(&entity.id).copied())
                .unwrap_or(options.edge_color);
            for (edge_index, curve) in entity.edges.iter().enumerate() {
                let explicit = if has_edge_overrides {
                    styles
                        .and_then(|s| s.edge_colors.get(&(entity.id.clone(), edge_index)).copied())
                } else {
                    None
                };
                let (color, emphasized) = match explicit {
                    Some(c) => (c, true),
                    None => (entity_edge_color, false),
                };
                let points = curve.sampled(camera, viewport);
                for pair in points.windows(2) {
                    let seg = if section_active {
                        clip_segment_to_section(pair[0], pair[1], options.section_plane)
                    } else {
                        Some((pair[0], pair[1]))
                    };
                    if let Some((a, b)) = seg {
                        rasterize_edge(
                            a,
                            b,
                            camera,
                            viewport,
                            is_ortho,
                            depth_bias,
                            color,
                            emphasized,
                            &mut rgba,
                            &mut zbuf,
                            options.width,
                            options.height,
                        );
                    }
                }
            }
        }
    }

    SoftwareImage {
        width: options.width,
        height: options.height,
        rgba,
    }
}

#[derive(Clone, Copy, Debug)]
struct RenderTri {
    pos: [Vec3; 3],
    norm: [Vec3; 3],
    face_normal: Vec3,
    face_index: usize,
}

#[inline]
fn section_signed_distance(p: Vec3, plane: [f32; 4]) -> f32 {
    p.x * plane[0] + p.y * plane[1] + p.z * plane[2] + plane[3]
}

/// Clip a triangle against the section half-space `dot(p, n) + d <= 0` (matching GPU shader).
fn clip_triangle_to_section(tri: RenderTri, plane: [f32; 4], out: &mut Vec<RenderTri>) {
    let mut poly_pos = [Vec3::ZERO; 4];
    let mut poly_norm = [Vec3::ZERO; 4];
    let mut count = 0usize;

    for i in 0..3 {
        let j = (i + 1) % 3;
        let pi = tri.pos[i];
        let pj = tri.pos[j];
        let ni = tri.norm[i];
        let nj = tri.norm[j];
        let di = section_signed_distance(pi, plane);
        let dj = section_signed_distance(pj, plane);
        let in_i = di <= 0.0;
        let in_j = dj <= 0.0;

        if in_i {
            poly_pos[count] = pi;
            poly_norm[count] = ni;
            count += 1;
        }
        if in_i != in_j {
            let denom = di - dj;
            if denom.abs() > 1e-12 {
                let t = (di / denom).clamp(0.0, 1.0);
                poly_pos[count] = pi + (pj - pi) * t;
                poly_norm[count] = (ni + (nj - ni) * t).normalize().unwrap_or(tri.face_normal);
                count += 1;
            }
        }
    }

    if count >= 3 {
        out.push(RenderTri {
            pos: [poly_pos[0], poly_pos[1], poly_pos[2]],
            norm: [poly_norm[0], poly_norm[1], poly_norm[2]],
            face_normal: tri.face_normal,
            face_index: tri.face_index,
        });
    }
    if count == 4 {
        out.push(RenderTri {
            pos: [poly_pos[0], poly_pos[2], poly_pos[3]],
            norm: [poly_norm[0], poly_norm[2], poly_norm[3]],
            face_normal: tri.face_normal,
            face_index: tri.face_index,
        });
    }
}

/// Clip a 3D edge segment to the kept half-space `dot(p, n) + d <= 0`.
fn clip_segment_to_section(a: Vec3, b: Vec3, plane: [f32; 4]) -> Option<(Vec3, Vec3)> {
    let da = section_signed_distance(a, plane);
    let db = section_signed_distance(b, plane);
    match (da <= 0.0, db <= 0.0) {
        (true, true) => Some((a, b)),
        (false, false) => None,
        (true, false) => {
            let t = (da / (da - db)).clamp(0.0, 1.0);
            Some((a, a + (b - a) * t))
        }
        (false, true) => {
            let t = (da / (da - db)).clamp(0.0, 1.0);
            Some((a + (b - a) * t, b))
        }
    }
}

fn collect_entity_triangles(
    entity: &SceneEntity,
    camera: &CameraState,
    viewport: Viewport,
    out: &mut Vec<RenderTri>,
) {
    for (piece, ring) in entity.faces.iter().enumerate() {
        if ring.len() < 3 || !ring.iter().all(|p| p.is_finite()) {
            continue;
        }
        let face_index = entity.face_owners.get(piece).copied().unwrap_or(piece);
        let face_normal = entity
            .face_normals
            .get(piece)
            .copied()
            .and_then(Vec3::normalize)
            .or_else(|| maths::normal(ring))
            .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
        let axis = entity.face_axes.get(piece).copied().flatten();
        if ring.len() == 3 {
            let (p0, p1, p2) = (ring[0], ring[1], ring[2]);
            out.push(RenderTri {
                pos: [p0, p1, p2],
                norm: [
                    vertex_normal(p0, face_normal, axis),
                    vertex_normal(p1, face_normal, axis),
                    vertex_normal(p2, face_normal, axis),
                ],
                face_normal,
                face_index,
            });
            continue;
        }
        let indices = triangulate_polygon(ring, face_normal);
        for tri in indices.as_chunks::<3>().0 {
            let p0 = ring[tri[0]];
            let p1 = ring[tri[1]];
            let p2 = ring[tri[2]];
            let n0 = vertex_normal(p0, face_normal, axis);
            let n1 = vertex_normal(p1, face_normal, axis);
            let n2 = vertex_normal(p2, face_normal, axis);
            out.push(RenderTri {
                pos: [p0, p1, p2],
                norm: [n0, n1, n2],
                face_normal,
                face_index,
            });
        }
    }

    for (band_idx, band) in entity.bands.iter().enumerate() {
        let face_index = entity
            .band_owners
            .get(band_idx)
            .copied()
            .unwrap_or(band_idx);
        collect_band_triangles(band, face_index, camera, viewport, out);
    }
}

fn vertex_normal(point: Vec3, fallback: Vec3, axis: Option<(Vec3, Vec3)>) -> Vec3 {
    let Some((origin, dir)) = axis else {
        return fallback;
    };
    let Some(unit_dir) = dir.normalize() else {
        return fallback;
    };
    let rel = point - origin;
    let radial = rel - unit_dir * rel.dot(unit_dir);
    let Some(mut n) = radial.normalize() else {
        return fallback;
    };
    if n.dot(fallback) < 0.0 {
        n = n * -1.0;
    }
    n
}

fn collect_band_triangles(
    band: &SceneBand,
    face_index: usize,
    camera: &CameraState,
    viewport: Viewport,
    out: &mut Vec<RenderTri>,
) {
    if !band.low.is_finite()
        || !band.high.is_finite()
        || !band.normal.is_finite()
        || !band.low_radius.is_finite()
        || !band.high_radius.is_finite()
    {
        return;
    }
    // Interpolated analytic vertex normals stay smooth at silhouette chord density without
    // emitting 360 flat-shaded quads per full bolt hole.
    let segments = band.gpu_segments(camera, viewport).max(8);
    // Reuse `frame::basis_of` so `band.start` matches the exact angular basis of scene caps and edges.
    let (u, v) = crate::frame::basis_of(band.normal);
    let axis = (band.high - band.low).normalize().unwrap_or(band.normal);
    let slope_dr = band.high_radius - band.low_radius;
    let height = (band.high - band.low).length().max(1e-6);
    let sign = if band.outward { 1.0 } else { -1.0 };

    let point_and_normal = |angle: f32| -> (Vec3, Vec3, Vec3) {
        let radial = u * angle.cos() + v * angle.sin();
        let low_p = band.low + radial * band.low_radius;
        let high_p = band.high + radial * band.high_radius;
        // Outward normal for a frustum/cylinder wall.
        let n = (radial * height - axis * slope_dr)
            .normalize()
            .unwrap_or(radial)
            * sign;
        (low_p, high_p, n)
    };

    for i in 0..segments {
        let a0 = band.start + band.span * (i as f32) / (segments as f32);
        let a1 = band.start + band.span * ((i + 1) as f32) / (segments as f32);
        let (l0, h0, n0) = point_and_normal(a0);
        let (l1, h1, n1) = point_and_normal(a1);
        let mid_n = (n0 + n1).normalize().unwrap_or(n0);
        out.push(RenderTri {
            pos: [l0, l1, h1],
            norm: [n0, n1, n1],
            face_normal: mid_n,
            face_index,
        });
        out.push(RenderTri {
            pos: [l0, h1, h0],
            norm: [n0, n1, n0],
            face_normal: mid_n,
            face_index,
        });
    }
}

/// Deterministic ear-clipping triangulation for simple planar polygons (convex or concave),
/// falling back to a triangle fan if degenerate.
fn triangulate_polygon(ring: &[Vec3], normal: Vec3) -> Vec<usize> {
    let n = ring.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![0, 1, 2];
    }

    let (u, v) = ortho_basis(normal);
    let origin = ring[0];
    let pts2: Vec<[f32; 2]> = ring
        .iter()
        .map(|p| {
            let d = *p - origin;
            [d.dot(u), d.dot(v)]
        })
        .collect();

    // Compute signed 2D area to know winding direction.
    let mut area2 = 0.0f32;
    for i in 0..n {
        let a = pts2[i];
        let b = pts2[(i + 1) % n];
        area2 += a[0] * b[1] - b[0] * a[1];
    }
    let ccw = area2 >= 0.0;

    let mut avail: Vec<usize> = (0..n).collect();
    let mut tris = Vec::with_capacity((n - 2) * 3);
    let mut guard = n * n;

    while avail.len() > 3 && guard > 0 {
        guard -= 1;
        let len = avail.len();
        let mut clipped = false;
        for i in 0..len {
            let prev = avail[(i + len - 1) % len];
            let curr = avail[i];
            let next = avail[(i + 1) % len];
            let a = pts2[prev];
            let b = pts2[curr];
            let c = pts2[next];
            let cross = cross2(a, b, c);
            let convex = if ccw { cross > 1e-8 } else { cross < -1e-8 };
            if !convex {
                continue;
            }
            let mut contains_other = false;
            for &idx in &avail {
                if idx == prev || idx == curr || idx == next {
                    continue;
                }
                if point_in_tri_2d(pts2[idx], a, b, c, ccw) {
                    contains_other = true;
                    break;
                }
            }
            if !contains_other {
                tris.extend_from_slice(&[prev, curr, next]);
                avail.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }

    if avail.len() == 3 {
        tris.extend_from_slice(&[avail[0], avail[1], avail[2]]);
        return tris;
    }

    // Fallback fan triangulation for degenerate/collinear polygons.
    tris.clear();
    for i in 1..(n - 1) {
        tris.extend_from_slice(&[0, i, i + 1]);
    }
    tris
}

fn cross2(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn point_in_tri_2d(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2], ccw: bool) -> bool {
    let c0 = cross2(a, b, p);
    let c1 = cross2(b, c, p);
    let c2 = cross2(c, a, p);
    if ccw {
        c0 >= -1e-7 && c1 >= -1e-7 && c2 >= -1e-7
    } else {
        c0 <= 1e-7 && c1 <= 1e-7 && c2 <= 1e-7
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_triangle(
    tri: &RenderTri,
    closed: bool,
    camera: &CameraState,
    viewport: Viewport,
    is_ortho: bool,
    light: LightRig,
    base_linear: [f32; 3],
    rgba: &mut [u8],
    zbuf: &mut [f32],
    mut translucent: Option<&mut TranslucentBuffer>,
    width: u32,
    height: u32,
) {
    // Back-face culling for closed solids using exact world-space view direction.
    let center = (tri.pos[0] + tri.pos[1] + tri.pos[2]) * (1.0 / 3.0);
    let view_dir = camera.view_from(center);
    let facing = tri.face_normal.dot(view_dir);
    if closed && facing < -1e-6 {
        return;
    }
    let flip_normal = !closed && facing < 0.0;

    let (Some(p0), Some(p1), Some(p2)) = (
        camera.project(tri.pos[0], viewport),
        camera.project(tri.pos[1], viewport),
        camera.project(tri.pos[2], viewport),
    ) else {
        return;
    };

    if !is_ortho && (p0.depth <= 1e-5 || p1.depth <= 1e-5 || p2.depth <= 1e-5) {
        return;
    }

    let mut s = [
        [
            (p0.screen.x * SUBPIXEL_SCALE).round() as i64,
            (p0.screen.y * SUBPIXEL_SCALE).round() as i64,
        ],
        [
            (p1.screen.x * SUBPIXEL_SCALE).round() as i64,
            (p1.screen.y * SUBPIXEL_SCALE).round() as i64,
        ],
        [
            (p2.screen.x * SUBPIXEL_SCALE).round() as i64,
            (p2.screen.y * SUBPIXEL_SCALE).round() as i64,
        ],
    ];
    let mut depths = [p0.depth, p1.depth, p2.depth];
    let mut norms = if flip_normal {
        [tri.norm[0] * -1.0, tri.norm[1] * -1.0, tri.norm[2] * -1.0]
    } else {
        tri.norm
    };

    let mut area = edge_fn(s[0], s[1], s[2]);
    if area == 0 {
        return;
    }
    if area < 0 {
        s.swap(1, 2);
        depths.swap(1, 2);
        norms.swap(1, 2);
        area = -area;
    }

    let min_x = (s[0][0].min(s[1][0]).min(s[2][0]) >> 4).max(0) as u32;
    let max_x = ((s[0][0].max(s[1][0]).max(s[2][0]) + 15) >> 4).min(width as i64 - 1);
    let min_y = (s[0][1].min(s[1][1]).min(s[2][1]) >> 4).max(0) as u32;
    let max_y = ((s[0][1].max(s[1][1]).max(s[2][1]) + 15) >> 4).min(height as i64 - 1);
    if max_x < min_x as i64 || max_y < min_y as i64 {
        return;
    }
    let max_x = max_x as u32;
    let max_y = max_y as u32;

    // Top-left fill rule biases: shared edges never crack or double-draw.
    let bias0 = if is_top_left(s[1], s[2]) { 0 } else { -1 };
    let bias1 = if is_top_left(s[2], s[0]) { 0 } else { -1 };
    let bias2 = if is_top_left(s[0], s[1]) { 0 } else { -1 };

    let inv_area = 1.0 / (area as f32);
    let inv_d = if is_ortho {
        [1.0, 1.0, 1.0]
    } else {
        [1.0 / depths[0], 1.0 / depths[1], 1.0 / depths[2]]
    };

    // Precompute flat-triangle shade once when all three vertex normals agree (all planar CAD faces).
    let flat_color = (norms[0] == norms[1] && norms[1] == norms[2]).then(|| {
        let n = norms[0].normalize().unwrap_or(tri.face_normal);
        shade_pixel(n, light, base_linear)
    });

    // Incremental edge-function stepping (exact 1/16px fixed point, zero multiplies in inner loop).
    let start_p = [
        (min_x as i64) * 16 + SUBPIXEL_HALF,
        (min_y as i64) * 16 + SUBPIXEL_HALF,
    ];
    let mut row_w0 = edge_fn(s[1], s[2], start_p);
    let mut row_w1 = edge_fn(s[2], s[0], start_p);
    let mut row_w2 = edge_fn(s[0], s[1], start_p);
    let step_x0 = (s[2][1] - s[1][1]) * 16;
    let step_y0 = (s[1][0] - s[2][0]) * 16;
    let step_x1 = (s[0][1] - s[2][1]) * 16;
    let step_y1 = (s[2][0] - s[0][0]) * 16;
    let step_x2 = (s[1][1] - s[0][1]) * 16;
    let step_y2 = (s[0][0] - s[1][0]) * 16;

    let w_usize = width as usize;
    for py in min_y..=max_y {
        let mut w0 = row_w0;
        let mut w1 = row_w1;
        let mut w2 = row_w2;
        let row_offset = (py as usize) * w_usize;
        for px in min_x..=max_x {
            if w0 + bias0 >= 0 && w1 + bias1 >= 0 && w2 + bias2 >= 0 {
                let b0 = (w0 as f32) * inv_area;
                let b1 = (w1 as f32) * inv_area;
                let b2 = (w2 as f32) * inv_area;

                let (depth, q_weights) = if is_ortho {
                    (
                        b0 * depths[0] + b1 * depths[1] + b2 * depths[2],
                        [b0, b1, b2],
                    )
                } else {
                    let q0 = b0 * inv_d[0];
                    let q1 = b1 * inv_d[1];
                    let q2 = b2 * inv_d[2];
                    let denom = q0 + q1 + q2;
                    if denom <= 0.0 || !denom.is_finite() {
                        w0 += step_x0;
                        w1 += step_x1;
                        w2 += step_x2;
                        continue;
                    }
                    let depth = 1.0 / denom;
                    (depth, [q0 * depth, q1 * depth, q2 * depth])
                };

                let idx = row_offset + (px as usize);
                if let Some(buf) = translucent.as_deref_mut() {
                    let color = flat_color.unwrap_or_else(|| {
                        let n = (norms[0] * q_weights[0]
                            + norms[1] * q_weights[1]
                            + norms[2] * q_weights[2])
                            .normalize()
                            .unwrap_or(tri.face_normal);
                        shade_pixel(n, light, base_linear)
                    });
                    buf.push(idx, depth, color);
                } else if depth < zbuf[idx] {
                    zbuf[idx] = depth;
                    let color = flat_color.unwrap_or_else(|| {
                        let n = (norms[0] * q_weights[0]
                            + norms[1] * q_weights[1]
                            + norms[2] * q_weights[2])
                            .normalize()
                            .unwrap_or(tri.face_normal);
                        shade_pixel(n, light, base_linear)
                    });
                    let base = idx * 4;
                    rgba[base] = color[0];
                    rgba[base + 1] = color[1];
                    rgba[base + 2] = color[2];
                    rgba[base + 3] = 255;
                }
            }
            w0 += step_x0;
            w1 += step_x1;
            w2 += step_x2;
        }
        row_w0 += step_y0;
        row_w1 += step_y1;
        row_w2 += step_y2;
    }
}

/// Accumulate back-face (+1) minus front-face (-1) coverage for a clipped closed solid
/// so pixels where the section plane lies inside the solid can be capped.
fn accumulate_section_winding(
    tri: &RenderTri,
    camera: &CameraState,
    viewport: Viewport,
    is_ortho: bool,
    winding: &mut [i32],
    width: u32,
    height: u32,
) {
    let center = (tri.pos[0] + tri.pos[1] + tri.pos[2]) * (1.0 / 3.0);
    let view_dir = camera.view_from(center);
    let facing = tri.face_normal.dot(view_dir);
    if facing.abs() < 1e-6 {
        return;
    }
    let delta: i32 = if facing < 0.0 { 1 } else { -1 };

    let (Some(p0), Some(p1), Some(p2)) = (
        camera.project(tri.pos[0], viewport),
        camera.project(tri.pos[1], viewport),
        camera.project(tri.pos[2], viewport),
    ) else {
        return;
    };
    if !is_ortho && (p0.depth <= 1e-5 || p1.depth <= 1e-5 || p2.depth <= 1e-5) {
        return;
    }

    let mut s = [
        [
            (p0.screen.x * SUBPIXEL_SCALE).round() as i64,
            (p0.screen.y * SUBPIXEL_SCALE).round() as i64,
        ],
        [
            (p1.screen.x * SUBPIXEL_SCALE).round() as i64,
            (p1.screen.y * SUBPIXEL_SCALE).round() as i64,
        ],
        [
            (p2.screen.x * SUBPIXEL_SCALE).round() as i64,
            (p2.screen.y * SUBPIXEL_SCALE).round() as i64,
        ],
    ];
    let area = edge_fn(s[0], s[1], s[2]);
    if area == 0 {
        return;
    }
    if area < 0 {
        s.swap(1, 2);
    }

    let min_x = (s[0][0].min(s[1][0]).min(s[2][0]) >> 4).max(0) as u32;
    let max_x = ((s[0][0].max(s[1][0]).max(s[2][0]) + 15) >> 4).min(width as i64 - 1);
    let min_y = (s[0][1].min(s[1][1]).min(s[2][1]) >> 4).max(0) as u32;
    let max_y = ((s[0][1].max(s[1][1]).max(s[2][1]) + 15) >> 4).min(height as i64 - 1);
    if max_x < min_x as i64 || max_y < min_y as i64 {
        return;
    }

    let bias0 = if is_top_left(s[1], s[2]) { 0 } else { -1 };
    let bias1 = if is_top_left(s[2], s[0]) { 0 } else { -1 };
    let bias2 = if is_top_left(s[0], s[1]) { 0 } else { -1 };
    let w_usize = width as usize;

    for py in min_y..=(max_y as u32) {
        let sy = (py as i64) * 16 + SUBPIXEL_HALF;
        for px in min_x..=(max_x as u32) {
            let sx = (px as i64) * 16 + SUBPIXEL_HALF;
            let p = [sx, sy];
            if edge_fn(s[1], s[2], p) + bias0 >= 0
                && edge_fn(s[2], s[0], p) + bias1 >= 0
                && edge_fn(s[0], s[1], p) + bias2 >= 0
            {
                winding[(py as usize) * w_usize + (px as usize)] += delta;
            }
        }
    }
}

/// Shade exposed solid section-cap pixels where the clip plane lies inside a closed solid.
#[allow(clippy::too_many_arguments)]
fn fill_section_cap(
    winding: &[i32],
    plane: [f32; 4],
    camera: &CameraState,
    viewport: Viewport,
    light: LightRig,
    base_linear: [f32; 3],
    rgba: &mut [u8],
    zbuf: &mut [f32],
    mut translucent: Option<&mut TranslucentBuffer>,
    width: u32,
    height: u32,
) {
    let Some(cap_n) = Vec3::new(plane[0], plane[1], plane[2]).normalize() else {
        return;
    };
    if cap_n.dot(light.eye_dir) <= 1e-6 {
        return;
    }
    let cap_color = shade_pixel(cap_n, light, base_linear);
    let w_usize = width as usize;

    for py in 0..height {
        for px in 0..width {
            let idx = (py as usize) * w_usize + (px as usize);
            if winding[idx] <= 0 {
                continue;
            }
            let Some((ray_o, ray_d)) = camera.ray(
                crate::maths::Point2::new(px as f32 + 0.5, py as f32 + 0.5),
                viewport,
            ) else {
                continue;
            };
            let denom = ray_d.x * plane[0] + ray_d.y * plane[1] + ray_d.z * plane[2];
            if denom.abs() <= 1e-6 {
                continue;
            }
            let t =
                -(ray_o.x * plane[0] + ray_o.y * plane[1] + ray_o.z * plane[2] + plane[3]) / denom;
            let hit = ray_o + ray_d * t;
            let Some(proj) = camera.project(hit, viewport) else {
                continue;
            };
            if let Some(buf) = translucent.as_deref_mut() {
                buf.push(idx, proj.depth, cap_color);
            } else if proj.depth < zbuf[idx] {
                zbuf[idx] = proj.depth;
                let base = idx * 4;
                rgba[base] = cap_color[0];
                rgba[base + 1] = cap_color[1];
                rgba[base + 2] = cap_color[2];
                rgba[base + 3] = 255;
            }
        }
    }
}

/// Clip a 2D line segment in parameter `t ∈ [0, 1]` against `[0, width] × [0, height]`
/// (Liang-Barsky) so heavily zoomed-in edges never waste steps or drop pixels off-screen.
fn clip_screen_segment(
    x0: f32,
    y0: f32,
    dx: f32,
    dy: f32,
    width: f32,
    height: f32,
) -> Option<(f32, f32)> {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (p, q) in [
        (-dx, x0 + 1.0),
        (dx, width + 1.0 - x0),
        (-dy, y0 + 1.0),
        (dy, height + 1.0 - y0),
    ] {
        if p.abs() <= 1e-12 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            if r > t1 {
                return None;
            }
            t0 = t0.max(r);
        } else {
            if r < t0 {
                return None;
            }
            t1 = t1.min(r);
        }
    }
    Some((t0, t1))
}

#[allow(clippy::too_many_arguments)]
fn rasterize_edge(
    a: Vec3,
    b: Vec3,
    camera: &CameraState,
    viewport: Viewport,
    is_ortho: bool,
    depth_bias: f32,
    edge_color: [u8; 3],
    emphasized: bool,
    rgba: &mut [u8],
    zbuf: &mut [f32],
    width: u32,
    height: u32,
) {
    let (Some(pa), Some(pb)) = (camera.project(a, viewport), camera.project(b, viewport)) else {
        return;
    };
    if !is_ortho && (pa.depth <= 1e-5 || pb.depth <= 1e-5) {
        return;
    }

    let dx = pb.screen.x - pa.screen.x;
    let dy = pb.screen.y - pa.screen.y;
    let Some((t_start, t_end)) = clip_screen_segment(
        pa.screen.x,
        pa.screen.y,
        dx,
        dy,
        width as f32,
        height as f32,
    ) else {
        return;
    };
    let span_t = t_end - t_start;
    let clipped_dx = dx * span_t;
    let clipped_dy = dy * span_t;
    let steps = clipped_dx.abs().max(clipped_dy.abs()).ceil() as i32;
    let max_steps = (width + height) as i32 * 2;
    let steps = steps.clamp(1, max_steps);

    let inv_da = if is_ortho { 1.0 } else { 1.0 / pa.depth };
    let inv_db = if is_ortho { 1.0 } else { 1.0 / pb.depth };
    let w_usize = width as usize;
    let w_i32 = width as i32;
    let h_i32 = height as i32;

    for step in 0..=steps {
        let t = t_start + span_t * (step as f32) / (steps as f32);
        let x = (pa.screen.x + dx * t).floor() as i32;
        let y = (pa.screen.y + dy * t).floor() as i32;
        if x < 0 || y < 0 || x >= w_i32 || y >= h_i32 {
            continue;
        }
        let depth = if is_ortho {
            pa.depth + (pb.depth - pa.depth) * t
        } else {
            let inv_d = inv_da + (inv_db - inv_da) * t;
            if inv_d <= 0.0 || !inv_d.is_finite() {
                continue;
            }
            1.0 / inv_d
        };
        let idx = (y as usize) * w_usize + (x as usize);
        if depth - depth_bias <= zbuf[idx] {
            set_pixel(rgba, width, x as u32, y as u32, edge_color);
            if emphasized {
                for (ox, oy) in [(1, 0), (0, 1)] {
                    let (nx, ny) = (x + ox, y + oy);
                    if nx < w_i32 && ny < h_i32 {
                        let nidx = (ny as usize) * w_usize + (nx as usize);
                        if depth - depth_bias <= zbuf[nidx] {
                            set_pixel(rgba, width, nx as u32, ny as u32, edge_color);
                        }
                    }
                }
            }
        }
    }
}

/// Straight-alpha Porter-Duff `source-over` compositing into an RGBA8 pixel.
#[inline]
fn blend_over(dst: &mut [u8], src_rgb: [u8; 3], src_alpha: f32) {
    let (da, sa) = (f32::from(dst[3]) / 255.0, src_alpha.clamp(0.0, 1.0));
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    let (inv_out_a, dst_weight) = (1.0 / out_a, da * (1.0 - sa));
    for c in 0..3 {
        let blended = (f32::from(src_rgb[c]) * sa + f32::from(dst[c]) * dst_weight) * inv_out_a;
        dst[c] = blended.clamp(0.0, 255.0).round() as u8;
    }
    dst[3] = (out_a * 255.0).clamp(0.0, 255.0).round() as u8;
}

/// Signed double-area edge function in 1/16-pixel fixed point.
#[inline]
fn edge_fn(a: [i64; 2], b: [i64; 2], p: [i64; 2]) -> i64 {
    (p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])
}

/// Top-left edge predicate for `area > 0` triangles in Y-down screen coordinates.
#[inline]
fn is_top_left(a: [i64; 2], b: [i64; 2]) -> bool {
    (b[1] > a[1]) || (b[1] == a[1] && b[0] < a[0])
}

fn shade_pixel(n: Vec3, light: LightRig, base_linear: [f32; 3]) -> [u8; 3] {
    // Two-light hemisphere + key/rim studio shading in linear RGB.
    let hemi = n.dot(light.cam_up) * 0.5 + 0.5;
    let ambient = 0.24 + 0.20 * hemi;
    let key = n.dot(light.key_dir).max(0.0);
    let rim = n.dot(light.rim_dir).max(0.0);
    let half_vec = (light.key_dir + light.eye_dir)
        .normalize()
        .unwrap_or(light.eye_dir);
    let spec = n.dot(half_vec).max(0.0).powi(24) * 0.14;

    let diffuse = ambient + 0.62 * key + 0.18 * rim;
    let r = linear_to_srgb(base_linear[0] * diffuse + spec);
    let g = linear_to_srgb(base_linear[1] * diffuse + spec);
    let b = linear_to_srgb(base_linear[2] * diffuse + spec);
    [r, g, b]
}

fn ortho_basis(normal: Vec3) -> (Vec3, Vec3) {
    let n = normal.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let helper = if n.z.abs() < 0.9 {
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let u = helper
        .cross(n)
        .normalize()
        .unwrap_or(Vec3::new(1.0, 0.0, 0.0));
    let v = n.cross(u).normalize().unwrap_or(Vec3::new(0.0, 1.0, 0.0));
    (u, v)
}

fn srgb_to_linear_rgb(c: [u8; 3]) -> [f32; 3] {
    [
        srgb_channel_to_linear(c[0]),
        srgb_channel_to_linear(c[1]),
        srgb_channel_to_linear(c[2]),
    ]
}

fn srgb_channel_to_linear(v: u8) -> f32 {
    let s = f32::from(v) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

static LINEAR_TO_SRGB_LUT: LazyLock<[u8; 4097]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let c = (i as f32) / 4096.0;
        let s = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s.clamp(0.0, 1.0) * 255.0).round() as u8
    })
});

#[inline]
fn linear_to_srgb(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        return (c * 12.92 * 255.0).round() as u8;
    }
    let idx = (c * 4096.0).round() as usize;
    LINEAR_TO_SRGB_LUT[idx.min(4096)]
}

fn fill_background(rgba: &mut [u8], bg: [u8; 3]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        px[0] = bg[0];
        px[1] = bg[1];
        px[2] = bg[2];
        px[3] = 255;
    }
}

fn divider_color(bg: [u8; 3]) -> [u8; 3] {
    let lum = (u16::from(bg[0]) + u16::from(bg[1]) + u16::from(bg[2])) / 3;
    if lum < 128 {
        [
            bg[0].saturating_add(36),
            bg[1].saturating_add(36),
            bg[2].saturating_add(40),
        ]
    } else {
        [
            bg[0].saturating_sub(36),
            bg[1].saturating_sub(36),
            bg[2].saturating_sub(40),
        ]
    }
}

fn set_pixel(rgba: &mut [u8], width: u32, x: u32, y: u32, color: [u8; 3]) {
    let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
    rgba[idx] = color[0];
    rgba[idx + 1] = color[1];
    rgba[idx + 2] = color[2];
    rgba[idx + 3] = 255;
}

fn blit(dst: &mut [u8], dst_width: u32, src: &SoftwareImage, ox: u32, oy: u32) {
    let dst_w = dst_width as usize;
    let src_w = src.width as usize;
    for y in 0..(src.height as usize) {
        let src_row = y * src_w * 4;
        let dst_row = ((oy as usize + y) * dst_w + (ox as usize)) * 4;
        dst[dst_row..(dst_row + src_w * 4)]
            .copy_from_slice(&src.rgba[src_row..(src_row + src_w * 4)]);
    }
}

#[cfg(test)]
#[path = "software_render_tests.rs"]
mod tests;
