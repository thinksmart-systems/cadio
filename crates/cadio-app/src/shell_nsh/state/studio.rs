//! View-only reference geometry and construction-plane framing.
use super::*;
use cadio_viewer::{Bounds, Projection, Vec3, Viewport};

pub(in crate::shell_nsh) fn bore_face(feature: &crate::session::Feature) -> Option<usize> {
    if feature.recipe.as_ref()?.command != "doc.cut_hole" {
        return None;
    }
    let body = feature.body.as_ref()?;
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .position(|face| {
            matches!(
                body.surface(face.surface),
                Some(cadio_model::SurfaceDef::Cylinder { .. })
            )
        })
}

fn motor_mount(s: &Session) -> bool {
    let [feature] = s.computed_features() else {
        return false;
    };
    feature
        .recipe
        .as_ref()
        .is_some_and(|r| r.command == "doc.cut_hole")
        && !feature.suppressed
        && !feature.hidden
        && feature.placement == Default::default()
        && s.evaluated_parameters().get("pilot") == Some(&22.)
        && s.binding_for_feature_param(&feature.id, "radius")
            .is_some_and(|(_, e)| e.trim() == "bore / 2")
}

impl Workbench {
    pub(in crate::shell_nsh) fn motor_available(&self) -> bool {
        motor_mount(self.session())
    }
    pub(in crate::shell_nsh) fn motor_visible(&self) -> bool {
        self.panels().motor && self.motor_available() && !self.sketch_open()
    }
    pub(in crate::shell_nsh) fn bore_selected(&self) -> bool {
        let d = self.session();
        let [pick] = d.view().selection().picks() else {
            return false;
        };
        pick.kind == cadio_viewer::PickKind::Face
            && d.selected_feature_id()
                .and_then(|id| d.document_feature(id))
                .and_then(bore_face)
                == Some(pick.index)
    }
    pub(super) fn select_bore(&mut self) {
        if let [f] = self.session().computed_features()
            && let Some(index) = bore_face(f)
        {
            let id = f.id.clone();
            let d = self.session_mut();
            d.select_face(&id, index);
            d.view_mut().selection_mut().click(false);
            d.view_mut().selection_mut().hover(None);
        }
    }
    pub(super) fn setup_view(&mut self) {
        let v = self.session_mut().view_mut();
        v.set_material(crate::session::MaterialPreset::Aluminum);
        let c = v.camera_mut();
        c.set_projection(Projection::Orthographic);
        c.set_z_up(true);
        c.set_named_view(cadio_viewer::NamedView::Front);
        c.orbit(0.61, 0.68);
    }
    pub(super) fn frame_part(t: &mut Tab, bounds: Bounds, vp: Viewport) {
        let reference = t.panels.motor && motor_mount(&t.session);
        // Fit a placed assembly around its visible instance centres. Keep enough
        // space for the actual extents even if a single large part dominates.
        let assembly = if t
            .session
            .computed_features()
            .iter()
            .any(|f| f.occurrence().is_some())
        {
            t.session
                .scene()
                .into_iter()
                .filter(|e| e.visible)
                .filter_map(|e| e.bounds())
                .map(|b| Bounds::new(b.center(), b.center()))
                .reduce(|a, b| a.union(b))
        } else {
            None
        };
        let camera = t.session.view_mut().camera_mut();
        if !camera.z_up() || camera.projection() != Projection::Orthographic {
            camera.fit(bounds, vp);
            return;
        }
        let size = bounds.max - bounds.min;
        let span = size.x.max(size.y).max(size.z);
        let center = if reference {
            Vec3::new(0., 0., -29.)
        } else if let Some(b) = &assembly {
            b.center()
        } else {
            bounds.center()
        };
        let scale = if reference {
            124_f32.max(span * 1.96)
        } else if let Some(b) = assembly {
            let clearance = 2. * (bounds.center() - center).length();
            ((b.max - b.min).length() * 1.38).max(size.length() * 0.82 + clearance)
        } else {
            span * 1.48
        };
        let scale = if vp.height < 500. {
            scale * 1.15
        } else {
            scale
        };
        camera.fit(Bounds::new(center, center), vp);
        let distance = scale.max(0.001) * vp.height
            / vp.width.min(vp.height)
            / (2. * (cadio_viewer::FIELD_OF_VIEW_Y * 0.5).tan());
        camera.dolly(distance / camera.distance());
    }
}
