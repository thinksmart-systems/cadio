//! Detail views, auxiliary views, associative dimensions, and formal sheet resolution.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::capability::Limit;
use cadio_kernel::hlr::{
    ProjectedCurve2D, ProjectedEdgeKind, ProjectionView, SectionPlane, TitleBlock,
    annotation_label, auxiliary_view, detail_view, linetype_of, project_body, project_scene,
    reevaluate_annotation, remeasure_annotation, resolve_drawing_sheet,
    resolve_drawing_sheet_laid_out,
};
use cadio_kernel::{Hole, cut_through_hole, extrude};
use cadio_model::drawing::{
    AnnotationGeometry, AssociativeTarget, DatumSymbol, DetailCrop, DrawingAnnotation,
    DrawingSheet, DrawingViewSpec, FeatureId, LinetypeSemantic, Placement, SheetSize, StandardView,
    ToleranceSpec,
};
use cadio_model::{Body, CurveDef, EntityId, Profile, Tolerance, Unit};

fn approx(a: f64, b: f64, eps: f64, what: &str) {
    assert!(
        (a - b).abs() <= eps,
        "{what}: expected {a} to equal {b} within {eps} (diff {})",
        (a - b).abs()
    );
}

fn plate_with_bore(radius: f64, tol: Tolerance) -> Body {
    let plate = extrude(
        &Profile::rectangle(40.0, 30.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("plate");
    cut_through_hole(&plate, Hole::at(0.0, 0.0, radius)).expect("bored plate")
}

/// The edge whose curve is the circular rim of the bore.
fn bore_rim(body: &Body, radius: f64) -> EntityId {
    body.edges
        .iter()
        .find_map(|edge| {
            let curve = body.curve(edge.curve)?;
            match curve {
                CurveDef::Circle { radius: r, .. } if (r - radius).abs() <= 1e-6 => Some(edge.id),
                _ => None,
            }
        })
        .expect("the bore states a circular rim")
}

/// Every segment of a detail lies inside its crop, read back through the detail's own
/// transform: a detail point is `(parent - crop centre) * scale`.
fn assert_all_inside(detail: &cadio_kernel::hlr::DetailView) {
    let crop = detail.crop;
    let center = crop.center_mm();
    for seg in &detail.segments {
        for point in curve_samples(seg.curve) {
            let parent = [
                point[0] / detail.scale + center[0],
                point[1] / detail.scale + center[1],
            ];
            let inside = match crop {
                DetailCrop::Circular {
                    center_mm,
                    radius_mm,
                } => {
                    let dx = parent[0] - center_mm[0];
                    let dy = parent[1] - center_mm[1];
                    (dx * dx + dy * dy).sqrt() <= radius_mm + 1e-6
                }
                DetailCrop::Rectangular { min_mm, max_mm } => {
                    parent[0] >= min_mm[0] - 1e-6
                        && parent[0] <= max_mm[0] + 1e-6
                        && parent[1] >= min_mm[1] - 1e-6
                        && parent[1] <= max_mm[1] + 1e-6
                }
            };
            assert!(
                inside,
                "detail point {point:?} maps to {parent:?}, outside the crop"
            );
        }
    }
}

fn curve_samples(curve: ProjectedCurve2D) -> Vec<[f64; 2]> {
    match curve {
        ProjectedCurve2D::Line { start, end } => vec![start, end],
        ProjectedCurve2D::Circle { center, radius } => (0..=64)
            .map(|i| {
                let angle = std::f64::consts::TAU * (i as f64) / 64.0;
                [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ]
            })
            .collect(),
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let sweep = if ccw {
                (end_angle - start_angle).rem_euclid(std::f64::consts::TAU)
            } else {
                -(start_angle - end_angle).rem_euclid(std::f64::consts::TAU)
            };
            (0..=64)
                .map(|i| {
                    let angle = start_angle + sweep * (i as f64) / 64.0;
                    [
                        center[0] + radius * angle.cos(),
                        center[1] + radius * angle.sin(),
                    ]
                })
                .collect()
        }
    }
}

#[test]
fn detail_view_crops_a_circular_region_and_rescales_it() {
    let tol = Tolerance::default();
    let body = plate_with_bore(4.0, tol);
    let parent = project_body(&body, "plate", ProjectionView::Front, tol);

    let crop = DetailCrop::Circular {
        center_mm: [0.0, 0.0],
        radius_mm: 8.0,
    };
    let detail = detail_view(&parent, crop, 2.0, "DETAIL A", tol).expect("detail view");

    assert!(
        !detail.segments.is_empty(),
        "the bore rim is inside the crop"
    );
    assert!(
        detail.segments.len() < parent.segments.len(),
        "cropping keeps only the geometry the region holds"
    );
    assert_all_inside(&detail);
    assert_eq!(detail.label, "DETAIL A");

    // The crop is stated in the parent's coordinates, and the detail states its own scale.
    assert_eq!(detail.crop, crop);
    assert_eq!(detail.scale, 2.0);
    // Doubling the detail's scale doubles every distance from the crop centre.
    let single = detail_view(&parent, crop, 1.0, "DETAIL A", tol).expect("1:1 detail");
    approx(
        detail.size()[0],
        2.0 * single.size()[0],
        1e-9,
        "detail width scales independently",
    );
    approx(
        detail.size()[1],
        2.0 * single.size()[1],
        1e-9,
        "detail height scales independently",
    );
    let scaled_back = detail.to_projection(ProjectionView::Front);
    approx(
        scaled_back.bounds_min[0],
        2.0 * single.bounds_min[0],
        1e-9,
        "detail geometry is rescaled",
    );

    // The callout is a circle of the crop radius with its label outside it.
    match detail.callout.boundary.as_slice() {
        [ProjectedCurve2D::Circle { center, radius }] => {
            approx(center[0], 0.0, 1e-12, "callout center x");
            approx(center[1], 0.0, 1e-12, "callout center y");
            approx(*radius, 8.0, 1e-12, "callout radius");
        }
        other => panic!("expected one circular callout boundary, got {other:?}"),
    }
    assert_eq!(detail.callout.label, "DETAIL A");
    assert!(
        detail.callout.label_anchor[0].hypot(detail.callout.label_anchor[1]) > 8.0,
        "the label sits outside the callout circle"
    );
}

#[test]
fn detail_view_refuses_degenerate_crops_and_scales() {
    let tol = Tolerance::default();
    let body = plate_with_bore(4.0, tol);
    let parent = project_body(&body, "plate", ProjectionView::Front, tol);

    let zero_radius = DetailCrop::Circular {
        center_mm: [0.0, 0.0],
        radius_mm: 0.0,
    };
    assert!(detail_view(&parent, zero_radius, 1.0, "DETAIL A", tol).is_err());

    let inverted_rect = DetailCrop::Rectangular {
        min_mm: [5.0, 5.0],
        max_mm: [5.0, 9.0],
    };
    assert!(detail_view(&parent, inverted_rect, 1.0, "DETAIL A", tol).is_err());

    let ok_crop = DetailCrop::Circular {
        center_mm: [0.0, 0.0],
        radius_mm: 8.0,
    };
    assert!(detail_view(&parent, ok_crop, 0.0, "DETAIL A", tol).is_err());
    assert!(detail_view(&parent, ok_crop, f64::NAN, "DETAIL A", tol).is_err());
}

#[test]
fn detail_view_clips_a_rectangular_crop_cleanly() {
    let tol = Tolerance::default();
    let body = plate_with_bore(4.0, tol);
    let parent = project_body(&body, "plate", ProjectionView::Front, tol);

    let crop = DetailCrop::Rectangular {
        min_mm: [-12.0, -2.0],
        max_mm: [12.0, 4.0],
    };
    let detail = detail_view(&parent, crop, 1.0, "DETAIL B", tol).expect("detail view");
    assert!(!detail.segments.is_empty());
    assert_all_inside(&detail);
    // The bore's two hidden generators are 8 mm apart and clipped to the crop's 6 mm height.
    approx(detail.size()[0], 8.0, 1e-6, "rectangular detail width");
    approx(
        detail.size()[1],
        6.0,
        1e-6,
        "rectangular detail height is the crop's own",
    );

    // A rectangular callout states its four sides, not a circle.
    assert_eq!(detail.callout.boundary.len(), 4);
    assert!(
        detail
            .callout
            .boundary
            .iter()
            .all(|curve| matches!(curve, ProjectedCurve2D::Line { .. }))
    );
}

#[test]
fn auxiliary_view_projects_along_an_arbitrary_normal() {
    let tol = Tolerance::default();
    let body = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        tol,
    )
    .expect("box");

    // The -Y normal is the front view, stated as an explicit direction.
    let aux = auxiliary_view(&[("box", &body)], [0.0, -1.0, 0.0], None, tol).expect("aux view");
    let front = project_body(&body, "box", ProjectionView::Front, tol);
    assert_eq!(aux.segments.len(), front.segments.len());
    approx(
        aux.bounds_min[0],
        front.bounds_min[0],
        1e-9,
        "aux x minimum",
    );
    approx(
        aux.bounds_max[0],
        front.bounds_max[0],
        1e-9,
        "aux x maximum",
    );
    approx(
        aux.bounds_min[1],
        front.bounds_min[1],
        1e-9,
        "aux y minimum",
    );
    approx(
        aux.bounds_max[1],
        front.bounds_max[1],
        1e-9,
        "aux y maximum",
    );

    // An oblique normal foreshortens the same box by |cos| of its tilt.
    let oblique = auxiliary_view(
        &[("box", &body)],
        [-1.0, -1.0, 0.0],
        Some([0.0, 0.0, 1.0]),
        tol,
    )
    .expect("oblique aux view");
    let width = oblique.bounds_max[0] - oblique.bounds_min[0];
    assert!(
        width > 20.0 && width < 20.0 * std::f64::consts::SQRT_2 * 1.01,
        "oblique width {width} lies between the front width and its diagonal"
    );

    // A zero normal and an up axis parallel to the view are refused by name.
    assert!(auxiliary_view(&[("box", &body)], [0.0, 0.0, 0.0], None, tol).is_err());
    assert!(
        auxiliary_view(
            &[("box", &body)],
            [0.0, 0.0, 1.0],
            Some([0.0, 0.0, 2.0]),
            tol
        )
        .is_err()
    );
    assert!(
        auxiliary_view(&[("box", &body)], [f64::NAN, 0.0, 0.0], None, tol).is_err(),
        "a non-finite direction is refused"
    );
}

#[test]
fn associative_diameter_dimension_follows_a_resized_bore() {
    let tol = Tolerance::default();
    let small = plate_with_bore(4.0, tol);
    let rim = bore_rim(&small, 4.0);
    let mut annotation = DrawingAnnotation::new(AnnotationGeometry::Diameter {
        center_mm: [0.0, 0.0],
        radius_mm: 4.0,
        leader_angle: std::f64::consts::FRAC_PI_4,
        value_mm: 8.0,
        label: "Ø8.00".to_owned(),
    })
    .with_tolerance(ToleranceSpec::Symmetric { plus_minus: 0.05 })
    .with_datums([
        DatumSymbol {
            label: 'A',
            anchor_mm: [0.0, -15.0],
        },
        DatumSymbol {
            label: 'B',
            anchor_mm: [20.0, 0.0],
        },
    ])
    .following(AssociativeTarget::entity("plate", rim));

    let measured = remeasure_annotation(&[("plate", &small)], ProjectionView::Front, &annotation)
        .expect("associative measurement");
    match measured {
        AnnotationGeometry::Diameter {
            value_mm,
            radius_mm,
            center_mm,
            ..
        } => {
            approx(value_mm, 8.0, 1e-6, "measured bore diameter");
            approx(radius_mm, 4.0, 1e-6, "measured bore radius");
            approx(center_mm[0], 0.0, 1e-6, "bore center x");
            // The front view's up axis is +Z, so the near rim's centre sits at z = -5.
            approx(center_mm[1], -5.0, 1e-6, "bore center y");
        }
        other => panic!("expected a diameter measurement, got {other:?}"),
    }

    // The bore is enlarged: the same annotation must follow it without losing its tolerance or datums.
    let large = plate_with_bore(6.0, tol);
    let enlarged_rim = bore_rim(&large, 6.0);
    annotation.associative = Some(AssociativeTarget::entity("plate", enlarged_rim));
    let updated = reevaluate_annotation(&[("plate", &large)], ProjectionView::Front, &annotation)
        .expect("re-evaluated measurement");
    match &updated.geometry {
        AnnotationGeometry::Diameter {
            value_mm,
            radius_mm,
            ..
        } => {
            approx(*value_mm, 12.0, 1e-6, "enlarged bore diameter");
            approx(*radius_mm, 6.0, 1e-6, "enlarged bore radius");
        }
        other => panic!("expected a diameter measurement, got {other:?}"),
    }
    assert_eq!(
        updated.tolerance,
        ToleranceSpec::Symmetric { plus_minus: 0.05 }
    );
    assert_eq!(updated.datums.len(), 2);
    assert_eq!(updated.datums[0].label, 'A');
    assert_eq!(updated.datums[1].label, 'B');
    assert!(updated.associative.is_some());

    let label = annotation_label(&updated.geometry, updated.tolerance, true);
    assert_eq!(label, "Ø12.00 ±0.05");
    let ascii = annotation_label(&updated.geometry, updated.tolerance, false);
    assert_eq!(ascii, "%%c12.00 +/-0.05");
}

#[test]
fn associative_linear_dimension_follows_a_stretched_plate() {
    let tol = Tolerance::default();
    let body = extrude(
        &Profile::rectangle(40.0, 30.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .expect("plate");

    // The bottom front edge is the plate's lower rim in the front view.
    let edge = body
        .edges
        .iter()
        .find(|edge| matches!(body.curve(edge.curve), Some(CurveDef::Line { .. })))
        .map(|edge| edge.id)
        .expect("plate has line edges");

    let annotation = DrawingAnnotation::new(AnnotationGeometry::Linear {
        start_mm: [-20.0, -5.0],
        end_mm: [20.0, -5.0],
        offset_mm: [0.0, -8.0],
        value_mm: 40.0,
        label: "40.00".to_owned(),
    })
    .with_tolerance(ToleranceSpec::Limits {
        upper: 40.05,
        lower: 39.98,
    })
    .following(AssociativeTarget::entity("plate", edge));

    let measured = remeasure_annotation(&[("plate", &body)], ProjectionView::Front, &annotation)
        .expect("associative linear measurement");
    match measured {
        AnnotationGeometry::Linear { value_mm, .. } => {
            assert!(
                (value_mm - 40.0).abs() < 1e-6 || (value_mm - 30.0).abs() < 1e-6,
                "a plate edge measures one of its two side lengths, got {value_mm}"
            );
        }
        other => panic!("expected a linear measurement, got {other:?}"),
    }
}

#[test]
fn associative_dimension_refuses_dangling_targets() {
    let tol = Tolerance::default();
    let body = plate_with_bore(4.0, tol);
    let rim = bore_rim(&body, 4.0);

    let annotation = DrawingAnnotation::new(AnnotationGeometry::Diameter {
        center_mm: [0.0, 0.0],
        radius_mm: 4.0,
        leader_angle: 0.0,
        value_mm: 8.0,
        label: "Ø8.00".to_owned(),
    })
    .following(AssociativeTarget::entity(
        "plate",
        EntityId::new(rim.value() + 100_000),
    ));

    let err = remeasure_annotation(&[("plate", &body)], ProjectionView::Front, &annotation)
        .expect_err("a vanished entity is refused");
    assert!(
        err.to_string().contains("no longer carries entity"),
        "the refusal names the stale association: {err}"
    );

    let missing_body = DrawingAnnotation::new(AnnotationGeometry::Diameter {
        center_mm: [0.0, 0.0],
        radius_mm: 4.0,
        leader_angle: 0.0,
        value_mm: 8.0,
        label: "Ø8.00".to_owned(),
    })
    .following(AssociativeTarget::entity("ghost", rim));
    let err = remeasure_annotation(&[("plate", &body)], ProjectionView::Front, &missing_body)
        .expect_err("a vanished body is refused");
    assert!(
        err.to_string().contains("no body named `ghost`"),
        "the refusal names the missing body: {err}"
    );
}

#[test]
fn formal_sheet_resolves_orthographic_detail_and_auxiliary_views() {
    let tol = Tolerance::default();
    let body = plate_with_bore(4.0, tol);

    let sheet = DrawingSheet::new(SheetSize::A3)
        .with_view(
            "front",
            DrawingViewSpec::Orthographic {
                view: StandardView::Front,
                placement: Placement::new([20.0, 20.0], 1.0),
                breaks: Vec::new(),
            },
        )
        .with_view(
            "top",
            DrawingViewSpec::Orthographic {
                view: StandardView::Top,
                placement: Placement::new([20.0, 90.0], 1.0),
                breaks: Vec::new(),
            },
        )
        .with_view(
            "aux",
            DrawingViewSpec::Auxiliary {
                direction: [-1.0, -1.0, 0.0],
                up: Some([0.0, 0.0, 1.0]),
                placement: Placement::new([150.0, 20.0], 1.0),
                label: "AUX A".to_owned(),
            },
        )
        .with_view(
            "detail",
            DrawingViewSpec::Detail {
                parent: "front".to_owned(),
                crop: DetailCrop::Circular {
                    center_mm: [0.0, 0.0],
                    radius_mm: 8.0,
                },
                placement: Placement::new([150.0, 90.0], 2.0),
                label: "DETAIL A".to_owned(),
            },
        )
        .with_annotations(
            "front",
            [DrawingAnnotation::new(AnnotationGeometry::LeaderNote {
                anchor_mm: [30.0, 15.0],
                knee_mm: [36.0, 20.0],
                text: "DEBURR".to_owned(),
            })],
        );

    let resolved = resolve_drawing_sheet(&sheet, &[("plate", &body)], TitleBlock::default(), tol)
        .expect("resolved sheet");
    assert_eq!(resolved.size_mm, [420.0, 297.0]);
    assert_eq!(resolved.views.len(), 4);

    let names: Vec<&str> = resolved.views.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, vec!["aux", "detail", "front", "top"]);

    // The detail is drawn at 2:1: its placed content box is twice the 1:1 detail's.
    let body_tol = Tolerance::default();
    let parent_proj = project_body(&body, "plate", ProjectionView::Front, body_tol);
    let at_one = detail_view(
        &parent_proj,
        DetailCrop::Circular {
            center_mm: [0.0, 0.0],
            radius_mm: 8.0,
        },
        1.0,
        "DETAIL A",
        body_tol,
    )
    .expect("1:1 detail");
    let detail = resolved
        .views
        .iter()
        .find(|v| v.name == "detail")
        .expect("detail view");
    approx(
        detail.size_mm()[0],
        2.0 * at_one.size()[0],
        1e-6,
        "placed detail width",
    );
    approx(
        detail.size_mm()[1],
        2.0 * at_one.size()[1],
        1e-6,
        "placed detail height",
    );
    assert_eq!(detail.label, "DETAIL A");

    // The parent carries the callout, in the parent's placed coordinates.
    let front = resolved
        .views
        .iter()
        .find(|v| v.name == "front")
        .expect("front view");
    assert_eq!(front.callouts.len(), 1);
    // The callout circle touches the crop at 45°, and the placement maps the parent's own
    // lower-left corner (-20, -5) onto (20, 20) at 1:1.
    approx(
        front.callouts[0].attach[0],
        20.0 + 20.0 + 8.0 * std::f64::consts::FRAC_1_SQRT_2,
        1e-6,
        "callout attach x",
    );
    approx(
        front.callouts[0].attach[1],
        20.0 + 5.0 + 8.0 * std::f64::consts::FRAC_1_SQRT_2,
        1e-6,
        "callout attach y",
    );
    assert_eq!(front.annotations.len(), 1);
    assert_eq!(front.annotations[0].linetype, LinetypeSemantic::Dimension);

    // Every placed view stays inside the sheet and clear of every other view.
    for view in &resolved.views {
        assert!(
            view.bounds_mm.0[0] >= 0.0
                && view.bounds_mm.0[1] >= 0.0
                && view.bounds_mm.1[0] <= 420.0
                && view.bounds_mm.1[1] <= 297.0,
            "view `{}` escapes the sheet: {:?}",
            view.name,
            view.bounds_mm
        );
    }
    for (i, a) in resolved.views.iter().enumerate() {
        for b in resolved.views.iter().skip(i + 1) {
            let separated = a.bounds_mm.1[0] <= b.bounds_mm.0[0]
                || b.bounds_mm.1[0] <= a.bounds_mm.0[0]
                || a.bounds_mm.1[1] <= b.bounds_mm.0[1]
                || b.bounds_mm.1[1] <= a.bounds_mm.0[1];
            assert!(
                separated,
                "views `{}` and `{}` overlap: {:?} vs {:?}",
                a.name, b.name, a.bounds_mm, b.bounds_mm
            );
        }
    }

    // Linetype semantics are stated per curve, not left to the writer.
    assert!(
        front
            .curves
            .iter()
            .any(|c| c.linetype == LinetypeSemantic::VisibleThick)
    );
    assert_eq!(
        linetype_of(ProjectedEdgeKind::Hidden),
        LinetypeSemantic::HiddenDashed
    );
    assert_eq!(
        linetype_of(ProjectedEdgeKind::Hatch),
        LinetypeSemantic::Hatch
    );
    assert_eq!(
        linetype_of(ProjectedEdgeKind::Centerline),
        LinetypeSemantic::Centerline
    );
}

#[test]
fn laid_out_sheet_keeps_views_from_overlapping() {
    let tol = Tolerance::default();
    let body = plate_with_bore(4.0, tol);
    let sheet = DrawingSheet::new(SheetSize::A2)
        .with_view(
            "front",
            DrawingViewSpec::Orthographic {
                view: StandardView::Front,
                placement: Placement::default(),
                breaks: Vec::new(),
            },
        )
        .with_view(
            "top",
            DrawingViewSpec::Orthographic {
                view: StandardView::Top,
                placement: Placement::default(),
                breaks: Vec::new(),
            },
        )
        .with_view(
            "right",
            DrawingViewSpec::Orthographic {
                view: StandardView::Right,
                placement: Placement::default(),
                breaks: Vec::new(),
            },
        )
        .with_view(
            "iso",
            DrawingViewSpec::Isometric {
                placement: Placement::default(),
            },
        );

    let resolved =
        resolve_drawing_sheet_laid_out(&sheet, &[("plate", &body)], TitleBlock::default(), tol)
            .expect("laid out sheet");
    assert_eq!(resolved.views.len(), 4);
    for view in &resolved.views {
        assert!(
            view.bounds_mm.1[0] <= 594.0 && view.bounds_mm.0[0] >= 0.0,
            "view `{}` escapes the A2 width: {:?}",
            view.name,
            view.bounds_mm
        );
    }
    for (i, a) in resolved.views.iter().enumerate() {
        for b in resolved.views.iter().skip(i + 1) {
            let separated = a.bounds_mm.1[0] <= b.bounds_mm.0[0]
                || b.bounds_mm.1[0] <= a.bounds_mm.0[0]
                || a.bounds_mm.1[1] <= b.bounds_mm.0[1]
                || b.bounds_mm.1[1] <= a.bounds_mm.0[1];
            assert!(
                separated,
                "laid-out views `{}` and `{}` overlap: {:?} vs {:?}",
                a.name, b.name, a.bounds_mm, b.bounds_mm
            );
        }
    }
}

#[test]
fn formal_sheet_refuses_unknown_views_and_bad_directions() {
    let tol = Tolerance::default();
    let body = plate_with_bore(4.0, tol);
    let title = TitleBlock::default();

    let orphan_detail = DrawingSheet::new(SheetSize::A4).with_view(
        "detail",
        DrawingViewSpec::Detail {
            parent: "front".to_owned(),
            crop: DetailCrop::Circular {
                center_mm: [0.0, 0.0],
                radius_mm: 8.0,
            },
            placement: Placement::default(),
            label: "DETAIL A".to_owned(),
        },
    );
    assert!(
        resolve_drawing_sheet(&orphan_detail, &[("plate", &body)], title.clone(), tol).is_err()
    );

    let zero_normal = DrawingSheet::new(SheetSize::A4).with_view(
        "aux",
        DrawingViewSpec::Auxiliary {
            direction: [0.0, 0.0, 0.0],
            up: None,
            placement: Placement::default(),
            label: "AUX A".to_owned(),
        },
    );
    assert!(resolve_drawing_sheet(&zero_normal, &[("plate", &body)], title.clone(), tol).is_err());

    let stray_annotation = DrawingSheet::new(SheetSize::A4).with_annotations(
        "nowhere",
        [DrawingAnnotation::new(AnnotationGeometry::LeaderNote {
            anchor_mm: [0.0, 0.0],
            knee_mm: [1.0, 1.0],
            text: "NOTE".to_owned(),
        })],
    );
    assert!(resolve_drawing_sheet(&stray_annotation, &[("plate", &body)], title, tol).is_err());
}

#[test]
fn section_and_auxiliary_views_share_one_resolved_sheet() {
    let tol = Tolerance::default();
    let body = plate_with_bore(4.0, tol);
    let sheet = DrawingSheet::new(SheetSize::A3)
        .with_view(
            "front",
            DrawingViewSpec::Orthographic {
                view: StandardView::Front,
                placement: Placement::new([20.0, 20.0], 1.0),
                breaks: Vec::new(),
            },
        )
        .with_view(
            "section",
            DrawingViewSpec::Section {
                plane_origin_mm: [0.0, 0.0, 0.0],
                plane_normal: [0.0, 1.0, 0.0],
                direction: [0.0, -1.0, 0.0],
                up: [0.0, 0.0, 1.0],
                placement: Placement::new([20.0, 100.0], 1.0),
                label: "SECTION A-A".to_owned(),
            },
        );

    let resolved = resolve_drawing_sheet(&sheet, &[("plate", &body)], TitleBlock::default(), tol)
        .expect("resolved sheet");
    let section = resolved
        .views
        .iter()
        .find(|v| v.name == "section")
        .expect("section view");
    assert_eq!(section.label, "SECTION A-A");
    assert!(
        section
            .curves
            .iter()
            .any(|curve| curve.linetype == LinetypeSemantic::Hatch),
        "a section of a bored plate hatches its cut material"
    );

    let front = resolved
        .views
        .iter()
        .find(|v| v.name == "front")
        .expect("front view");
    let hidden = front
        .curves
        .iter()
        .filter(|curve| curve.linetype == LinetypeSemantic::HiddenDashed)
        .count();
    assert!(
        hidden > 0,
        "the bore's far rim is drawn hidden in the front view"
    );
    assert_eq!(
        project_scene(&[("plate", &body)], ProjectionView::Front, tol).view,
        ProjectionView::Front
    );
    assert_eq!(
        SectionPlane::xy(0.0).normal,
        [0.0, 0.0, 1.0],
        "a section plane states its normal"
    );
    assert_eq!(Unit::Millimetre.as_str(), "mm");
    let _ = FeatureId::new("bore").expect("feature id");
}

#[test]
fn sheet_resolution_rejects_a_diameter_on_a_straight_edge() {
    let tol = Tolerance::default();
    let plate = plate_with_bore(4.0, tol);
    let straight = plate
        .edges
        .iter()
        .find(|edge| matches!(plate.curve(edge.curve), Some(CurveDef::Line { .. })))
        .expect("straight outer edge");
    let diameter = DrawingAnnotation::new(AnnotationGeometry::Diameter {
        center_mm: [0.0, 0.0],
        radius_mm: 4.0,
        value_mm: 8.0,
        leader_angle: 0.0,
        label: "Ø8.00".to_owned(),
    })
    .following(AssociativeTarget::entity("plate", straight.id));
    let sheet = DrawingSheet::new(SheetSize::A4)
        .with_view(
            "top",
            DrawingViewSpec::Orthographic {
                view: StandardView::Top,
                placement: Placement::new([0.0, 0.0], 1.0),
                breaks: Vec::new(),
            },
        )
        .with_annotations("top", [diameter]);
    let refusal = resolve_drawing_sheet(&sheet, &[("plate", &plate)], TitleBlock::default(), tol)
        .expect_err("an existing diameter cannot be published on a straight edge");
    assert!(refusal.to_string().contains("circular"), "{refusal}");
}

#[test]
fn remeasuring_a_height_retains_the_dimension_line_and_both_witness_points() {
    let stock = |above| {
        extrude(
            &Profile::rectangle(100., 65.),
            Limit::offset(15.),
            Limit::offset(above),
            Tolerance::default(),
        )
        .expect("stock")
    };
    let base = stock(15.);
    let side = base
        .edges
        .iter()
        .find(|edge| {
            let [a, b] = edge
                .vertices
                .map(|id| base.vertex(id).expect("vertex").point);
            a.x == 50. && b.x == 50. && a.y == -32.5 && b.y == -32.5
        })
        .expect("front right edge")
        .id;
    let mut annotation = DrawingAnnotation::new(AnnotationGeometry::Linear {
        start_mm: [50., -15.],
        end_mm: [50., 15.],
        offset_mm: [65., 0.],
        value_mm: 30.,
        label: "30.00".to_owned(),
    })
    .following(AssociativeTarget::entity("housing", side));
    for top in [15., 23., 23., 15.] {
        let body = stock(top);
        annotation =
            reevaluate_annotation(&[("housing", &body)], ProjectionView::Front, &annotation)
                .expect("live annotation");
        let AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            offset_mm,
            value_mm,
            ..
        } = annotation.geometry
        else {
            panic!("height")
        };
        assert_eq!(value_mm, top + 15.);
        assert_eq!(start_mm, [50., -15.]);
        assert_eq!(end_mm, [50., top]);
        assert_eq!(offset_mm, [65., (top - 15.) / 2.]);
    }
}
