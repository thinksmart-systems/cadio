#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "kernel PMI sheet layout integration tests fail fast"
)]

//! Regression tests for multi-view semantic PMI canonical assignment, collision-free
//! sheet-clamped layout, and dynamic title-block scale derivation.

use std::collections::BTreeSet;

use cadio_kernel::boolean::{Hole, cut_through_hole};
use cadio_kernel::capability::Limit;
use cadio_kernel::extrude::extrude;
use cadio_kernel::hlr::{
    ProjectionView, SectionPlane, TitleBlock, project_scene, resolve_drawing_sheet,
};
use cadio_kernel::pmi::{SheetViewPmiInput, ViewSheetTransform, project_pmi_to_sheet};
use cadio_model::drawing::{DrawingSheet, DrawingViewSpec, Placement, SheetSize, StandardView};
use cadio_model::{
    Body, DatumFeature, DatumGeometryKind, DatumRefEntry, MaterialCondition, PmiAnchor,
    PmiStandard, Profile, SemanticFeatureControlFrame, SemanticGdtKind, SurfaceDef, Tolerance,
};

fn plate_with_bore() -> (Body, u64, u64, u64, u64) {
    let raw = extrude(
        &Profile::rectangle(80.0, 50.0),
        Limit::offset(6.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("plate");
    let plate = cut_through_hole(&raw, Hole::at(0.0, 0.0, 8.0)).expect("holed plate");

    let mut bottom_face = None;
    let mut top_face = None;
    let mut right_face = None;
    let mut bore_face = None;
    for f in &plate.shells[0].faces {
        match plate.surface(f.surface) {
            Some(SurfaceDef::Plane { normal, origin, .. }) => {
                if normal.z.abs() > 0.9 && origin.z < -4.0 {
                    bottom_face = Some(f.id.value());
                } else if normal.z.abs() > 0.9 && origin.z > 4.0 {
                    top_face = Some(f.id.value());
                } else if normal.x.abs() > 0.9 && origin.x > 35.0 {
                    right_face = Some(f.id.value());
                }
            }
            Some(SurfaceDef::Cylinder { .. }) => {
                bore_face = Some(f.id.value());
            }
            _ => {}
        }
    }

    (
        plate,
        bottom_face.expect("bottom face"),
        top_face.expect("top face"),
        right_face.expect("right face"),
        bore_face.expect("cylindrical bore face"),
    )
}

fn rects_overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] - 1e-6 && a[2] > b[0] + 1e-6 && a[1] < b[3] - 1e-6 && a[3] > b[1] + 1e-6
}

#[test]
fn multiview_pmi_deduplicates_skips_iso_and_clamps_inside_a3_without_view_collision() {
    let (plate, bottom_face, top_face, right_face, bore_face) = plate_with_bore();
    let bodies: Vec<(&str, &Body)> = vec![("plate", &plate)];

    let datums = vec![
        DatumFeature {
            id: "datum_a".to_owned(),
            label: 'A',
            anchor: PmiAnchor::face("plate", bottom_face),
            datum_kind: DatumGeometryKind::Plane,
        },
        DatumFeature {
            id: "datum_b".to_owned(),
            label: 'B',
            anchor: PmiAnchor::face("plate", bore_face),
            datum_kind: DatumGeometryKind::Axis,
        },
        DatumFeature {
            id: "datum_c".to_owned(),
            label: 'C',
            anchor: PmiAnchor::face("plate", right_face),
            datum_kind: DatumGeometryKind::Plane,
        },
    ];
    let frames = vec![
        SemanticFeatureControlFrame {
            id: "fcf_flat".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Flatness,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![],
            target: PmiAnchor::face("plate", bottom_face),
        },
        SemanticFeatureControlFrame {
            id: "fcf_par".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.04,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", top_face),
        },
        SemanticFeatureControlFrame {
            id: "fcf_pos".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Position,
            diameter_zone: true,
            tolerance_mm: 0.12,
            material_condition: MaterialCondition::Mmc,
            datum_frame: vec![
                DatumRefEntry::new('A'),
                DatumRefEntry::with_modifier('B', MaterialCondition::Mmc),
                DatumRefEntry::new('C'),
            ],
            target: PmiAnchor::face("plate", bore_face),
        },
        SemanticFeatureControlFrame {
            id: "fcf_runout".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.03,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('B')],
            target: PmiAnchor::face("plate", bore_face),
        },
    ];

    let sheet_size = DrawingSheet::new(SheetSize::A3).size_mm(); // 420 x 297 mm
    let tol = Tolerance::default();
    let scale = 1.5;

    // Place Front and Right close together (only 22 mm gap) and Iso near the right border
    // to reproduce the exact Wave 4 visual eval collision & right-margin overflow scenario.
    let specs = [
        ("front", ProjectionView::Front, [110.0, 110.0]),
        ("top", ProjectionView::Top, [110.0, 215.0]),
        ("right", ProjectionView::Right, [252.0, 110.0]),
        ("iso", ProjectionView::Iso, [320.0, 200.0]),
    ];

    let mut inputs = Vec::new();
    let mut view_rects = Vec::new();
    for (name, view, origin) in specs {
        let proj = project_scene(&bodies, view, tol);
        let w = (proj.bounds_max[0] - proj.bounds_min[0]) * scale;
        let h = (proj.bounds_max[1] - proj.bounds_min[1]) * scale;
        let bounds = (origin, [origin[0] + w, origin[1] + h]);
        view_rects.push((name, [bounds.0[0], bounds.0[1], bounds.1[0], bounds.1[1]]));
        inputs.push(SheetViewPmiInput {
            view_name: name,
            view,
            is_detail: false,
            eligible_datum_ids: None,
            eligible_frame_ids: None,
            sheet_view_bounds: bounds,
            transform: ViewSheetTransform {
                sheet_origin_mm: origin,
                view_bounds_min: proj.bounds_min,
                scale,
            },
            break_map: None,
            section_plane: None,
        });
    }

    let projected = project_pmi_to_sheet(sheet_size, &inputs, &bodies, &datums, &frames);

    // 1. Isometric receives ZERO PMI when orthographic views exist.
    assert!(
        projected.iter().all(|v| v.view_name != "iso"),
        "isometric view must not receive PMI when orthographic views exist: {projected:?}"
    );

    // 2. Zero duplicate datums or FCFs across all views.
    let mut seen_datums = BTreeSet::new();
    let mut seen_frames = BTreeSet::new();
    let mut all_callout_rects = Vec::new();
    for v in &projected {
        for d in &v.datums {
            assert!(
                seen_datums.insert(d.datum_id.clone()),
                "duplicate datum `{}` across views",
                d.datum_id
            );
            let rect = d.box_bounds();
            assert!(
                rect[0] >= 0.0
                    && rect[1] >= 0.0
                    && rect[2] <= sheet_size[0]
                    && rect[3] <= sheet_size[1],
                "datum `{}` overflows A3 sheet: {rect:?}",
                d.datum_id
            );
            all_callout_rects.push((format!("datum:{}", d.datum_id), rect));
        }
        for f in &v.frames {
            assert!(
                seen_frames.insert(f.frame_id.clone()),
                "duplicate FCF `{}` across views",
                f.frame_id
            );
            let rect = f.box_bounds();
            assert!(
                rect[0] >= 0.0
                    && rect[1] >= 0.0
                    && rect[2] <= sheet_size[0]
                    && rect[3] <= sheet_size[1],
                "FCF `{}` overflows A3 sheet: {rect:?}",
                f.frame_id
            );
            all_callout_rects.push((format!("fcf:{}", f.frame_id), rect));
        }
    }
    assert_eq!(seen_datums.len(), datums.len());
    assert_eq!(seen_frames.len(), frames.len());

    // 3. No PMI callout collides with any view footprint or with another PMI callout.
    for (id, rect) in &all_callout_rects {
        for (vname, vrect) in &view_rects {
            assert!(
                !rects_overlap(*rect, *vrect),
                "PMI callout `{id}` {rect:?} collides with view `{vname}` {vrect:?}"
            );
        }
    }
    for i in 0..all_callout_rects.len() {
        for j in (i + 1)..all_callout_rects.len() {
            assert!(
                !rects_overlap(all_callout_rects[i].1, all_callout_rects[j].1),
                "PMI callouts `{}` and `{}` overlap",
                all_callout_rects[i].0,
                all_callout_rects[j].0
            );
        }
    }
}

#[test]
fn iso_only_sheet_receives_pmi_clamped_within_sheet_margins() {
    let (plate, bottom_face, _, _, bore_face) = plate_with_bore();
    let bodies: Vec<(&str, &Body)> = vec![("plate", &plate)];
    let datums = vec![DatumFeature {
        id: "datum_a".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("plate", bottom_face),
        datum_kind: DatumGeometryKind::Plane,
    }];
    let frames = vec![SemanticFeatureControlFrame {
        id: "fcf_pos".to_owned(),
        standard: PmiStandard::Iso1101,
        characteristic: SemanticGdtKind::Position,
        diameter_zone: true,
        tolerance_mm: 0.12,
        material_condition: MaterialCondition::Mmc,
        datum_frame: vec![DatumRefEntry::new('A')],
        target: PmiAnchor::face("plate", bore_face),
    }];

    let sheet_size = DrawingSheet::new(SheetSize::A3).size_mm();
    let proj = project_scene(&bodies, ProjectionView::Iso, Tolerance::default());
    let origin = [330.0, 200.0]; // Deliberately close to the right edge of A3 (420 mm).
    let bounds = (
        origin,
        [
            origin[0] + (proj.bounds_max[0] - proj.bounds_min[0]),
            origin[1] + (proj.bounds_max[1] - proj.bounds_min[1]),
        ],
    );
    let inputs = vec![SheetViewPmiInput {
        view_name: "iso",
        view: ProjectionView::Iso,
        is_detail: false,
        eligible_datum_ids: None,
        eligible_frame_ids: None,
        sheet_view_bounds: bounds,
        transform: ViewSheetTransform {
            sheet_origin_mm: origin,
            view_bounds_min: proj.bounds_min,
            scale: 1.0,
        },
        break_map: None,
        section_plane: None,
    }];

    let projected = project_pmi_to_sheet(sheet_size, &inputs, &bodies, &datums, &frames);
    assert_eq!(projected.len(), 1);
    assert_eq!(projected[0].view_name, "iso");
    assert_eq!(projected[0].datums.len(), 1);
    assert_eq!(projected[0].frames.len(), 1);
    let fcf_rect = projected[0].frames[0].box_bounds();
    assert!(
        fcf_rect[0] >= 0.0
            && fcf_rect[1] >= 0.0
            && fcf_rect[2] <= sheet_size[0]
            && fcf_rect[3] <= sheet_size[1],
        "iso-only FCF must stay inside A3 bounds, got {fcf_rect:?}"
    );
}

#[test]
fn resolved_sheet_title_block_derives_dynamic_primary_view_scale() {
    let plate = extrude(
        &Profile::rectangle(40.0, 30.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("plate");
    let bodies: Vec<(&str, &Body)> = vec![("plate", &plate)];

    let sheet_enlarged = DrawingSheet::new(SheetSize::A3)
        .with_view(
            "front",
            DrawingViewSpec::orthographic(StandardView::Front, Placement::new([40.0, 80.0], 1.5)),
        )
        .with_view(
            "iso",
            DrawingViewSpec::Isometric {
                placement: Placement::new([250.0, 140.0], 1.0),
            },
        );
    let resolved_enlarged = resolve_drawing_sheet(
        &sheet_enlarged,
        &bodies,
        TitleBlock::default(),
        Tolerance::default(),
    )
    .expect("resolve 1.5:1 sheet");
    assert_eq!(resolved_enlarged.title_block.scale_label, "1.5:1");

    let sheet_reduced = DrawingSheet::new(SheetSize::A3).with_view(
        "front",
        DrawingViewSpec::orthographic(StandardView::Front, Placement::new([40.0, 80.0], 0.5)),
    );
    let resolved_reduced = resolve_drawing_sheet(
        &sheet_reduced,
        &bodies,
        TitleBlock::default(),
        Tolerance::default(),
    )
    .expect("resolve 1:2 sheet");
    assert_eq!(resolved_reduced.title_block.scale_label, "1:2");
}

#[test]
fn unannotated_detail_view_remains_sheet_obstacle_for_neighboring_pmi() {
    let (plate, bottom_face, top_face, _, bore_face) = plate_with_bore();
    let bodies: Vec<(&str, &Body)> = vec![("plate", &plate)];
    let datums = vec![DatumFeature {
        id: "datum_a".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("plate", bottom_face),
        datum_kind: DatumGeometryKind::Plane,
    }];
    let frames = vec![
        SemanticFeatureControlFrame {
            id: "fcf_par".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Parallelism,
            diameter_zone: false,
            tolerance_mm: 0.04,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", top_face),
        },
        SemanticFeatureControlFrame {
            id: "fcf_runout".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Runout { total: true },
            diameter_zone: false,
            tolerance_mm: 0.03,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![DatumRefEntry::new('A')],
            target: PmiAnchor::face("plate", bore_face),
        },
    ];

    let sheet_size = DrawingSheet::new(SheetSize::A3).size_mm();
    let proj = project_scene(&bodies, ProjectionView::Front, Tolerance::default());
    let front_origin = [80.0, 120.0];
    let front_bounds = (
        front_origin,
        [
            front_origin[0] + (proj.bounds_max[0] - proj.bounds_min[0]),
            front_origin[1] + (proj.bounds_max[1] - proj.bounds_min[1]),
        ],
    );
    // Place an unannotated detail view immediately to the right of `front` where FCFs would
    // otherwise be placed.
    let detail_bounds = (
        [front_bounds.1[0] + 5.0, front_bounds.0[1] - 10.0],
        [front_bounds.1[0] + 55.0, front_bounds.1[1] + 20.0],
    );
    let detail_rect = [
        detail_bounds.0[0],
        detail_bounds.0[1],
        detail_bounds.1[0],
        detail_bounds.1[1],
    ];
    let inputs = vec![
        SheetViewPmiInput {
            view_name: "front",
            view: ProjectionView::Front,
            is_detail: false,
            eligible_datum_ids: None,
            eligible_frame_ids: None,
            sheet_view_bounds: front_bounds,
            transform: ViewSheetTransform {
                sheet_origin_mm: front_origin,
                view_bounds_min: proj.bounds_min,
                scale: 1.0,
            },
            break_map: None,
            section_plane: None,
        },
        SheetViewPmiInput {
            view_name: "detail_empty",
            view: ProjectionView::Front,
            is_detail: true,
            eligible_datum_ids: Some(BTreeSet::new()),
            eligible_frame_ids: Some(BTreeSet::new()),
            sheet_view_bounds: detail_bounds,
            transform: ViewSheetTransform {
                sheet_origin_mm: detail_bounds.0,
                view_bounds_min: [0.0, 0.0],
                scale: 2.0,
            },
            break_map: None,
            section_plane: None,
        },
    ];

    let projected = project_pmi_to_sheet(sheet_size, &inputs, &bodies, &datums, &frames);
    assert!(
        projected.iter().all(|v| v.view_name != "detail_empty"),
        "unannotated detail view must not receive PMI annotations"
    );
    for v in &projected {
        for d in &v.datums {
            assert!(
                !rects_overlap(d.box_bounds(), detail_rect),
                "datum `{}` collided with unannotated detail view",
                d.datum_id
            );
        }
        for f in &v.frames {
            assert!(
                !rects_overlap(f.box_bounds(), detail_rect),
                "FCF `{}` collided with unannotated detail view",
                f.frame_id
            );
        }
    }
}

#[test]
fn section_view_excludes_clipped_features_from_canonical_assignment() {
    let (plate, bottom_face, top_face, _, _) = plate_with_bore();
    let bodies: Vec<(&str, &Body)> = vec![("plate", &plate)];
    let datums = vec![DatumFeature {
        id: "datum_bottom".to_owned(),
        label: 'A',
        anchor: PmiAnchor::face("plate", bottom_face),
        datum_kind: DatumGeometryKind::Plane,
    }];
    let frames = vec![
        SemanticFeatureControlFrame {
            id: "fcf_top_clipped".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Flatness,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![],
            target: PmiAnchor::face("plate", top_face),
        },
        SemanticFeatureControlFrame {
            id: "fcf_bottom_kept".to_owned(),
            standard: PmiStandard::Iso1101,
            characteristic: SemanticGdtKind::Flatness,
            diameter_zone: false,
            tolerance_mm: 0.05,
            material_condition: MaterialCondition::Rfs,
            datum_frame: vec![],
            target: PmiAnchor::face("plate", bottom_face),
        },
    ];

    let sheet_size = DrawingSheet::new(SheetSize::A3).size_mm();
    let proj = project_scene(&bodies, ProjectionView::Front, Tolerance::default());
    let sec_origin = [80.0, 120.0];
    let sec_bounds = (
        sec_origin,
        [
            sec_origin[0] + (proj.bounds_max[0] - proj.bounds_min[0]),
            sec_origin[1] + (proj.bounds_max[1] - proj.bounds_min[1]),
        ],
    );
    let iso_origin = [240.0, 120.0];
    let iso_proj = project_scene(&bodies, ProjectionView::Iso, Tolerance::default());
    let iso_bounds = (
        iso_origin,
        [
            iso_origin[0] + (iso_proj.bounds_max[0] - iso_proj.bounds_min[0]),
            iso_origin[1] + (iso_proj.bounds_max[1] - iso_proj.bounds_min[1]),
        ],
    );
    // Cut plane at z = 0 with normal +Z discards z > 0 (top_face at z = +6) and keeps z <= 0 (bottom_face at z = -6).
    let cut_plane = SectionPlane::xy(0.0);
    let inputs = vec![
        SheetViewPmiInput {
            view_name: "section_aa",
            view: ProjectionView::Front,
            is_detail: false,
            eligible_datum_ids: None,
            eligible_frame_ids: None,
            sheet_view_bounds: sec_bounds,
            transform: ViewSheetTransform {
                sheet_origin_mm: sec_origin,
                view_bounds_min: proj.bounds_min,
                scale: 1.0,
            },
            break_map: None,
            section_plane: Some(cut_plane),
        },
        SheetViewPmiInput {
            view_name: "iso",
            view: ProjectionView::Iso,
            is_detail: false,
            eligible_datum_ids: None,
            eligible_frame_ids: None,
            sheet_view_bounds: iso_bounds,
            transform: ViewSheetTransform {
                sheet_origin_mm: iso_origin,
                view_bounds_min: iso_proj.bounds_min,
                scale: 1.0,
            },
            break_map: None,
            section_plane: None,
        },
    ];

    let projected = project_pmi_to_sheet(sheet_size, &inputs, &bodies, &datums, &frames);
    let sec_pmi = projected
        .iter()
        .find(|v| v.view_name == "section_aa")
        .expect("section view receives kept bottom features");
    assert!(
        sec_pmi
            .frames
            .iter()
            .any(|f| f.frame_id == "fcf_bottom_kept"),
        "section view must keep unclipped bottom FCF"
    );
    assert!(
        sec_pmi
            .frames
            .iter()
            .all(|f| f.frame_id != "fcf_top_clipped"),
        "section view must NOT receive FCF clipped away on positive side of cut plane"
    );
    let iso_pmi = projected
        .iter()
        .find(|v| v.view_name == "iso")
        .expect("iso view receives clipped top FCF fallback");
    assert!(
        iso_pmi
            .frames
            .iter()
            .any(|f| f.frame_id == "fcf_top_clipped"),
        "clipped top FCF must fall back to unclipped view"
    );
}
