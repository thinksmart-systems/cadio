//! Pipe-spool BOM, multi-conductor wire cut-list BOM, fitting rollup, pairwise interference
//! clash detection, and minimum bend-radius compliance verification.

use std::collections::BTreeMap;

use cadio_model::{
    BendViolationEntry, Body, FittingBomRow, FittingSpec, HarnessBomRow, HarnessSpec, PipeSpec,
    PipeSpoolBomRow, RoutingBomReport, RoutingClashEntry, Sketch3D, Tolerance, WireCutListRow,
};

use crate::interference::exact_interference;
use crate::mass;
use crate::routing::RoutingError;
use crate::routing::harness::compute_bundle_diameter;
use crate::routing::pipe::{check_sketch3d_bend_radii, prepare_routing_spine};

/// Input pipe route entry for [`verify_routing_bom`].
pub struct PipeRouteEntry<'a> {
    pub route_id: String,
    pub sketch_3d_id: String,
    pub sketch: &'a Sketch3D,
    pub spec: &'a PipeSpec,
    pub body: &'a Body,
}

/// Input standard fitting entry for [`verify_routing_bom`].
pub struct FittingEntry<'a> {
    pub feature_id: String,
    pub fitting: &'a FittingSpec,
    pub body: &'a Body,
}

/// Input wire harness entry for [`verify_routing_bom`].
pub struct HarnessEntry<'a> {
    pub harness_id: String,
    pub sketch_3d_id: String,
    pub sketch: &'a Sketch3D,
    pub spec: &'a HarnessSpec,
    pub body: &'a Body,
}

/// Input obstacle solid body for pairwise clash verification in [`verify_routing_bom`].
pub struct ObstacleEntry<'a> {
    pub feature_id: String,
    pub body: &'a Body,
}

/// Compute exact pipe-spool & wire cut-list BOMs, grouped fitting totals, pairwise clash checks
/// across all routed bodies and declared obstacles, and bend-radius compliance diagnostics.
pub fn verify_routing_bom(
    pipes: &[PipeRouteEntry<'_>],
    fittings: &[FittingEntry<'_>],
    harnesses: &[HarnessEntry<'_>],
    obstacles: &[ObstacleEntry<'_>],
    tolerance: Tolerance,
) -> Result<RoutingBomReport, RoutingError> {
    let mut pipe_rows = Vec::with_capacity(pipes.len());
    let mut total_pipe_length_mm = 0.0;
    let mut bend_violations: Vec<BendViolationEntry> = Vec::new();

    for entry in pipes {
        let viols = check_sketch3d_bend_radii(
            &entry.route_id,
            entry.sketch,
            entry.spec.min_bend_radius_mm,
            tolerance,
        )?;
        let had_viols = !viols.is_empty();
        let min_viol_r = viols.iter().map(|v| v.measured_radius_mm).reduce(f64::min);
        bend_violations.extend(viols);

        let (straight_len, bend_len, spline_len, total_len, bend_cnt, min_r) = if had_viols {
            // Still compute lengths without failing when auditing a violating sketch.
            let lowered = crate::sketch3d_wire::lower_sketch3d_spine(entry.sketch, tolerance)
                .map_err(|e| RoutingError::InvalidCenterline {
                    route_id: entry.route_id.clone(),
                    reason: e.to_string(),
                })?;
            let mut s_len = 0.0;
            let mut b_len = 0.0;
            let mut sp_len = 0.0;
            let mut b_cnt = 0usize;
            let mut min_rad: Option<f64> = min_viol_r;
            for c in &lowered.curves {
                match c {
                    cadio_model::CurveDef::Line { length, .. } => s_len += *length,
                    cadio_model::CurveDef::Circle { radius, span, .. } => {
                        b_len += (radius * span.abs()).abs();
                        b_cnt += 1;
                        min_rad = Some(min_rad.map_or(*radius, |cur| cur.min(*radius)));
                    }
                    cadio_model::CurveDef::Nurbs(n) => {
                        sp_len += crate::routing::pipe::exact_nurbs_arc_length(n);
                        if let Some(r) = crate::routing::pipe::min_curve_radius(c) {
                            min_rad = Some(min_rad.map_or(r, |cur| cur.min(r)));
                        }
                    }
                    _ => {}
                }
            }
            (s_len, b_len, sp_len, s_len + b_len + sp_len, b_cnt, min_rad)
        } else {
            let spine = prepare_routing_spine(
                &entry.route_id,
                entry.sketch,
                entry.spec.min_bend_radius_mm,
                entry.spec.effective_bend_radius_mm(),
                tolerance,
            )?;
            (
                spine.straight_length_mm,
                spine.bend_length_mm,
                spine.spline_length_mm,
                spine.total_length_mm,
                spine.bend_count,
                spine.min_measured_bend_radius_mm,
            )
        };

        let mass_kg = entry.spec.material_density_g_cm3.and_then(|rho| {
            mass::try_volume(entry.body)
                .ok()
                .map(|vol| vol * rho * 1e-6)
        });

        total_pipe_length_mm += total_len;
        pipe_rows.push(PipeSpoolBomRow {
            route_id: entry.route_id.clone(),
            sketch_3d_id: entry.sketch_3d_id.clone(),
            nominal_size_mm: entry.spec.effective_nominal_size_mm(),
            outer_diameter_mm: entry.spec.outer_diameter_mm,
            wall_thickness_mm: entry.spec.wall_thickness_mm,
            straight_length_mm: straight_len,
            bend_length_mm: bend_len,
            spline_length_mm: spline_len,
            total_length_mm: total_len,
            bend_count: bend_cnt,
            min_measured_bend_radius_mm: min_r,
            mass_kg,
        });
    }

    // Group fittings deterministically by `(kind, quantized_nominal_size, quantized_branch_size)`.
    let quant = |v: f64| -> i64 { (v * 1e4).round() as i64 };
    let mut fitting_groups: BTreeMap<(&'static str, i64, Option<i64>), FittingBomRow> =
        BTreeMap::new();
    for entry in fittings {
        let kind = entry.fitting.kind_name();
        let nom = entry.fitting.nominal_size_mm();
        let branch = entry.fitting.branch_size_mm();
        let key = (kind, quant(nom), branch.map(quant));
        let row = fitting_groups.entry(key).or_insert_with(|| FittingBomRow {
            kind: kind.to_owned(),
            nominal_size_mm: nom,
            branch_size_mm: branch,
            count: 0,
            feature_ids: Vec::new(),
        });
        row.count += 1;
        row.feature_ids.push(entry.feature_id.clone());
    }
    let fitting_rows: Vec<FittingBomRow> = fitting_groups.into_values().collect();
    let total_fitting_count = fittings.len();

    // Wire harnesses and per-wire cut lists.
    let mut harness_rows = Vec::with_capacity(harnesses.len());
    let mut total_wire_cut_length_mm = 0.0;
    for entry in harnesses {
        let viols = check_sketch3d_bend_radii(
            &entry.harness_id,
            entry.sketch,
            entry.spec.min_bend_radius_mm,
            tolerance,
        )?;
        let had_viols = !viols.is_empty();
        bend_violations.extend(viols);

        let packing = compute_bundle_diameter(&entry.spec.wires, entry.spec.jacket_thickness_mm)?;
        let centerline_len = if had_viols {
            crate::sketch3d_wire::lower_sketch3d_spine(entry.sketch, tolerance)
                .map_err(|e| RoutingError::InvalidCenterline {
                    route_id: entry.harness_id.clone(),
                    reason: e.to_string(),
                })?
                .total_length
        } else {
            prepare_routing_spine(
                &entry.harness_id,
                entry.sketch,
                entry.spec.min_bend_radius_mm,
                entry.spec.effective_bend_radius_mm(),
                tolerance,
            )?
            .total_length_mm
        };

        let mut wire_rows = Vec::with_capacity(entry.spec.wires.len());
        for w in &entry.spec.wires {
            let cut_len = centerline_len + w.strip_allowance_mm;
            total_wire_cut_length_mm += cut_len;
            wire_rows.push(WireCutListRow {
                wire_id: w.id.clone(),
                outer_diameter_mm: w.outer_diameter_mm,
                conductor_gauge: w.conductor_gauge.clone(),
                color: w.color.clone(),
                centerline_length_mm: centerline_len,
                strip_allowance_mm: w.strip_allowance_mm,
                cut_length_mm: cut_len,
            });
        }
        let mass_kg = entry.spec.material_density_g_cm3.and_then(|rho| {
            mass::try_volume(entry.body)
                .ok()
                .map(|vol| vol * rho * 1e-6)
        });
        harness_rows.push(HarnessBomRow {
            harness_id: entry.harness_id.clone(),
            sketch_3d_id: entry.sketch_3d_id.clone(),
            centerline_length_mm: centerline_len,
            bundle_outer_diameter_mm: packing.bundle_outer_diameter_mm,
            jacket_thickness_mm: entry.spec.jacket_thickness_mm,
            wire_count: wire_rows.len(),
            wires: wire_rows,
            mass_kg,
        });
    }

    // Pairwise interference / clash verification across all routed bodies and declared obstacles.
    let mut routed_bodies: Vec<(&str, &Body)> = Vec::new();
    for p in pipes {
        routed_bodies.push((p.route_id.as_str(), p.body));
    }
    for f in fittings {
        routed_bodies.push((f.feature_id.as_str(), f.body));
    }
    for h in harnesses {
        routed_bodies.push((h.harness_id.as_str(), h.body));
    }

    let mut clashes: Vec<RoutingClashEntry> = Vec::new();
    // 1. Routed body vs routed body.
    for i in 0..routed_bodies.len() {
        for j in (i + 1)..routed_bodies.len() {
            let (id_a, body_a) = routed_bodies[i];
            let (id_b, body_b) = routed_bodies[j];
            if id_a == id_b {
                continue;
            }
            if let Some(hit) = exact_interference(body_a, body_b, tolerance)?
                && hit.overlap_volume > tolerance.linear().powi(3)
            {
                let (a, b) = if id_a <= id_b {
                    (id_a.to_owned(), id_b.to_owned())
                } else {
                    (id_b.to_owned(), id_a.to_owned())
                };
                clashes.push(RoutingClashEntry {
                    a,
                    b,
                    overlap_volume_mm3: hit.overlap_volume,
                });
            }
        }
    }
    // 2. Routed body vs obstacle body.
    for &(id_r, body_r) in &routed_bodies {
        for obs in obstacles {
            if id_r == obs.feature_id.as_str() {
                continue;
            }
            if let Some(hit) = exact_interference(body_r, obs.body, tolerance)?
                && hit.overlap_volume > tolerance.linear().powi(3)
            {
                let (a, b) = if id_r <= obs.feature_id.as_str() {
                    (id_r.to_owned(), obs.feature_id.clone())
                } else {
                    (obs.feature_id.clone(), id_r.to_owned())
                };
                clashes.push(RoutingClashEntry {
                    a,
                    b,
                    overlap_volume_mm3: hit.overlap_volume,
                });
            }
        }
    }

    // Sort clashes deterministically by `(a, b)`.
    clashes.sort_by(|x, y| x.a.cmp(&y.a).then_with(|| x.b.cmp(&y.b)));
    clashes.dedup_by(|x, y| x.a == y.a && x.b == y.b);

    let passed = clashes.is_empty() && bend_violations.is_empty();
    Ok(RoutingBomReport {
        pipes: pipe_rows,
        fittings: fitting_rows,
        harnesses: harness_rows,
        total_pipe_length_mm,
        total_wire_cut_length_mm,
        total_fitting_count,
        clashes,
        bend_violations,
        passed,
    })
}
