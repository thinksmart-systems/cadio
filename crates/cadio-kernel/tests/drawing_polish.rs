//! Track 2A-3 kernel verification: orthographic break views (Zigzag & SCurve, single/multi-gap,
//! horizontal/vertical, unshortened associative B-Rep dimensions) and associative assembly BOM
//! callout balloon anchoring and collision-free layout.

#![allow(clippy::expect_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use cadio_kernel::capability::Limit;
use cadio_kernel::hlr::{
    BalloonLayoutConfig, BomBalloonTarget, ProjectedCurve2D, ProjectedEdgeKind, ProjectionView,
    TitleBlock, annotation_label, apply_break_view, layout_bom_balloons, point_to_curve_distance,
    project_body, project_scene, resolve_drawing_sheet, resolve_drawing_sheet_with_bom,
    select_occurrence_anchor,
};
use cadio_kernel::{Hole, cut_through_hole, extrude, extrude_on};
use cadio_model::drawing::{
    AnnotationGeometry, AssociativeTarget, BreakInterval, BreakStyle, DrawingAnnotation,
    DrawingError, DrawingSheet, DrawingViewSpec, LinetypeSemantic, Placement, SheetSize,
    StandardView, ToleranceSpec,
};
use cadio_model::{Body, CurveDef, EntityId, Plane, Point3, Profile, Tolerance, Vector3};

fn approx(actual: f64, expected: f64, eps: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= eps,
        "{what}: expected {expected} +/- {eps}, got {actual} (diff {})",
        (actual - expected).abs()
    );
}

/// Build a horizontal cylindrical shaft of length `length_mm` along +X (`x in [0, length_mm]`)
/// and diameter `diameter_mm` centered on the X axis (`y, z in [-r, r]`).
fn horizontal_shaft(length_mm: f64, diameter_mm: f64, tol: Tolerance) -> Body {
    let radius = 0.5 * diameter_mm;
    let yz_plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let half = 0.5 * length_mm;
    extrude_on(
        &Profile::circle(radius),
        yz_plane,
        Limit::offset(half),
        Limit::offset(half),
        tol,
    )
    .expect("horizontal cylindrical shaft")
    .translated([half, 0.0, 0.0])
}

/// Build a rectangular beam of length `length_mm` along +X (`x in [0, length_mm]`), width `20 mm`,
/// height `20 mm`.
fn horizontal_beam(length_mm: f64, tol: Tolerance) -> Body {
    let beam = extrude(
        &Profile::rectangle(length_mm, 20.0),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .expect("beam");
    beam.translated([0.5 * length_mm, 0.0, 0.0])
}

/// Find a straight B-Rep edge spanning `expected_len` along X.
fn long_edge_id(body: &Body, expected_len: f64) -> EntityId {
    body.edges
        .iter()
        .find_map(|edge| {
            let CurveDef::Line {
                direction, length, ..
            } = body.curve(edge.curve)?
            else {
                return None;
            };
            let dx = (direction.x * *length).abs();
            ((dx - expected_len).abs() <= 1e-3).then_some(edge.id)
        })
        .expect("long straight edge")
}

fn translate_body(body: &Body, x: f64, y: f64, z: f64) -> Body {
    body.translated([x, y, z])
}

#[test]
fn orthographic_break_view_shortens_600mm_shaft_to_248mm_and_preserves_true_dimension() {
    let tol = Tolerance::default();
    let shaft = horizontal_shaft(600.0, 20.0, tol);
    let front = project_body(&shaft, "shaft", ProjectionView::Front, tol);
    approx(
        front.bounds_size()[0],
        600.0,
        1e-4,
        "unshortened shaft width",
    );
    approx(front.bounds_size()[1], 20.0, 1e-4, "shaft diameter height");

    for style in [BreakStyle::Zigzag, BreakStyle::SCurve] {
        let br = BreakInterval::horizontal(120.0, 480.0, 8.0, style);
        let broken = apply_break_view("front", &front, &[br]).expect("apply break view");

        // Width shrinks from 600.0 mm to 248.0 mm within 1e-4 mm.
        approx(
            broken.projection.bounds_size()[0],
            248.0,
            1e-4,
            "shortened shaft width",
        );
        approx(
            broken.projection.bounds_size()[1],
            20.0,
            1e-4,
            "shortened shaft diameter",
        );

        // Zero stray segments inside the collapsed gap (120.0, 128.0).
        for seg in &broken.projection.segments {
            match seg.curve {
                ProjectedCurve2D::Line { start, end } => {
                    let mid_x = 0.5 * (start[0] + end[0]);
                    assert!(
                        mid_x <= 120.0 + 1e-6 || mid_x >= 128.0 - 1e-6,
                        "stray line segment inside collapsed gap: {:?}",
                        seg.curve
                    );
                }
                ProjectedCurve2D::Circle { center, .. } | ProjectedCurve2D::Arc { center, .. } => {
                    assert!(
                        center[0] <= 120.0 + 1e-6 || center[0] >= 128.0 - 1e-6,
                        "stray curved segment inside gap: {:?}",
                        seg.curve
                    );
                }
            }
        }

        // Break strokes exist, are tagged LinetypeSemantic::Callout, and meet clipped silhouette ends.
        assert!(
            !broken.break_curves.is_empty(),
            "break style {style:?} emits break strokes"
        );
        assert!(
            broken
                .break_curves
                .iter()
                .all(|curve| curve.linetype == LinetypeSemantic::Callout),
            "all break strokes carry LinetypeSemantic::Callout"
        );

        for (cut_x, side) in [(120.0, "left"), (128.0, "right")] {
            for sil_y in [-10.0, 10.0] {
                let target = [cut_x, sil_y];
                let min_d = broken
                    .break_curves
                    .iter()
                    .map(|c| point_to_curve_distance(target, c.curve))
                    .fold(f64::INFINITY, f64::min);
                assert!(
                    min_d <= 1e-4,
                    "{style:?} {side} break curve must touch clipped silhouette endpoint {target:?}, min_d={min_d}"
                );
            }
        }

        // Associative overall linear dimension across shaft ends preserves true 600.00 mm value
        // while remapping paper witness coordinates to the shortened 248.0 mm span.
        let seam = long_edge_id(&shaft, 600.0);
        let overall_dim = DrawingAnnotation::new(AnnotationGeometry::Linear {
            start_mm: [0.0, 10.0],
            end_mm: [600.0, 10.0],
            offset_mm: [300.0, 22.0],
            value_mm: 600.0,
            label: "600.00".to_owned(),
        })
        .following(AssociativeTarget::entity("shaft", seam));

        let sheet = DrawingSheet::new(SheetSize::A3)
            .with_view(
                "front",
                DrawingViewSpec::Orthographic {
                    view: StandardView::Front,
                    placement: Placement::new([30.0, 80.0], 1.0),
                    breaks: vec![br],
                },
            )
            .with_annotations("front", [overall_dim]);

        let resolved =
            resolve_drawing_sheet(&sheet, &[("shaft", &shaft)], TitleBlock::default(), tol)
                .expect("resolved broken shaft sheet");
        let view = &resolved.views[0];
        approx(view.size_mm()[0], 248.0, 1e-4, "resolved broken view width");
        assert!(
            view.curves
                .iter()
                .any(|c| c.linetype == LinetypeSemantic::Callout),
            "resolved view includes callout break strokes"
        );
        let ann = &view.annotations[0];
        let label = annotation_label(&ann.geometry, ToleranceSpec::None, true);
        assert_eq!(label, "600.00", "true unshortened B-Rep dimension text");
        let AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            value_mm,
            ..
        } = &ann.geometry
        else {
            panic!("expected linear annotation");
        };
        approx(*value_mm, 600.0, 1e-4, "true unshortened B-Rep value_mm");
        approx(
            (end_mm[0] - start_mm[0]).abs(),
            248.0,
            1e-4,
            "paper witness span matches shortened shaft",
        );
    }
}

#[test]
fn multi_gap_horizontal_vertical_and_arc_circle_break_clipping_works_cleanly() {
    let tol = Tolerance::default();
    let beam = horizontal_beam(600.0, tol);
    // Cut a bore centered at x = 200.0 so the first break slices right through a circular edge.
    let bored_beam = cut_through_hole(&beam, Hole::at(200.0, 0.0, 6.0)).expect("bored beam");
    let top = project_body(&bored_beam, "beam", ProjectionView::Top, tol);

    let breaks = vec![
        BreakInterval::horizontal(100.0, 200.0, 8.0, BreakStyle::Zigzag),
        BreakInterval::horizontal(350.0, 500.0, 10.0, BreakStyle::SCurve),
    ];
    let broken = apply_break_view("top", &top, &breaks).expect("multi-gap break");
    // Expected width: 600 - (100 - 8) - (150 - 10) = 600 - 92 - 140 = 368.0 mm.
    approx(
        broken.projection.bounds_size()[0],
        368.0,
        1e-3,
        "multi-gap shortened width",
    );
    // Clipped bore circle becomes an exact Arc on the retained side x >= 200 -> shifted to x >= 108.
    assert!(
        broken
            .projection
            .segments
            .iter()
            .any(|seg| matches!(seg.curve, ProjectedCurve2D::Arc { .. })),
        "circle split by break boundary emits exact surviving Arc"
    );

    // Vertical break on a tall vertical column (600 mm along Z, front view maps Z -> Y).
    let column = extrude(
        &Profile::rectangle(24.0, 24.0),
        Limit::offset(300.0),
        Limit::offset(300.0),
        tol,
    )
    .expect("vertical column")
    .translated([0.0, 0.0, 300.0]);
    let col_front = project_body(&column, "col", ProjectionView::Front, tol);
    approx(col_front.bounds_size()[1], 600.0, 1e-4, "column height");
    let v_break = BreakInterval::vertical(100.0, 500.0, 10.0, BreakStyle::Zigzag);
    let broken_col = apply_break_view("front", &col_front, &[v_break]).expect("vertical break");
    // 600 - (400 - 10) = 210.0 mm.
    approx(
        broken_col.projection.bounds_size()[1],
        210.0,
        1e-4,
        "shortened vertical column height",
    );
}

#[test]
fn six_occurrence_assembly_places_collision_free_visible_bom_balloons_deterministically() {
    let tol = Tolerance::default();
    let plate = extrude(
        &Profile::rectangle(26.0, 18.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("plate");
    let block = extrude(
        &Profile::rectangle(16.0, 16.0),
        Limit::offset(8.0),
        Limit::offset(8.0),
        tol,
    )
    .expect("block");
    let pin = extrude(
        &Profile::circle(5.0),
        Limit::offset(9.0),
        Limit::offset(9.0),
        tol,
    )
    .expect("pin");

    let occs = vec![
        (
            "occ_1",
            "def_plate",
            1_u32,
            translate_body(&plate, 0.0, 0.0, 0.0),
        ),
        (
            "occ_2",
            "def_block",
            2_u32,
            translate_body(&block, 36.0, 0.0, 4.0),
        ),
        (
            "occ_3",
            "def_pin",
            3_u32,
            translate_body(&pin, 64.0, 0.0, 0.0),
        ),
        (
            "occ_4",
            "def_plate",
            1_u32,
            translate_body(&plate, 0.0, 0.0, 30.0),
        ),
        (
            "occ_5",
            "def_block",
            2_u32,
            translate_body(&block, 36.0, 0.0, 30.0),
        ),
        (
            "occ_6",
            "def_pin",
            3_u32,
            translate_body(&pin, 64.0, 0.0, 30.0),
        ),
    ];
    let scene: Vec<(&str, &Body)> = occs.iter().map(|(id, _, _, b)| (*id, b)).collect();
    let targets: Vec<BomBalloonTarget> = occs
        .iter()
        .map(|(occ, def, item, _)| BomBalloonTarget {
            occurrence_id: (*occ).to_owned(),
            definition_id: (*def).to_owned(),
            item_number: *item,
        })
        .collect();
    let config = BalloonLayoutConfig {
        radius_mm: 4.5,
        min_clearance_mm: 2.5,
        rail_offset_mm: 12.0,
    };

    for view in [ProjectionView::Front, ProjectionView::Iso] {
        let proj = project_scene(&scene, view, tol);
        let first = layout_bom_balloons(&proj, &targets, config).expect("first balloon layout");
        let second = layout_bom_balloons(&proj, &targets, config).expect("second balloon layout");
        assert_eq!(
            first, second,
            "K0 byte-identical balloon coordinates on {view:?}"
        );
        assert_eq!(first.len(), 6);

        let mut placed = Vec::new();
        for (target, geom) in targets.iter().zip(&first) {
            let AnnotationGeometry::BomBalloon {
                anchor_mm,
                center_mm,
                radius_mm,
                item_number,
                occurrence_id,
                definition_id,
            } = geom
            else {
                panic!("expected BomBalloon");
            };
            assert_eq!(*item_number, target.item_number);
            assert_eq!(occurrence_id, &target.occurrence_id);
            assert_eq!(definition_id, &target.definition_id);
            approx(*radius_mm, config.radius_mm, 1e-12, "balloon radius");

            // Anchor must lie strictly on a VISIBLE or SILHOUETTE segment owned by this occurrence.
            let min_visible_dist = proj
                .segments
                .iter()
                .filter(|seg| {
                    seg.source_body == target.occurrence_id
                        && matches!(
                            seg.kind,
                            ProjectedEdgeKind::Visible | ProjectedEdgeKind::Silhouette
                        )
                })
                .map(|seg| point_to_curve_distance(*anchor_mm, seg.curve))
                .fold(f64::INFINITY, f64::min);
            assert!(
                min_visible_dist <= 1e-6,
                "anchor {:?} for {} must lie on visible geometry on {view:?}, dist={min_visible_dist}",
                anchor_mm,
                target.occurrence_id
            );
            placed.push((*anchor_mm, *center_mm, *radius_mm));
        }

        // Pairwise non-overlapping clearance across ALL 6 balloons.
        for i in 0..placed.len() {
            for j in (i + 1)..placed.len() {
                let dx = placed[i].1[0] - placed[j].1[0];
                let dy = placed[i].1[1] - placed[j].1[1];
                let dist = dx.hypot(dy);
                let required = placed[i].2 + placed[j].2 + config.min_clearance_mm;
                assert!(
                    dist + 1e-6 >= required,
                    "balloons {i} and {j} overlap on {view:?}: dist={dist} < required={required}"
                );
            }
        }
    }

    // Dynamic BOM re-synchronization via resolve_drawing_sheet_with_bom.
    let front_proj = project_scene(&scene, ProjectionView::Front, tol);
    let initial_balloons = layout_bom_balloons(&front_proj, &targets, config).expect("balloons");
    let sheet = DrawingSheet::new(SheetSize::A3)
        .with_view(
            "front",
            DrawingViewSpec::orthographic(StandardView::Front, Placement::new([40.0, 60.0], 1.0)),
        )
        .with_annotations(
            "front",
            initial_balloons.into_iter().map(DrawingAnnotation::new),
        );

    // Shift canonical BOM ordering: def_plate -> 4, def_block -> 1, def_pin -> 2.
    let mut updated_bom = BTreeMap::new();
    for (occ, def, _, _) in &occs {
        let new_num = match *def {
            "def_block" => 1,
            "def_pin" => 2,
            _ => 4,
        };
        updated_bom.insert((*occ).to_owned(), ((*def).to_owned(), new_num));
    }
    let resolved =
        resolve_drawing_sheet_with_bom(&sheet, &scene, &updated_bom, TitleBlock::default(), tol)
            .expect("resolve with updated BOM");
    for ann in &resolved.views[0].annotations {
        let AnnotationGeometry::BomBalloon {
            item_number,
            occurrence_id,
            ..
        } = &ann.geometry
        else {
            panic!("expected BomBalloon");
        };
        assert_eq!(*item_number, updated_bom[occurrence_id].1);
    }
}

#[test]
fn invalid_breaks_and_occluded_or_unknown_balloon_targets_refuse_explicitly() {
    let tol = Tolerance::default();
    let shaft = horizontal_shaft(600.0, 20.0, tol);
    let front = project_body(&shaft, "shaft", ProjectionView::Front, tol);
    let iso = project_body(&shaft, "shaft", ProjectionView::Iso, tol);

    // Non-orthographic view refuses.
    assert!(matches!(
        apply_break_view(
            "iso",
            &iso,
            &[BreakInterval::horizontal(120.0, 480.0, 8.0, BreakStyle::Zigzag)]
        ),
        Err(DrawingError::InvalidBreak { view, .. }) if view == "iso"
    ));

    // start >= end, gap <= 0, overlapping, over-spanning full view, or leaving zero geometry on one side.
    for bad in [
        vec![BreakInterval::horizontal(
            480.0,
            120.0,
            8.0,
            BreakStyle::Zigzag,
        )],
        vec![BreakInterval::horizontal(
            120.0,
            480.0,
            0.0,
            BreakStyle::Zigzag,
        )],
        vec![
            BreakInterval::horizontal(100.0, 300.0, 8.0, BreakStyle::Zigzag),
            BreakInterval::horizontal(250.0, 450.0, 8.0, BreakStyle::Zigzag),
        ],
        vec![BreakInterval::horizontal(
            -10.0,
            610.0,
            8.0,
            BreakStyle::Zigzag,
        )],
        vec![BreakInterval::horizontal(
            0.0,
            300.0,
            8.0,
            BreakStyle::Zigzag,
        )],
        vec![BreakInterval::horizontal(
            300.0,
            600.0,
            8.0,
            BreakStyle::Zigzag,
        )],
    ] {
        assert!(
            matches!(
                apply_break_view("front", &front, &bad),
                Err(DrawingError::InvalidBreak { view, .. }) if view == "front"
            ),
            "expected InvalidBreak for {bad:?}"
        );
    }

    // Unknown occurrence target refuses explicitly by occurrence name.
    assert!(matches!(
        select_occurrence_anchor(&front, "ghost_occ"),
        Err(DrawingError::InvalidBalloonTarget { occurrence, .. }) if occurrence == "ghost_occ"
    ));

    // 100%-occluded occurrence behind a much larger foreground wall refuses in Front view (-Y view_forward:
    // smaller depth = larger Y! Let's place front wall at y = +40 and small hidden block at y = -40).
    let front_wall = translate_body(
        &extrude(
            &Profile::rectangle(100.0, 10.0),
            Limit::offset(40.0),
            Limit::offset(40.0),
            tol,
        )
        .expect("wall"),
        0.0,
        40.0,
        0.0,
    );
    let hidden_block = translate_body(
        &extrude(
            &Profile::rectangle(12.0, 10.0),
            Limit::offset(6.0),
            Limit::offset(6.0),
            tol,
        )
        .expect("hidden block"),
        0.0,
        -40.0,
        0.0,
    );
    let occluded_proj = project_scene(
        &[("front_wall", &front_wall), ("hidden_block", &hidden_block)],
        ProjectionView::Front,
        tol,
    );
    assert!(
        select_occurrence_anchor(&occluded_proj, "front_wall").is_ok(),
        "foreground wall is visible"
    );
    assert!(
        matches!(
            select_occurrence_anchor(&occluded_proj, "hidden_block"),
            Err(DrawingError::InvalidBalloonTarget { occurrence, .. }) if occurrence == "hidden_block"
        ),
        "100% occluded occurrence must refuse cleanly"
    );
}
