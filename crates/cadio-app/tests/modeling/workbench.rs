//! Native workbench and measured input used by the modeling contracts.
pub(crate) use crate::native::Mounted;
pub(crate) use cadio_app::shell_nsh::state::Workbench;
pub(crate) type State = std::rc::Rc<std::cell::RefCell<Workbench>>;
#[derive(Copy, Clone)]
#[allow(dead_code)]
pub(crate) struct Point {
    pub x: f32,
    pub y: f32,
}
#[allow(dead_code)]
pub(crate) fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}
pub(crate) fn keys(ui: &mut Mounted, strokes: &str) {
    for s in strokes.split_whitespace() {
        let _ = ui.keyboard_chord(&s.replace("ctrl-", "mod+").replace("enter", "return"));
    }
}
pub(crate) trait ModelFrame {
    fn frame(&self, vp: cadio_viewer::Viewport) -> Option<cadio_viewer::Frame>;
}
impl ModelFrame for Workbench {
    fn frame(&self, vp: cadio_viewer::Viewport) -> Option<cadio_viewer::Frame> {
        cadio_viewer::Frame::build(&self.viewport_scene(), self.session().view().camera(), vp)
    }
}
