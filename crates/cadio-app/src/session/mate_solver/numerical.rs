//! Numerical SO(3) rigid-body constraint system construction and damped least-squares solver.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

use cadio_kernel::constraint::{
    AssemblyConstraint3, AssemblySystem3, ConstraintState, ConstraintStatus, DenseMatrix, Point3,
    RigidBody3, SolveOptions, Vector3, qr_column_pivoted, rotation_increment,
};
use cadio_model::OccurrencePlacement;
use cadio_model::mate::{
    AssemblyMate, MateDofKind, MateError, MateKind, SolvedMateInfo, TopologyAnchor,
    anchor_world_frame, solve_mate_tree,
};

use super::{
    AssemblySolveOutcome, MateGraphInfo, MateSolverError, axis_angle_to_rotation_matrix,
    euler_to_rotation_matrix, mat_mul, placement_to_rigid_body, rigid_body_to_placement,
    rotation_matrix_to_axis_angle, summarize_kinematics,
};

#[derive(Clone, Debug)]
struct RigidPoseState(Vec<RigidBody3>);

impl ConstraintState for RigidPoseState {
    fn apply_increment(&mut self, increment: &[f64]) {
        for (idx, body) in self.0.iter_mut().enumerate() {
            let base = 6 * idx;
            body.origin.x += increment[base];
            body.origin.y += increment[base + 1];
            body.origin.z += increment[base + 2];
            let delta = rotation_increment(Vector3::new(
                increment[base + 3],
                increment[base + 4],
                increment[base + 5],
            ));
            let updated = mat_mul(delta, body.rotation_matrix());
            body.rotation = rotation_matrix_to_axis_angle(updated);
        }
    }
}

pub(super) fn soft_target_seed(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    current_placements: &BTreeMap<String, OccurrencePlacement>,
    grounded: &[String],
    mates: &[AssemblyMate],
    target_occ: &str,
    delta: [f64; 3],
) -> Result<BTreeMap<String, OccurrencePlacement>, MateSolverError> {
    let built = build_assembly_system(base_placements, current_placements, grounded, mates)?;
    let Some(&target_body) = built.occ_to_body.get(target_occ) else {
        return Err(MateSolverError::InvalidTarget {
            reason: format!("unknown occurrence `{target_occ}`"),
        });
    };

    let mut state = RigidPoseState(built.system.bodies().to_vec());
    let constraints = built.system.constraints();
    let cols = 6 * state.0.len();
    let desired_origin = Point3::new(
        state.0[target_body].origin.x + delta[0],
        state.0[target_body].origin.y + delta[1],
        state.0[target_body].origin.z + delta[2],
    );

    let eval_residuals = |s: &RigidPoseState| -> Vec<f64> {
        let mut res = Vec::with_capacity(constraints.len() * 6);
        for c in constraints {
            append_constraint_residuals(&s.0, c, &mut res);
        }
        res
    };

    let eps = 1e-6;
    let sub_steps = 8usize;
    let options = SolveOptions::default();

    for step_idx in 0..sub_steps {
        let base_r = eval_residuals(&state);
        let rows = base_r.len();
        let mut jac = DenseMatrix::zeros(rows, cols);
        for col in 0..cols {
            let mut plus = state.clone();
            let mut minus = state.clone();
            let mut inc = vec![0.0; cols];
            inc[col] = eps;
            plus.apply_increment(&inc);
            inc[col] = -eps;
            minus.apply_increment(&inc);
            let rp = eval_residuals(&plus);
            let rm = eval_residuals(&minus);
            for row in 0..rows {
                jac.set(row, col, (rp[row] - rm[row]) / (2.0 * eps));
            }
        }

        // Columns `rank..cols` of `qr.q` (from factoring J^T) form an orthonormal basis of
        // `null(J)`, the exact constraint-preserving tangent space.
        let qr = qr_column_pivoted(&jac.transpose(), 1e-9);
        if qr.rank >= cols {
            break;
        }
        let remaining = (sub_steps - step_idx) as f64;
        let cur = state.0[target_body].origin;
        let mut grad = vec![0.0; cols];
        let base_col = 6 * target_body;
        grad[base_col] = (desired_origin.x - cur.x) / remaining;
        grad[base_col + 1] = (desired_origin.y - cur.y) / remaining;
        grad[base_col + 2] = (desired_origin.z - cur.z) / remaining;

        let mut null_step = vec![0.0; cols];
        for null_col in qr.rank..cols {
            let coeff: f64 = (0..cols).map(|r| qr.q.get(r, null_col) * grad[r]).sum();
            for (r, out) in null_step.iter_mut().enumerate() {
                *out += coeff * qr.q.get(r, null_col);
            }
        }
        let step_norm: f64 = null_step.iter().map(|v| v * v).sum::<f64>().sqrt();
        if step_norm <= 1e-12 {
            break;
        }
        state.apply_increment(&null_step);

        // Project back onto the exact nonlinear constraint manifold after each tangent step.
        let mut proj_sys = AssemblySystem3::new();
        for body in &state.0 {
            proj_sys.add_body(body.origin, body.rotation)?;
        }
        for c in constraints {
            proj_sys.add_constraint(c.clone())?;
        }
        let report = proj_sys.solve(&options)?;
        if matches!(report.status, ConstraintStatus::Inconsistent { .. }) {
            break;
        }
        state.0 = proj_sys.bodies().to_vec();
    }

    let mut out = BTreeMap::new();
    for (occ_id, &body_id) in &built.occ_to_body {
        out.insert(occ_id.clone(), rigid_body_to_placement(state.0[body_id]));
    }
    Ok(out)
}

fn body_world_point(body: RigidBody3, local: Point3) -> Vector3 {
    let r = body.rotation_matrix();
    let v = Vector3::from(local);
    let rotated = Vector3::new(
        r[0][0] * v.x + r[0][1] * v.y + r[0][2] * v.z,
        r[1][0] * v.x + r[1][1] * v.y + r[1][2] * v.z,
        r[2][0] * v.x + r[2][1] * v.y + r[2][2] * v.z,
    );
    Vector3::from(body.origin) + rotated
}

fn body_world_dir(body: RigidBody3, local: Vector3) -> Vector3 {
    let r = body.rotation_matrix();
    Vector3::new(
        r[0][0] * local.x + r[0][1] * local.y + r[0][2] * local.z,
        r[1][0] * local.x + r[1][1] * local.y + r[1][2] * local.z,
        r[2][0] * local.x + r[2][1] * local.y + r[2][2] * local.z,
    )
    .normalized()
    .unwrap_or(Vector3::ZERO)
}

fn append_constraint_residuals(
    bodies: &[RigidBody3],
    constraint: &AssemblyConstraint3,
    out: &mut Vec<f64>,
) {
    match constraint {
        AssemblyConstraint3::FixedBody3 {
            body,
            target_origin,
            target_rotation,
        } => {
            let b = bodies[*body];
            out.push(b.origin.x - target_origin.x);
            out.push(b.origin.y - target_origin.y);
            out.push(b.origin.z - target_origin.z);
            let target_r = axis_angle_to_rotation_matrix(*target_rotation);
            let cur_r = b.rotation_matrix();
            let cur_rt = [
                [cur_r[0][0], cur_r[1][0], cur_r[2][0]],
                [cur_r[0][1], cur_r[1][1], cur_r[2][1]],
                [cur_r[0][2], cur_r[1][2], cur_r[2][2]],
            ];
            let err = rotation_matrix_to_axis_angle(mat_mul(target_r, cur_rt));
            out.extend_from_slice(&err);
        }
        AssemblyConstraint3::CoincidentPoint3 {
            a,
            local_a,
            b,
            local_b,
        } => {
            let diff =
                body_world_point(bodies[*a], *local_a) - body_world_point(bodies[*b], *local_b);
            out.extend_from_slice(&[diff.x, diff.y, diff.z]);
        }
        AssemblyConstraint3::Coaxial3 {
            a,
            point_a,
            axis_a,
            b,
            point_b,
            axis_b,
        } => {
            let da = body_world_dir(bodies[*a], *axis_a);
            let db = body_world_dir(bodies[*b], *axis_b);
            let c1 = da.cross(db);
            out.extend_from_slice(&[c1.x, c1.y, c1.z]);
            let offset =
                body_world_point(bodies[*a], *point_a) - body_world_point(bodies[*b], *point_b);
            let c2 = offset.cross(db);
            out.extend_from_slice(&[c2.x, c2.y, c2.z]);
        }
        AssemblyConstraint3::Coplanar3 {
            a,
            point_a,
            normal_a,
            b,
            point_b,
            normal_b,
            offset,
            aligned,
        } => {
            let na = body_world_dir(bodies[*a], *normal_a);
            let nb = body_world_dir(bodies[*b], *normal_b);
            match aligned {
                Some(same) => {
                    let sign = if *same { 1.0 } else { -1.0 };
                    let diff = na - nb * sign;
                    out.extend_from_slice(&[diff.x, diff.y, diff.z]);
                }
                None => {
                    let c = na.cross(nb);
                    out.extend_from_slice(&[c.x, c.y, c.z]);
                }
            }
            let diff =
                body_world_point(bodies[*a], *point_a) - body_world_point(bodies[*b], *point_b);
            out.push(diff.dot(nb) - offset);
        }
        AssemblyConstraint3::Distance3 {
            a,
            local_a,
            b,
            local_b,
            distance,
        } => {
            let diff =
                body_world_point(bodies[*a], *local_a) - body_world_point(bodies[*b], *local_b);
            out.push(diff.length() - distance);
        }
        AssemblyConstraint3::Angle3 {
            a,
            direction_a,
            b,
            direction_b,
            angle,
        } => {
            let da = body_world_dir(bodies[*a], *direction_a);
            let db = body_world_dir(bodies[*b], *direction_b);
            let val = da.cross(db).length().atan2(da.dot(db));
            out.push(val - angle);
        }
        AssemblyConstraint3::ParallelAxis3 {
            a,
            direction_a,
            b,
            direction_b,
        } => {
            let da = body_world_dir(bodies[*a], *direction_a);
            let db = body_world_dir(bodies[*b], *direction_b);
            let c = da.cross(db);
            out.extend_from_slice(&[c.x, c.y, c.z]);
        }
        AssemblyConstraint3::PerpendicularAxis3 {
            a,
            direction_a,
            b,
            direction_b,
        } => {
            let da = body_world_dir(bodies[*a], *direction_a);
            let db = body_world_dir(bodies[*b], *direction_b);
            out.push(da.dot(db));
        }
    }
}

pub(super) fn validate_inputs(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    mates: &[AssemblyMate],
) -> Result<(), MateSolverError> {
    for placement in base_placements.values() {
        if !placement.is_finite() {
            return Err(MateSolverError::Mate(MateError::NonFinite));
        }
    }
    let mut seen_ids = BTreeSet::new();
    for mate in mates {
        if !seen_ids.insert(mate.id.clone()) {
            return Err(MateSolverError::Mate(MateError::DuplicateMateId {
                id: mate.id.clone(),
            }));
        }
        mate.validate()?;
        if !base_placements.contains_key(&mate.parent.entity) {
            return Err(MateSolverError::Mate(MateError::InvalidAnchor {
                reason: format!("unknown parent occurrence `{}`", mate.parent.entity),
            }));
        }
        if !base_placements.contains_key(&mate.child.entity) {
            return Err(MateSolverError::Mate(MateError::InvalidAnchor {
                reason: format!("unknown child occurrence `{}`", mate.child.entity),
            }));
        }
    }
    Ok(())
}

pub(super) struct BuiltSystem {
    pub(super) system: AssemblySystem3,
    pub(super) occ_to_body: BTreeMap<String, usize>,
    constraint_mate_owner: Vec<Option<usize>>,
}

pub(super) fn build_assembly_system(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    seed_placements: &BTreeMap<String, OccurrencePlacement>,
    grounded: &[String],
    mates: &[AssemblyMate],
) -> Result<BuiltSystem, MateSolverError> {
    let mut system = AssemblySystem3::new();
    let mut occ_to_body = BTreeMap::new();
    let mut constraint_mate_owner = Vec::new();

    // Only include occurrences that participate in at least one mate so large assemblies
    // with hundreds of unmated static parts never inflate the dense Jacobian.
    let mut mated_occs: BTreeSet<&str> = BTreeSet::new();
    for mate in mates {
        mated_occs.insert(mate.parent.entity.as_str());
        mated_occs.insert(mate.child.entity.as_str());
    }

    for (id, base) in base_placements {
        if !mated_occs.contains(id.as_str()) {
            continue;
        }
        let seed = seed_placements.get(id).copied().unwrap_or(*base);
        let rigid = placement_to_rigid_body(seed);
        let body_id = system.add_body(rigid.origin, rigid.rotation)?;
        occ_to_body.insert(id.clone(), body_id);
    }

    for g_id in grounded {
        if let (Some(&body_id), Some(&base)) = (occ_to_body.get(g_id), base_placements.get(g_id)) {
            let fixed = placement_to_rigid_body(base);
            system.fixed_body(body_id, fixed.origin, fixed.rotation)?;
            constraint_mate_owner.push(None);
        }
    }

    for (mate_idx, mate) in mates.iter().enumerate() {
        let parent_id = occ_to_body[&mate.parent.entity];
        let child_id = occ_to_body[&mate.child.entity];
        let p_frame = anchor_local_frame(&mate.parent)?;
        let c_frame = anchor_local_frame(&mate.child)?;
        let before = system.constraints().len();
        lower_mate_constraints(
            &mut system,
            parent_id,
            &p_frame,
            child_id,
            &c_frame,
            &mate.kind,
        )?;
        let added = system.constraints().len() - before;
        for _ in 0..added {
            constraint_mate_owner.push(Some(mate_idx));
        }
    }

    Ok(BuiltSystem {
        system,
        occ_to_body,
        constraint_mate_owner,
    })
}

#[derive(Clone, Copy)]
struct LocalFrame {
    origin: Point3,
    u: Vector3,
    v: Vector3,
    n: Vector3,
    rot: [[f64; 3]; 3],
}

fn anchor_local_frame(anchor: &TopologyAnchor) -> Result<LocalFrame, MateError> {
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
    Ok(LocalFrame {
        origin: Point3::new(anchor.origin[0], anchor.origin[1], anchor.origin[2]),
        u,
        v,
        n,
        rot: [[u.x, v.x, n.x], [u.y, v.y, n.y], [u.z, v.z, n.z]],
    })
}

fn lower_mate_constraints(
    system: &mut AssemblySystem3,
    parent_id: usize,
    p: &LocalFrame,
    child_id: usize,
    c: &LocalFrame,
    kind: &MateKind,
) -> Result<(), MateSolverError> {
    match kind {
        MateKind::Fastened { offset, angles } => {
            let p_target = p.origin + p.u * offset[0] + p.v * offset[1] + p.n * offset[2];
            let rel = euler_to_rotation_matrix(angles[0], angles[1], angles[2]);
            let combined = mat_mul(p.rot, rel);
            let target_v = Vector3::new(combined[0][1], combined[1][1], combined[2][1]);
            let target_n = Vector3::new(combined[0][2], combined[1][2], combined[2][2]);

            system.coincident_point(parent_id, p_target, child_id, c.origin)?;
            system.parallel_axis(parent_id, target_n, child_id, c.n)?;
            system.perpendicular_axis(parent_id, target_v, child_id, c.u)?;
        }
        MateKind::Coincident => {
            system.coplanar(
                child_id,
                c.origin,
                c.n,
                parent_id,
                p.origin,
                p.n,
                0.0,
                Some(true),
            )?;
            system.coincident_point(parent_id, p.origin, child_id, c.origin)?;
        }
        MateKind::Concentric => {
            system.coaxial(parent_id, p.origin, p.n, child_id, c.origin, c.n)?;
        }
        MateKind::Parallel => {
            system.parallel_axis(parent_id, p.n, child_id, c.n)?;
        }
        MateKind::Perpendicular => {
            system.perpendicular_axis(parent_id, p.n, child_id, c.n)?;
        }
        MateKind::Angle { degrees } => {
            let theta = degrees.to_radians().rem_euclid(TAU);
            let unsigned = if theta > PI { TAU - theta } else { theta };
            if unsigned <= 1e-9 || (PI - unsigned).abs() <= 1e-9 {
                system.parallel_axis(parent_id, p.n, child_id, c.n)?;
            } else {
                system.angle(parent_id, p.n, child_id, c.n, unsigned)?;
            }
        }
        MateKind::Distance { value } => {
            system.coplanar(
                child_id,
                c.origin,
                c.n,
                parent_id,
                p.origin,
                p.n,
                *value,
                Some(true),
            )?;
        }
        MateKind::Revolute { angle } => {
            let rad = angle.to_radians();
            let (s, cs) = rad.sin_cos();
            let target_v = p.u * (-s) + p.v * cs;
            system.coincident_point(parent_id, p.origin, child_id, c.origin)?;
            system.parallel_axis(parent_id, p.n, child_id, c.n)?;
            system.perpendicular_axis(parent_id, target_v, child_id, c.u)?;
        }
        MateKind::Slider { offset } => {
            let p_target = p.origin + p.n * *offset;
            system.coincident_point(parent_id, p_target, child_id, c.origin)?;
            system.parallel_axis(parent_id, p.n, child_id, c.n)?;
            system.perpendicular_axis(parent_id, p.v, child_id, c.u)?;
        }
        MateKind::FreeRevolute => {
            system.coincident_point(parent_id, p.origin, child_id, c.origin)?;
            system.parallel_axis(parent_id, p.n, child_id, c.n)?;
        }
        MateKind::FreeSlider => {
            system.coaxial(parent_id, p.origin, p.n, child_id, c.origin, c.n)?;
            system.perpendicular_axis(parent_id, p.v, child_id, c.u)?;
        }
        MateKind::Gear { .. }
        | MateKind::RackAndPinion { .. }
        | MateKind::CamFollower { .. }
        | MateKind::LimitDistance { .. }
        | MateKind::LimitAngle { .. } => {
            return Err(MateSolverError::InvalidTarget {
                reason: "advanced mechanical mate requires the coupled assembly solver".to_owned(),
            });
        }
    }
    Ok(())
}

pub(super) fn solve_loop_from_seed(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    seed_placements: &BTreeMap<String, OccurrencePlacement>,
    graph: &MateGraphInfo,
    mates: &[AssemblyMate],
    options: &SolveOptions,
) -> Result<Result<AssemblySolveOutcome, MateSolverError>, MateSolverError> {
    let built = build_assembly_system(base_placements, seed_placements, &graph.grounded, mates)?;
    let mut system = built.system;
    let report = system.solve(options)?;

    if let ConstraintStatus::Inconsistent {
        residual,
        conflicting_constraints,
    } = &report.status
    {
        let mut mate_indices: Vec<usize> = conflicting_constraints
            .iter()
            .filter_map(|&c_idx| built.constraint_mate_owner.get(c_idx).copied().flatten())
            .collect();
        mate_indices.sort_unstable();
        mate_indices.dedup();
        let conflicting_mates: Vec<String> = mate_indices
            .iter()
            .filter_map(|&m_idx| mates.get(m_idx).map(|m| m.id.clone()))
            .collect();
        return Ok(Err(MateSolverError::Inconsistent {
            residual: *residual,
            conflicting_mates,
            conflicting_indices: mate_indices,
        }));
    }

    let mut placements = base_placements.clone();
    for (occ_id, &body_id) in &built.occ_to_body {
        let body = system.body(body_id)?;
        placements.insert(occ_id.clone(), rigid_body_to_placement(body));
    }

    // `coaxial` + `perpendicular_axis(p.v, c.u)` admits 180° flipped axes/reference frames;
    // reject reversed `FreeSlider` orientations so callers retry from the spanning-forest seed
    // (which aligns frames directionally) or refuse genuinely incompatible loops.
    for (mate_idx, mate) in mates.iter().enumerate() {
        if matches!(mate.kind, MateKind::FreeSlider) {
            let p_world = anchor_world_frame(&mate.parent, placements[&mate.parent.entity])?;
            let c_world = anchor_world_frame(&mate.child, placements[&mate.child.entity])?;
            let n_dot = p_world.normal[0] * c_world.normal[0]
                + p_world.normal[1] * c_world.normal[1]
                + p_world.normal[2] * c_world.normal[2];
            let u_dot = p_world.ref_axis[0] * c_world.ref_axis[0]
                + p_world.ref_axis[1] * c_world.ref_axis[1]
                + p_world.ref_axis[2] * c_world.ref_axis[2];
            if n_dot < 1.0 - 1e-4 || u_dot < 1.0 - 1e-4 {
                return Ok(Err(MateSolverError::Inconsistent {
                    residual: (1.0 - n_dot).max(1.0 - u_dot),
                    conflicting_mates: vec![mate.id.clone()],
                    conflicting_indices: vec![mate_idx],
                }));
            }
        }
    }

    let mut solved_mates = Vec::with_capacity(mates.len());
    for mate in mates {
        let p_placed = placements[&mate.parent.entity];
        let p_world = anchor_world_frame(&mate.parent, p_placed)?;
        let dof = match mate.kind {
            MateKind::Fastened { .. } => MateDofKind::Fixed,
            MateKind::Revolute { angle } => MateDofKind::Revolute {
                axis_origin: p_world.origin,
                axis_dir: p_world.normal,
                angle,
            },
            MateKind::Slider { offset } => MateDofKind::Slider {
                axis_origin: p_world.origin,
                axis_dir: p_world.normal,
                offset,
            },
            MateKind::FreeRevolute | MateKind::Gear { .. } | MateKind::LimitAngle { .. } => {
                let c_placed = placements[&mate.child.entity];
                let c_world = anchor_world_frame(&mate.child, c_placed)?;
                let cu = Vector3::new(
                    c_world.ref_axis[0],
                    c_world.ref_axis[1],
                    c_world.ref_axis[2],
                );
                let pu = Vector3::new(
                    p_world.ref_axis[0],
                    p_world.ref_axis[1],
                    p_world.ref_axis[2],
                );
                let pv = Vector3::new(
                    p_world.binormal[0],
                    p_world.binormal[1],
                    p_world.binormal[2],
                );
                let angle = cu.dot(pv).atan2(cu.dot(pu)).to_degrees();
                MateDofKind::Revolute {
                    axis_origin: p_world.origin,
                    axis_dir: p_world.normal,
                    angle,
                }
            }
            MateKind::FreeSlider
            | MateKind::RackAndPinion { .. }
            | MateKind::LimitDistance { .. } => {
                let c_placed = placements[&mate.child.entity];
                let c_world = anchor_world_frame(&mate.child, c_placed)?;
                let diff = Vector3::new(
                    c_world.origin[0] - p_world.origin[0],
                    c_world.origin[1] - p_world.origin[1],
                    c_world.origin[2] - p_world.origin[2],
                );
                let pn = Vector3::new(p_world.normal[0], p_world.normal[1], p_world.normal[2]);
                MateDofKind::Slider {
                    axis_origin: p_world.origin,
                    axis_dir: p_world.normal,
                    offset: diff.dot(pn),
                }
            }
            MateKind::Coincident | MateKind::Distance { .. } | MateKind::CamFollower { .. } => {
                MateDofKind::Planar
            }
            MateKind::Concentric => MateDofKind::Cylindrical,
            MateKind::Parallel | MateKind::Perpendicular | MateKind::Angle { .. } => {
                MateDofKind::ParallelOrient
            }
        };
        solved_mates.push(SolvedMateInfo {
            id: mate.id.clone(),
            parent_entity: mate.parent.entity.clone(),
            child_entity: mate.child.entity.clone(),
            kind: mate.kind.clone(),
            dof,
        });
    }

    let (part_dofs, redundant_constraints, conflicting_constraints) =
        summarize_kinematics(&system, &built.occ_to_body, options);
    Ok(Ok(AssemblySolveOutcome {
        placements,
        mates: solved_mates,
        roots: graph.grounded.clone(),
        residual: report.residual,
        rank: report.rank,
        dof: report.dof,
        status: report.status,
        has_cycles: graph.has_cycles,
        mate_count: mates.len(),
        part_dofs,
        redundant_constraints,
        conflicting_constraints,
    }))
}

pub(super) fn spanning_forest_seed(
    base_placements: &BTreeMap<String, OccurrencePlacement>,
    grounded: &[String],
    mates: &[AssemblyMate],
) -> Option<BTreeMap<String, OccurrencePlacement>> {
    let mut visited: BTreeSet<String> = grounded.iter().cloned().collect();
    let mut tree_mates: Vec<AssemblyMate> = Vec::new();
    let mut progressed = true;
    while progressed {
        progressed = false;
        for mate in mates {
            let p_in = visited.contains(&mate.parent.entity);
            let c_in = visited.contains(&mate.child.entity);
            if p_in && !c_in {
                visited.insert(mate.child.entity.clone());
                tree_mates.push(mate.clone());
                progressed = true;
            } else if !p_in && c_in {
                // Reverse directed edge so spanning forest expands outward from grounded roots.
                visited.insert(mate.parent.entity.clone());
                let reversed = reverse_mate_for_seed(mate);
                tree_mates.push(reversed);
                progressed = true;
            }
        }
    }
    solve_mate_tree(base_placements, &tree_mates)
        .ok()
        .map(|t| t.placements)
}

fn reverse_mate_for_seed(mate: &AssemblyMate) -> AssemblyMate {
    let kind = match mate.kind {
        MateKind::Fastened { offset, angles } => MateKind::Fastened {
            offset: [-offset[0], -offset[1], -offset[2]],
            angles: [-angles[0], -angles[1], -angles[2]],
        },
        MateKind::Revolute { angle } => MateKind::Revolute { angle: -angle },
        MateKind::Slider { offset } => MateKind::Slider { offset: -offset },
        MateKind::Distance { value } => MateKind::Distance { value: -value },
        ref other => other.clone(),
    };
    AssemblyMate {
        id: mate.id.clone(),
        parent: mate.child.clone(),
        child: mate.parent.clone(),
        kind,
    }
}
