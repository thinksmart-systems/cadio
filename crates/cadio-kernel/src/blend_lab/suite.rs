//! Frozen Gearbox Blend Lab evaluation suite runner (`blend-lab-v2`), producing
//! JSONL observations consumed by `scripts/kernel_eval.py`.

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_4;

use cadio_model::{Body, Tolerance};
use serde_json::{Value, json};

use crate::blend_lab::housing::{
    GearboxHousingSpec, ProtectedInterfaces, SemanticEdgeSelector, build_narrow_face_bar,
    build_two_rib_section, build_unseen_clevis_lug, build_unseen_island_rib_block,
    build_unseen_manifold_block, build_unseen_stepped_pocket, measure_opposing_channel_section,
};
use crate::blend_lab::measure::{build_shape_review, measure_blend_radii};
use crate::blend_lab::solvers::{
    SolveInput, StrategyRun, run_strategy, run_strategy_with_executor,
};
use crate::blend_lab::{
    AttemptExecOutcome, BlendContract, BlendStrategy, CandidateRecipe, CaseSplit, ContinuityTarget,
    EvalBudget, EvalTolerances,
};
use crate::mass;
use crate::tessellate::{is_closed, tessellate};
use crate::validate::validate;

/// Specification of one frozen Blend Lab v2 benchmark case.
#[derive(Clone, Debug)]
pub struct LabCase {
    pub case_id: String,
    pub family: String,
    pub split: CaseSplit,
    pub negative: bool,
    pub contract: BlendContract,
    pub selectors: Vec<SemanticEdgeSelector>,
    pub keep_selectors: Vec<SemanticEdgeSelector>,
    pub expected_curved_faces: Option<usize>,
    pub opposing_channel: Option<OpposingChannelCheck>,
    pub analytical_volume_mm3: Option<f64>,
    pub protected: Option<ProtectedInterfaces>,
    pub stock: Body,
}

/// Optional opposing-rib channel section verification geometry.
#[derive(Clone, Copy, Debug)]
pub struct OpposingChannelCheck {
    pub span_lo: f64,
    pub span_hi: f64,
    pub center_perp: f64,
    pub half_gap: f64,
    pub floor_z: f64,
    pub channel_along_y: bool,
    pub is_2d_section: bool,
}

/// Measure signed land on the 2D `rib_roots` baseline section (Y=0 floor, X=±3 walls).
fn measure_2d_rib_roots_land(body: &Body) -> Option<f64> {
    let mut contacts = [None; 2];
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if !matches!(
            body.surface(face.surface)?,
            cadio_model::SurfaceDef::Cylinder { .. }
        ) {
            continue;
        }
        let mut side = None;
        let mut contact = None;
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            for v in body.edge(coedge.edge)?.vertices {
                let p = body.vertex(v)?.point;
                if p.y.abs() <= body.tolerance.linear() {
                    contact = Some(p.x);
                } else if (p.x.abs() - 3.0).abs() <= body.tolerance.linear() {
                    side = Some(usize::from(p.x > 0.0));
                }
            }
        }
        if contacts[side?].replace(contact?).is_some() {
            return None;
        }
    }
    Some(contacts[1]? - contacts[0]?)
}

/// Evaluate one [`LabCase`] under a single [`BlendStrategy`] and return the JSONL observation row.
pub fn evaluate_case(
    case: &LabCase,
    strategy: BlendStrategy,
    budget: EvalBudget,
    tolerances: EvalTolerances,
) -> Value {
    let body_tol = Tolerance::default();
    let input = SolveInput {
        stock: &case.stock,
        selectors: &case.selectors,
        keep_selectors: &case.keep_selectors,
        contract: &case.contract,
        protected: case.protected.as_ref(),
        budget,
        tolerances,
        body_tol,
    };
    let run = run_strategy(&input, strategy);
    format_observation(case, &run)
}

/// Evaluate one [`LabCase`] using a caller-supplied attempt executor (for per-attempt isolation).
pub fn evaluate_case_with_executor<F>(
    case: &LabCase,
    strategy: BlendStrategy,
    budget: EvalBudget,
    tolerances: EvalTolerances,
    exec: F,
) -> Value
where
    F: FnMut(&SolveInput<'_>, &CandidateRecipe) -> AttemptExecOutcome,
{
    let body_tol = Tolerance::default();
    let input = SolveInput {
        stock: &case.stock,
        selectors: &case.selectors,
        keep_selectors: &case.keep_selectors,
        contract: &case.contract,
        protected: case.protected.as_ref(),
        budget,
        tolerances,
        body_tol,
    };
    let run = run_strategy_with_executor(&input, strategy, exec);
    format_observation(case, &run)
}

/// Format a [`StrategyRun`] into the canonical `blend-lab-v2` JSON observation row.
pub fn format_observation(case: &LabCase, run: &StrategyRun) -> Value {
    let mut row = json!({
        "schema": "blend-lab-v2",
        "case": case.case_id,
        "family": case.family,
        "split": case.split.as_str(),
        "contract": case.contract.kind_str(),
        "contract_spec": case.contract,
        "negative": case.negative,
        "strategy": run.strategy.as_str(),
        "requested_mm": case.contract.requested_mm(),
        "built": run.built,
        "import_ok": true,
        "selector_status": run.selector_status,
        "attempts": run.attempts,
        "attempt_count": run.attempts.len(),
        "budget_exhausted": run.budget_exhausted,
        "winning_recipe_id": run.winning_recipe_id,
    });

    if let Some(cc) = run.trim_cluster_count {
        row["trim_cluster_count"] = json!(cc);
    }
    if let Some(op) = run.trim_overlap_pairs {
        row["trim_overlap_pairs"] = json!(op);
    }

    if !run.built {
        row["failure"] = json!(run.failure_kind);
        row["reason"] = json!(run.failure_reason);
        return row;
    }

    let Some(body) = run.body.as_ref() else {
        row["built"] = json!(false);
        row["failure"] = json!("failed");
        row["reason"] = json!("missing body on built run");
        return row;
    };

    let valid_res = validate(body);
    let valid_ok = valid_res.is_ok();
    row["valid"] = json!(valid_ok);
    if let Err(err) = valid_res {
        row["reason"] = json!(format!("{err:?}"));
    }

    let mesh = tessellate(body, body.tolerance);
    row["mesh_closed"] = json!(mesh.as_deref().ok().map(is_closed));
    row["mesh_error"] = json!(mesh.err().map(|e| e.to_string()));

    if let Some(rm) = measure_blend_radii(&case.stock, body, &run.journal) {
        row["curved_faces"] = json!(rm.curved_faces);
        row["radius_mm"] = json!([rm.min_mm, rm.max_mm]);
        row["radius_sampled"] = json!(rm.sampled);
        row["radius_sample_count"] = json!(rm.sample_count);
    }
    if let Some(exp_faces) = case.expected_curved_faces {
        row["expected_curved_faces"] = json!(exp_faces);
    }

    let mut section_samples: BTreeMap<String, Vec<[f64; 3]>> = BTreeMap::new();
    if let Some(ch) = case.opposing_channel {
        if ch.is_2d_section {
            let land = measure_2d_rib_roots_land(body);
            row["land_mm"] = json!(land);
            row["channel_gap_mm"] = json!(ch.half_gap * 2.0);
        } else {
            let sec = measure_opposing_channel_section(
                body,
                ch.span_lo,
                ch.span_hi,
                ch.center_perp,
                ch.half_gap,
                ch.floor_z,
                ch.channel_along_y,
                case.protected.as_ref().and_then(|p| p.bore),
            );
            row["land_mm"] = json!(sec.signed_land_mm);
            row["channel_gap_mm"] = json!(ch.half_gap * 2.0);
            row["section_s1"] = json!({
                "section_x_mm": sec.section_x_mm,
                "signed_land_mm": sec.signed_land_mm,
                "floor_thickness_mm": sec.floor_thickness_mm,
                "min_bore_clearance_mm": sec.min_bore_clearance_mm,
            });
            if !sec.section_points.is_empty() {
                section_samples.insert("S1_opposing_rib_bay".to_string(), sec.section_points);
            }
        }
    }

    if let Ok(vol) = mass::try_volume(body)
        && vol.is_finite()
    {
        row["volume_mm3"] = json!(vol);
        if let Some(exp_vol) = case.analytical_volume_mm3 {
            row["expected_volume_mm3"] = json!(exp_vol);
            row["volume_error_mm3"] = json!(vol - exp_vol);
        }
    }

    if let Some(adj) = &run.permitted_adjustment {
        row["permitted_adjustment"] = json!(adj);
    }
    if let Some(cont) = &run.continuity {
        row["continuity"] = json!(cont);
    }
    if let Some(topo) = &run.topology_events {
        row["topology_events"] = json!(topo);
    }
    if let Some(rep) = &run.replay {
        row["replay"] = json!(rep);
    }

    let shape_review = build_shape_review(
        &case.stock,
        body,
        &run.journal,
        run.continuity.as_ref(),
        section_samples,
    );
    row["shape_review"] = json!(shape_review);
    row
}

/// Build the complete frozen `blend-lab-v2` case set across all `dev` and `unseen` families.
pub fn build_frozen_v2_cases() -> Result<Vec<LabCase>, String> {
    build_frozen_v2_cases_filtered(None)
}

/// Build frozen `blend-lab-v2` cases, lazily constructing only the stock needed when
/// `case_filter` targets a single `case_id`.
pub fn build_frozen_v2_cases_filtered(case_filter: Option<&str>) -> Result<Vec<LabCase>, String> {
    let tol = Tolerance::default();
    let tols = EvalTolerances::default();
    let mut cases = Vec::new();
    let want = |prefix: &str| case_filter.is_none_or(|cf| cf.starts_with(prefix));

    // -------------------------------------------------------------------------
    // DEV FAMILY 1: narrow_face (2 mm bar, rollover vs strict & design contracts)
    // -------------------------------------------------------------------------
    if want("narrow_face_") {
        let bar = build_narrow_face_bar(tol).map_err(|e| format!("narrow_face stock: {e}"))?;
        let nf_edge = SemanticEdgeSelector::LineTrack {
            label: "narrow_top_right".to_string(),
            anchor: [1.0, 5.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            tol_mm: 1e-3,
        };
        let nf_keep = SemanticEdgeSelector::LineTrack {
            label: "narrow_top_left_keep".to_string(),
            anchor: [-1.0, 5.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            tol_mm: 1e-3,
        };
        for (tag, r) in [
            ("r1_50", 1.5),
            ("r1_99", 1.99),
            ("r2_00", 2.0),
            ("r2_50", 2.5),
        ] {
            cases.push(LabCase {
                case_id: format!("narrow_face_strict_{tag}"),
                family: "narrow_face".to_string(),
                split: CaseSplit::Dev,
                negative: r >= 2.0,
                contract: BlendContract::StrictFillet {
                    requested_mm: r,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: None,
                },
                selectors: vec![nf_edge.clone()],
                keep_selectors: vec![nf_keep.clone()],
                expected_curved_faces: Some(1),
                opposing_channel: None,
                analytical_volume_mm3: None,
                protected: None,
                stock: bar.clone(),
            });
        }
        for (tag, r) in [("r2_00", 2.0), ("r2_50", 2.5)] {
            cases.push(LabCase {
                case_id: format!("narrow_face_design_{tag}"),
                family: "narrow_face".to_string(),
                split: CaseSplit::Dev,
                negative: false,
                contract: BlendContract::DesignBlend {
                    target_mm: r,
                    allowed_radius_mm: [0.95, 5.0],
                    permit_face_consumption: true,
                    continuity_target: ContinuityTarget::G1,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: 1.0,
                },
                selectors: vec![nf_edge.clone()],
                keep_selectors: vec![nf_keep.clone()],
                expected_curved_faces: Some(1),
                opposing_channel: None,
                analytical_volume_mm3: None,
                protected: None,
                stock: bar.clone(),
            });
        }
    }

    // -------------------------------------------------------------------------
    // DEV FAMILY 2: rib_roots (6 mm opposing ribs, strict & design contracts)
    // -------------------------------------------------------------------------
    if want("rib_roots_") {
        let rib_stock = build_two_rib_section(tol).map_err(|e| format!("rib_roots stock: {e}"))?;
        let rr_sels = vec![
            SemanticEdgeSelector::LineTrack {
                label: "rib_root_left".to_string(),
                anchor: [-3.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                tol_mm: 1e-3,
            },
            SemanticEdgeSelector::LineTrack {
                label: "rib_root_right".to_string(),
                anchor: [3.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                tol_mm: 1e-3,
            },
        ];
        for (tag, r) in [
            ("r2_99", 2.99),
            ("r3_00", 3.0),
            ("r3_01", 3.01),
            ("r3_50", 3.5),
        ] {
            let neg = 2.0 * r > 6.0;
            let vol = (!neg).then_some(10.0 * (160.0 + 2.0 * r * r * (1.0 - FRAC_PI_4)));
            cases.push(LabCase {
                case_id: format!("rib_roots_strict_{tag}"),
                family: "rib_roots".to_string(),
                split: CaseSplit::Dev,
                negative: neg,
                contract: BlendContract::StrictFillet {
                    requested_mm: r,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(3.5),
                },
                selectors: rr_sels.clone(),
                keep_selectors: Vec::new(),
                expected_curved_faces: Some(2),
                opposing_channel: Some(OpposingChannelCheck {
                    span_lo: -5.0,
                    span_hi: 5.0,
                    center_perp: 0.0,
                    half_gap: 3.0,
                    floor_z: 0.0,
                    channel_along_y: false,
                    is_2d_section: true,
                }),
                analytical_volume_mm3: vol,
                protected: None,
                stock: rib_stock.clone(),
            });
        }
        cases.push(LabCase {
            case_id: "rib_roots_design_overlap_r3_50".to_string(),
            family: "rib_roots".to_string(),
            split: CaseSplit::Dev,
            negative: false,
            contract: BlendContract::DesignBlend {
                target_mm: 3.5,
                allowed_radius_mm: [2.5, 3.5],
                permit_face_consumption: true,
                continuity_target: ContinuityTarget::G1,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: 3.5,
            },
            selectors: rr_sels,
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(2),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: -5.0,
                span_hi: 5.0,
                center_perp: 0.0,
                half_gap: 3.0,
                floor_z: 0.0,
                channel_along_y: false,
                is_2d_section: true,
            }),
            analytical_volume_mm3: None,
            protected: None,
            stock: rib_stock,
        });
    }

    // -------------------------------------------------------------------------
    // DEV FAMILY 3: gearbox_housing (full housing: flange, boss, bore, ribs, crossing rib)
    // -------------------------------------------------------------------------
    if case_filter.is_none_or(|cf| {
        cf.starts_with("gearbox_")
            && !cf.starts_with("gearbox_narrow_pitch_")
            && !cf.starts_with("gearbox_thin_wall_")
    }) {
        let default_spec = GearboxHousingSpec::default();
        let default_housing = default_spec
            .build(tol)
            .map_err(|e| format!("default gearbox housing: {e}"))?;
        let default_prot = default_spec.protected_interfaces();

        for (tag, r) in [("r2_50", 2.5), ("r3_00", 3.0), ("r3_20", 3.2)] {
            let neg = 2.0 * r > default_spec.rib_gap;
            cases.push(LabCase {
                case_id: format!("gearbox_outer_bay_strict_{tag}"),
                family: "gearbox_housing".to_string(),
                split: CaseSplit::Dev,
                negative: neg,
                contract: BlendContract::StrictFillet {
                    requested_mm: r,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(3.0),
                },
                selectors: default_spec.outer_bay_rib_root_selectors().to_vec(),
                keep_selectors: Vec::new(),
                expected_curved_faces: Some(2),
                opposing_channel: Some(OpposingChannelCheck {
                    span_lo: default_spec.cross_x_hi(),
                    span_hi: default_spec.half_x(),
                    center_perp: 0.0,
                    half_gap: default_spec.rib_inner_y(),
                    floor_z: default_spec.flange_thickness,
                    channel_along_y: false,
                    is_2d_section: false,
                }),
                analytical_volume_mm3: None,
                protected: Some(default_prot.clone()),
                stock: default_housing.clone(),
            });
        }

        cases.push(LabCase {
            case_id: "gearbox_outer_bay_design_overlap_r3_50".to_string(),
            family: "gearbox_housing".to_string(),
            split: CaseSplit::Dev,
            negative: false,
            contract: BlendContract::DesignBlend {
                target_mm: 3.5,
                allowed_radius_mm: [2.5, 3.5],
                permit_face_consumption: true,
                continuity_target: ContinuityTarget::G1,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: 3.0,
            },
            selectors: default_spec.outer_bay_rib_root_selectors().to_vec(),
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(2),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: default_spec.cross_x_hi(),
                span_hi: default_spec.half_x(),
                center_perp: 0.0,
                half_gap: default_spec.rib_inner_y(),
                floor_z: default_spec.flange_thickness,
                channel_along_y: false,
                is_2d_section: false,
            }),
            analytical_volume_mm3: None,
            protected: Some(default_prot.clone()),
            stock: default_housing.clone(),
        });

        // Mixed topology: circular boss top rim + opposing outer-bay planar rib roots.
        // Evaluated under BOTH strict_fillet (exposes split-circle NURBS deviation) and design_blend.
        let mut mixed_sels = vec![default_spec.boss_top_rim_selector()];
        mixed_sels.extend(default_spec.outer_bay_rib_root_selectors());
        cases.push(LabCase {
            case_id: "gearbox_boss_rim_and_ribs_strict_r1_50".to_string(),
            family: "gearbox_housing".to_string(),
            split: CaseSplit::Dev,
            negative: false,
            contract: BlendContract::StrictFillet {
                requested_mm: 1.5,
                linear_tol_mm: tols.linear_mm,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: Some(3.0),
            },
            selectors: mixed_sels.clone(),
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(4),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: default_spec.cross_x_hi(),
                span_hi: default_spec.half_x(),
                center_perp: 0.0,
                half_gap: default_spec.rib_inner_y(),
                floor_z: default_spec.flange_thickness,
                channel_along_y: false,
                is_2d_section: false,
            }),
            analytical_volume_mm3: None,
            protected: Some(default_prot.clone()),
            stock: default_housing.clone(),
        });
        cases.push(LabCase {
            case_id: "gearbox_boss_rim_and_ribs_design_r1_50".to_string(),
            family: "gearbox_housing".to_string(),
            split: CaseSplit::Dev,
            negative: false,
            contract: BlendContract::DesignBlend {
                target_mm: 1.5,
                allowed_radius_mm: [1.45, 1.55],
                permit_face_consumption: false,
                continuity_target: ContinuityTarget::G1,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: 3.0,
            },
            selectors: mixed_sels,
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(4),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: default_spec.cross_x_hi(),
                span_hi: default_spec.half_x(),
                center_perp: 0.0,
                half_gap: default_spec.rib_inner_y(),
                floor_z: default_spec.flange_thickness,
                channel_along_y: false,
                is_2d_section: false,
            }),
            analytical_volume_mm3: None,
            protected: Some(default_prot.clone()),
            stock: default_housing.clone(),
        });

        // Rib-to-boss vertical junction (planar rib wall meeting convex boss cylinder).
        cases.push(LabCase {
            case_id: "gearbox_rib_to_boss_junction_strict_r1_50".to_string(),
            family: "gearbox_housing".to_string(),
            split: CaseSplit::Dev,
            negative: false,
            contract: BlendContract::StrictFillet {
                requested_mm: 1.5,
                linear_tol_mm: tols.linear_mm,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: Some(3.0),
            },
            selectors: vec![default_spec.rib_to_boss_junction_selectors()[0].clone()],
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(1),
            opposing_channel: None,
            analytical_volume_mm3: None,
            protected: Some(default_prot.clone()),
            stock: default_housing,
        });
    }

    // Narrow-pitch housing variant (`rib_gap = 4.0 mm`): R=2.0 tangent limit & R=2.2 negative.
    if want("gearbox_narrow_pitch_") {
        let narrow_spec = GearboxHousingSpec::narrow_pitch();
        let narrow_housing = narrow_spec
            .build(tol)
            .map_err(|e| format!("narrow_pitch housing: {e}"))?;
        let narrow_prot = narrow_spec.protected_interfaces();
        for (tag, r) in [("r2_00", 2.0), ("r2_20", 2.2)] {
            let neg = 2.0 * r > narrow_spec.rib_gap;
            cases.push(LabCase {
                case_id: format!("gearbox_narrow_pitch_strict_{tag}"),
                family: "gearbox_housing".to_string(),
                split: CaseSplit::Dev,
                negative: neg,
                contract: BlendContract::StrictFillet {
                    requested_mm: r,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(3.0),
                },
                selectors: narrow_spec.outer_bay_rib_root_selectors().to_vec(),
                keep_selectors: Vec::new(),
                expected_curved_faces: Some(2),
                opposing_channel: Some(OpposingChannelCheck {
                    span_lo: narrow_spec.cross_x_hi(),
                    span_hi: narrow_spec.half_x(),
                    center_perp: 0.0,
                    half_gap: narrow_spec.rib_inner_y(),
                    floor_z: narrow_spec.flange_thickness,
                    channel_along_y: false,
                    is_2d_section: false,
                }),
                analytical_volume_mm3: None,
                protected: Some(narrow_prot.clone()),
                stock: narrow_housing.clone(),
            });
        }
    }

    // Thin-wall housing variant (`flange_thickness = 4.0`, `rib_width = 3.0`).
    if want("gearbox_thin_wall_") {
        let thin_spec = GearboxHousingSpec::thin_wall();
        let thin_housing = thin_spec
            .build(tol)
            .map_err(|e| format!("thin_wall housing: {e}"))?;
        cases.push(LabCase {
            case_id: "gearbox_thin_wall_strict_r2_00".to_string(),
            family: "gearbox_housing".to_string(),
            split: CaseSplit::Dev,
            negative: false,
            contract: BlendContract::StrictFillet {
                requested_mm: 2.0,
                linear_tol_mm: tols.linear_mm,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: Some(2.5),
            },
            selectors: thin_spec.outer_bay_rib_root_selectors().to_vec(),
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(2),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: thin_spec.cross_x_hi(),
                span_hi: thin_spec.half_x(),
                center_perp: 0.0,
                half_gap: thin_spec.rib_inner_y(),
                floor_z: thin_spec.flange_thickness,
                channel_along_y: false,
                is_2d_section: false,
            }),
            analytical_volume_mm3: None,
            protected: Some(thin_spec.protected_interfaces()),
            stock: thin_housing,
        });
    }

    // -------------------------------------------------------------------------
    // UNSEEN FAMILY 1: unseen_stepped_pocket (holdout - Y-axis unequal walls + boss)
    // -------------------------------------------------------------------------
    if want("unseen_stepped_pocket_") {
        let (sp_body, sp_prot, _) =
            build_unseen_stepped_pocket(tol).map_err(|e| format!("unseen stepped pocket: {e}"))?;
        let sp_sels = vec![
            SemanticEdgeSelector::LineTrack {
                label: "stepped_pocket_low_wall_root".to_string(),
                anchor: [8.0, 0.0, 5.0],
                axis: [0.0, 1.0, 0.0],
                tol_mm: 1e-3,
            },
            SemanticEdgeSelector::LineTrack {
                label: "stepped_pocket_high_wall_root".to_string(),
                anchor: [13.0, 0.0, 5.0],
                axis: [0.0, 1.0, 0.0],
                tol_mm: 1e-3,
            },
        ];
        for (tag, r) in [("r2_00", 2.0), ("r2_50", 2.5), ("r2_80", 2.8)] {
            let neg = 2.0 * r > 5.0;
            cases.push(LabCase {
                case_id: format!("unseen_stepped_pocket_strict_{tag}"),
                family: "unseen_stepped_pocket".to_string(),
                split: CaseSplit::Unseen,
                negative: neg,
                contract: BlendContract::StrictFillet {
                    requested_mm: r,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(3.0),
                },
                selectors: sp_sels.clone(),
                keep_selectors: Vec::new(),
                expected_curved_faces: Some(2),
                opposing_channel: Some(OpposingChannelCheck {
                    span_lo: -16.0,
                    span_hi: 16.0,
                    center_perp: 10.5,
                    half_gap: 2.5,
                    floor_z: 5.0,
                    channel_along_y: true,
                    is_2d_section: false,
                }),
                analytical_volume_mm3: None,
                protected: Some(sp_prot.clone()),
                stock: sp_body.clone(),
            });
        }
        cases.push(LabCase {
            case_id: "unseen_stepped_pocket_design_overlap_r3_00".to_string(),
            family: "unseen_stepped_pocket".to_string(),
            split: CaseSplit::Unseen,
            negative: false,
            contract: BlendContract::DesignBlend {
                target_mm: 3.0,
                allowed_radius_mm: [2.0, 3.0],
                permit_face_consumption: true,
                continuity_target: ContinuityTarget::G1,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: 3.0,
            },
            selectors: sp_sels,
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(2),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: -16.0,
                span_hi: 16.0,
                center_perp: 10.5,
                half_gap: 2.5,
                floor_z: 5.0,
                channel_along_y: true,
                is_2d_section: false,
            }),
            analytical_volume_mm3: None,
            protected: Some(sp_prot),
            stock: sp_body,
        });
    }

    // -------------------------------------------------------------------------
    // UNSEEN FAMILY 2: unseen_clevis_lug (holdout - twin-ear Y-slot + bore)
    // -------------------------------------------------------------------------
    if want("unseen_clevis_lug_") {
        let (cl_body, cl_prot, _) =
            build_unseen_clevis_lug(tol).map_err(|e| format!("unseen clevis lug: {e}"))?;
        let cl_sels = vec![
            SemanticEdgeSelector::LineTrack {
                label: "clevis_ear_left_root".to_string(),
                anchor: [6.0, 0.0, 6.0],
                axis: [0.0, 1.0, 0.0],
                tol_mm: 1e-3,
            },
            SemanticEdgeSelector::LineTrack {
                label: "clevis_ear_right_root".to_string(),
                anchor: [11.0, 0.0, 6.0],
                axis: [0.0, 1.0, 0.0],
                tol_mm: 1e-3,
            },
        ];
        for (tag, r) in [("r2_00", 2.0), ("r2_75", 2.75)] {
            let neg = 2.0 * r > 5.0;
            cases.push(LabCase {
                case_id: format!("unseen_clevis_lug_strict_{tag}"),
                family: "unseen_clevis_lug".to_string(),
                split: CaseSplit::Unseen,
                negative: neg,
                contract: BlendContract::StrictFillet {
                    requested_mm: r,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(3.0),
                },
                selectors: cl_sels.clone(),
                keep_selectors: Vec::new(),
                expected_curved_faces: Some(2),
                opposing_channel: Some(OpposingChannelCheck {
                    span_lo: -12.0,
                    span_hi: 12.0,
                    center_perp: 8.5,
                    half_gap: 2.5,
                    floor_z: 6.0,
                    channel_along_y: true,
                    is_2d_section: false,
                }),
                analytical_volume_mm3: None,
                protected: Some(cl_prot.clone()),
                stock: cl_body.clone(),
            });
        }
        cases.push(LabCase {
            case_id: "unseen_clevis_lug_design_overlap_r3_00".to_string(),
            family: "unseen_clevis_lug".to_string(),
            split: CaseSplit::Unseen,
            negative: false,
            contract: BlendContract::DesignBlend {
                target_mm: 3.0,
                allowed_radius_mm: [2.0, 3.0],
                permit_face_consumption: true,
                continuity_target: ContinuityTarget::G1,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: 3.0,
            },
            selectors: cl_sels,
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(2),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: -12.0,
                span_hi: 12.0,
                center_perp: 8.5,
                half_gap: 2.5,
                floor_z: 6.0,
                channel_along_y: true,
                is_2d_section: false,
            }),
            analytical_volume_mm3: None,
            protected: Some(cl_prot.clone()),
            stock: cl_body.clone(),
        });
        // Ambiguous selector control on unseen clevis lug (Spec Scenario 4).
        cases.push(LabCase {
            case_id: "unseen_clevis_lug_ambiguous_selector".to_string(),
            family: "unseen_clevis_lug".to_string(),
            split: CaseSplit::Unseen,
            negative: true,
            contract: BlendContract::StrictFillet {
                requested_mm: 1.5,
                linear_tol_mm: tols.linear_mm,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: Some(3.0),
            },
            selectors: vec![SemanticEdgeSelector::PlaneFilter {
                label: "underspecified_z6_edges".to_string(),
                z_plane: 6.0,
                tol_mm: 1e-3,
            }],
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(1),
            opposing_channel: None,
            analytical_volume_mm3: None,
            protected: Some(cl_prot),
            stock: cl_body,
        });
    }

    // -------------------------------------------------------------------------
    // UNSEEN FAMILY 3: unseen_manifold_block (holdout - mixed collar rim + Y rails)
    // -------------------------------------------------------------------------
    if want("unseen_manifold_") {
        let (mb_body, mb_prot, _) =
            build_unseen_manifold_block(tol).map_err(|e| format!("unseen manifold block: {e}"))?;
        let mb_mixed_sels = vec![
            SemanticEdgeSelector::CircleTrack {
                label: "manifold_collar_top_rim".to_string(),
                centre: [-12.0, 0.0, 13.0],
                normal: [0.0, 0.0, 1.0],
                radius: 6.0,
                tol_mm: 1e-3,
            },
            SemanticEdgeSelector::LineTrack {
                label: "manifold_rail_left_root".to_string(),
                anchor: [3.5, 0.0, 5.0],
                axis: [0.0, 1.0, 0.0],
                tol_mm: 1e-3,
            },
            SemanticEdgeSelector::LineTrack {
                label: "manifold_rail_right_root".to_string(),
                anchor: [10.5, 0.0, 5.0],
                axis: [0.0, 1.0, 0.0],
                tol_mm: 1e-3,
            },
        ];
        cases.push(LabCase {
            case_id: "unseen_manifold_mixed_rim_and_rails_strict_r1_50".to_string(),
            family: "unseen_manifold_block".to_string(),
            split: CaseSplit::Unseen,
            negative: false,
            contract: BlendContract::StrictFillet {
                requested_mm: 1.5,
                linear_tol_mm: tols.linear_mm,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: Some(2.5),
            },
            selectors: mb_mixed_sels,
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(3),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: -14.0,
                span_hi: 14.0,
                center_perp: 7.0,
                half_gap: 3.5,
                floor_z: 5.0,
                channel_along_y: true,
                is_2d_section: false,
            }),
            analytical_volume_mm3: None,
            protected: Some(mb_prot.clone()),
            stock: mb_body.clone(),
        });
        cases.push(LabCase {
            case_id: "unseen_manifold_rails_design_overlap_r4_00".to_string(),
            family: "unseen_manifold_block".to_string(),
            split: CaseSplit::Unseen,
            negative: false,
            contract: BlendContract::DesignBlend {
                target_mm: 4.0,
                allowed_radius_mm: [3.0, 4.0],
                permit_face_consumption: true,
                continuity_target: ContinuityTarget::G1,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: 2.5,
            },
            selectors: vec![
                SemanticEdgeSelector::LineTrack {
                    label: "manifold_rail_left_root".to_string(),
                    anchor: [3.5, 0.0, 5.0],
                    axis: [0.0, 1.0, 0.0],
                    tol_mm: 1e-3,
                },
                SemanticEdgeSelector::LineTrack {
                    label: "manifold_rail_right_root".to_string(),
                    anchor: [10.5, 0.0, 5.0],
                    axis: [0.0, 1.0, 0.0],
                    tol_mm: 1e-3,
                },
            ],
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(2),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: -14.0,
                span_hi: 14.0,
                center_perp: 7.0,
                half_gap: 3.5,
                floor_z: 5.0,
                channel_along_y: true,
                is_2d_section: false,
            }),
            analytical_volume_mm3: None,
            protected: Some(mb_prot),
            stock: mb_body,
        });
    }

    // -------------------------------------------------------------------------
    // UNSEEN FAMILY 4: unseen_island_ribs (holdout - mid-face rib end stress case)
    // -------------------------------------------------------------------------
    if want("unseen_island_ribs_") {
        let (ir_body, ir_prot, _) =
            build_unseen_island_rib_block(tol).map_err(|e| format!("unseen island ribs: {e}"))?;
        cases.push(LabCase {
            case_id: "unseen_island_ribs_midface_strict_r1_50".to_string(),
            family: "unseen_island_ribs".to_string(),
            split: CaseSplit::Unseen,
            negative: false,
            contract: BlendContract::StrictFillet {
                requested_mm: 1.5,
                linear_tol_mm: tols.linear_mm,
                protected_tol_mm: tols.protected_face_mm,
                min_wall_mm: Some(3.0),
            },
            selectors: vec![
                SemanticEdgeSelector::LineTrack {
                    label: "island_rib_left_root".to_string(),
                    anchor: [0.0, -2.5, 6.0],
                    axis: [1.0, 0.0, 0.0],
                    tol_mm: 1e-3,
                },
                SemanticEdgeSelector::LineTrack {
                    label: "island_rib_right_root".to_string(),
                    anchor: [0.0, 2.5, 6.0],
                    axis: [1.0, 0.0, 0.0],
                    tol_mm: 1e-3,
                },
            ],
            keep_selectors: Vec::new(),
            expected_curved_faces: Some(2),
            opposing_channel: Some(OpposingChannelCheck {
                span_lo: -9.0,
                span_hi: 9.0,
                center_perp: 0.0,
                half_gap: 2.5,
                floor_z: 6.0,
                channel_along_y: false,
                is_2d_section: false,
            }),
            analytical_volume_mm3: None,
            protected: Some(ir_prot),
            stock: ir_body,
        });
    }

    if let Some(cf) = case_filter {
        cases.retain(|c| c.case_id == cf);
    }

    Ok(cases)
}
