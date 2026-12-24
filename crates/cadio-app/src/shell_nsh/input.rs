//! Pointer positions in the viewport are logical points; the identity attachment is in pixels.

pub(crate) fn pick_pixel(point: [f32; 2], bounds: [f32; 2], target: [u32; 2]) -> Option<[u32; 2]> {
    let pixel = |axis: usize| {
        let (p, side, pixels) = (point[axis], bounds[axis], target[axis]);
        (side.is_finite() && (0.0..side).contains(&p) && pixels != 0)
            .then(|| (f64::from(p) / f64::from(side) * f64::from(pixels)) as u32)
            .map(|px| px.min(pixels - 1))
    };
    Some([pixel(0)?, pixel(1)?])
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    Left,
    ShiftLeft,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Motion {
    Orbit([f32; 2]),
    Pan([f32; 2]),
    Marquee([f32; 2], [f32; 2]),
    Vertex(usize, [f32; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Release {
    Pick([f32; 2], bool),
    Box([f32; 2], [f32; 2], bool),
    Vertex(usize, [f32; 2]),
}

#[derive(Default)]
pub(crate) struct Pointer {
    down: Option<[f32; 2]>,
    last: Option<[f32; 2]>,
    marquee_additive: Option<bool>,
    dragged: bool,
    vertex: Option<usize>,
}

impl Pointer {
    pub(crate) fn down(
        &mut self,
        p: [f32; 2],
        marquee_additive: Option<bool>,
        vertex: Option<usize>,
    ) {
        self.down = Some(p);
        self.last = Some(p);
        self.marquee_additive = marquee_additive;
        self.vertex = vertex;
        self.dragged = false;
    }

    pub(crate) fn moved(&mut self, p: [f32; 2], button: Option<Button>) -> Option<Motion> {
        let last = self.last.replace(p)?;
        if button == Some(Button::Middle) {
            self.down = None;
            return Some(Motion::Pan([p[0] - last[0], p[1] - last[1]]));
        }
        let start = self.down?;
        if !matches!(button, Some(Button::Left | Button::ShiftLeft)) {
            self.down = None;
            return None;
        }
        if !self.dragged && (p[0] - start[0]).hypot(p[1] - start[1]) <= 3.0 {
            return None;
        }
        let from = if self.dragged { last } else { start };
        self.dragged = true;
        Some(if let Some(index) = self.vertex {
            Motion::Vertex(index, p)
        } else if self.marquee_additive.is_some() {
            Motion::Marquee(start, p)
        } else if button == Some(Button::ShiftLeft) {
            Motion::Pan([p[0] - from[0], p[1] - from[1]])
        } else {
            Motion::Orbit([p[0] - from[0], p[1] - from[1]])
        })
    }

    pub(crate) fn up(&mut self, p: [f32; 2], additive: bool) -> Option<Release> {
        let start = self.down.take()?;
        if !self.dragged && (p[0] - start[0]).hypot(p[1] - start[1]) <= 3.0 {
            Some(Release::Pick(p, additive))
        } else if let Some(index) = self.vertex {
            Some(Release::Vertex(index, p))
        } else {
            self.marquee_additive
                .map(|additive| Release::Box(start, p, additive))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_across_a_click_threshold_does_not_commit_a_pick_or_jitter_on_press() {
        let mut pointer = Pointer::default();
        pointer.down([20., 30.], None, None);
        assert_eq!(pointer.moved([21., 31.], Some(Button::Left)), None);
        assert_eq!(
            pointer.moved([27., 31.], Some(Button::Left)),
            Some(Motion::Orbit([7., 1.]))
        );
        assert_eq!(pointer.up([27., 31.], false), None);
        pointer.down([42., 15.], None, None);
        assert_eq!(
            pointer.up([42., 15.], true),
            Some(Release::Pick([42., 15.], true))
        );
    }

    #[test]
    fn dragging_a_sketch_vertex_suppresses_orbit_but_stationary_clicks_still_close_profiles() {
        let mut pointer = Pointer::default();
        pointer.down([20., 30.], None, Some(2));
        assert_eq!(pointer.moved([22., 31.], Some(Button::Left)), None);
        assert_eq!(
            pointer.up([22., 31.], false),
            Some(Release::Pick([22., 31.], false))
        );
        pointer.down([20., 30.], Some(true), Some(2));
        assert_eq!(
            pointer.moved([28., 34.], Some(Button::Left)),
            Some(Motion::Vertex(2, [28., 34.]))
        );
        assert_eq!(
            pointer.up([31., 36.], false),
            Some(Release::Vertex(2, [31., 36.]))
        );
    }

    #[test]
    fn marquee_uses_shift_at_press_even_when_shift_is_released_first() {
        let mut pointer = Pointer::default();
        pointer.down([20., 30.], Some(true), None);
        assert_eq!(
            pointer.moved([42., 57.], Some(Button::Left)),
            Some(Motion::Marquee([20., 30.], [42., 57.]))
        );
        assert_eq!(
            pointer.up([45., 60.], false),
            Some(Release::Box([20., 30.], [45., 60.], true))
        );
    }

    #[test]
    fn pick_uses_the_actual_frame_after_nsh_caps_a_retina_viewport() {
        let p = pick_pixel([2500.0, 1000.0], [5000.0, 2000.0], [4096, 1638]);
        assert_eq!(p, Some([2048, 819]));
        assert_eq!(pick_pixel([-1.0, 2.0], [10.0, 10.0], [20, 20]), None);
        assert_eq!(pick_pixel([10.0, 2.0], [10.0, 10.0], [20, 20]), None);
    }
}
