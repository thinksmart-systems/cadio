//! Deterministic multi-conductor wire harness circle-packing bundle diameter calculation
//! and `Sketch3D`-driven validated harness envelope solid construction.

use std::f64::consts::TAU;

use cadio_model::{Body, HarnessSpec, Profile, Sketch3D, Tolerance, WireSpec};

use crate::loft::{SweepOptions, sweep_along_curve};
use crate::mass;
use crate::routing::RoutingError;
use crate::routing::pipe::{PreparedRoutingSpine, prepare_routing_spine};
use crate::validate::validate;

/// Deterministic 2D wire-bundle cross-section packing result.
#[derive(Clone, Debug, PartialEq)]
pub struct WirePackingLayout {
    /// Final outer diameter including protective jacket (`core_diameter_mm + 2 * jacket_thickness_mm`).
    pub bundle_outer_diameter_mm: f64,
    /// Minimum enclosing diameter of the packed constituent wires without outer jacket.
    pub core_diameter_mm: f64,
    /// Protective sleeve/jacket wall thickness in millimetres.
    pub jacket_thickness_mm: f64,
    /// Non-overlapping 2D cross-section positions `(wire_id, [x, y], outer_diameter_mm)`.
    pub wire_centers: Vec<(String, [f64; 2], f64)>,
}

/// Complete validated output of [`build_wire_harness`].
#[derive(Clone, Debug, PartialEq)]
pub struct WireHarnessResult {
    pub body: Body,
    pub spine: PreparedRoutingSpine,
    pub packing: WirePackingLayout,
    pub volume_mm3: f64,
    pub mass_kg: Option<f64>,
}

/// Compute the deterministic outer bundle diameter and non-overlapping 2D wire cross-section layout.
///
/// - For `1..=7` uniform-diameter wires, uses exact closed-form optimal circle-packing factors
///   (`1.0, 2.0, 1 + 2/sqrt(3) ≈ 2.1547, 1 + sqrt(2) ≈ 2.4142, 1 + sqrt(2 + 2/sqrt(5)) ≈ 2.7013, 3.0, 3.0`)
///   with exact witness coordinates.
/// - For heterogeneous wire diameters or `m > 7`, uses a deterministic greedy tangent-spiral
///   circle-packing solver + tight minimum-enclosing-disk centering, guaranteed strictly
///   non-overlapping and satisfying `core_diameter_mm >= sqrt(sum(d_i^2))`.
pub fn compute_bundle_diameter(
    wires: &[WireSpec],
    jacket_thickness_mm: f64,
) -> Result<WirePackingLayout, RoutingError> {
    if wires.is_empty() {
        return Err(RoutingError::InvalidHarnessSpec {
            reason: "wire harness requires at least one wire".to_owned(),
        });
    }
    if !jacket_thickness_mm.is_finite() || jacket_thickness_mm < 0.0 {
        return Err(RoutingError::InvalidHarnessSpec {
            reason: format!(
                "jacket_thickness_mm must be finite and >= 0, got {jacket_thickness_mm}"
            ),
        });
    }
    for w in wires {
        w.validate()
            .map_err(|reason| RoutingError::InvalidHarnessSpec { reason })?;
    }

    let m = wires.len();
    let d0 = wires[0].outer_diameter_mm;
    let uniform = wires
        .iter()
        .all(|w| (w.outer_diameter_mm - d0).abs() <= 1e-9 * d0.max(1.0));

    let (core_diameter_mm, wire_centers) = if uniform && (1..=7).contains(&m) {
        pack_uniform_optimal(wires, d0)
    } else {
        pack_heterogeneous_greedy(wires)
    };

    let bundle_outer_diameter_mm = core_diameter_mm + 2.0 * jacket_thickness_mm;

    Ok(WirePackingLayout {
        bundle_outer_diameter_mm,
        core_diameter_mm,
        jacket_thickness_mm,
        wire_centers,
    })
}

/// Exact optimal circle packing for `1..=7` equal-diameter disks of diameter `d`.
fn pack_uniform_optimal(wires: &[WireSpec], d: f64) -> (f64, Vec<(String, [f64; 2], f64)>) {
    let r = 0.5 * d;
    let m = wires.len();
    let mut coords: Vec<[f64; 2]> = Vec::with_capacity(m);
    let factor = match m {
        1 => {
            coords.push([0.0, 0.0]);
            1.0
        }
        2 => {
            coords.push([-r, 0.0]);
            coords.push([r, 0.0]);
            2.0
        }
        3 => {
            let ring_r = 2.0 * r / 3.0_f64.sqrt();
            for k in 0..3 {
                let ang = TAU * k as f64 / 3.0;
                coords.push([ring_r * ang.cos(), ring_r * ang.sin()]);
            }
            1.0 + 2.0 / 3.0_f64.sqrt()
        }
        4 => {
            let ring_r = r * 2.0_f64.sqrt();
            for k in 0..4 {
                let ang = TAU * k as f64 / 4.0;
                coords.push([ring_r * ang.cos(), ring_r * ang.sin()]);
            }
            1.0 + 2.0_f64.sqrt()
        }
        5 => {
            // Regular pentagon of side `d = 2r` has circumradius `r / sin(pi/5)`.
            let ring_r = r / (std::f64::consts::PI / 5.0).sin();
            for k in 0..5 {
                let ang = TAU * k as f64 / 5.0;
                coords.push([ring_r * ang.cos(), ring_r * ang.sin()]);
            }
            1.0 + (2.0 + 2.0 / 5.0_f64.sqrt()).sqrt()
        }
        6 => {
            // Six tangent disks on a ring of radius `2r`.
            let ring_r = 2.0 * r;
            for k in 0..6 {
                let ang = TAU * k as f64 / 6.0;
                coords.push([ring_r * ang.cos(), ring_r * ang.sin()]);
            }
            3.0
        }
        _ => {
            // 7: 1 central disk + 6 hexagonal ring disks at radius `2r`.
            coords.push([0.0, 0.0]);
            let ring_r = 2.0 * r;
            for k in 0..6 {
                let ang = TAU * k as f64 / 6.0;
                coords.push([ring_r * ang.cos(), ring_r * ang.sin()]);
            }
            3.0
        }
    };

    let centers = wires
        .iter()
        .zip(coords)
        .map(|(w, xy)| (w.id.clone(), xy, w.outer_diameter_mm))
        .collect();
    (factor * d, centers)
}

/// Deterministic greedy tangent-spiral circle packing for arbitrary heterogeneous wire diameters.
fn pack_heterogeneous_greedy(wires: &[WireSpec]) -> (f64, Vec<(String, [f64; 2], f64)>) {
    // Sort deterministically by descending diameter, then ascending wire ID.
    let mut order: Vec<usize> = (0..wires.len()).collect();
    order.sort_by(|&a, &b| {
        wires[b]
            .outer_diameter_mm
            .total_cmp(&wires[a].outer_diameter_mm)
            .then_with(|| wires[a].id.cmp(&wires[b].id))
    });

    // Placed disks: `(orig_idx, x, y, r)`.
    let mut placed: Vec<(usize, f64, f64, f64)> = Vec::with_capacity(wires.len());

    for (step, &orig_idx) in order.iter().enumerate() {
        let rk = 0.5 * wires[orig_idx].outer_diameter_mm;
        if step == 0 {
            placed.push((orig_idx, 0.0, 0.0, rk));
            continue;
        }
        if step == 1 {
            let r0 = placed[0].3;
            placed.push((orig_idx, r0 + rk, 0.0, rk));
            continue;
        }

        let mut best: Option<(f64, f64, f64)> = None; // (enclosing_radius, x, y)
        let consider = |best: &mut Option<(f64, f64, f64)>, cx: f64, cy: f64| {
            if !cx.is_finite() || !cy.is_finite() {
                return;
            }
            for &(_, px, py, pr) in &placed {
                let dist = (cx - px).hypot(cy - py);
                if dist < pr + rk - 1e-8 {
                    return;
                }
            }
            // Measure enclosing radius about current weighted center (approximate, then refined).
            let mut trial = placed
                .iter()
                .map(|&(_, x, y, r)| (x, y, r))
                .collect::<Vec<_>>();
            trial.push((cx, cy, rk));
            let (_, _, r_enc) = enclosing_disk_radius(&trial);
            let better = match *best {
                None => true,
                Some((br, bx, by)) => {
                    r_enc < br - 1e-11
                        || ((r_enc - br).abs() <= 1e-11
                            && (cy < by - 1e-11 || ((cy - by).abs() <= 1e-11 && cx < bx)))
                }
            };
            if better {
                *best = Some((r_enc, cx, cy));
            }
        };

        // 1. Exact pairwise tangent intersections between all pairs of already-placed disks.
        for i in 0..placed.len() {
            let (_, x0, y0, r0) = placed[i];
            let d0 = r0 + rk;
            for j in (i + 1)..placed.len() {
                let (_, x1, y1, r1) = placed[j];
                let d1 = r1 + rk;
                let dx = x1 - x0;
                let dy = y1 - y0;
                let sep = dx.hypot(dy);
                if sep <= 1e-12 || sep > d0 + d1 + 1e-9 || sep < (d0 - d1).abs() - 1e-9 {
                    continue;
                }
                let a = (d0 * d0 - d1 * d1 + sep * sep) / (2.0 * sep);
                let h_sq = (d0 * d0 - a * a).max(0.0);
                let h = h_sq.sqrt();
                let xm = x0 + a * dx / sep;
                let ym = y0 + a * dy / sep;
                let rx = -dy * (h / sep);
                let ry = dx * (h / sep);
                consider(&mut best, xm + rx, ym + ry);
                consider(&mut best, xm - rx, ym - ry);
            }
        }

        // 2. Deterministic angular spiral fallback around each placed disk.
        if best.is_none() {
            const ANGLES: usize = 36;
            for &(_, px, py, pr) in &placed {
                let dist = pr + rk + 1e-7;
                for a in 0..ANGLES {
                    let ang = TAU * a as f64 / ANGLES as f64;
                    consider(&mut best, px + dist * ang.cos(), py + dist * ang.sin());
                }
            }
        }

        let (_, bx, by) = best.unwrap_or_else(|| {
            let max_x = placed
                .iter()
                .map(|&(_, x, _, r)| x + r)
                .fold(0.0_f64, f64::max);
            (0.0, max_x + rk, 0.0)
        });
        placed.push((orig_idx, bx, by, rk));
    }

    // Center the final packing on its tight minimum enclosing circle center.
    let disks: Vec<(f64, f64, f64)> = placed.iter().map(|&(_, x, y, r)| (x, y, r)).collect();
    let (cx, cy, r_enc) = enclosing_disk_radius(&disks);

    // Restore original wire declaration order for output determinism.
    let mut positioned = vec![([0.0; 2], 0.0); wires.len()];
    for (orig_idx, x, y, r) in placed {
        positioned[orig_idx] = ([x - cx, y - cy], 2.0 * r);
    }
    let centers = wires
        .iter()
        .enumerate()
        .map(|(i, w)| (w.id.clone(), positioned[i].0, positioned[i].1))
        .collect();
    (2.0 * r_enc, centers)
}

/// Compute tight enclosing circle `(cx, cy, radius)` for a set of 2D disks via deterministic
/// coordinate descent minimizing `max_i (hypot(x_i - cx, y_i - cy) + r_i)`.
fn enclosing_disk_radius(disks: &[(f64, f64, f64)]) -> (f64, f64, f64) {
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut w_sum = 0.0;
    for &(x, y, r) in disks {
        let w = r * r;
        cx += x * w;
        cy += y * w;
        w_sum += w;
    }
    if w_sum > 0.0 {
        cx /= w_sum;
        cy /= w_sum;
    }
    let eval = |x: f64, y: f64| -> (f64, usize) {
        let mut worst = -1.0_f64;
        let mut idx = 0usize;
        for (i, &(dx, dy, dr)) in disks.iter().enumerate() {
            let val = (dx - x).hypot(dy - y) + dr;
            if val > worst {
                worst = val;
                idx = i;
            }
        }
        (worst, idx)
    };

    let (mut best_r, mut worst_idx) = eval(cx, cy);
    let mut step = best_r * 0.5;
    for _ in 0..80 {
        let (wx, wy, _) = disks[worst_idx];
        let vx = wx - cx;
        let vy = wy - cy;
        let len = vx.hypot(vy);
        if len <= 1e-12 {
            break;
        }
        let nx = cx + step * (vx / len);
        let ny = cy + step * (vy / len);
        let (nr, ni) = eval(nx, ny);
        if nr < best_r {
            cx = nx;
            cy = ny;
            best_r = nr;
            worst_idx = ni;
        }
        step *= 0.85;
    }
    (cx, cy, best_r)
}

/// Build a closed, validated multi-conductor wire harness bundle solid along a solved [`Sketch3D`].
pub fn build_wire_harness(
    harness_id: &str,
    sketch: &Sketch3D,
    spec: &HarnessSpec,
    tolerance: Tolerance,
) -> Result<WireHarnessResult, RoutingError> {
    spec.validate()
        .map_err(|reason| RoutingError::InvalidHarnessSpec { reason })?;

    let packing = compute_bundle_diameter(&spec.wires, spec.jacket_thickness_mm)?;
    let bundle_r = 0.5 * packing.bundle_outer_diameter_mm;
    if spec.min_bend_radius_mm <= bundle_r + 1e-6 {
        return Err(RoutingError::InvalidHarnessSpec {
            reason: format!(
                "harness `{harness_id}` min_bend_radius_mm ({:.3}) must exceed bundle outer radius ({bundle_r:.3})",
                spec.min_bend_radius_mm
            ),
        });
    }

    let bend_r = spec.effective_bend_radius_mm();
    let spine = prepare_routing_spine(
        harness_id,
        sketch,
        spec.min_bend_radius_mm,
        bend_r,
        tolerance,
    )?;

    let profile = Profile::circle(bundle_r);
    let body = sweep_along_curve(
        &profile,
        &spine.composite,
        SweepOptions::default(),
        tolerance,
    )?;
    validate(&body).map_err(|e| {
        RoutingError::Kernel(crate::error::KernelError::InvalidTopology { check: e.check() })
    })?;

    let volume_mm3 = mass::try_volume(&body)?;
    let mass_kg = spec
        .material_density_g_cm3
        .map(|rho| volume_mm3 * rho * 1e-6);

    Ok(WireHarnessResult {
        body,
        spine,
        packing,
        volume_mm3,
        mass_kg,
    })
}
