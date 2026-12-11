//! Ground plane projection shared by desktop renderers.

use crate::{CameraState, Point2, Vec3, Viewport};

/// The ground plane drawn through the world origin: lines a step apart, the
/// step chosen so neighbouring lines never crowd together on screen, and every
/// fifth one drawn stronger.
///
/// A grid projected in the world reads as a floor the model stands on, and it
/// converges with the camera; a grid drawn in screen space reads as graph paper
/// laid over the picture.
pub fn ground_grid(camera: &CameraState, viewport: Viewport) -> Vec<([Point2; 2], bool)> {
    /// The widest line spacing ever drawn, and the narrowest.
    const STEPS: [f32; 12] = [
        0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0,
    ];
    /// How far apart two neighbouring lines must stay on screen, in pixels.
    const SPACING: f32 = 14.0;

    let target = camera.target();
    let unit = Vec3::new(target.x + 1.0, target.y, target.z);
    let (Some(here), Some(there)) = (
        camera.project(target, viewport),
        camera.project(unit, viewport),
    ) else {
        return Vec::new();
    };
    let per_unit = (there.screen.x - here.screen.x).abs();
    if !(per_unit.is_finite() && per_unit > 0.0) {
        return Vec::new();
    }
    let step = STEPS
        .into_iter()
        .find(|step| step * per_unit >= SPACING)
        .unwrap_or(*STEPS.last().unwrap_or(&50.0));
    // Enough lines to cover the viewport and then some, so the plane reaches
    // past every corner instead of ending at a visible edge.
    let reach = viewport.width.max(viewport.height) * 0.5 / per_unit;
    let span = reach * 2.0;
    let count = ((span / step).ceil() as i32).clamp(1, 220);

    let at = |x: f32, z: f32| {
        let projected = camera.project(Vec3::new(x, 0.0, z), viewport)?;
        Some(projected.screen)
    };

    let mut lines = Vec::with_capacity((count * 4) as usize);
    for index in -count..=count {
        let major = index % 5 == 0;
        let offset = target.x + index as f32 * step;
        if let (Some(start), Some(end)) = (at(offset, target.z - span), at(offset, target.z + span))
        {
            lines.push(([start, end], major));
        }
        let offset = target.z + index as f32 * step;
        if let (Some(start), Some(end)) = (at(target.x - span, offset), at(target.x + span, offset))
        {
            lines.push(([start, end], major));
        }
    }
    lines
}
