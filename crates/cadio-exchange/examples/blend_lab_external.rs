//! External STEP Blend Lab fixture generator and transfer evaluator.
//!
//! Usage:
//! - `--generate <DIR>` writes the four independently authored unseen STEP fixtures and
//!   `sha256sums.txt`.
//! - `--eval <DIR>` verifies SHA-256 digests, imports each STEP file, and runs all three Blend Lab
//!   strategies (`one_shot`, `bounded_search`, `joint_overlap`) directly on the imported solids.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use cadio_exchange::step::{read_step, write_step};
use cadio_kernel::blend_lab::housing::{
    ProtectedInterfaces, SemanticEdgeSelector, build_unseen_clevis_lug,
    build_unseen_island_rib_block, build_unseen_manifold_block, build_unseen_stepped_pocket,
    check_protected_interfaces,
};
use cadio_kernel::blend_lab::solvers::{SolveInput, run_strategy};
use cadio_kernel::blend_lab::{
    BlendContract, BlendStrategy, ContinuityTarget, EvalBudget, EvalTolerances, sha256_hex,
};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{Body, Tolerance, Unit};

struct ExternalFixture {
    filename: &'static str,
    family: &'static str,
    body: Body,
    protected: ProtectedInterfaces,
    analytical_vol: f64,
}

fn build_fixtures() -> Result<Vec<ExternalFixture>, String> {
    let tol = Tolerance::default();
    let (b1, p1, v1) = build_unseen_stepped_pocket(tol).map_err(|e| e.to_string())?;
    let (b2, p2, v2) = build_unseen_clevis_lug(tol).map_err(|e| e.to_string())?;
    let (b3, p3, v3) = build_unseen_manifold_block(tol).map_err(|e| e.to_string())?;
    let (b4, p4, v4) = build_unseen_island_rib_block(tol).map_err(|e| e.to_string())?;
    Ok(vec![
        ExternalFixture {
            filename: "unseen_stepped_pocket.step",
            family: "unseen_stepped_pocket",
            body: b1,
            protected: p1,
            analytical_vol: v1,
        },
        ExternalFixture {
            filename: "unseen_clevis_lug.step",
            family: "unseen_clevis_lug",
            body: b2,
            protected: p2,
            analytical_vol: v2,
        },
        ExternalFixture {
            filename: "unseen_manifold_block.step",
            family: "unseen_manifold_block",
            body: b3,
            protected: p3,
            analytical_vol: v3,
        },
        ExternalFixture {
            filename: "unseen_island_ribs.step",
            family: "unseen_island_ribs",
            body: b4,
            protected: p4,
            analytical_vol: v4,
        },
    ])
}

fn generate_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    let fixtures = build_fixtures()?;
    let mut manifest_lines = Vec::new();
    for fix in &fixtures {
        let out_path = dir.join(fix.filename);
        write_step(&out_path, &fix.body, Unit::Millimetre)
            .map_err(|e| format!("write {}: {e}", out_path.display()))?;
        let bytes = fs::read(&out_path).map_err(|e| format!("read {}: {e}", out_path.display()))?;
        let digest = sha256_hex(&bytes);
        manifest_lines.push(format!("{digest}  {}", fix.filename));
        println!(
            "generated {} ({} bytes, sha256={}, exact_vol={:.6} mm3)",
            fix.filename,
            bytes.len(),
            digest,
            fix.analytical_vol
        );
    }
    manifest_lines.sort();
    let sums_path = dir.join("sha256sums.txt");
    fs::write(&sums_path, format!("{}\n", manifest_lines.join("\n")))
        .map_err(|e| format!("write sha256sums: {e}"))?;
    Ok(())
}

fn eval_dir(dir: &Path) -> Result<(), String> {
    let tol = Tolerance::default();
    let tols = EvalTolerances::default();
    let budget = EvalBudget::default();
    let fixtures = build_fixtures()?;

    for fix in &fixtures {
        let path = dir.join(fix.filename);
        let bytes = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let digest = sha256_hex(&bytes);
        let (imported, unit) =
            read_step(&path).map_err(|e| format!("import {}: {e}", fix.filename))?;
        let valid_ok = validate(&imported).is_ok();
        let closed_ok = tessellate(&imported, tol)
            .ok()
            .is_some_and(|tris| is_closed(&tris));
        let vol = mass::try_volume(&imported).unwrap_or(f64::NAN);
        let prot = check_protected_interfaces(&imported, &fix.protected, tol);
        println!(
            "IMPORT {} | unit={unit:?} | sha256={} | valid={valid_ok} | closed={closed_ok} | vol_err={:.6} | prot_mount={:?} | prot_bore={:?}",
            fix.family,
            &digest[..12],
            (vol - fix.analytical_vol).abs(),
            prot.mounting_dev_mm,
            prot.bore_dev_mm
        );

        let trials: Vec<(&str, Vec<SemanticEdgeSelector>, BlendContract)> = match fix.family {
            "unseen_stepped_pocket" => vec![
                (
                    "strict_r2_50_tangent",
                    vec![
                        SemanticEdgeSelector::LineTrack {
                            label: "low_wall".to_string(),
                            anchor: [8.0, 0.0, 5.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                        SemanticEdgeSelector::LineTrack {
                            label: "high_wall".to_string(),
                            anchor: [13.0, 0.0, 5.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                    ],
                    BlendContract::StrictFillet {
                        requested_mm: 2.5,
                        linear_tol_mm: tols.linear_mm,
                        protected_tol_mm: tols.protected_face_mm,
                        min_wall_mm: Some(3.0),
                    },
                ),
                (
                    "design_overlap_r3_00",
                    vec![
                        SemanticEdgeSelector::LineTrack {
                            label: "low_wall".to_string(),
                            anchor: [8.0, 0.0, 5.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                        SemanticEdgeSelector::LineTrack {
                            label: "high_wall".to_string(),
                            anchor: [13.0, 0.0, 5.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                    ],
                    BlendContract::DesignBlend {
                        target_mm: 3.0,
                        allowed_radius_mm: [2.0, 3.0],
                        permit_face_consumption: true,
                        continuity_target: ContinuityTarget::G1,
                        protected_tol_mm: tols.protected_face_mm,
                        min_wall_mm: 3.0,
                    },
                ),
            ],
            "unseen_clevis_lug" => vec![
                (
                    "strict_r2_00",
                    vec![
                        SemanticEdgeSelector::LineTrack {
                            label: "ear_l".to_string(),
                            anchor: [6.0, 0.0, 6.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                        SemanticEdgeSelector::LineTrack {
                            label: "ear_r".to_string(),
                            anchor: [11.0, 0.0, 6.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                    ],
                    BlendContract::StrictFillet {
                        requested_mm: 2.0,
                        linear_tol_mm: tols.linear_mm,
                        protected_tol_mm: tols.protected_face_mm,
                        min_wall_mm: Some(3.0),
                    },
                ),
                (
                    "ambiguous_selector_control",
                    vec![SemanticEdgeSelector::PlaneFilter {
                        label: "z6_edges".to_string(),
                        z_plane: 6.0,
                        tol_mm: 1e-3,
                    }],
                    BlendContract::StrictFillet {
                        requested_mm: 1.5,
                        linear_tol_mm: tols.linear_mm,
                        protected_tol_mm: tols.protected_face_mm,
                        min_wall_mm: Some(3.0),
                    },
                ),
            ],
            "unseen_manifold_block" => vec![
                (
                    "mixed_collar_and_rails_r1_50",
                    vec![
                        SemanticEdgeSelector::CircleTrack {
                            label: "collar_rim".to_string(),
                            centre: [-12.0, 0.0, 13.0],
                            normal: [0.0, 0.0, 1.0],
                            radius: 6.0,
                            tol_mm: 1e-3,
                        },
                        SemanticEdgeSelector::LineTrack {
                            label: "rail_l".to_string(),
                            anchor: [3.5, 0.0, 5.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                        SemanticEdgeSelector::LineTrack {
                            label: "rail_r".to_string(),
                            anchor: [10.5, 0.0, 5.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                    ],
                    BlendContract::StrictFillet {
                        requested_mm: 1.5,
                        linear_tol_mm: tols.linear_mm,
                        protected_tol_mm: tols.protected_face_mm,
                        min_wall_mm: Some(2.5),
                    },
                ),
                (
                    "design_overlap_r4_00",
                    vec![
                        SemanticEdgeSelector::LineTrack {
                            label: "rail_l".to_string(),
                            anchor: [3.5, 0.0, 5.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                        SemanticEdgeSelector::LineTrack {
                            label: "rail_r".to_string(),
                            anchor: [10.5, 0.0, 5.0],
                            axis: [0.0, 1.0, 0.0],
                            tol_mm: 1e-3,
                        },
                    ],
                    BlendContract::DesignBlend {
                        target_mm: 4.0,
                        allowed_radius_mm: [3.0, 4.0],
                        permit_face_consumption: true,
                        continuity_target: ContinuityTarget::G1,
                        protected_tol_mm: tols.protected_face_mm,
                        min_wall_mm: 2.5,
                    },
                ),
            ],
            "unseen_island_ribs" => vec![(
                "midface_strict_r1_50",
                vec![
                    SemanticEdgeSelector::LineTrack {
                        label: "island_l".to_string(),
                        anchor: [0.0, -2.5, 6.0],
                        axis: [1.0, 0.0, 0.0],
                        tol_mm: 1e-3,
                    },
                    SemanticEdgeSelector::LineTrack {
                        label: "island_r".to_string(),
                        anchor: [0.0, 2.5, 6.0],
                        axis: [1.0, 0.0, 0.0],
                        tol_mm: 1e-3,
                    },
                ],
                BlendContract::StrictFillet {
                    requested_mm: 1.5,
                    linear_tol_mm: tols.linear_mm,
                    protected_tol_mm: tols.protected_face_mm,
                    min_wall_mm: Some(3.0),
                },
            )],
            _ => Vec::new(),
        };

        for (trial_name, sels, contract) in &trials {
            for strat in [
                BlendStrategy::OneShot,
                BlendStrategy::BoundedSearch,
                BlendStrategy::JointOverlap,
            ] {
                let input = SolveInput {
                    stock: &imported,
                    selectors: sels,
                    keep_selectors: &[],
                    contract,
                    protected: Some(&fix.protected),
                    budget,
                    tolerances: tols,
                    body_tol: tol,
                };
                let run = run_strategy(&input, strat);
                let replay_ok = run
                    .replay
                    .as_ref()
                    .map(|r| r.geometry_equal && r.identities_equal);
                let g1 = run.continuity.as_ref().map(|c| c.g1_max_angle_deg);
                println!(
                    "  STEP {}/{:<30} | {:<14} | sel={:<10} | built={:<5} | fail={:?} | att={} | g1={:?} | replay={:?}",
                    fix.family,
                    trial_name,
                    strat.as_str(),
                    run.selector_status,
                    run.built,
                    run.failure_kind,
                    run.attempts.len(),
                    g1,
                    replay_ok
                );
            }
        }
    }
    Ok(())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() == 2 && args[0] == "--generate" {
        return generate_dir(&PathBuf::from(&args[1]));
    }
    if args.len() == 2 && args[0] == "--eval" {
        return eval_dir(&PathBuf::from(&args[1]));
    }
    Err("usage: blend_lab_external (--generate <DIR> | --eval <DIR>)".to_string())
}
