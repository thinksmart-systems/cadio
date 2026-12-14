//! Deterministic zero-GPU software preview rasterizer.
//!
//! Renders [`SceneEntity`] collections directly to RGBA pixel buffers in pure safe Rust,
//! with zero graphics-API or windowing dependencies. Supports single orthographic/isometric
//! views (`front`, `back`, `right`, `left`, `top`, `iso`, `current`) and 2x2 `quad` studio
//! contact sheets with view-space Z-buffering and depth-occluded B-Rep feature edges.

use std::f32::consts::{FRAC_PI_2, PI};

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
        }
    }
}

/// Rendered RGBA8 image produced by [`render_scene`].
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
    if options.width == 0 || options.height == 0 {
        return None;
    }
    let bounds = scene_bounds(scene);

    if options.view == SoftwareView::Quad {
        return render_quad(scene, camera, bounds, options);
    }

    let viewport = Viewport::new(options.width as f32, options.height as f32);
    let view_camera = prepare_camera(*camera, options.view, bounds, viewport);
    Some(render_single(scene, &view_camera, bounds, options))
}

fn render_quad(
    scene: &[SceneEntity],
    base_camera: &CameraState,
    bounds: Option<Bounds>,
    options: SoftwareRenderOptions,
) -> Option<SoftwareImage> {
    let w = options.width;
    let h = options.height;
    let left_w = (w / 2).max(1);
    let right_w = w.saturating_sub(left_w).max(1);
    let top_h = (h / 2).max(1);
    let bottom_h = h.saturating_sub(top_h).max(1);

    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    fill_background(&mut out, options.background);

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
        let tile = render_single(scene, &tile_cam, bounds, tile_opts);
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

fn render_single(
    scene: &[SceneEntity],
    camera: &CameraState,
    bounds: Option<Bounds>,
    options: SoftwareRenderOptions,
) -> SoftwareImage {
    let w = options.width as usize;
    let h = options.height as usize;
    let mut rgba = vec![0u8; w * h * 4];
    fill_background(&mut rgba, options.background);
    let mut zbuf = vec![f32::INFINITY; w * h];

    let viewport = Viewport::new(options.width as f32, options.height as f32);
    let diag = bounds
        .map(|b| (b.max - b.min).length())
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(10.0);
    let base_linear = srgb_to_linear_rgb(options.surface_color);
    let is_ortho = camera.projection() == Projection::Orthographic;

    let section_active = {
        let sp = options.section_plane;
        sp[0] * sp[0] + sp[1] * sp[1] + sp[2] * sp[2] > 1e-12
    };

    if options.draw_faces {
        let mut triangles = Vec::new();
        let mut clipped = Vec::new();
        for entity in scene.iter().filter(|e| e.visible) {
            triangles.clear();
            collect_entity_triangles(entity, camera, viewport, &mut triangles);
            for tri in &triangles {
                if section_active {
                    clipped.clear();
                    clip_triangle_to_section(*tri, options.section_plane, &mut clipped);
                    for ctri in &clipped {
                        rasterize_triangle(
                            ctri,
                            entity.closed,
                            camera,
                            viewport,
                            is_ortho,
                            base_linear,
                            &mut rgba,
                            &mut zbuf,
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
                        base_linear,
                        &mut rgba,
                        &mut zbuf,
                        options.width,
                        options.height,
                    );
                }
            }
        }
    }

    if options.draw_edges {
        // Scale-invariant view-space depth bias keeps front B-Rep edges crisp while
        // keeping back/hidden edges strictly occluded by closer faces.
        let depth_bias = (diag * 2.5e-3).max(1e-4);
        for entity in scene.iter().filter(|e| e.visible) {
            for curve in &entity.edges {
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
                            options.edge_color,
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
        });
    }
    if count == 4 {
        out.push(RenderTri {
            pos: [poly_pos[0], poly_pos[2], poly_pos[3]],
            norm: [poly_norm[0], poly_norm[2], poly_norm[3]],
            face_normal: tri.face_normal,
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
        let face_normal = entity
            .face_normals
            .get(piece)
            .copied()
            .and_then(Vec3::normalize)
            .or_else(|| maths::normal(ring))
            .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
        let axis = entity.face_axes.get(piece).copied().flatten();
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
            });
        }
    }

    for band in &entity.bands {
        collect_band_triangles(band, camera, viewport, out);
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
    let segments = band.segments(camera, viewport).max(8);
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
        });
        out.push(RenderTri {
            pos: [l0, h1, h0],
            norm: [n0, n1, n0],
            face_normal: mid_n,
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
    base_linear: [f32; 3],
    rgba: &mut [u8],
    zbuf: &mut [f32],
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

    // Camera-relative studio lighting basis (key, fill, rim) so every view is evenly legible.
    let eye_dir = view_dir.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let (cam_right, cam_up) = camera_light_basis(camera, eye_dir);
    let key_dir = (eye_dir * 0.72 + cam_right * 0.45 + cam_up * 0.52)
        .normalize()
        .unwrap_or(eye_dir);
    let rim_dir = (eye_dir * -0.25 - cam_right * 0.65 + cam_up * 0.70)
        .normalize()
        .unwrap_or(cam_up);

    let w_usize = width as usize;
    for py in min_y..=max_y {
        let sy = (py as i64) * 16 + SUBPIXEL_HALF;
        for px in min_x..=max_x {
            let sx = (px as i64) * 16 + SUBPIXEL_HALF;
            let p = [sx, sy];
            let w0 = edge_fn(s[1], s[2], p);
            let w1 = edge_fn(s[2], s[0], p);
            let w2 = edge_fn(s[0], s[1], p);
            if w0 + bias0 < 0 || w1 + bias1 < 0 || w2 + bias2 < 0 {
                continue;
            }
            let b0 = (w0 as f32) * inv_area;
            let b1 = (w1 as f32) * inv_area;
            let b2 = (w2 as f32) * inv_area;

            let (depth, n) = if is_ortho {
                let depth = b0 * depths[0] + b1 * depths[1] + b2 * depths[2];
                let n = (norms[0] * b0 + norms[1] * b1 + norms[2] * b2)
                    .normalize()
                    .unwrap_or(tri.face_normal);
                (depth, n)
            } else {
                let q0 = b0 * inv_d[0];
                let q1 = b1 * inv_d[1];
                let q2 = b2 * inv_d[2];
                let denom = q0 + q1 + q2;
                if denom <= 0.0 || !denom.is_finite() {
                    continue;
                }
                let depth = 1.0 / denom;
                let n =
                    (norms[0] * (q0 * depth) + norms[1] * (q1 * depth) + norms[2] * (q2 * depth))
                        .normalize()
                        .unwrap_or(tri.face_normal);
                (depth, n)
            };

            let idx = (py as usize) * w_usize + (px as usize);
            if depth < zbuf[idx] {
                zbuf[idx] = depth;
                let color = shade_pixel(n, eye_dir, key_dir, rim_dir, cam_up, base_linear);
                let base = idx * 4;
                rgba[base] = color[0];
                rgba[base + 1] = color[1];
                rgba[base + 2] = color[2];
                rgba[base + 3] = 255;
            }
        }
    }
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
    let steps = dx.abs().max(dy.abs()).ceil() as i32;
    let max_steps = (width + height) as i32 * 2;
    let steps = steps.clamp(1, max_steps);

    let inv_da = if is_ortho { 1.0 } else { 1.0 / pa.depth };
    let inv_db = if is_ortho { 1.0 } else { 1.0 / pb.depth };
    let w_usize = width as usize;

    for step in 0..=steps {
        let t = (step as f32) / (steps as f32);
        let x = (pa.screen.x + dx * t).floor() as i32;
        let y = (pa.screen.y + dy * t).floor() as i32;
        if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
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
            let base = idx * 4;
            rgba[base] = edge_color[0];
            rgba[base + 1] = edge_color[1];
            rgba[base + 2] = edge_color[2];
            rgba[base + 3] = 255;
        }
    }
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

fn shade_pixel(
    n: Vec3,
    eye_dir: Vec3,
    key_dir: Vec3,
    rim_dir: Vec3,
    cam_up: Vec3,
    base_linear: [f32; 3],
) -> [u8; 3] {
    // Two-light hemisphere + key/rim studio shading in linear RGB.
    let hemi = n.dot(cam_up) * 0.5 + 0.5;
    let ambient = 0.24 + 0.20 * hemi;
    let key = n.dot(key_dir).max(0.0);
    let rim = n.dot(rim_dir).max(0.0);
    let half_vec = (key_dir + eye_dir).normalize().unwrap_or(eye_dir);
    let spec = n.dot(half_vec).max(0.0).powi(24) * 0.14;

    let diffuse = ambient + 0.62 * key + 0.18 * rim;
    let r = linear_to_srgb(base_linear[0] * diffuse + spec);
    let g = linear_to_srgb(base_linear[1] * diffuse + spec);
    let b = linear_to_srgb(base_linear[2] * diffuse + spec);
    [r, g, b]
}

fn camera_light_basis(camera: &CameraState, eye_dir: Vec3) -> (Vec3, Vec3) {
    let world_up = if camera.z_up() {
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let right = world_up
        .cross(eye_dir)
        .normalize()
        .unwrap_or(Vec3::new(1.0, 0.0, 0.0));
    let up = eye_dir
        .cross(right)
        .normalize()
        .unwrap_or(Vec3::new(0.0, 1.0, 0.0));
    (right, up)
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

fn linear_to_srgb(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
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
mod tests {
    use super::*;
    use crate::EntityId;
    use crate::frame::{Emphasis, SceneCurve, wound_outward};

    fn unit_box_entity(min: Vec3, max: Vec3) -> SceneEntity {
        let p000 = Vec3::new(min.x, min.y, min.z);
        let p100 = Vec3::new(max.x, min.y, min.z);
        let p110 = Vec3::new(max.x, max.y, min.z);
        let p010 = Vec3::new(min.x, max.y, min.z);
        let p001 = Vec3::new(min.x, min.y, max.z);
        let p101 = Vec3::new(max.x, min.y, max.z);
        let p111 = Vec3::new(max.x, max.y, max.z);
        let p011 = Vec3::new(min.x, max.y, max.z);

        let raw_faces = [
            (vec![p000, p010, p110, p100], Vec3::new(0.0, 0.0, -1.0)),
            (vec![p001, p101, p111, p011], Vec3::new(0.0, 0.0, 1.0)),
            (vec![p000, p100, p101, p001], Vec3::new(0.0, -1.0, 0.0)),
            (vec![p010, p011, p111, p110], Vec3::new(0.0, 1.0, 0.0)),
            (vec![p000, p001, p011, p010], Vec3::new(-1.0, 0.0, 0.0)),
            (vec![p100, p110, p111, p101], Vec3::new(1.0, 0.0, 0.0)),
        ];
        let faces: Vec<Vec<Vec3>> = raw_faces
            .iter()
            .map(|(ring, n)| wound_outward(ring.clone(), *n))
            .collect();
        let face_normals: Vec<Vec3> = raw_faces.iter().map(|(_, n)| *n).collect();
        let line = |from: Vec3, to: Vec3| SceneCurve::Line { from, to };
        let edges = vec![
            line(p000, p100),
            line(p100, p110),
            line(p110, p010),
            line(p010, p000),
            line(p001, p101),
            line(p101, p111),
            line(p111, p011),
            line(p011, p001),
            line(p000, p001),
            line(p100, p101),
            line(p110, p111),
            line(p010, p011),
        ];

        SceneEntity {
            id: EntityId::new("box"),
            visible: true,
            emphasis: Emphasis::Normal,
            closed: true,
            faces,
            face_owners: (0..6).collect(),
            face_normals,
            face_axes: Vec::new(),
            edges,
            bands: Vec::new(),
            band_owners: Vec::new(),
            edge_owners: vec![0; 12],
        }
    }

    fn non_bg_bbox(img: &SoftwareImage, bg: [u8; 3]) -> Option<(u32, u32, u32, u32)> {
        let mut min_x = img.width;
        let mut min_y = img.height;
        let mut max_x = 0;
        let mut max_y = 0;
        let mut found = false;
        for y in 0..img.height {
            for x in 0..img.width {
                let px = img.pixel(x, y).expect("in bounds");
                if [px[0], px[1], px[2]] != bg {
                    found = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        found.then_some((min_x, min_y, max_x, max_y))
    }

    #[test]
    fn quad_and_single_views_are_deterministic_and_framed() {
        let entity = unit_box_entity(Vec3::new(0.0, 0.0, 0.0), Vec3::new(20.0, 10.0, 4.0));
        let mut camera = CameraState::default();
        camera.set_z_up(true);
        let opts = SoftwareRenderOptions {
            width: 256,
            height: 256,
            view: SoftwareView::Quad,
            ..Default::default()
        };

        let first =
            render_scene(std::slice::from_ref(&entity), &camera, opts).expect("render quad");
        let second =
            render_scene(std::slice::from_ref(&entity), &camera, opts).expect("render quad again");
        assert_eq!(first.width, 256);
        assert_eq!(first.height, 256);
        assert_eq!(first.rgba.len(), 256 * 256 * 4);
        assert_eq!(
            first.rgba, second.rgba,
            "repeated renders must be byte-identical"
        );

        // Every quadrant of the 2x2 contact sheet must contain non-background silhouette pixels.
        for (qx, qy) in [(0, 0), (128, 0), (0, 128), (128, 128)] {
            let mut lit = 0usize;
            for y in (qy + 4)..(qy + 124) {
                for x in (qx + 4)..(qx + 124) {
                    let px = first.pixel(x, y).expect("pixel");
                    if [px[0], px[1], px[2]] != opts.background {
                        lit += 1;
                    }
                }
            }
            assert!(
                lit > 100,
                "quadrant ({qx},{qy}) had too few silhouette pixels ({lit})"
            );
        }

        for view in [
            SoftwareView::Front,
            SoftwareView::Back,
            SoftwareView::Right,
            SoftwareView::Left,
            SoftwareView::Top,
            SoftwareView::Iso,
        ] {
            let img = render_scene(
                std::slice::from_ref(&entity),
                &camera,
                SoftwareRenderOptions {
                    width: 128,
                    height: 128,
                    view,
                    ..Default::default()
                },
            )
            .expect("render single view");
            let bbox = non_bg_bbox(&img, opts.background).expect("non-empty silhouette");
            assert!(bbox.2 > bbox.0 + 10 && bbox.3 > bbox.1 + 10);
        }
    }

    #[test]
    fn hidden_back_edge_is_occluded_by_front_face() {
        // Place a solid plate in front and a bright red edge strictly behind it.
        let mut front = unit_box_entity(Vec3::new(-10.0, -1.0, -10.0), Vec3::new(10.0, 1.0, 10.0));
        front.edges.clear();
        let hidden_edge_entity = SceneEntity {
            id: EntityId::new("hidden-edge"),
            visible: true,
            emphasis: Emphasis::Normal,
            closed: false,
            faces: Vec::new(),
            face_owners: Vec::new(),
            face_normals: Vec::new(),
            face_axes: Vec::new(),
            // Front camera with z_up=true looks from -Y toward +Y; y=+8 is strictly behind y=-1..+1.
            edges: vec![SceneCurve::Line {
                from: Vec3::new(-5.0, 8.0, 0.0),
                to: Vec3::new(5.0, 8.0, 0.0),
            }],
            bands: Vec::new(),
            band_owners: Vec::new(),
            edge_owners: vec![0],
        };

        let mut camera = CameraState::default();
        camera.set_z_up(true);
        let marker = [255, 0, 128];
        let img = render_scene(
            &[front, hidden_edge_entity],
            &camera,
            SoftwareRenderOptions {
                width: 128,
                height: 128,
                view: SoftwareView::Front,
                edge_color: marker,
                ..Default::default()
            },
        )
        .expect("render occlusion scene");

        let mut marker_pixels = 0usize;
        for y in 0..img.height {
            for x in 0..img.width {
                let px = img.pixel(x, y).expect("pixel");
                if [px[0], px[1], px[2]] == marker {
                    marker_pixels += 1;
                }
            }
        }
        assert_eq!(
            marker_pixels, 0,
            "edge behind the solid front plate must be occluded"
        );
    }

    #[test]
    fn section_plane_clips_geometry_beyond_half_space() {
        let entity = unit_box_entity(Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 10.0, 10.0));
        let mut camera = CameraState::default();
        camera.set_z_up(true);
        // Clip away everything with x > -1.0 (plane: +x + 1 > 0 -> entire box x in [0,10] clipped).
        let opts = SoftwareRenderOptions {
            width: 128,
            height: 128,
            view: SoftwareView::Iso,
            section_plane: [1.0, 0.0, 0.0, 1.0],
            ..Default::default()
        };
        let clipped =
            render_scene(std::slice::from_ref(&entity), &camera, opts).expect("render clipped box");
        assert!(
            non_bg_bbox(&clipped, opts.background).is_none(),
            "entire box in x=[0,10] must be clipped by x + 1 > 0"
        );
    }

    #[test]
    fn partial_band_uses_frame_basis_matching_scene_quads() {
        let band = SceneBand {
            low: Vec3::new(0.0, 0.0, 0.0),
            low_radius: 5.0,
            high: Vec3::new(0.0, 0.0, 10.0),
            high_radius: 5.0,
            normal: Vec3::new(0.0, 0.0, 1.0),
            start: 0.0,
            span: FRAC_PI_2,
            outward: true,
        };
        let mut camera = CameraState::default();
        camera.set_z_up(true);
        let vp = Viewport::new(128.0, 128.0);
        let scene_quads = band.quads(&camera, vp);
        let mut tris = Vec::new();
        collect_band_triangles(&band, &camera, vp, &mut tris);
        // First vertex of first triangle must match first vertex of SceneBand::quads.
        let diff = (tris[0].pos[0] - scene_quads[0][0]).length();
        assert!(
            diff < 1e-5,
            "band start vertex diverged from SceneBand::quads by {diff}"
        );
    }
}
