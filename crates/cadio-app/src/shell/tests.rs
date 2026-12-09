use cadio_viewer::{
    CameraState, Emphasis, NamedView, SceneCurve, SceneEntity, Vec3, wound_outward,
};
use gpui_kit::{Rgba, px};

use crate::session::DisplayStyle;
use crate::theme;

use super::canvas::{Overlay, contains_entity_token, cpu_diagnostic_overlays};
use super::{SketchSnapKind, resolve_sketch_snap};

#[::core::prelude::v1::test]
fn entity_token_scan_respects_boundaries() {
    assert!(contains_entity_token("no feature `f1`", "f1"));
    assert!(contains_entity_token("f1 cannot be shelled", "f1"));
    assert!(!contains_entity_token("no feature `f10`", "f1"));
    assert!(!contains_entity_token("part/f1-copy", "f1"));
    assert!(contains_entity_token("part/f1 is invalid", "part/f1"));
    assert!(contains_entity_token("f10 failed, then f1 failed", "f1"));
}

#[::core::prelude::v1::test]
fn cpu_diagnostic_overlays_paint_warning_wash_and_outline() {
    let t = theme::tokens(true);
    let p0 = Vec3::new(-1.0, -1.0, 0.0);
    let p1 = Vec3::new(1.0, -1.0, 0.0);
    let p2 = Vec3::new(1.0, 1.0, 0.0);
    let p3 = Vec3::new(-1.0, 1.0, 0.0);
    let entity = SceneEntity {
        id: cadio_viewer::EntityId::new("f1"),
        visible: true,
        emphasis: Emphasis::Normal,
        closed: true,
        faces: vec![wound_outward(
            vec![p0, p1, p2, p3],
            Vec3::new(0.0, 0.0, 1.0),
        )],
        face_owners: vec![0],
        face_normals: Vec::new(),
        face_axes: vec![None],
        edges: vec![SceneCurve::line(p0, p1), SceneCurve::line(p1, p2)],
        bands: Vec::new(),
        band_owners: Vec::new(),
        edge_owners: vec![0, 0],
    };
    let mut camera = CameraState::new(Vec3::ZERO, 10.0);
    camera.set_named_view(NamedView::Front);
    let viewport = cadio_viewer::Viewport::new(400.0, 300.0);
    let overlays: Vec<Overlay> = cpu_diagnostic_overlays(
        gpui_kit::point(px(0.0), px(0.0)),
        std::slice::from_ref(&entity),
        &camera,
        viewport,
        DisplayStyle::ShadedEdges,
        &["f1".to_owned()],
        t.warning,
    );
    assert_eq!(overlays.len(), 3);
    assert_eq!(
        overlays[0].wash,
        Some(Rgba {
            a: 0.35,
            ..t.warning
        })
    );
    assert_eq!(overlays[1].stroke, Some(t.warning));
    assert_eq!(overlays[2].stroke, Some(t.warning));

    // Wireframe omits face wash while preserving warning edge outlines.
    let wf = cpu_diagnostic_overlays(
        gpui_kit::point(px(0.0), px(0.0)),
        std::slice::from_ref(&entity),
        &camera,
        viewport,
        DisplayStyle::Wireframe,
        &["f1".to_owned()],
        t.warning,
    );
    assert_eq!(wf.len(), 2);
    assert!(
        wf.iter()
            .all(|overlay| overlay.wash.is_none() && overlay.stroke == Some(t.warning))
    );
}

#[::core::prelude::v1::test]
fn resolve_sketch_snap_obeys_priority_shift_and_grid() {
    let p0 = cadio_model::Point2::new(0.0, 0.0);
    let p1 = cadio_model::Point2::new(2.0, 0.0);
    let p2 = cadio_model::Point2::new(2.0, 1.5);
    let loop_pts = [p0, p1, p2];

    // 1. CloseLoop takes priority over Origin when >= 3 points, !arc_armed, within 12 px.
    assert_eq!(
        resolve_sketch_snap(
            cadio_model::Point2::new(0.05, 0.04),
            (108.0, 106.0),
            Some((100.0, 100.0)),
            &loop_pts,
            false,
            false,
            true,
        ),
        (p0, Some(SketchSnapKind::CloseLoop))
    );

    // arc_armed disables CloseLoop and Horizontal/Vertical.
    assert_eq!(
        resolve_sketch_snap(
            cadio_model::Point2::new(2.43, 1.51),
            (100.0, 100.0),
            Some((100.0, 100.0)),
            &loop_pts,
            true,
            true,
            false,
        ),
        (cadio_model::Point2::new(2.4, 1.5), None)
    );

    // 2. Origin snaps within 0.15 mm even if fewer than 3 points.
    assert_eq!(
        resolve_sketch_snap(
            cadio_model::Point2::new(0.08, -0.09),
            (100.0, 100.0),
            Some((100.0, 100.0)),
            &[p0, p1],
            false,
            false,
            true,
        ),
        (
            cadio_model::Point2::new(0.0, 0.0),
            Some(SketchSnapKind::Origin)
        )
    );

    // 3. Soft Horizontal / Vertical alignment within 0.08 mm.
    assert_eq!(
        resolve_sketch_snap(
            cadio_model::Point2::new(3.44, 1.54),
            (200.0, 200.0),
            None,
            &loop_pts,
            false,
            false,
            false,
        ),
        (
            cadio_model::Point2::new(3.4, 1.5),
            Some(SketchSnapKind::Horizontal)
        )
    );
    assert_eq!(
        resolve_sketch_snap(
            cadio_model::Point2::new(1.95, 2.74),
            (200.0, 200.0),
            None,
            &loop_pts,
            false,
            false,
            false,
        ),
        (
            cadio_model::Point2::new(2.0, 2.7),
            Some(SketchSnapKind::Vertical)
        )
    );

    // Shift forces closer axis even outside soft 0.08 mm threshold.
    assert_eq!(
        resolve_sketch_snap(
            cadio_model::Point2::new(4.23, 2.04),
            (200.0, 200.0),
            None,
            &loop_pts,
            false,
            true,
            false,
        ),
        (
            cadio_model::Point2::new(4.2, 1.5),
            Some(SketchSnapKind::Horizontal)
        )
    );

    // 4. Opt-in 1 mm Grid snap rounds to nearest 1.0 mm; off defaults to 0.1 mm None.
    assert_eq!(
        resolve_sketch_snap(
            cadio_model::Point2::new(3.44, 2.66),
            (200.0, 200.0),
            None,
            &loop_pts,
            false,
            false,
            true,
        ),
        (
            cadio_model::Point2::new(3.0, 3.0),
            Some(SketchSnapKind::Grid)
        )
    );
    assert_eq!(
        resolve_sketch_snap(
            cadio_model::Point2::new(3.44, 2.66),
            (200.0, 200.0),
            None,
            &loop_pts,
            false,
            false,
            false,
        ),
        (cadio_model::Point2::new(3.4, 2.7), None)
    );
}
