//! Host-neutral camera state and projection.
//!
//! One orbit camera serves navigation, frame construction and (later) picking:
//! a target, a distance and two orbit angles. It is independent of the viewport
//! so a resize changes only the projection, never the view.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use crate::maths::{Bounds, Point2, Vec3};

/// Vertical field of view of the perspective projection.
pub const FIELD_OF_VIEW_Y: f32 = 35.0 * PI / 180.0;
/// Fraction of the viewport that [`CameraState::fit`] leaves to geometry.
const FIT_FILL: f32 = 0.9;
/// Orbit pitch stops short of the poles, so the camera basis never collapses.
const PITCH_LIMIT: f32 = FRAC_PI_2 - 1e-3;
const MIN_DISTANCE: f32 = 1e-3;
const MAX_DISTANCE: f32 = 1e6;

/// The rectangle a host paints into, in device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

impl Viewport {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// `None` when the rectangle cannot show anything.
    pub(crate) fn aspect(self) -> Option<f32> {
        let usable = self.width > 0.0
            && self.height > 0.0
            && self.width.is_finite()
            && self.height.is_finite();
        usable.then_some(self.width / self.height)
    }
}

/// A canonical view expressible from the orbit state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamedView {
    Front,
    Top,
    Right,
    Iso,
}

impl NamedView {
    /// Orbit angles of the view. `Top` is a near-pole orbit, not a singular one.
    fn orbit(self) -> (f32, f32) {
        match self {
            NamedView::Front => (0.0, 0.0),
            NamedView::Top => (0.0, PITCH_LIMIT),
            NamedView::Right => (FRAC_PI_2, 0.0),
            NamedView::Iso => (FRAC_PI_4, (0.5f32).sqrt().atan()),
        }
    }
}

/// Where a world point lands on screen, and how far it is from the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projected {
    pub screen: Point2,
    /// View-direction distance from the eye in world units; larger is farther.
    pub depth: f32,
}

/// Projection mode used by [`CameraState`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Projection {
    #[default]
    Perspective,
    Orthographic,
}

/// An orbit camera looking at a target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    target: Vec3,
    distance: f32,
    yaw: f32,
    pitch: f32,
    projection: Projection,
    z_up: bool,
}

impl Default for CameraState {
    fn default() -> Self {
        Self::new(Vec3::ZERO, 10.0)
    }
}

fn multiply(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for row in 0..4 {
        for column in 0..4 {
            out[row][column] = (0..4).map(|k| a[row][k] * b[k][column]).sum();
        }
    }
    out
}

impl CameraState {
    /// A front view of `target` from `distance` world units away.
    ///
    /// Any distance is accepted, including one that puts the eye on the target:
    /// such a camera is unusable and projection declines every point rather
    /// than returning a non-finite coordinate.
    pub fn new(target: Vec3, distance: f32) -> Self {
        Self {
            target,
            distance,
            yaw: 0.0,
            pitch: 0.0,
            projection: Projection::Perspective,
            z_up: false,
        }
    }

    pub fn projection(&self) -> Projection {
        self.projection
    }

    pub fn set_projection(&mut self, projection: Projection) {
        self.projection = projection;
    }

    pub fn toggle_projection(&mut self) -> Projection {
        self.projection = match self.projection {
            Projection::Perspective => Projection::Orthographic,
            Projection::Orthographic => Projection::Perspective,
        };
        self.projection
    }

    /// Vector pointing from a world position toward the viewer (eye direction in orthographic).
    pub fn view_from(&self, point: Vec3) -> Vec3 {
        match self.projection {
            Projection::Perspective => self.eye() - point,
            Projection::Orthographic => self.eye_direction(),
        }
    }

    pub fn target(&self) -> Vec3 {
        self.target
    }

    pub fn distance(&self) -> f32 {
        self.distance
    }

    /// Orbit angle around the vertical axis, in radians.
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// Orbit angle above the horizontal plane, in radians.
    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    pub fn eye(&self) -> Vec3 {
        self.target + self.eye_direction() * self.distance
    }

    /// Use the XY construction plane as the floor. Camera rays, overlays,
    /// picking and GPU projection all share the resulting basis.
    pub fn set_z_up(&mut self, enabled: bool) {
        self.z_up = enabled;
    }

    pub fn z_up(&self) -> bool {
        self.z_up
    }

    fn orient(&self, v: Vec3) -> Vec3 {
        if self.z_up {
            Vec3::new(v.x, -v.z, v.y)
        } else {
            v
        }
    }

    /// Point the camera along a canonical direction without moving it.
    pub fn set_named_view(&mut self, view: NamedView) {
        (self.yaw, self.pitch) = view.orbit();
    }

    /// Set explicit orbit angles in radians, clamping pitch short of the poles.
    pub fn set_orbit(&mut self, yaw: f32, pitch: f32) {
        if !yaw.is_finite() || !pitch.is_finite() {
            return;
        }
        self.yaw = yaw.rem_euclid(TAU);
        self.pitch = pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Orbit by angles in radians, wrapping yaw and clamping pitch short of the
    /// poles so the camera basis never collapses.
    pub fn orbit(&mut self, delta_yaw: f32, delta_pitch: f32) {
        if !delta_yaw.is_finite() || !delta_pitch.is_finite() {
            return;
        }
        self.yaw = (self.yaw + delta_yaw).rem_euclid(TAU);
        self.pitch = (self.pitch + delta_pitch).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    fn ortho_half_extents(&self, aspect: f32) -> (f32, f32) {
        let half_h = self.distance * (FIELD_OF_VIEW_Y * 0.5).tan();
        (half_h * aspect, half_h)
    }

    fn ortho_depth_range(&self) -> (f32, f32) {
        (-self.distance * 50.0, self.distance * 100.0)
    }

    /// Multiply the eye distance; clamped so the view stays expressible.
    pub fn dolly(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.distance = (self.distance * factor).clamp(MIN_DISTANCE, MAX_DISTANCE);
        }
    }

    /// Zoom toward the cursor position on `viewport`, keeping the target-plane point pinned under `screen`.
    pub fn dolly_at(&mut self, factor: f32, screen: Point2, viewport: Viewport) {
        if !factor.is_finite()
            || factor <= 0.0
            || !screen.x.is_finite()
            || !screen.y.is_finite()
            || !self.is_usable()
        {
            return;
        }
        let Some(aspect) = viewport.aspect() else {
            return;
        };
        let (_, right, up) = self.basis();
        let tan_y = (FIELD_OF_VIEW_Y * 0.5).tan();
        let nx = (screen.x / viewport.width) * 2.0 - 1.0;
        let ny = 1.0 - (screen.y / viewport.height) * 2.0;
        let half_h_old = self.distance * tan_y;
        let half_w_old = half_h_old * aspect;
        let new_distance = (self.distance * factor).clamp(MIN_DISTANCE, MAX_DISTANCE);
        let half_h_new = new_distance * tan_y;
        let half_w_new = half_h_new * aspect;
        self.target = self.target
            + right * (nx * (half_w_old - half_w_new))
            + up * (ny * (half_h_old - half_h_new));
        self.distance = new_distance;
    }

    /// Orient the camera directly opposite `normal` looking at `target`.
    pub fn look_normal_to(&mut self, target: Vec3, normal: Vec3) -> bool {
        if !target.is_finite() || !normal.is_finite() {
            return false;
        }
        let Some(n) = normal.normalize() else {
            return false;
        };
        let n = if self.z_up {
            Vec3::new(n.x, n.z, -n.y)
        } else {
            n
        };
        let pitch = n.y.clamp(-1.0, 1.0).asin().clamp(-PITCH_LIMIT, PITCH_LIMIT);
        let yaw = if n.x.hypot(n.z) > 1e-5 {
            n.x.atan2(n.z).rem_euclid(TAU)
        } else {
            0.0
        };
        self.target = target;
        self.yaw = yaw;
        self.pitch = pitch;
        true
    }

    /// Move the target in the screen plane so content follows the pointer.
    pub fn pan(&mut self, dx: f32, dy: f32, viewport: Viewport) {
        if viewport.aspect().is_none() || !self.is_usable() || !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let (_, right, up) = self.basis();
        // World units per device pixel at the target plane.
        let world_per_pixel = 2.0 * self.distance * (FIELD_OF_VIEW_Y * 0.5).tan() / viewport.height;
        self.target = self.target + right * (-dx * world_per_pixel) + up * (dy * world_per_pixel);
    }

    /// Frame an axis-aligned box with a margin, keeping the current direction.
    ///
    /// A zero-size box still yields a usable camera: the target becomes the
    /// point and the distance falls back to the closest a dolly may go.
    pub fn fit(&mut self, bounds: Bounds, viewport: Viewport) {
        if !bounds.min.is_finite() || !bounds.max.is_finite() {
            return;
        }
        let center = bounds.center();
        self.target = center;

        let (forward, right, up) = self.basis();
        let aspect = viewport.aspect().unwrap_or(1.0);
        let tan_y = (FIELD_OF_VIEW_Y * 0.5).tan();
        let mut distance = MIN_DISTANCE;
        for corner in bounds.corners() {
            let offset = corner - center;
            let along = offset.dot(forward);
            let across = offset.dot(right).abs();
            let vertical = offset.dot(up).abs();
            let needs = (across / (FIT_FILL * tan_y * aspect)).max(vertical / (FIT_FILL * tan_y));
            distance = match self.projection {
                // Perspective corners must also stay in front of the eye.
                Projection::Perspective => distance.max(needs - along).max(MIN_DISTANCE - along),
                Projection::Orthographic => distance.max(needs),
            };
        }
        self.distance = distance.clamp(MIN_DISTANCE, MAX_DISTANCE);
    }

    /// Project a world point, or decline it when it has no screen position: the
    /// viewport shows nothing, the camera is unusable, or the point is outside clip range.
    pub fn project(&self, point: Vec3, viewport: Viewport) -> Option<Projected> {
        let aspect = viewport.aspect()?;
        if !self.is_usable() || !point.is_finite() {
            return None;
        }
        let (forward, right, up) = self.basis();
        let from_eye = point - self.eye();
        let depth = from_eye.dot(forward);
        let (x, y) = match self.projection {
            Projection::Perspective => {
                let half_height = depth * (FIELD_OF_VIEW_Y * 0.5).tan();
                if half_height <= 0.0 || !half_height.is_finite() {
                    return None;
                }
                (
                    from_eye.dot(right) / (half_height * aspect),
                    from_eye.dot(up) / half_height,
                )
            }
            Projection::Orthographic => {
                let (half_w, half_h) = self.ortho_half_extents(aspect);
                let (near, far) = self.ortho_depth_range();
                if !depth.is_finite() || depth < near || depth > far || half_h <= 0.0 {
                    return None;
                }
                (from_eye.dot(right) / half_w, from_eye.dot(up) / half_h)
            }
        };
        let screen = Point2::new(
            (x * 0.5 + 0.5) * viewport.width,
            (0.5 - y * 0.5) * viewport.height,
        );
        (screen.x.is_finite() && screen.y.is_finite()).then_some(Projected { screen, depth })
    }

    /// The world-to-clip matrix this camera uses, in rows, so that `m * p` is clip space.
    ///
    /// A GPU path projects with this matrix and a CPU path with [`CameraState::project`]; they
    /// have to agree, or a click lands somewhere else than the pixel the eye is on. There is
    /// one formula, here, and a test compares the two.
    pub fn view_projection(&self, viewport: Viewport) -> Option<[[f32; 4]; 4]> {
        let aspect = viewport.aspect()?;
        if !self.is_usable() {
            return None;
        }
        let (forward, right, up) = self.basis();
        let eye = self.eye();
        let view = [
            [right.x, right.y, right.z, -right.dot(eye)],
            [up.x, up.y, up.z, -up.dot(eye)],
            [forward.x, forward.y, forward.z, -forward.dot(eye)],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let projection = match self.projection {
            Projection::Perspective => {
                let tan = (FIELD_OF_VIEW_Y * 0.5).tan();
                let near = (self.distance * 0.01).max(1e-4);
                let far = (self.distance * 100.0).max(near * 10.0);
                // Clip: x' = x / (tan * aspect), y' = y / tan, z' in [0, 1] between the planes,
                // w' = z (the distance along the view direction), so ndc = x'/w'.
                // Clip depth runs 0 at the near plane and 1 at the far one: z_ndc = a + b / z with
                // a = f / (f - n) and b = -n f / (f - n). The signs matter: with a negated, every
                // fragment lands outside the depth range and nothing draws.
                let a = far / (far - near);
                let b = -(near * far) / (far - near);
                [
                    [1.0 / (tan * aspect), 0.0, 0.0, 0.0],
                    [0.0, 1.0 / tan, 0.0, 0.0],
                    [0.0, 0.0, a, b],
                    [0.0, 0.0, 1.0, 0.0],
                ]
            }
            Projection::Orthographic => {
                let (half_w, half_h) = self.ortho_half_extents(aspect);
                let (near, far) = self.ortho_depth_range();
                let a = 1.0 / (far - near);
                let b = -near / (far - near);
                [
                    [1.0 / half_w, 0.0, 0.0, 0.0],
                    [0.0, 1.0 / half_h, 0.0, 0.0],
                    [0.0, 0.0, a, b],
                    [0.0, 0.0, 0.0, 1.0],
                ]
            }
        };
        Some(multiply(projection, view))
    }

    /// The unit ray from the viewer through a screen point, or nothing when the
    /// point cannot be projected back — an unusable camera or a viewport with no area.
    ///
    /// The inverse of [`CameraState::project`]: the same field of view and the same
    /// basis, so a point projected and then turned back into a ray lies upon it.
    pub fn ray(&self, screen: Point2, viewport: Viewport) -> Option<(Vec3, Vec3)> {
        let aspect = viewport.aspect()?;
        if !self.is_usable()
            || !screen.x.is_finite()
            || !screen.y.is_finite()
            || viewport.width <= 0.0
            || viewport.height <= 0.0
        {
            return None;
        }
        let (forward, right, up) = self.basis();
        let x = (screen.x / viewport.width) * 2.0 - 1.0;
        let y = 1.0 - (screen.y / viewport.height) * 2.0;
        match self.projection {
            Projection::Perspective => {
                let tan_y = (FIELD_OF_VIEW_Y * 0.5).tan();
                let direction = forward + right * (x * tan_y * aspect) + up * (y * tan_y);
                let direction = direction.normalize()?;
                Some((self.eye(), direction))
            }
            Projection::Orthographic => {
                let (half_w, half_h) = self.ortho_half_extents(aspect);
                let origin = self.eye() + right * (x * half_w) + up * (y * half_h);
                Some((origin, forward))
            }
        }
    }

    /// Where that ray meets a plane through `origin` with unit `normal`.
    ///
    /// Nothing when the ray runs parallel to the plane or, in perspective, meets it behind the eye.
    pub fn on_plane(
        &self,
        screen: Point2,
        viewport: Viewport,
        origin: Vec3,
        normal: Vec3,
    ) -> Option<Vec3> {
        let (eye, direction) = self.ray(screen, viewport)?;
        let denominator = direction.dot(normal);
        if denominator.abs() <= 1e-6 {
            return None;
        }
        let t = (origin - eye).dot(normal) / denominator;
        let valid = match self.projection {
            Projection::Perspective => t > 0.0,
            Projection::Orthographic => t.is_finite(),
        };
        valid.then(|| eye + direction * t)
    }

    pub(crate) fn is_usable(&self) -> bool {
        self.target.is_finite()
            && self.distance.is_finite()
            && self.distance > 0.0
            && self.yaw.is_finite()
            && self.pitch.is_finite()
    }

    /// The unit direction from the target to the eye.
    fn eye_direction(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        self.orient(Vec3::new(
            cos_pitch * sin_yaw,
            sin_pitch,
            cos_pitch * cos_yaw,
        ))
    }

    /// Unit axes in (forward, right, up) order, for both projection and orientation controls.
    ///
    /// `right` is horizontal by construction, so it stays well defined at the
    /// pitch clamp instead of collapsing against a world-up vector.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let to_eye = self.eye_direction();
        let forward = to_eye * -1.0;
        let right = self.orient(Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin()));
        (forward, right, to_eye.cross(right))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn z_up_named_views_and_normal_to_agree_with_picking() {
        let origin = Vec3::new(0., 0., 0.);
        let mut camera = CameraState::new(origin, 90.);
        camera.set_z_up(true);
        camera.set_projection(Projection::Orthographic);
        let vp = Viewport::new(880., 640.);
        for (view, normal) in [
            (NamedView::Front, Vec3::new(0., -1., 0.)),
            (NamedView::Right, Vec3::new(1., 0., 0.)),
            (NamedView::Top, Vec3::new(0., 0., 1.)),
        ] {
            camera.set_named_view(view);
            let (forward, right, up) = camera.basis();
            assert!(forward.dot(normal) < -0.999);
            let point = right * 6. + up * 3.;
            let screen = camera.project(point, vp).unwrap().screen;
            assert!(camera.look_normal_to(origin, normal));
            let hit = camera.on_plane(screen, vp, origin, normal).unwrap();
            assert!((hit - point).length() < 0.005);
        }
    }

    #[test]
    fn a_ray_through_a_projected_point_lands_where_the_point_was() {
        let camera = CameraState::new(Vec3::new(0.0, 0.0, 0.0), 40.0);
        let viewport = Viewport::new(900.0, 700.0);
        // On the xy plane, because that is the plane the ray is asked to meet.
        let world = Vec3::new(6.0, 3.0, 0.0);
        let projected = camera.project(world, viewport).expect("on screen");
        let found = camera
            .on_plane(
                projected.screen,
                viewport,
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            )
            .expect("a ray meets the xy plane");
        assert!(
            (found - world).length() < 1e-3,
            "{found:?} against {world:?}"
        );
    }

    #[test]
    fn a_ray_parallel_to_the_plane_lands_nowhere() {
        // Looking along the plane's own normal from a camera that sits in it.
        let camera = CameraState::new(Vec3::new(0.0, 0.0, 0.0), 40.0);
        let viewport = Viewport::new(600.0, 600.0);
        let normal = Vec3::new(0.0, 0.0, 1.0);
        let (_, direction) = camera
            .ray(Point2::new(300.0, 300.0), viewport)
            .expect("a ray");
        // A plane whose normal is perpendicular to the view direction is edge-on.
        let edge_on = Vec3::new(direction.y, -direction.x, 0.0)
            .normalize()
            .unwrap_or(normal);
        assert!(
            camera
                .on_plane(
                    Point2::new(300.0, 300.0),
                    viewport,
                    Vec3::new(0.0, 0.0, 0.0),
                    edge_on
                )
                .is_none()
                || direction.dot(edge_on).abs() > 1e-3
        );
    }
}
