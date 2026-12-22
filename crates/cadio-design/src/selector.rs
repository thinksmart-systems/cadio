//! Fluent semantic topology selector builders for the `cadio-design` Rust DSL.
//!
//! [`FaceQuery`] and [`EdgeQuery`] lower directly to [`FaceSelector`] and [`EdgeSelector`]
//! in `cadio-model`, and [`format_face_selector`] / [`format_edge_selector`] lift those
//! ASTs back into canonical fluent Rust DSL expressions.

use cadio_model::commands::{ChamferParams, Command, DraftParams, FilletParams, ShellParams};
use cadio_model::selector::{Axis, EdgeSelector, FaceSelector, SurfaceKindFilter};

use crate::part::{IntoDirectionRef, IntoPlaneRef, Part};
use crate::sketch::IntoMm;

impl Part {
    /// Round edges of `target` selected by a semantic [`EdgeSelector`] (`doc.fillet`).
    #[track_caller]
    pub fn fillet_selected(
        self,
        id: &str,
        target: &str,
        selector: impl Into<EdgeSelector>,
        radius: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams {
                id: qualified,
                radius,
                selector: Some(selector.into()),
                ..Default::default()
            }),
        )
    }

    /// Chamfer edges of `target` selected by a semantic [`EdgeSelector`] (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer_selected(
        self,
        id: &str,
        target: &str,
        selector: impl Into<EdgeSelector>,
        distance: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Chamfer(ChamferParams {
                id: qualified,
                distance,
                selector: Some(selector.into()),
                ..Default::default()
            }),
        )
    }

    /// Draft faces of `target` selected by a semantic [`FaceSelector`] (`doc.draft`).
    #[track_caller]
    pub fn draft_selected(
        self,
        id: &str,
        target: &str,
        selector: impl Into<FaceSelector>,
        neutral_plane: impl IntoPlaneRef,
        pull_direction: impl IntoDirectionRef,
        angle_degrees: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Draft(DraftParams {
                id: qualified,
                faces: Vec::new(),
                face_ids: None,
                neutral_plane: neutral_plane.into_plane_ref(),
                pull_direction: pull_direction.into_direction_ref(),
                angle_degrees,
                unit: None,
                selector: Some(selector.into()),
            }),
        )
    }

    /// Hollow `target` to `wall` thickness leaving faces matched by `selector` open (`doc.shell`).
    #[track_caller]
    pub fn shell_selected(
        self,
        id: &str,
        target: &str,
        wall: f64,
        selector: impl Into<FaceSelector>,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Shell(ShellParams {
                id: qualified,
                wall,
                selector: Some(selector.into()),
                ..Default::default()
            }),
        )
    }
}

/// Start a fluent face selector query (initially matching all faces).
pub fn faces() -> FaceQuery {
    FaceQuery(FaceSelector::All)
}

/// Start a fluent edge selector query (initially matching all edges).
pub fn edges() -> EdgeQuery {
    EdgeQuery(EdgeSelector::All)
}

/// Fluent builder for [`FaceSelector`].
#[derive(Clone, Debug, PartialEq)]
pub struct FaceQuery(FaceSelector);

impl FaceQuery {
    /// Wrap an existing [`FaceSelector`] in a fluent query builder.
    pub fn from_selector(selector: FaceSelector) -> Self {
        Self(selector)
    }

    /// Extract the underlying [`FaceSelector`].
    pub fn into_selector(self) -> FaceSelector {
        self.0
    }

    fn refine(self, predicate: FaceSelector) -> Self {
        match self.0 {
            FaceSelector::All => Self(predicate),
            existing => Self(existing.and(predicate)),
        }
    }

    pub fn all(self) -> Self {
        Self(FaceSelector::All)
    }

    pub fn top(self) -> Self {
        self.refine(FaceSelector::Top)
    }

    pub fn bottom(self) -> Self {
        self.refine(FaceSelector::Bottom)
    }

    pub fn front(self) -> Self {
        self.refine(FaceSelector::Front)
    }

    pub fn back(self) -> Self {
        self.refine(FaceSelector::Back)
    }

    pub fn left(self) -> Self {
        self.refine(FaceSelector::Left)
    }

    pub fn right(self) -> Self {
        self.refine(FaceSelector::Right)
    }

    pub fn sides(self) -> Self {
        self.refine(FaceSelector::Sides)
    }

    pub fn max_axis(self, axis: impl crate::anchor::IntoModelAxis) -> Self {
        self.refine(FaceSelector::MaxAxis {
            axis: axis.into_model_axis(),
        })
    }

    pub fn min_axis(self, axis: impl crate::anchor::IntoModelAxis) -> Self {
        self.refine(FaceSelector::MinAxis {
            axis: axis.into_model_axis(),
        })
    }

    pub fn coord_gt(self, axis: impl crate::anchor::IntoModelAxis, value: impl IntoMm) -> Self {
        self.refine(FaceSelector::CoordGt {
            axis: axis.into_model_axis(),
            value: value.into_mm(),
        })
    }

    pub fn coord_lt(self, axis: impl crate::anchor::IntoModelAxis, value: impl IntoMm) -> Self {
        self.refine(FaceSelector::CoordLt {
            axis: axis.into_model_axis(),
            value: value.into_mm(),
        })
    }

    pub fn surface_kind(self, surface: SurfaceKindFilter) -> Self {
        self.refine(FaceSelector::SurfaceKind { surface })
    }

    pub fn bore(self) -> Self {
        self.refine(FaceSelector::Bore)
    }

    pub fn boss(self) -> Self {
        self.refine(FaceSelector::Boss)
    }

    pub fn created_by(self, feature: impl Into<String>) -> Self {
        self.refine(FaceSelector::CreatedBy {
            feature: feature.into(),
        })
    }

    pub fn and(self, other: impl Into<FaceSelector>) -> Self {
        self.refine(other.into())
    }

    pub fn or(self, other: impl Into<FaceSelector>) -> Self {
        Self(self.0.or(other.into()))
    }

    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Self {
        Self(self.0.negated())
    }
}

impl From<FaceQuery> for FaceSelector {
    fn from(query: FaceQuery) -> Self {
        query.0
    }
}

/// Fluent builder for [`EdgeSelector`].
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeQuery(EdgeSelector);

impl EdgeQuery {
    /// Wrap an existing [`EdgeSelector`] in a fluent query builder.
    pub fn from_selector(selector: EdgeSelector) -> Self {
        Self(selector)
    }

    /// Extract the underlying [`EdgeSelector`].
    pub fn into_selector(self) -> EdgeSelector {
        self.0
    }

    fn refine(self, predicate: EdgeSelector) -> Self {
        match self.0 {
            EdgeSelector::All => Self(predicate),
            existing => Self(existing.and(predicate)),
        }
    }

    pub fn all(self) -> Self {
        Self(EdgeSelector::All)
    }

    pub fn vertical(self) -> Self {
        self.refine(EdgeSelector::Vertical)
    }

    pub fn horizontal(self) -> Self {
        self.refine(EdgeSelector::Horizontal)
    }

    pub fn top_rim(self) -> Self {
        self.refine(EdgeSelector::TopRim)
    }

    pub fn bottom_rim(self) -> Self {
        self.refine(EdgeSelector::BottomRim)
    }

    pub fn outer_rim(self) -> Self {
        self.refine(EdgeSelector::OuterRim)
    }

    pub fn convex(self) -> Self {
        self.refine(EdgeSelector::Convex)
    }

    pub fn concave(self) -> Self {
        self.refine(EdgeSelector::Concave)
    }

    pub fn sharp(self, min_deg: f64) -> Self {
        self.refine(EdgeSelector::Sharp { min_deg })
    }

    pub fn seam_of(self, feature: impl Into<String>) -> Self {
        self.refine(EdgeSelector::SeamOf {
            feature: feature.into(),
        })
    }

    pub fn on_faces(self, faces: impl Into<FaceSelector>) -> Self {
        self.refine(EdgeSelector::OnFaces {
            faces: Box::new(faces.into()),
        })
    }

    pub fn between(self, a: impl Into<FaceSelector>, b: impl Into<FaceSelector>) -> Self {
        self.refine(EdgeSelector::Between {
            a: Box::new(a.into()),
            b: Box::new(b.into()),
        })
    }

    pub fn and(self, other: impl Into<EdgeSelector>) -> Self {
        self.refine(other.into())
    }

    pub fn or(self, other: impl Into<EdgeSelector>) -> Self {
        Self(self.0.or(other.into()))
    }

    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Self {
        Self(self.0.negated())
    }
}

impl From<EdgeQuery> for EdgeSelector {
    fn from(query: EdgeQuery) -> Self {
        query.0
    }
}

/// Format an [`Axis`] as a Rust DSL expression.
fn format_axis(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "Axis::X",
        Axis::Y => "Axis::Y",
        Axis::Z => "Axis::Z",
    }
}

/// Format a [`SurfaceKindFilter`] as a Rust DSL expression.
fn format_surface_kind(kind: SurfaceKindFilter) -> &'static str {
    match kind {
        SurfaceKindFilter::Plane => "SurfaceKindFilter::Plane",
        SurfaceKindFilter::Cylinder => "SurfaceKindFilter::Cylinder",
        SurfaceKindFilter::Cone => "SurfaceKindFilter::Cone",
        SurfaceKindFilter::Sphere => "SurfaceKindFilter::Sphere",
        SurfaceKindFilter::Torus => "SurfaceKindFilter::Torus",
        SurfaceKindFilter::Nurbs => "SurfaceKindFilter::Nurbs",
    }
}

fn format_float(v: f64) -> String {
    if v.fract() == 0.0 && v.is_finite() {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

fn face_method_suffix(selector: &FaceSelector) -> Option<String> {
    match selector {
        FaceSelector::Top => Some(".top()".to_owned()),
        FaceSelector::Bottom => Some(".bottom()".to_owned()),
        FaceSelector::Front => Some(".front()".to_owned()),
        FaceSelector::Back => Some(".back()".to_owned()),
        FaceSelector::Left => Some(".left()".to_owned()),
        FaceSelector::Right => Some(".right()".to_owned()),
        FaceSelector::Sides => Some(".sides()".to_owned()),
        FaceSelector::MaxAxis { axis } => Some(format!(".max_axis({})", format_axis(*axis))),
        FaceSelector::MinAxis { axis } => Some(format!(".min_axis({})", format_axis(*axis))),
        FaceSelector::CoordGt { axis, value } => Some(format!(
            ".coord_gt({}, {})",
            format_axis(*axis),
            format_float(*value)
        )),
        FaceSelector::CoordLt { axis, value } => Some(format!(
            ".coord_lt({}, {})",
            format_axis(*axis),
            format_float(*value)
        )),
        FaceSelector::SurfaceKind { surface } => {
            Some(format!(".surface_kind({})", format_surface_kind(*surface)))
        }
        FaceSelector::Bore => Some(".bore()".to_owned()),
        FaceSelector::Boss => Some(".boss()".to_owned()),
        FaceSelector::CreatedBy { feature } => Some(format!(".created_by({feature:?})")),
        _ => None,
    }
}

/// Lift a [`FaceSelector`] to its canonical fluent Rust DSL expression (`faces()...`).
pub fn format_face_selector(selector: &FaceSelector) -> String {
    if matches!(selector, FaceSelector::All) {
        return "faces()".to_owned();
    }
    if let Some(suffix) = face_method_suffix(selector) {
        return format!("faces(){suffix}");
    }
    match selector {
        FaceSelector::And { selectors } => {
            let mut out = "faces()".to_owned();
            for child in selectors {
                if let Some(suffix) = face_method_suffix(child) {
                    out.push_str(&suffix);
                } else {
                    out.push_str(&format!(".and({})", format_face_selector(child)));
                }
            }
            out
        }
        FaceSelector::Or { selectors } => {
            let mut iter = selectors.iter();
            let Some(first) = iter.next() else {
                return "faces()".to_owned();
            };
            let mut out = format_face_selector(first);
            for child in iter {
                out.push_str(&format!(".or({})", format_face_selector(child)));
            }
            out
        }
        FaceSelector::Not { selector: inner } => {
            format!("{}.not()", format_face_selector(inner))
        }
        _ => "faces()".to_owned(),
    }
}

fn edge_method_suffix(selector: &EdgeSelector) -> Option<String> {
    match selector {
        EdgeSelector::Vertical => Some(".vertical()".to_owned()),
        EdgeSelector::Horizontal => Some(".horizontal()".to_owned()),
        EdgeSelector::TopRim => Some(".top_rim()".to_owned()),
        EdgeSelector::BottomRim => Some(".bottom_rim()".to_owned()),
        EdgeSelector::OuterRim => Some(".outer_rim()".to_owned()),
        EdgeSelector::Convex => Some(".convex()".to_owned()),
        EdgeSelector::Concave => Some(".concave()".to_owned()),
        EdgeSelector::Sharp { min_deg } => Some(format!(".sharp({})", format_float(*min_deg))),
        EdgeSelector::SeamOf { feature } => Some(format!(".seam_of({feature:?})")),
        EdgeSelector::OnFaces { faces } => {
            Some(format!(".on_faces({})", format_face_selector(faces)))
        }
        EdgeSelector::Between { a, b } => Some(format!(
            ".between({}, {})",
            format_face_selector(a),
            format_face_selector(b)
        )),
        _ => None,
    }
}

/// Lift an [`EdgeSelector`] to its canonical fluent Rust DSL expression (`edges()...`).
pub fn format_edge_selector(selector: &EdgeSelector) -> String {
    if matches!(selector, EdgeSelector::All) {
        return "edges()".to_owned();
    }
    if let Some(suffix) = edge_method_suffix(selector) {
        return format!("edges(){suffix}");
    }
    match selector {
        EdgeSelector::And { selectors } => {
            let mut out = "edges()".to_owned();
            for child in selectors {
                if let Some(suffix) = edge_method_suffix(child) {
                    out.push_str(&suffix);
                } else {
                    out.push_str(&format!(".and({})", format_edge_selector(child)));
                }
            }
            out
        }
        EdgeSelector::Or { selectors } => {
            let mut iter = selectors.iter();
            let Some(first) = iter.next() else {
                return "edges()".to_owned();
            };
            let mut out = format_edge_selector(first);
            for child in iter {
                out.push_str(&format!(".or({})", format_edge_selector(child)));
            }
            out
        }
        EdgeSelector::Not { selector: inner } => {
            format!("{}.not()", format_edge_selector(inner))
        }
        _ => "edges()".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fluent_builders_lower_and_format_canonically() {
        let e = edges().vertical().convex().into_selector();
        assert_eq!(
            e,
            EdgeSelector::And {
                selectors: vec![EdgeSelector::Vertical, EdgeSelector::Convex]
            }
        );
        assert_eq!(format_edge_selector(&e), "edges().vertical().convex()");

        let seam = edges().seam_of("bore").into_selector();
        assert_eq!(format_edge_selector(&seam), "edges().seam_of(\"bore\")");

        let f = faces().top().coord_gt(Axis::Z, 1.5).into_selector();
        assert_eq!(
            format_face_selector(&f),
            "faces().top().coord_gt(Axis::Z, 1.5)"
        );
    }

    #[test]
    fn dsl_eval_and_lift_round_trip_preserves_semantic_selectors() {
        let src = r#"
use cadio_design::{Part, edges, faces, mm};

pub fn bracket() -> Part {
    Part::new("bracket")
        .box_("body", 40.0, 20.0, 3.0, 3.0)
        .fillet("round", "body", edges().vertical().convex(), mm(2.0))
        .chamfer("bevel", "body", edges().top_rim(), mm(0.5))
        .draft("taper", "body", faces().sides(), "xy", "z", 2.0)
        .shell("hollow", "body", mm(1.5), faces().top())
}
"#;
        let eval1 = crate::eval_rust_dsl(src).expect("eval dsl with selectors");
        assert_eq!(eval1.document.program.len(), 5);
        let lifted = crate::lift_document(&eval1.document);
        assert!(
            lifted.unlifted.is_empty(),
            "all selector records must lift cleanly"
        );
        assert!(lifted.source.contains("edges().vertical().convex()"));
        assert!(lifted.source.contains("edges().top_rim()"));
        assert!(lifted.source.contains("faces().sides()"));
        assert!(lifted.source.contains("faces().top()"));

        let eval2 = crate::eval_rust_dsl(&lifted.source).expect("re-eval lifted source");
        assert_eq!(eval2.document.program.len(), eval1.document.program.len());
        for (a, b) in eval1
            .document
            .program
            .iter()
            .zip(eval2.document.program.iter())
        {
            assert_eq!(a.command, b.command);
            assert_eq!(a.params, b.params);
        }
    }

    #[test]
    fn lift_and_eval_preserve_shell_face_ids_and_unit_aware_draft_selector() {
        use cadio_model::{Document, DocumentId, Record, Unit};
        let mut doc = Document::new(
            DocumentId::new("fallback-roundtrip").expect("id"),
            "Fallback Roundtrip",
            Unit::Millimetre,
        );
        doc.push(Record::new(
            "p/box",
            cadio_model::commands::CREATE_BODY,
            serde_json::json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
        ));
        doc.push(Record::new(
            "p/taper",
            cadio_model::commands::DRAFT,
            serde_json::to_value(DraftParams {
                id: "p/box".to_owned(),
                faces: Vec::new(),
                face_ids: None,
                neutral_plane: cadio_model::commands::PlaneRef::Named("xy".to_owned()),
                pull_direction: cadio_model::commands::DirectionRef::Named("z".to_owned()),
                angle_degrees: 3.0,
                unit: Some("mm".to_owned()),
                selector: Some(FaceSelector::Sides),
            })
            .expect("draft params"),
        ));
        doc.push(Record::new(
            "p/hollow",
            cadio_model::commands::SHELL,
            serde_json::to_value(ShellParams {
                id: "p/taper".to_owned(),
                wall: 1.5,
                open: None,
                face_ids: Some(vec![7, 9]),
                selector: None,
            })
            .expect("shell params"),
        ));

        let lifted = crate::lift_document(&doc);
        assert!(lifted.unlifted.is_empty(), "records must lift cleanly");
        assert!(lifted.source.contains("face_ids: Some(vec![7, 9])"));
        assert!(
            lifted
                .source
                .contains("selector: Some(faces().sides().into_selector())")
        );

        let re_eval = crate::eval_rust_dsl(&lifted.source).expect("re-eval fallback source");
        assert_eq!(re_eval.document.program.len(), 3);
        let decoded_draft: DraftParams =
            serde_json::from_value(re_eval.document.program[1].params.clone()).expect("draft");
        assert_eq!(decoded_draft.selector, Some(FaceSelector::Sides));
        assert_eq!(decoded_draft.unit.as_deref(), Some("mm"));
        let decoded_shell: ShellParams =
            serde_json::from_value(re_eval.document.program[2].params.clone()).expect("shell");
        assert_eq!(decoded_shell.face_ids, Some(vec![7, 9]));
        assert_eq!(decoded_shell.open, None);
    }

    #[test]
    fn lift_and_eval_preserve_edge_selectors_in_non_fluent_fillet_and_chamfer_fallbacks() {
        use cadio_model::commands::BlendContinuityMode;
        use cadio_model::{Document, DocumentId, Record, Unit};
        let mut doc = Document::new(
            DocumentId::new("edge-fallback-roundtrip").expect("id"),
            "Edge Fallback Roundtrip",
            Unit::Millimetre,
        );
        doc.push(Record::new(
            "p/box",
            cadio_model::commands::CREATE_BODY,
            serde_json::json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
        ));
        let vertical = edges().vertical().convex().into_selector();
        doc.push(Record::new(
            "p/round",
            cadio_model::commands::FILLET,
            serde_json::to_value(FilletParams {
                id: "p/box".to_owned(),
                radius: 2.0,
                continuity: Some(BlendContinuityMode::G1),
                selector: Some(vertical.clone()),
                ..Default::default()
            })
            .expect("fillet params"),
        ));
        let top_right = edges()
            .between(faces().top(), faces().right())
            .into_selector();
        doc.push(Record::new(
            "p/bevel",
            cadio_model::commands::CHAMFER,
            serde_json::to_value(ChamferParams {
                id: "p/box".to_owned(),
                distance: 0.5,
                angle_tolerance: Some(0.01),
                selector: Some(top_right.clone()),
                ..Default::default()
            })
            .expect("chamfer params"),
        ));

        let lifted = crate::lift_document(&doc);
        assert!(lifted.unlifted.is_empty());
        let re_eval = crate::eval_rust_dsl(&lifted.source).expect("re-eval edge fallback source");
        let decoded_fillet: FilletParams =
            serde_json::from_value(re_eval.document.program[1].params.clone()).expect("fillet");
        assert_eq!(decoded_fillet.selector, Some(vertical));
        assert_eq!(decoded_fillet.continuity, Some(BlendContinuityMode::G1));
        let decoded_chamfer: ChamferParams =
            serde_json::from_value(re_eval.document.program[2].params.clone()).expect("chamfer");
        assert_eq!(decoded_chamfer.selector, Some(top_right));
    }

    #[test]
    fn native_part_body_evaluation_honors_semantic_selectors_and_lineage() {
        use std::f64::consts::PI;

        // 1. Native shell_selected(faces().bottom()) opens the bottom face (z = -2), not the top.
        let shelled = Part::new("cup")
            .box_("base", 20.0, 10.0, 2.0, 2.0)
            .shell_selected("hollow", "base", 1.0, faces().bottom())
            .body()
            .expect("native shell_selected");
        let top_faces =
            cadio_kernel::selector::select_faces(&shelled, None, &FaceSelector::Top).expect("top");
        assert_eq!(
            top_faces.len(),
            1,
            "top cap remains closed when bottom is opened"
        );
        let vol = cadio_kernel::mass::volume(&shelled);
        let expected_shell_vol = 20.0 * 10.0 * 4.0 - 18.0 * 8.0 * 3.0;
        assert!((vol - expected_shell_vol).abs() < 1e-2);

        // 2. Native fillet_selected(edges().vertical().convex()) rounds the 4 vertical edges.
        let filleted = Part::new("rounded")
            .box_("base", 20.0, 10.0, 2.0, 2.0)
            .fillet_selected("round", "base", edges().vertical().convex(), 2.0)
            .body()
            .expect("native fillet_selected");
        let expected_fillet_vol = 20.0 * 10.0 * 4.0 - (4.0 - PI) * 4.0 * 4.0;
        assert!((cadio_kernel::mass::volume(&filleted) - expected_fillet_vol).abs() < 1e-3);

        // 3. Native draft_selected(faces().sides()) tapers side faces cleanly.
        let drafted = Part::new("tapered")
            .box_("base", 20.0, 10.0, 2.0, 2.0)
            .draft_selected("taper", "base", faces().sides(), "xy", "z", 3.0)
            .body()
            .expect("native draft_selected");
        assert!(cadio_kernel::mass::volume(&drafted) > 0.0);

        // 4. Native lineage-backed edges().seam_of("bore") and ancestor created_by("plate").
        let bored = Part::new("flange")
            .box_("plate", 24.0, 16.0, 2.0, 2.0)
            .cylinder("bore", 3.0, 12.0)
            .cut("bored", "plate", "bore")
            .fillet_selected("rim", "bored", edges().seam_of("bore"), 0.5)
            .body()
            .expect("native seam_of bore fillet");
        assert!(cadio_kernel::mass::volume(&bored) > 0.0);

        let plate_draft = Part::new("flange_draft")
            .box_("plate", 24.0, 16.0, 2.0, 2.0)
            .cylinder("bore", 3.0, 12.0)
            .cut("bored", "plate", "bore")
            .draft_selected(
                "taper",
                "bored",
                faces().created_by("plate").sides(),
                "xy",
                "z",
                2.0,
            )
            .body()
            .expect("native ancestor created_by(plate) survives boolean cut");
        assert!(cadio_kernel::mass::volume(&plate_draft) > 0.0);

        // 5. Native non-boolean feature registers its own introduced faces for created_by & seam_of.
        let bevel_draft = Part::new("bevel_lineage")
            .box_("plate", 24.0, 16.0, 2.0, 2.0)
            .chamfer_selected("bevel", "plate", edges().vertical(), 1.5)
            .draft_selected(
                "taper",
                "plate",
                faces().created_by("bevel"),
                "xy",
                "z",
                1.0,
            )
            .body()
            .expect("native non-boolean feature created_by(bevel) resolves introduced faces");
        assert!(cadio_kernel::mass::volume(&bevel_draft) > 0.0);

        // 6. Native shell preserves parent lineage for downstream selectors targeting the shell.
        let shelled_draft = Part::new("shell_lineage")
            .box_("base", 24.0, 16.0, 4.0, 4.0)
            .shell_selected("hollow", "base", 1.0, faces().top())
            .draft_selected(
                "taper",
                "hollow",
                faces().created_by("base").sides(),
                "xy",
                "z",
                1.0,
            )
            .body()
            .expect("native shell preserves parent lineage for created_by(base)");
        assert!(cadio_kernel::mass::volume(&shelled_draft) > 0.0);
    }

    #[test]
    fn parameterized_selector_thresholds_preserve_bindings_and_lift_back() {
        let src = r#"
use cadio_design::{Axis, Part, edges, faces, mm};

pub fn param_part() -> Part {
    let z_cut = 1.0;
    let sharp_deg = 85.0;
    Part::new("param_part")
        .box_("base", 20.0, 10.0, 2.0, 2.0)
        .fillet("round", "base", edges().vertical().sharp(sharp_deg), mm(1.5))
        .shell("hollow", "base", mm(1.0), faces().top().coord_gt(Axis::Z, z_cut))
}
"#;
        let eval = crate::eval_rust_dsl(src).expect("eval parameterized selectors");
        assert!(
            eval.document
                .bindings
                .contains_key("param_part/round.selector.selectors[1].min_deg"),
            "bindings: {:?}",
            eval.document.bindings
        );
        assert!(
            eval.document
                .bindings
                .contains_key("param_part/hollow.selector.selectors[1].value"),
            "bindings: {:?}",
            eval.document.bindings
        );
        let lifted = crate::lift_document(&eval.document);
        assert!(
            lifted.source.contains(".sharp(sharp_deg)"),
            "{}",
            lifted.source
        );
        assert!(
            lifted.source.contains(".coord_gt(Axis::Z, z_cut)"),
            "{}",
            lifted.source
        );

        // Typed fallback (e.g. fillet with continuity: Some(G1)) must also preserve selector bindings.
        let mut fallback_doc = eval.document.clone();
        fallback_doc.program[1].params["continuity"] = serde_json::json!("g1");
        let lifted_fallback = crate::lift_document(&fallback_doc);
        assert!(
            lifted_fallback.source.contains(".sharp(sharp_deg)"),
            "typed fallback lost selector binding:\n{}",
            lifted_fallback.source
        );
    }
}
