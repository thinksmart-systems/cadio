//! Analytical residuals and Jacobians on `SE(3)^M` for all assembly mates including
//! `Gear`, `RackAndPinion`, `CamFollower`, `LimitDistance`, and `LimitAngle`.
//!
//! Every mate emits an algebraically minimal set of independent rows so Jacobian SVD rank and
//! nullspace diagnostics distinguish genuine mechanism DOF, consistent redundancy, and
//! unsatisfiable conflicts without artificial self-redundancy.

use std::collections::BTreeMap;
use std::f64::consts::{PI, TAU};

use cadio_model::mate::{AssemblyMate, MateError, MateKind, TopologyAnchor};
use cadio_model::mate_advanced::{CamProfile, CamSegment};
use cadio_model::pcurve::NurbsCurve2;
use cadio_model::{OccurrencePlacement, Point2, Point3, Vector3};

use super::assembly3_rows::{
    axis_vector, multiply_matrix_vector, right_jacobian_inverse, rotation_vector_from_matrix,
    transpose_rotation,
};
use super::linalg::DenseMatrix;
use super::solver::{multiply_rotation, rotation_increment};

/// Active-set boundary status of an inequality limit mate (`LimitDistance` or `LimitAngle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LimitBoundState {
    Inactive,
    ActiveLower,
    ActiveUpper,
}

impl LimitBoundState {
    /// Canonical snake_case label for diagnostics and JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::ActiveLower => "active_lower",
            Self::ActiveUpper => "active_upper",
        }
    }
}

/// Instantaneous measurement and gradient of one inequality limit mate.
#[derive(Clone, Debug)]
pub struct LimitEvaluation {
    pub mate_id: String,
    pub mate_index: usize,
    pub kind_name: &'static str,
    /// Current measured scalar (mm for `LimitDistance`, radians for `LimitAngle`).
    pub value: f64,
    /// Lower bound in matching internal units (mm or radians).
    pub min: f64,
    /// Upper bound in matching internal units (mm or radians).
    pub max: f64,
    /// Display units scale (`1.0` for mm, `180/PI` for degrees).
    pub display_scale: f64,
    /// Exact analytical gradient `d(value)/dq` across the `6M` tangent vector.
    pub gradient: Vec<f64>,
}

/// Row ownership metadata mapping each Jacobian row back to ground or an exact mate ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoupledRowOwner {
    Grounded {
        occurrence: String,
    },
    Mate {
        mate_id: String,
        mate_index: usize,
    },
    ActiveLimit {
        mate_id: String,
        mate_index: usize,
        bound: LimitBoundState,
    },
}

/// Closest-point contact evaluation on a closed 2D planar [`CamProfile`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CamContactSample {
    pub closest_point: [f64; 2],
    pub outward_normal: [f64; 2],
    pub signed_distance: f64,
}

/// Local orthonormal frame of a [`TopologyAnchor`] inside its owning rigid body.
#[derive(Clone, Copy, Debug)]
pub struct AnchorLocalFrame {
    pub origin: Point3,
    pub u: Vector3,
    pub v: Vector3,
    pub n: Vector3,
    pub rot: [[f64; 3]; 3],
}

/// World-space reference frame recorded at `base_placements` for relative gear/rack kinematics.
#[derive(Clone, Copy, Debug)]
pub struct AnchorRefWorld {
    pub origin: Vector3,
    pub u: Vector3,
    pub v: Vector3,
    pub n: Vector3,
}

/// One rigid body pose on `SE(3)` represented directly by origin and proper rotation matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigidPose {
    pub origin: Vector3,
    pub rot: [[f64; 3]; 3],
}

impl RigidPose {
    /// Construct from Cadio's canonical `OccurrencePlacement` (`Ry(roll) * Rx(tilt) * Rz(spin)`).
    pub fn from_placement(p: OccurrencePlacement) -> Self {
        Self {
            origin: Vector3::new(p.x, p.y, p.z),
            rot: euler_to_rot(p.spin, p.tilt, p.roll),
        }
    }

    /// Convert back to Cadio's canonical `OccurrencePlacement`.
    pub fn to_placement(self) -> OccurrencePlacement {
        let (spin, tilt, roll) = OccurrencePlacement::angles_from_rotation_matrix(self.rot);
        OccurrencePlacement {
            x: clean_zero(self.origin.x),
            y: clean_zero(self.origin.y),
            z: clean_zero(self.origin.z),
            spin: clean_zero(spin),
            tilt: clean_zero(tilt),
            roll: clean_zero(roll),
        }
    }

    /// Apply an infinitesimal left tangent step `(dt, domega)` in `se(3)` and re-orthonormalize.
    pub fn apply_step(&mut self, dt: Vector3, domega: Vector3) {
        self.origin = self.origin + dt;
        let inc = rotation_increment(domega);
        self.rot = reorthonormalize(multiply_rotation(inc, self.rot));
    }

    /// Compute the left tangent displacement `(dt, domega)` taking `self` to `target`.
    pub fn tangent_to(self, target: Self) -> [f64; 6] {
        let dt = target.origin - self.origin;
        let rel = multiply_rotation(target.rot, transpose_rotation(self.rot));
        let omega = rotation_vector_from_matrix(rel);
        [dt.x, dt.y, dt.z, omega[0], omega[1], omega[2]]
    }
}

/// Coupled multi-body state on `SE(3)^M` together with continuous unwrapped angles.
#[derive(Clone, Debug)]
pub struct CoupledState {
    pub poses: Vec<RigidPose>,
    /// Continuous unwrapped angle state keyed by `(mate_index, slot)` (`slot 0 = parent`, `1 = child`).
    pub unwrapped_angles: BTreeMap<(usize, u8), f64>,
}

impl CoupledState {
    /// Total tangent dimension `6 * M`.
    pub fn dim(&self) -> usize {
        self.poses.len() * 6
    }

    /// Apply a `6M` tangent increment to all body poses.
    pub fn apply_increment(&mut self, inc: &[f64]) {
        assert_eq!(
            inc.len(),
            self.dim(),
            "coupled increment dimension mismatch"
        );
        for (i, pose) in self.poses.iter_mut().enumerate() {
            let b = 6 * i;
            pose.apply_step(
                Vector3::new(inc[b], inc[b + 1], inc[b + 2]),
                Vector3::new(inc[b + 3], inc[b + 4], inc[b + 5]),
            );
        }
    }

    /// Update continuous unwrapped angles after an accepted state move.
    pub fn refresh_unwrapped(&mut self, mates: &[AssemblyMate], ctx: &CoupledEvalContext) {
        for (idx, mate) in mates.iter().enumerate() {
            let p_body = ctx.occ_to_body[&mate.parent.entity];
            let c_body = ctx.occ_to_body[&mate.child.entity];
            let p_loc = &ctx.parent_locals[idx];
            let c_loc = &ctx.child_locals[idx];
            match mate.kind {
                MateKind::Gear { .. } => {
                    let raw_a =
                        raw_world_spin(self.poses[p_body], p_loc, &ctx.parent_ref_worlds[idx]);
                    let raw_b =
                        raw_world_spin(self.poses[c_body], c_loc, &ctx.child_ref_worlds[idx]);
                    update_unwrap(&mut self.unwrapped_angles, (idx, 0), raw_a);
                    update_unwrap(&mut self.unwrapped_angles, (idx, 1), raw_b);
                }
                MateKind::RackAndPinion { .. } => {
                    let raw_a =
                        raw_world_spin(self.poses[p_body], p_loc, &ctx.parent_ref_worlds[idx]);
                    update_unwrap(&mut self.unwrapped_angles, (idx, 0), raw_a);
                }
                MateKind::LimitAngle { .. } => {
                    let raw_rel =
                        raw_relative_spin(self.poses[p_body], p_loc, self.poses[c_body], c_loc);
                    update_unwrap(&mut self.unwrapped_angles, (idx, 0), raw_rel);
                }
                _ => {}
            }
        }
    }
}

/// Precomputed invariant frames for evaluating residuals and analytical Jacobians.
#[derive(Clone, Debug)]
pub struct CoupledEvalContext {
    pub occ_to_body: BTreeMap<String, usize>,
    pub body_to_occ: Vec<String>,
    pub grounded_bodies: Vec<(usize, String, RigidPose)>,
    pub parent_locals: Vec<AnchorLocalFrame>,
    pub child_locals: Vec<AnchorLocalFrame>,
    pub parent_ref_worlds: Vec<AnchorRefWorld>,
    pub child_ref_worlds: Vec<AnchorRefWorld>,
}

impl CoupledEvalContext {
    /// Build evaluation frames from base placements, grounded occurrence IDs, and mates.
    pub fn build(
        base_placements: &BTreeMap<String, OccurrencePlacement>,
        grounded: &[String],
        mates: &[AssemblyMate],
    ) -> Result<Self, MateError> {
        let mut occ_to_body = BTreeMap::new();
        let mut body_to_occ = Vec::new();
        for occ_id in base_placements.keys() {
            let bid = body_to_occ.len();
            occ_to_body.insert(occ_id.clone(), bid);
            body_to_occ.push(occ_id.clone());
        }

        let mut grounded_bodies = Vec::new();
        for g in grounded {
            if let (Some(&bid), Some(&place)) = (occ_to_body.get(g), base_placements.get(g)) {
                grounded_bodies.push((bid, g.clone(), RigidPose::from_placement(place)));
            }
        }

        let mut parent_locals = Vec::with_capacity(mates.len());
        let mut child_locals = Vec::with_capacity(mates.len());
        let mut parent_ref_worlds = Vec::with_capacity(mates.len());
        let mut child_ref_worlds = Vec::with_capacity(mates.len());

        for mate in mates {
            let p_loc = anchor_local_frame(&mate.parent)?;
            let c_loc = anchor_local_frame(&mate.child)?;
            let p_pose = RigidPose::from_placement(base_placements[&mate.parent.entity]);
            let c_pose = RigidPose::from_placement(base_placements[&mate.child.entity]);
            parent_ref_worlds.push(anchor_ref_world(p_pose, &p_loc));
            child_ref_worlds.push(anchor_ref_world(c_pose, &c_loc));
            parent_locals.push(p_loc);
            child_locals.push(c_loc);
        }

        Ok(Self {
            occ_to_body,
            body_to_occ,
            grounded_bodies,
            parent_locals,
            child_locals,
            parent_ref_worlds,
            child_ref_worlds,
        })
    }
}

/// Output of evaluating all equality + active inequality constraint rows at a [`CoupledState`].
#[derive(Clone, Debug)]
pub struct CoupledEvaluation {
    pub residuals: Vec<f64>,
    pub jacobian: DenseMatrix,
    pub owners: Vec<CoupledRowOwner>,
    pub limits: Vec<LimitEvaluation>,
}

/// Evaluate all residuals, exact analytical Jacobian rows, and limit measurements at `state`.
pub fn evaluate_coupled_system(
    state: &CoupledState,
    mates: &[AssemblyMate],
    ctx: &CoupledEvalContext,
    active_limits: &BTreeMap<String, LimitBoundState>,
) -> CoupledEvaluation {
    let dim = state.dim();
    let mut residuals = Vec::new();
    let mut jac_rows: Vec<Vec<f64>> = Vec::new();
    let mut owners = Vec::new();
    let mut limits = Vec::new();

    for &(body_id, ref occ_id, target_pose) in &ctx.grounded_bodies {
        append_grounded_rows(
            state,
            body_id,
            target_pose,
            occ_id,
            &mut residuals,
            &mut jac_rows,
            &mut owners,
        );
    }

    for (idx, mate) in mates.iter().enumerate() {
        let p_body = ctx.occ_to_body[&mate.parent.entity];
        let c_body = ctx.occ_to_body[&mate.child.entity];
        let p_loc = &ctx.parent_locals[idx];
        let c_loc = &ctx.child_locals[idx];
        let p_ref = &ctx.parent_ref_worlds[idx];
        let c_ref = &ctx.child_ref_worlds[idx];

        match &mate.kind {
            MateKind::LimitDistance { min, max } => {
                let p_o = world_point(state, p_body, p_loc.origin);
                let p_n = world_dir(state, p_body, p_loc.n);
                let c_o = world_point(state, c_body, c_loc.origin);
                let dist = c_o.sub(&p_o).dot(&p_n);
                let bound = active_limits
                    .get(&mate.id)
                    .copied()
                    .unwrap_or(LimitBoundState::Inactive);
                match bound {
                    LimitBoundState::ActiveLower => {
                        residuals.push(dist.value - min);
                        jac_rows.push(dist.grad.clone());
                        owners.push(CoupledRowOwner::ActiveLimit {
                            mate_id: mate.id.clone(),
                            mate_index: idx,
                            bound,
                        });
                    }
                    LimitBoundState::ActiveUpper => {
                        residuals.push(dist.value - max);
                        jac_rows.push(dist.grad.clone());
                        owners.push(CoupledRowOwner::ActiveLimit {
                            mate_id: mate.id.clone(),
                            mate_index: idx,
                            bound,
                        });
                    }
                    LimitBoundState::Inactive => {}
                }
                limits.push(LimitEvaluation {
                    mate_id: mate.id.clone(),
                    mate_index: idx,
                    kind_name: "limit_distance",
                    value: dist.value,
                    min: *min,
                    max: *max,
                    display_scale: 1.0,
                    gradient: dist.grad,
                });
            }
            MateKind::LimitAngle { min_deg, max_deg } => {
                let p_u = world_dir(state, p_body, p_loc.u);
                let p_v = world_dir(state, p_body, p_loc.v);
                let c_u = world_dir(state, c_body, c_loc.u);
                let prev = state
                    .unwrapped_angles
                    .get(&(idx, 0))
                    .copied()
                    .unwrap_or(0.0);
                let theta = unwrapped_atan2(&c_u.dot(&p_v), &c_u.dot(&p_u), prev);
                let min_rad = min_deg.to_radians();
                let max_rad = max_deg.to_radians();
                let bound = active_limits
                    .get(&mate.id)
                    .copied()
                    .unwrap_or(LimitBoundState::Inactive);
                match bound {
                    LimitBoundState::ActiveLower => {
                        residuals.push(theta.value - min_rad);
                        jac_rows.push(theta.grad.clone());
                        owners.push(CoupledRowOwner::ActiveLimit {
                            mate_id: mate.id.clone(),
                            mate_index: idx,
                            bound,
                        });
                    }
                    LimitBoundState::ActiveUpper => {
                        residuals.push(theta.value - max_rad);
                        jac_rows.push(theta.grad.clone());
                        owners.push(CoupledRowOwner::ActiveLimit {
                            mate_id: mate.id.clone(),
                            mate_index: idx,
                            bound,
                        });
                    }
                    LimitBoundState::Inactive => {}
                }
                limits.push(LimitEvaluation {
                    mate_id: mate.id.clone(),
                    mate_index: idx,
                    kind_name: "limit_angle",
                    value: theta.value,
                    min: min_rad,
                    max: max_rad,
                    display_scale: 180.0 / PI,
                    gradient: theta.grad,
                });
            }
            _ => {
                append_equality_mate_rows(
                    state,
                    idx,
                    mate,
                    p_body,
                    p_loc,
                    p_ref,
                    c_body,
                    c_loc,
                    c_ref,
                    &mut residuals,
                    &mut jac_rows,
                    &mut owners,
                );
            }
        }
    }

    let jacobian = if jac_rows.is_empty() {
        DenseMatrix::zeros(0, dim)
    } else {
        DenseMatrix::from_rows(&jac_rows)
    };

    CoupledEvaluation {
        residuals,
        jacobian,
        owners,
        limits,
    }
}

/// Cross-check analytical Jacobian against central-difference finite differences (`eps = 1e-7`).
/// Returns the maximum absolute entry error across the entire Jacobian matrix.
pub fn max_central_diff_jacobian_error(
    state: &CoupledState,
    mates: &[AssemblyMate],
    ctx: &CoupledEvalContext,
    active_limits: &BTreeMap<String, LimitBoundState>,
    eps: f64,
) -> f64 {
    let base = evaluate_coupled_system(state, mates, ctx, active_limits);
    let rows = base.jacobian.rows();
    let cols = base.jacobian.cols();
    let mut max_err = 0.0_f64;

    for col in 0..cols {
        let mut inc = vec![0.0; cols];
        inc[col] = eps;
        let mut plus = state.clone();
        plus.apply_increment(&inc);
        let r_plus = evaluate_coupled_system(&plus, mates, ctx, active_limits).residuals;

        inc[col] = -eps;
        let mut minus = state.clone();
        minus.apply_increment(&inc);
        let r_minus = evaluate_coupled_system(&minus, mates, ctx, active_limits).residuals;

        for row in 0..rows {
            let numeric = (r_plus[row] - r_minus[row]) / (2.0 * eps);
            let analytic = base.jacobian.get(row, col);
            let scale = 1.0 + analytic.abs().max(numeric.abs());
            max_err = max_err.max((analytic - numeric).abs() / scale);
        }
    }
    max_err
}

#[allow(clippy::too_many_arguments)]
fn append_equality_mate_rows(
    state: &CoupledState,
    mate_idx: usize,
    mate: &AssemblyMate,
    p_body: usize,
    p_loc: &AnchorLocalFrame,
    p_ref: &AnchorRefWorld,
    c_body: usize,
    c_loc: &AnchorLocalFrame,
    c_ref: &AnchorRefWorld,
    residuals: &mut Vec<f64>,
    jac_rows: &mut Vec<Vec<f64>>,
    owners: &mut Vec<CoupledRowOwner>,
) {
    let owner = CoupledRowOwner::Mate {
        mate_id: mate.id.clone(),
        mate_index: mate_idx,
    };
    let mut push = |scalar: DualScalar| {
        residuals.push(scalar.value);
        jac_rows.push(scalar.grad);
        owners.push(owner.clone());
    };

    match &mate.kind {
        MateKind::Fastened { offset, angles } => {
            let p_target_local = Point3::new(
                p_loc.origin.x
                    + p_loc.u.x * offset[0]
                    + p_loc.v.x * offset[1]
                    + p_loc.n.x * offset[2],
                p_loc.origin.y
                    + p_loc.u.y * offset[0]
                    + p_loc.v.y * offset[1]
                    + p_loc.n.y * offset[2],
                p_loc.origin.z
                    + p_loc.u.z * offset[0]
                    + p_loc.v.z * offset[1]
                    + p_loc.n.z * offset[2],
            );
            let rel = euler_to_rot(angles[0], angles[1], angles[2]);
            let combined = multiply_rotation(p_loc.rot, rel);
            let tu_loc = Vector3::new(combined[0][0], combined[1][0], combined[2][0]);
            let tv_loc = Vector3::new(combined[0][1], combined[1][1], combined[2][1]);
            let tn_loc = Vector3::new(combined[0][2], combined[1][2], combined[2][2]);

            let p_pt = world_point(state, p_body, p_target_local);
            let c_pt = world_point(state, c_body, c_loc.origin);
            let diff = c_pt.sub(&p_pt);
            for comp in 0..3 {
                push(diff.component(comp));
            }
            let tu = world_dir(state, p_body, tu_loc);
            let tv = world_dir(state, p_body, tv_loc);
            let tn = world_dir(state, p_body, tn_loc);
            let cn = world_dir(state, c_body, c_loc.n);
            let cu = world_dir(state, c_body, c_loc.u);
            push_aligned_normal(&tu, &tv, &tn, &cn, &mut push);
            push(dual_atan2(&cu.dot(&tv), &cu.dot(&tu)));
        }
        MateKind::Revolute { angle } => {
            let p_pt = world_point(state, p_body, p_loc.origin);
            let c_pt = world_point(state, c_body, c_loc.origin);
            let diff = c_pt.sub(&p_pt);
            for comp in 0..3 {
                push(diff.component(comp));
            }
            let (s, cs) = angle.to_radians().sin_cos();
            let tu_loc = p_loc.u * cs + p_loc.v * s;
            let tv_loc = p_loc.u * (-s) + p_loc.v * cs;
            let pu = world_dir(state, p_body, p_loc.u);
            let pv = world_dir(state, p_body, p_loc.v);
            let pn = world_dir(state, p_body, p_loc.n);
            let tu = world_dir(state, p_body, tu_loc);
            let tv = world_dir(state, p_body, tv_loc);
            let cn = world_dir(state, c_body, c_loc.n);
            let cu = world_dir(state, c_body, c_loc.u);
            push_aligned_normal(&pu, &pv, &pn, &cn, &mut push);
            push(dual_atan2(&cu.dot(&tv), &cu.dot(&tu)));
        }
        MateKind::Slider { offset } => {
            let p_target_local = Point3::new(
                p_loc.origin.x + p_loc.n.x * offset,
                p_loc.origin.y + p_loc.n.y * offset,
                p_loc.origin.z + p_loc.n.z * offset,
            );
            let p_pt = world_point(state, p_body, p_target_local);
            let c_pt = world_point(state, c_body, c_loc.origin);
            let diff = c_pt.sub(&p_pt);
            for comp in 0..3 {
                push(diff.component(comp));
            }
            let pu = world_dir(state, p_body, p_loc.u);
            let pv = world_dir(state, p_body, p_loc.v);
            let pn = world_dir(state, p_body, p_loc.n);
            let cn = world_dir(state, c_body, c_loc.n);
            let cu = world_dir(state, c_body, c_loc.u);
            push_aligned_normal(&pu, &pv, &pn, &cn, &mut push);
            push(dual_atan2(&cu.dot(&pv), &cu.dot(&pu)));
        }
        MateKind::FreeRevolute | MateKind::Coincident => {
            let p_pt = world_point(state, p_body, p_loc.origin);
            let c_pt = world_point(state, c_body, c_loc.origin);
            let diff = c_pt.sub(&p_pt);
            for comp in 0..3 {
                push(diff.component(comp));
            }
            let pu = world_dir(state, p_body, p_loc.u);
            let pv = world_dir(state, p_body, p_loc.v);
            let pn = world_dir(state, p_body, p_loc.n);
            let cn = world_dir(state, c_body, c_loc.n);
            push_aligned_normal(&pu, &pv, &pn, &cn, &mut push);
        }
        MateKind::FreeSlider => {
            let p_pt = world_point(state, p_body, p_loc.origin);
            let c_pt = world_point(state, c_body, c_loc.origin);
            let diff = c_pt.sub(&p_pt);
            let pu = world_dir(state, p_body, p_loc.u);
            let pv = world_dir(state, p_body, p_loc.v);
            let pn = world_dir(state, p_body, p_loc.n);
            let cn = world_dir(state, c_body, c_loc.n);
            let cu = world_dir(state, c_body, c_loc.u);
            push(diff.dot(&pu));
            push(diff.dot(&pv));
            push_aligned_normal(&pu, &pv, &pn, &cn, &mut push);
            push(dual_atan2(&cu.dot(&pv), &cu.dot(&pu)));
        }
        MateKind::Concentric => {
            let p_pt = world_point(state, p_body, p_loc.origin);
            let c_pt = world_point(state, c_body, c_loc.origin);
            let diff = c_pt.sub(&p_pt);
            let pu = world_dir(state, p_body, p_loc.u);
            let pv = world_dir(state, p_body, p_loc.v);
            let pn = world_dir(state, p_body, p_loc.n);
            let cn = world_dir(state, c_body, c_loc.n);
            push(diff.dot(&pu));
            push(diff.dot(&pv));
            push_aligned_normal(&pu, &pv, &pn, &cn, &mut push);
        }
        MateKind::Distance { value } => {
            let p_pt = world_point(state, p_body, p_loc.origin);
            let c_pt = world_point(state, c_body, c_loc.origin);
            let pu = world_dir(state, p_body, p_loc.u);
            let pv = world_dir(state, p_body, p_loc.v);
            let pn = world_dir(state, p_body, p_loc.n);
            let cn = world_dir(state, c_body, c_loc.n);
            push_aligned_normal(&pu, &pv, &pn, &cn, &mut push);
            let mut proj = c_pt.sub(&p_pt).dot(&pn);
            proj.value -= value;
            push(proj);
        }
        MateKind::Parallel => {
            let pu = world_dir(state, p_body, p_loc.u);
            let pv = world_dir(state, p_body, p_loc.v);
            let cn = world_dir(state, c_body, c_loc.n);
            // Exact 2-row collinearity in the parent normal's orthogonal complement:
            // cn . pu == 0 and cn . pv == 0 (rank 2 without 3-row cross-product degeneracy).
            push(cn.dot(&pu));
            push(cn.dot(&pv));
        }
        MateKind::Perpendicular => {
            let pn = world_dir(state, p_body, p_loc.n);
            let cn = world_dir(state, c_body, c_loc.n);
            push(pn.dot(&cn));
        }
        MateKind::Angle { degrees } => {
            let theta = degrees.to_radians().rem_euclid(TAU);
            let unsigned = if theta > PI { TAU - theta } else { theta };
            let pu = world_dir(state, p_body, p_loc.u);
            let pv = world_dir(state, p_body, p_loc.v);
            let pn = world_dir(state, p_body, p_loc.n);
            let cn = world_dir(state, c_body, c_loc.n);
            if unsigned <= 1e-9 || (PI - unsigned).abs() <= 1e-9 {
                push(cn.dot(&pu));
                push(cn.dot(&pv));
            } else {
                let mut d = pn.dot(&cn);
                d.value -= unsigned.cos();
                push(d);
            }
        }
        MateKind::Gear { ratio, reverse } => {
            let s = if *reverse { -1.0 } else { 1.0 };
            let ua = world_dir(state, p_body, p_loc.u);
            let ub = world_dir(state, c_body, c_loc.u);
            let prev_a = state
                .unwrapped_angles
                .get(&(mate_idx, 0))
                .copied()
                .unwrap_or(0.0);
            let prev_b = state
                .unwrapped_angles
                .get(&(mate_idx, 1))
                .copied()
                .unwrap_or(0.0);
            let theta_a = unwrapped_atan2(&ua.dot_const(p_ref.v), &ua.dot_const(p_ref.u), prev_a);
            let theta_b = unwrapped_atan2(&ub.dot_const(c_ref.v), &ub.dot_const(c_ref.u), prev_b);
            push(theta_b.sub(&theta_a.scale(s * *ratio)));
        }
        MateKind::RackAndPinion {
            pitch_radius,
            reverse,
        } => {
            let s = if *reverse { -1.0 } else { 1.0 };
            let ua = world_dir(state, p_body, p_loc.u);
            let prev_a = state
                .unwrapped_angles
                .get(&(mate_idx, 0))
                .copied()
                .unwrap_or(0.0);
            let theta_pinion =
                unwrapped_atan2(&ua.dot_const(p_ref.v), &ua.dot_const(p_ref.u), prev_a);
            let c_pt = world_point(state, c_body, c_loc.origin);
            let mut slide = c_pt.dot_const(c_ref.n);
            slide.value -= c_ref.origin.dot(c_ref.n);
            push(slide.sub(&theta_pinion.scale(s * *pitch_radius)));
        }
        MateKind::CamFollower {
            profile,
            follower_radius,
            contact_sense,
        } => {
            let cam_o = world_point(state, p_body, p_loc.origin);
            let cam_u = world_dir(state, p_body, p_loc.u);
            let cam_v = world_dir(state, p_body, p_loc.v);
            let fol_p = world_point(state, c_body, c_loc.origin);
            let rel = fol_p.sub(&cam_o);
            let u = rel.dot(&cam_u);
            let v = rel.dot(&cam_v);
            let sample = cam_profile_signed_distance(profile, [u.value, v.value]);
            let sense = contact_sense.signum();
            // By the Envelope Theorem, d(signed_distance)/d(u, v) = outward_normal exactly.
            let mut grad = vec![0.0; state.dim()];
            for i in 0..state.dim() {
                grad[i] = sense
                    * (sample.outward_normal[0] * u.grad[i] + sample.outward_normal[1] * v.grad[i]);
            }
            push(DualScalar {
                value: sense * sample.signed_distance - follower_radius,
                grad,
            });
        }
        MateKind::LimitDistance { .. } | MateKind::LimitAngle { .. } => {}
    }
}

fn push_aligned_normal(
    pu: &DualVec,
    pv: &DualVec,
    pn: &DualVec,
    cn: &DualVec,
    push: &mut impl FnMut(DualScalar),
) {
    let mut r1 = cn.dot(pu);
    let r2 = cn.dot(pv);
    if cn.value.dot(pn.value) < 0.0 {
        // Escape antipodal 180-degree saddle while preserving exact tangent derivative.
        r1.value += 2.0;
    }
    push(r1);
    push(r2);
}

fn append_grounded_rows(
    state: &CoupledState,
    body_id: usize,
    target: RigidPose,
    occ_id: &str,
    residuals: &mut Vec<f64>,
    jac_rows: &mut Vec<Vec<f64>>,
    owners: &mut Vec<CoupledRowOwner>,
) {
    let dim = state.dim();
    let base = 6 * body_id;
    let cur = state.poses[body_id];
    let diff = cur.origin - target.origin;
    let comps = [diff.x, diff.y, diff.z];
    let owner = CoupledRowOwner::Grounded {
        occurrence: occ_id.to_owned(),
    };
    for (axis, &val) in comps.iter().enumerate() {
        let mut row = vec![0.0; dim];
        row[base + axis] = 1.0;
        residuals.push(val);
        jac_rows.push(row);
        owners.push(owner.clone());
    }

    let err_mat = multiply_rotation(target.rot, transpose_rotation(cur.rot));
    let err_vec = rotation_vector_from_matrix(err_mat);
    let inv_jr = right_jacobian_inverse(Vector3::new(err_vec[0], err_vec[1], err_vec[2]));
    for comp in 0..3 {
        let mut row = vec![0.0; dim];
        for axis in 0..3 {
            let col_vec = multiply_matrix_vector(inv_jr, axis_vector(axis)) * -1.0;
            row[base + 3 + axis] = match comp {
                0 => col_vec.x,
                1 => col_vec.y,
                _ => col_vec.z,
            };
        }
        residuals.push(err_vec[comp]);
        jac_rows.push(row);
        owners.push(owner.clone());
    }
}

/// Evaluate exact signed distance and outward unit normal from 2D point `query` to a closed
/// planar [`CamProfile`]. Positive distance = outside; negative = inside.
pub fn cam_profile_signed_distance(profile: &CamProfile, query: [f64; 2]) -> CamContactSample {
    match profile {
        CamProfile::Circle { center, radius } => {
            let dx = query[0] - center[0];
            let dy = query[1] - center[1];
            let rho = dx.hypot(dy);
            let normal = if rho > 1e-12 {
                [dx / rho, dy / rho]
            } else {
                [1.0, 0.0]
            };
            CamContactSample {
                closest_point: [
                    center[0] + radius * normal[0],
                    center[1] + radius * normal[1],
                ],
                outward_normal: normal,
                signed_distance: rho - radius,
            }
        }
        CamProfile::Ellipse {
            center,
            semi_major,
            semi_minor,
            rotation_deg,
        } => ellipse_signed_distance(query, *center, *semi_major, *semi_minor, *rotation_deg),
        CamProfile::Profile { segments } => profile_loop_signed_distance(query, segments),
        CamProfile::NurbsCurve {
            degree,
            control,
            weights,
            knots,
        } => nurbs_loop_signed_distance(query, *degree, control, weights, knots),
    }
}

fn ellipse_signed_distance(
    query: [f64; 2],
    center: [f64; 2],
    a: f64,
    b: f64,
    rotation_deg: f64,
) -> CamContactSample {
    let (s, c) = rotation_deg.to_radians().sin_cos();
    let dx = query[0] - center[0];
    let dy = query[1] - center[1];
    let qx = c * dx + s * dy;
    let qy = -s * dx + c * dy;

    let samples = 64usize;
    let mut best_t = 0.0;
    let mut best_d2 = f64::INFINITY;
    for i in 0..samples {
        let t = (i as f64) * TAU / (samples as f64);
        let px = a * t.cos();
        let py = b * t.sin();
        let d2 = (px - qx).powi(2) + (py - qy).powi(2);
        if d2 < best_d2 {
            best_d2 = d2;
            best_t = t;
        }
    }

    let mut t = best_t;
    for _ in 0..24 {
        let (st, ct) = t.sin_cos();
        let px = a * ct;
        let py = b * st;
        let dpx = -a * st;
        let dpy = b * ct;
        let ddpx = -a * ct;
        let ddpy = -b * st;
        let rx = px - qx;
        let ry = py - qy;
        let f = rx * dpx + ry * dpy;
        if f.abs() <= 1e-13 * (1.0 + a.max(b)) {
            break;
        }
        let df = dpx * dpx + dpy * dpy + rx * ddpx + ry * ddpy;
        if df.abs() <= 1e-14 {
            break;
        }
        let step = (f / df).clamp(-0.5, 0.5);
        t -= step;
    }

    let (st, ct) = t.sin_cos();
    let cl_x = a * ct;
    let cl_y = b * st;
    let inside_metric = (qx / a).powi(2) + (qy / b).powi(2);
    let sign = if inside_metric >= 1.0 { 1.0 } else { -1.0 };
    let dist = (qx - cl_x).hypot(qy - cl_y);

    // Exact analytic outward normal on the ellipse boundary: normalize(b cos t, a sin t).
    let nx_l = b * ct;
    let ny_l = a * st;
    let nlen = nx_l.hypot(ny_l).max(1e-12);
    let (nx_l, ny_l) = (nx_l / nlen, ny_l / nlen);

    // Rotate closest point and outward normal back to cam anchor frame.
    let closest_point = [
        center[0] + c * cl_x - s * cl_y,
        center[1] + s * cl_x + c * cl_y,
    ];
    let outward_normal = [c * nx_l - s * ny_l, s * nx_l + c * ny_l];

    CamContactSample {
        closest_point,
        outward_normal,
        signed_distance: sign * dist,
    }
}

fn profile_loop_signed_distance(query: [f64; 2], segments: &[CamSegment]) -> CamContactSample {
    let mut best_pt = [0.0, 0.0];
    let mut best_dist = f64::INFINITY;
    let mut best_seg_normal = [1.0, 0.0];
    let mut poly: Vec<[f64; 2]> = Vec::new();

    for seg in segments {
        match *seg {
            CamSegment::Line { start, end } => {
                poly.push(start);
                let vx = end[0] - start[0];
                let vy = end[1] - start[1];
                let len2 = vx * vx + vy * vy;
                let u = if len2 > 1e-24 {
                    (((query[0] - start[0]) * vx + (query[1] - start[1]) * vy) / len2)
                        .clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let pt = [start[0] + u * vx, start[1] + u * vy];
                let d = (query[0] - pt[0]).hypot(query[1] - pt[1]);
                if d < best_dist {
                    best_dist = d;
                    best_pt = pt;
                    let len = len2.sqrt().max(1e-12);
                    best_seg_normal = [vy / len, -vx / len];
                }
            }
            CamSegment::Arc {
                start,
                through,
                end,
            } => {
                if let Some((center, radius, a0, sweep)) = arc_circle_params(start, through, end) {
                    let steps = 16usize;
                    for k in 0..steps {
                        let a = a0 + sweep * (k as f64) / (steps as f64);
                        poly.push([center[0] + radius * a.cos(), center[1] + radius * a.sin()]);
                    }
                    let (pt, n_cand) = closest_on_arc(query, center, radius, a0, sweep, start, end);
                    let d = (query[0] - pt[0]).hypot(query[1] - pt[1]);
                    if d < best_dist {
                        best_dist = d;
                        best_pt = pt;
                        best_seg_normal = n_cand;
                    }
                } else {
                    poly.push(start);
                }
            }
        }
    }

    let inside = point_in_polygon(query, &poly);
    let sign = if inside { -1.0 } else { 1.0 };
    let dx = query[0] - best_pt[0];
    let dy = query[1] - best_pt[1];
    let outward_normal = if best_dist > 1e-11 {
        [sign * dx / best_dist, sign * dy / best_dist]
    } else {
        // Ensure outward normal agrees with polygon winding orientation.
        let ccw = polygon_signed_area(&poly) >= 0.0;
        if ccw {
            best_seg_normal
        } else {
            [-best_seg_normal[0], -best_seg_normal[1]]
        }
    };

    CamContactSample {
        closest_point: best_pt,
        outward_normal,
        signed_distance: sign * best_dist,
    }
}

fn arc_circle_params(
    start: [f64; 2],
    through: [f64; 2],
    end: [f64; 2],
) -> Option<([f64; 2], f64, f64, f64)> {
    let d = 2.0
        * (start[0] * (through[1] - end[1])
            + through[0] * (end[1] - start[1])
            + end[0] * (start[1] - through[1]));
    if d.abs() <= 1e-12 {
        return None;
    }
    let s2 = start[0] * start[0] + start[1] * start[1];
    let t2 = through[0] * through[0] + through[1] * through[1];
    let e2 = end[0] * end[0] + end[1] * end[1];
    let cx =
        (s2 * (through[1] - end[1]) + t2 * (end[1] - start[1]) + e2 * (start[1] - through[1])) / d;
    let cy =
        (s2 * (end[0] - through[0]) + t2 * (start[0] - end[0]) + e2 * (through[0] - start[0])) / d;
    let r = (start[0] - cx).hypot(start[1] - cy);
    let a0 = (start[1] - cy).atan2(start[0] - cx);
    let am = (through[1] - cy).atan2(through[0] - cx);
    let a1 = (end[1] - cy).atan2(end[0] - cx);
    let ccw_m = (am - a0).rem_euclid(TAU);
    let ccw_1 = (a1 - a0).rem_euclid(TAU);
    let sweep = if ccw_m <= ccw_1 { ccw_1 } else { ccw_1 - TAU };
    Some(([cx, cy], r, a0, sweep))
}

fn closest_on_arc(
    query: [f64; 2],
    center: [f64; 2],
    radius: f64,
    a0: f64,
    sweep: f64,
    start: [f64; 2],
    end: [f64; 2],
) -> ([f64; 2], [f64; 2]) {
    let aq = (query[1] - center[1]).atan2(query[0] - center[0]);
    let in_arc = if sweep >= 0.0 {
        (aq - a0).rem_euclid(TAU) <= sweep
    } else {
        (a0 - aq).rem_euclid(TAU) <= -sweep
    };
    if in_arc {
        let nx = aq.cos();
        let ny = aq.sin();
        return ([center[0] + radius * nx, center[1] + radius * ny], [nx, ny]);
    }
    let d_start = (query[0] - start[0]).hypot(query[1] - start[1]);
    let d_end = (query[0] - end[0]).hypot(query[1] - end[1]);
    if d_start <= d_end {
        let nx = (start[0] - center[0]) / radius.max(1e-12);
        let ny = (start[1] - center[1]) / radius.max(1e-12);
        (start, [nx, ny])
    } else {
        let nx = (end[0] - center[0]) / radius.max(1e-12);
        let ny = (end[1] - center[1]) / radius.max(1e-12);
        (end, [nx, ny])
    }
}

fn nurbs_loop_signed_distance(
    query: [f64; 2],
    degree: usize,
    control: &[[f64; 2]],
    weights: &[f64],
    knots: &[f64],
) -> CamContactSample {
    let pts: Vec<Point2> = control.iter().map(|&[x, y]| Point2::new(x, y)).collect();
    let Ok(curve) = NurbsCurve2::new(degree, pts, weights.to_vec(), knots.to_vec()) else {
        return CamContactSample {
            closest_point: [0.0, 0.0],
            outward_normal: [1.0, 0.0],
            signed_distance: query[0].hypot(query[1]),
        };
    };
    let [t0, t1] = curve.domain();
    let span = (t1 - t0).max(1e-12);
    let samples = 64usize;
    let mut poly = Vec::with_capacity(samples);
    let mut best_t = t0;
    let mut best_d2 = f64::INFINITY;
    for i in 0..samples {
        let t = t0 + span * (i as f64) / (samples as f64);
        let p = curve.point_at(t);
        poly.push([p.x, p.y]);
        let d2 = (p.x - query[0]).powi(2) + (p.y - query[1]).powi(2);
        if d2 < best_d2 {
            best_d2 = d2;
            best_t = t;
        }
    }

    let mut t = best_t;
    let h = span * 1e-6;
    for _ in 0..24 {
        let (p, dp, ddp) = eval_nurbs_2nd(&curve, t, t0, t1, h);
        let rx = p[0] - query[0];
        let ry = p[1] - query[1];
        let f = rx * dp[0] + ry * dp[1];
        if f.abs() <= 1e-12 {
            break;
        }
        let df = dp[0] * dp[0] + dp[1] * dp[1] + rx * ddp[0] + ry * ddp[1];
        if df.abs() <= 1e-14 {
            break;
        }
        let step = (f / df).clamp(-0.15 * span, 0.15 * span);
        let cand = t0 + (t - step - t0).rem_euclid(span);
        let pc = curve.point_at(cand);
        let cand_d2 = (pc.x - query[0]).powi(2) + (pc.y - query[1]).powi(2);
        let cur_d2 = rx * rx + ry * ry;
        if cand_d2 <= cur_d2 + 1e-14 {
            t = cand;
        } else {
            t = t0 + (t - 0.5 * step - t0).rem_euclid(span);
        }
    }

    let (pt, dp, _) = eval_nurbs_2nd(&curve, t, t0, t1, h);
    let inside = point_in_polygon(query, &poly);
    let sign = if inside { -1.0 } else { 1.0 };
    let dist = (query[0] - pt[0]).hypot(query[1] - pt[1]);
    let outward_normal = if dist > 1e-11 {
        [
            sign * (query[0] - pt[0]) / dist,
            sign * (query[1] - pt[1]) / dist,
        ]
    } else {
        let len = dp[0].hypot(dp[1]).max(1e-12);
        let ccw = polygon_signed_area(&poly) >= 0.0;
        if ccw {
            [dp[1] / len, -dp[0] / len]
        } else {
            [-dp[1] / len, dp[0] / len]
        }
    };

    CamContactSample {
        closest_point: pt,
        outward_normal,
        signed_distance: sign * dist,
    }
}

fn eval_nurbs_2nd(
    curve: &NurbsCurve2,
    t: f64,
    t0: f64,
    t1: f64,
    h: f64,
) -> ([f64; 2], [f64; 2], [f64; 2]) {
    let span = (t1 - t0).max(1e-12);
    let wrap = |u: f64| t0 + (u - t0).rem_euclid(span);
    let p = curve.point_at(t);
    let pm = curve.point_at(wrap(t - h));
    let pp = curve.point_at(wrap(t + h));
    let dp = [(pp.x - pm.x) / (2.0 * h), (pp.y - pm.y) / (2.0 * h)];
    let ddp = [
        (pp.x - 2.0 * p.x + pm.x) / (h * h),
        (pp.y - 2.0 * p.y + pm.y) / (h * h),
    ];
    ([p.x, p.y], dp, ddp)
}

fn polygon_signed_area(poly: &[[f64; 2]]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * sum
}

fn point_in_polygon(pt: [f64; 2], poly: &[[f64; 2]]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let cond = (a[1] > pt[1]) != (b[1] > pt[1]);
        if cond {
            let x_int = a[0] + (pt[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if pt[0] < x_int {
                inside = !inside;
            }
        }
    }
    inside
}

/// Parse a [`TopologyAnchor`] into a local orthonormal frame inside its body.
pub fn anchor_local_frame(anchor: &TopologyAnchor) -> Result<AnchorLocalFrame, MateError> {
    anchor.validate()?;
    let n = Vector3::new(anchor.normal[0], anchor.normal[1], anchor.normal[2])
        .normalized()
        .ok_or_else(|| MateError::InvalidAnchor {
            reason: format!(
                "topology anchor on `{}` has a zero-length normal",
                anchor.entity
            ),
        })?;
    let raw_ref = Vector3::new(anchor.ref_axis[0], anchor.ref_axis[1], anchor.ref_axis[2]);
    let projected = raw_ref - n * raw_ref.dot(n);
    let u = projected.normalized().unwrap_or_else(|| {
        let helper = if n.x.abs() < 0.9 {
            Vector3::new(1.0, 0.0, 0.0)
        } else {
            Vector3::new(0.0, 1.0, 0.0)
        };
        n.cross(helper).normalized().unwrap_or(helper)
    });
    let v = n.cross(u);
    Ok(AnchorLocalFrame {
        origin: Point3::new(anchor.origin[0], anchor.origin[1], anchor.origin[2]),
        u,
        v,
        n,
        rot: [[u.x, v.x, n.x], [u.y, v.y, n.y], [u.z, v.z, n.z]],
    })
}

fn anchor_ref_world(pose: RigidPose, local: &AnchorLocalFrame) -> AnchorRefWorld {
    AnchorRefWorld {
        origin: pose.origin + multiply_matrix_vector(pose.rot, Vector3::from(local.origin)),
        u: multiply_matrix_vector(pose.rot, local.u),
        v: multiply_matrix_vector(pose.rot, local.v),
        n: multiply_matrix_vector(pose.rot, local.n),
    }
}

fn raw_world_spin(pose: RigidPose, local: &AnchorLocalFrame, reference: &AnchorRefWorld) -> f64 {
    let u_w = multiply_matrix_vector(pose.rot, local.u);
    u_w.dot(reference.v).atan2(u_w.dot(reference.u))
}

fn raw_relative_spin(
    p_pose: RigidPose,
    p_local: &AnchorLocalFrame,
    c_pose: RigidPose,
    c_local: &AnchorLocalFrame,
) -> f64 {
    let pu = multiply_matrix_vector(p_pose.rot, p_local.u);
    let pv = multiply_matrix_vector(p_pose.rot, p_local.v);
    let cu = multiply_matrix_vector(c_pose.rot, c_local.u);
    cu.dot(pv).atan2(cu.dot(pu))
}

fn wrap_pi(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

fn update_unwrap(map: &mut BTreeMap<(usize, u8), f64>, key: (usize, u8), raw: f64) {
    let prev = map.get(&key).copied().unwrap_or(0.0);
    let next = prev + wrap_pi(raw - prev);
    map.insert(key, next);
}

#[derive(Clone, Debug)]
struct DualVec {
    value: Vector3,
    cols: Vec<Vector3>,
}

#[derive(Clone, Debug)]
struct DualScalar {
    value: f64,
    grad: Vec<f64>,
}

impl DualScalar {
    fn sub(&self, other: &Self) -> Self {
        Self {
            value: self.value - other.value,
            grad: self
                .grad
                .iter()
                .zip(&other.grad)
                .map(|(a, b)| a - b)
                .collect(),
        }
    }

    fn scale(&self, factor: f64) -> Self {
        Self {
            value: self.value * factor,
            grad: self.grad.iter().map(|g| g * factor).collect(),
        }
    }
}

impl DualVec {
    fn sub(&self, other: &Self) -> Self {
        Self {
            value: self.value - other.value,
            cols: self
                .cols
                .iter()
                .zip(&other.cols)
                .map(|(a, b)| *a - *b)
                .collect(),
        }
    }

    fn dot(&self, other: &Self) -> DualScalar {
        DualScalar {
            value: self.value.dot(other.value),
            grad: self
                .cols
                .iter()
                .zip(&other.cols)
                .map(|(a, b)| a.dot(other.value) + self.value.dot(*b))
                .collect(),
        }
    }

    fn dot_const(&self, c: Vector3) -> DualScalar {
        DualScalar {
            value: self.value.dot(c),
            grad: self.cols.iter().map(|a| a.dot(c)).collect(),
        }
    }

    fn component(&self, idx: usize) -> DualScalar {
        let pick = |v: Vector3| match idx {
            0 => v.x,
            1 => v.y,
            _ => v.z,
        };
        DualScalar {
            value: pick(self.value),
            grad: self.cols.iter().map(|&c| pick(c)).collect(),
        }
    }
}

fn world_point(state: &CoupledState, body: usize, local: Point3) -> DualVec {
    let pose = state.poses[body];
    let rel = multiply_matrix_vector(pose.rot, Vector3::from(local));
    let mut cols = vec![Vector3::ZERO; state.dim()];
    let base = 6 * body;
    cols[base] = Vector3::new(1.0, 0.0, 0.0);
    cols[base + 1] = Vector3::new(0.0, 1.0, 0.0);
    cols[base + 2] = Vector3::new(0.0, 0.0, 1.0);
    for axis in 0..3 {
        cols[base + 3 + axis] = axis_vector(axis).cross(rel);
    }
    DualVec {
        value: pose.origin + rel,
        cols,
    }
}

fn world_dir(state: &CoupledState, body: usize, local: Vector3) -> DualVec {
    let pose = state.poses[body];
    let value = multiply_matrix_vector(pose.rot, local);
    let mut cols = vec![Vector3::ZERO; state.dim()];
    let base = 6 * body;
    for axis in 0..3 {
        cols[base + 3 + axis] = axis_vector(axis).cross(value);
    }
    DualVec { value, cols }
}

fn dual_atan2(y: &DualScalar, x: &DualScalar) -> DualScalar {
    let raw = y.value.atan2(x.value);
    let denom = (x.value * x.value + y.value * y.value).max(1e-24);
    let grad = x
        .grad
        .iter()
        .zip(&y.grad)
        .map(|(&dx, &dy)| (x.value * dy - y.value * dx) / denom)
        .collect();
    DualScalar { value: raw, grad }
}

fn unwrapped_atan2(y: &DualScalar, x: &DualScalar, prev: f64) -> DualScalar {
    let mut out = dual_atan2(y, x);
    out.value = prev + wrap_pi(out.value - prev);
    out
}

/// Cadio canonical Euler rotation matrix `Ry(roll) * Rx(tilt) * Rz(spin)` from degrees.
pub(crate) fn euler_to_rot(spin_deg: f64, tilt_deg: f64, roll_deg: f64) -> [[f64; 3]; 3] {
    let (sa, ca) = spin_deg.to_radians().sin_cos();
    let (sb, cb) = tilt_deg.to_radians().sin_cos();
    let (sg, cg) = roll_deg.to_radians().sin_cos();
    [
        [cg * ca + sg * sb * sa, -cg * sa + sg * sb * ca, sg * cb],
        [cb * sa, cb * ca, -sb],
        [-sg * ca + cg * sb * sa, sg * sa + cg * sb * ca, cg * cb],
    ]
}

fn reorthonormalize(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let c0 = Vector3::new(m[0][0], m[1][0], m[2][0])
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    let c1_raw = Vector3::new(m[0][1], m[1][1], m[2][1]);
    let c1 = (c1_raw - c0 * c1_raw.dot(c0))
        .normalized()
        .unwrap_or_else(|| {
            let h = if c0.x.abs() < 0.9 {
                Vector3::new(1.0, 0.0, 0.0)
            } else {
                Vector3::new(0.0, 1.0, 0.0)
            };
            c0.cross(h).normalized().unwrap_or(h)
        });
    let c2 = c0.cross(c1);
    [[c0.x, c1.x, c2.x], [c0.y, c1.y, c2.y], [c0.z, c1.z, c2.z]]
}

fn clean_zero(v: f64) -> f64 {
    if v.abs() < 1e-12 { 0.0 } else { v }
}
