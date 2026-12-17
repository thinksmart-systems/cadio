use std::collections::{BTreeMap, BTreeSet};

use super::assembly3_rows::{
    AssemblyRowBuilder, AssemblyRowsResult, AssemblyState, rotation_increment,
};
use super::decomp;
use super::solver::drag_solve_tracked;
use super::{
    ConstraintError, ConstraintStatus, DenseMatrix, Point3, RowIndependence, SolveOptions,
    SolveReport, Vector3, norm, rank_threshold, solve,
};

/// A handle to a rigid body in an [`AssemblySystem3`].
pub type BodyId3 = usize;
/// Another name for [`BodyId3`].
pub type RigidBodyId3 = BodyId3;
/// Another name for [`BodyId3`].
pub type AssemblyBodyId3 = BodyId3;

/// A rigid body frame: a world origin and an SO(3) rotation vector.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RigidBody3 {
    pub origin: Point3,
    /// Axis-angle rotation vector in world coordinates.
    pub rotation: [f64; 3],
}

impl RigidBody3 {
    pub const fn new(origin: Point3, rotation: [f64; 3]) -> Self {
        Self { origin, rotation }
    }

    pub fn rotation_matrix(self) -> [[f64; 3]; 3] {
        rotation_increment(Vector3::new(
            self.rotation[0],
            self.rotation[1],
            self.rotation[2],
        ))
    }
}

/// One of the eight spatial assembly relations.
#[derive(Clone, Debug, PartialEq)]
pub enum AssemblyConstraint3 {
    FixedBody3 {
        body: BodyId3,
        target_origin: Point3,
        target_rotation: [f64; 3],
    },
    CoincidentPoint3 {
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
    },
    Coaxial3 {
        a: BodyId3,
        point_a: Point3,
        axis_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        axis_b: Vector3,
    },
    Coplanar3 {
        a: BodyId3,
        point_a: Point3,
        normal_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        normal_b: Vector3,
        offset: f64,
        aligned: Option<bool>,
    },
    Distance3 {
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
        distance: f64,
    },
    Angle3 {
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
        angle: f64,
    },
    ParallelAxis3 {
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    },
    PerpendicularAxis3 {
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    },
}

/// Another name for [`AssemblyConstraint3`].
pub type Constraint3 = AssemblyConstraint3;
pub type AssemblyConstraint3Kind = AssemblyConstraint3;

impl AssemblyConstraint3 {
    pub fn fixed_body(body: BodyId3, target_origin: Point3, target_rotation: [f64; 3]) -> Self {
        Self::FixedBody3 {
            body,
            target_origin,
            target_rotation,
        }
    }

    pub fn coincident_point(a: BodyId3, local_a: Point3, b: BodyId3, local_b: Point3) -> Self {
        Self::CoincidentPoint3 {
            a,
            local_a,
            b,
            local_b,
        }
    }

    pub fn coaxial(
        a: BodyId3,
        point_a: Point3,
        axis_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        axis_b: Vector3,
    ) -> Self {
        Self::Coaxial3 {
            a,
            point_a,
            axis_a,
            b,
            point_b,
            axis_b,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn coplanar(
        a: BodyId3,
        point_a: Point3,
        normal_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        normal_b: Vector3,
        offset: f64,
        aligned: Option<bool>,
    ) -> Self {
        Self::Coplanar3 {
            a,
            point_a,
            normal_a,
            b,
            point_b,
            normal_b,
            offset,
            aligned,
        }
    }

    pub fn distance(
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
        distance: f64,
    ) -> Self {
        Self::Distance3 {
            a,
            local_a,
            b,
            local_b,
            distance,
        }
    }

    pub fn angle(
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
        angle: f64,
    ) -> Self {
        Self::Angle3 {
            a,
            direction_a,
            b,
            direction_b,
            angle,
        }
    }

    pub fn parallel_axis(
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    ) -> Self {
        Self::ParallelAxis3 {
            a,
            direction_a,
            b,
            direction_b,
        }
    }

    pub fn perpendicular_axis(
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    ) -> Self {
        Self::PerpendicularAxis3 {
            a,
            direction_a,
            b,
            direction_b,
        }
    }
}

/// A set of rigid body frames and the spatial constraints between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssemblySystem3 {
    pub bodies: Vec<RigidBody3>,
    pub constraints: Vec<AssemblyConstraint3>,
}

impl AssemblySystem3 {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_body(
        &mut self,
        origin: Point3,
        rotation: [f64; 3],
    ) -> Result<BodyId3, ConstraintError> {
        ConstraintError::check_point3("body origin", origin)?;
        for value in rotation {
            ConstraintError::check_finite("body rotation", value)?;
        }
        let id = self.bodies.len();
        self.bodies.push(RigidBody3::new(origin, rotation));
        Ok(id)
    }

    pub fn add_rigid_body(
        &mut self,
        origin: Point3,
        rotation: [f64; 3],
    ) -> Result<BodyId3, ConstraintError> {
        self.add_body(origin, rotation)
    }

    pub fn add_body_value(&mut self, body: RigidBody3) -> Result<BodyId3, ConstraintError> {
        self.add_body(body.origin, body.rotation)
    }

    pub fn body(&self, id: BodyId3) -> Result<RigidBody3, ConstraintError> {
        let body = *self
            .bodies
            .get(id)
            .ok_or(ConstraintError::InvalidEntityId { id })?;
        ConstraintError::check_point3("body origin", body.origin)?;
        for value in body.rotation {
            ConstraintError::check_finite("body rotation", value)?;
        }
        Ok(body)
    }

    pub fn set_body(&mut self, id: BodyId3, body: RigidBody3) -> Result<(), ConstraintError> {
        self.body(id)?;
        ConstraintError::check_point3("body origin", body.origin)?;
        for value in body.rotation {
            ConstraintError::check_finite("body rotation", value)?;
        }
        self.bodies[id] = body;
        Ok(())
    }

    pub fn bodies(&self) -> &[RigidBody3] {
        &self.bodies
    }

    pub fn add_constraint(
        &mut self,
        constraint: AssemblyConstraint3,
    ) -> Result<usize, ConstraintError> {
        self.validate_constraint(&constraint)?;
        let index = self.constraints.len();
        self.constraints.push(constraint);
        Ok(index)
    }

    pub fn constrain(&mut self, constraint: AssemblyConstraint3) -> Result<usize, ConstraintError> {
        self.add_constraint(constraint)
    }

    pub fn constraints(&self) -> &[AssemblyConstraint3] {
        &self.constraints
    }

    pub fn clear_constraints(&mut self) {
        self.constraints.clear();
    }

    pub fn fixed_body(
        &mut self,
        body: BodyId3,
        target_origin: Point3,
        target_rotation: [f64; 3],
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::fixed_body(
            body,
            target_origin,
            target_rotation,
        ))
    }

    pub fn coincident_point(
        &mut self,
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::coincident_point(
            a, local_a, b, local_b,
        ))
    }

    pub fn coaxial(
        &mut self,
        a: BodyId3,
        point_a: Point3,
        axis_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        axis_b: Vector3,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::coaxial(
            a, point_a, axis_a, b, point_b, axis_b,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn coplanar(
        &mut self,
        a: BodyId3,
        point_a: Point3,
        normal_a: Vector3,
        b: BodyId3,
        point_b: Point3,
        normal_b: Vector3,
        offset: f64,
        aligned: Option<bool>,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::coplanar(
            a, point_a, normal_a, b, point_b, normal_b, offset, aligned,
        ))
    }

    pub fn distance(
        &mut self,
        a: BodyId3,
        local_a: Point3,
        b: BodyId3,
        local_b: Point3,
        distance: f64,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::distance(
            a, local_a, b, local_b, distance,
        ))
    }

    pub fn angle(
        &mut self,
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
        angle: f64,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::angle(
            a,
            direction_a,
            b,
            direction_b,
            angle,
        ))
    }

    pub fn parallel_axis(
        &mut self,
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::parallel_axis(
            a,
            direction_a,
            b,
            direction_b,
        ))
    }

    pub fn perpendicular_axis(
        &mut self,
        a: BodyId3,
        direction_a: Vector3,
        b: BodyId3,
        direction_b: Vector3,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(AssemblyConstraint3::perpendicular_axis(
            a,
            direction_a,
            b,
            direction_b,
        ))
    }

    fn check_direction(value: Vector3, what: &'static str) -> Result<(), ConstraintError> {
        ConstraintError::check_finite(what, value.x)?;
        ConstraintError::check_finite(what, value.y)?;
        ConstraintError::check_finite(what, value.z)?;
        let length = value.length();
        if length <= 0.0 || !length.is_finite() {
            return Err(ConstraintError::InvalidLength { value: length });
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<(), ConstraintError> {
        for body in &self.bodies {
            ConstraintError::check_point3("body origin", body.origin)?;
            for value in body.rotation {
                ConstraintError::check_finite("body rotation", value)?;
            }
        }
        for constraint in &self.constraints {
            self.validate_constraint(constraint)?;
        }
        Ok(())
    }

    fn validate_constraint(&self, constraint: &AssemblyConstraint3) -> Result<(), ConstraintError> {
        match constraint {
            AssemblyConstraint3::FixedBody3 {
                body,
                target_origin,
                target_rotation,
            } => {
                self.body(*body)?;
                ConstraintError::check_point3("target origin", *target_origin)?;
                for value in target_rotation {
                    ConstraintError::check_finite("target rotation", *value)?;
                }
            }
            AssemblyConstraint3::CoincidentPoint3 {
                a,
                local_a,
                b,
                local_b,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                ConstraintError::check_point3("local point", *local_a)?;
                ConstraintError::check_point3("local point", *local_b)?;
            }
            AssemblyConstraint3::Coaxial3 {
                a,
                point_a,
                axis_a,
                b,
                point_b,
                axis_b,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                ConstraintError::check_point3("local point", *point_a)?;
                ConstraintError::check_point3("local point", *point_b)?;
                Self::check_direction(*axis_a, "axis")?;
                Self::check_direction(*axis_b, "axis")?;
            }
            AssemblyConstraint3::Coplanar3 {
                a,
                point_a,
                normal_a,
                b,
                point_b,
                normal_b,
                offset,
                ..
            } => {
                self.body(*a)?;
                self.body(*b)?;
                ConstraintError::check_point3("local point", *point_a)?;
                ConstraintError::check_point3("local point", *point_b)?;
                Self::check_direction(*normal_a, "normal")?;
                Self::check_direction(*normal_b, "normal")?;
                ConstraintError::check_finite("plane offset", *offset)?;
            }
            AssemblyConstraint3::Distance3 {
                a,
                local_a,
                b,
                local_b,
                distance,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                ConstraintError::check_point3("local point", *local_a)?;
                ConstraintError::check_point3("local point", *local_b)?;
                ConstraintError::check_length(*distance)?;
            }
            AssemblyConstraint3::Angle3 {
                a,
                direction_a,
                b,
                direction_b,
                angle,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                Self::check_direction(*direction_a, "direction")?;
                Self::check_direction(*direction_b, "direction")?;
                ConstraintError::check_angle(*angle)?;
            }
            AssemblyConstraint3::ParallelAxis3 {
                a,
                direction_a,
                b,
                direction_b,
            }
            | AssemblyConstraint3::PerpendicularAxis3 {
                a,
                direction_a,
                b,
                direction_b,
            } => {
                self.body(*a)?;
                self.body(*b)?;
                Self::check_direction(*direction_a, "direction")?;
                Self::check_direction(*direction_b, "direction")?;
            }
        }
        Ok(())
    }

    pub(crate) fn state(&self) -> Vec<f64> {
        let mut values = Vec::with_capacity(6 * self.bodies.len());
        for body in &self.bodies {
            values.extend_from_slice(&[
                body.origin.x,
                body.origin.y,
                body.origin.z,
                body.rotation[0],
                body.rotation[1],
                body.rotation[2],
            ]);
        }
        values
    }

    fn load_state(&mut self, state: &AssemblyState) {
        for (id, body) in self.bodies.iter_mut().enumerate() {
            let base = 6 * id;
            body.origin = Point3::new(
                state.values[base],
                state.values[base + 1],
                state.values[base + 2],
            );
            body.rotation = [
                state.values[base + 3],
                state.values[base + 4],
                state.values[base + 5],
            ];
        }
    }

    pub(crate) fn evaluate_state(&self, state: &AssemblyState) -> AssemblyRowsResult {
        let mut rows = AssemblyRowBuilder {
            state,
            residuals: Vec::new(),
            jacobian: Vec::new(),
            owners: Vec::new(),
        };
        for (owner, constraint) in self.constraints.iter().enumerate() {
            rows.constraint(owner, constraint);
        }
        let columns = state.values.len();
        let jacobian = if rows.jacobian.is_empty() {
            DenseMatrix::zeros(0, columns)
        } else {
            DenseMatrix::from_rows(&rows.jacobian)
        };
        AssemblyRowsResult {
            residuals: rows.residuals,
            jacobian,
            owners: rows.owners,
        }
    }

    pub(crate) fn constraint_indices(&self, rows: &[usize], owners: &[usize]) -> Vec<usize> {
        let mut indices: Vec<usize> = rows
            .iter()
            .filter_map(|row| owners.get(*row).copied())
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() && !self.constraints.is_empty() {
            indices.extend(0..self.constraints.len());
        }
        indices
    }

    fn constraint_entities_and_eqs(
        &self,
        constraint: &AssemblyConstraint3,
    ) -> (BTreeSet<usize>, usize, bool) {
        let mut entities = BTreeSet::new();
        let (eq_count, is_ground) = match constraint {
            AssemblyConstraint3::FixedBody3 { body, .. } => {
                entities.insert(*body);
                (6, true)
            }
            AssemblyConstraint3::CoincidentPoint3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (3, false)
            }
            AssemblyConstraint3::Coaxial3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (4, false)
            }
            AssemblyConstraint3::Coplanar3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (3, false)
            }
            AssemblyConstraint3::Distance3 { a, b, .. }
            | AssemblyConstraint3::Angle3 { a, b, .. }
            | AssemblyConstraint3::PerpendicularAxis3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (1, false)
            }
            AssemblyConstraint3::ParallelAxis3 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (2, false)
            }
        };
        (entities, eq_count, is_ground)
    }

    fn bipartite_graph(&self) -> decomp::BipartiteGraph {
        let entity_dofs = vec![6; self.bodies.len()];
        let constraints = self
            .constraints
            .iter()
            .map(|c| {
                let (entities, eq_count, is_ground) = self.constraint_entities_and_eqs(c);
                decomp::ConstraintEdge {
                    entities,
                    eq_count,
                    is_ground,
                }
            })
            .collect();
        decomp::BipartiteGraph {
            entity_dofs,
            constraints,
            rigidity_dof: 6,
        }
    }

    fn extract_subsystem(
        &self,
        values: &[f64],
        constraint_indices: &[usize],
    ) -> (AssemblySystem3, BTreeMap<usize, usize>) {
        let mut body_set = BTreeSet::new();
        for &c_idx in constraint_indices {
            match &self.constraints[c_idx] {
                AssemblyConstraint3::FixedBody3 { body, .. } => {
                    body_set.insert(*body);
                }
                AssemblyConstraint3::CoincidentPoint3 { a, b, .. }
                | AssemblyConstraint3::Coaxial3 { a, b, .. }
                | AssemblyConstraint3::Coplanar3 { a, b, .. }
                | AssemblyConstraint3::Distance3 { a, b, .. }
                | AssemblyConstraint3::Angle3 { a, b, .. }
                | AssemblyConstraint3::ParallelAxis3 { a, b, .. }
                | AssemblyConstraint3::PerpendicularAxis3 { a, b, .. } => {
                    body_set.insert(*a);
                    body_set.insert(*b);
                }
            }
        }

        let mut sub = AssemblySystem3::new();
        let mut b_map = BTreeMap::new();
        for b in body_set {
            let new_id = sub.bodies.len();
            let base = 6 * b;
            sub.bodies.push(RigidBody3::new(
                Point3::new(values[base], values[base + 1], values[base + 2]),
                [values[base + 3], values[base + 4], values[base + 5]],
            ));
            b_map.insert(b, new_id);
        }

        for &c_idx in constraint_indices {
            let remapped = match self.constraints[c_idx].clone() {
                AssemblyConstraint3::FixedBody3 {
                    body,
                    target_origin,
                    target_rotation,
                } => AssemblyConstraint3::FixedBody3 {
                    body: b_map[&body],
                    target_origin,
                    target_rotation,
                },
                AssemblyConstraint3::CoincidentPoint3 {
                    a,
                    local_a,
                    b,
                    local_b,
                } => AssemblyConstraint3::CoincidentPoint3 {
                    a: b_map[&a],
                    local_a,
                    b: b_map[&b],
                    local_b,
                },
                AssemblyConstraint3::Coaxial3 {
                    a,
                    point_a,
                    axis_a,
                    b,
                    point_b,
                    axis_b,
                } => AssemblyConstraint3::Coaxial3 {
                    a: b_map[&a],
                    point_a,
                    axis_a,
                    b: b_map[&b],
                    point_b,
                    axis_b,
                },
                AssemblyConstraint3::Coplanar3 {
                    a,
                    point_a,
                    normal_a,
                    b,
                    point_b,
                    normal_b,
                    offset,
                    aligned,
                } => AssemblyConstraint3::Coplanar3 {
                    a: b_map[&a],
                    point_a,
                    normal_a,
                    b: b_map[&b],
                    point_b,
                    normal_b,
                    offset,
                    aligned,
                },
                AssemblyConstraint3::Distance3 {
                    a,
                    local_a,
                    b,
                    local_b,
                    distance,
                } => AssemblyConstraint3::Distance3 {
                    a: b_map[&a],
                    local_a,
                    b: b_map[&b],
                    local_b,
                    distance,
                },
                AssemblyConstraint3::Angle3 {
                    a,
                    direction_a,
                    b,
                    direction_b,
                    angle,
                } => AssemblyConstraint3::Angle3 {
                    a: b_map[&a],
                    direction_a,
                    b: b_map[&b],
                    direction_b,
                    angle,
                },
                AssemblyConstraint3::ParallelAxis3 {
                    a,
                    direction_a,
                    b,
                    direction_b,
                } => AssemblyConstraint3::ParallelAxis3 {
                    a: b_map[&a],
                    direction_a,
                    b: b_map[&b],
                    direction_b,
                },
                AssemblyConstraint3::PerpendicularAxis3 {
                    a,
                    direction_a,
                    b,
                    direction_b,
                } => AssemblyConstraint3::PerpendicularAxis3 {
                    a: b_map[&a],
                    direction_a,
                    b: b_map[&b],
                    direction_b,
                },
            };
            sub.constraints.push(remapped);
        }

        (sub, b_map)
    }

    fn solve_decomposed_state(&self, values: &mut [f64], options: &SolveOptions) {
        if self.bodies.len() < 8 && self.constraints.len() < 8 {
            return;
        }
        let graph = self.bipartite_graph();
        let components = graph.connected_components();
        let step_options = SolveOptions {
            tolerance: options.tolerance,
            max_iterations: options.max_iterations.min(40),
        };

        for (comp_entities, comp_constraints) in components {
            if comp_constraints.is_empty() {
                continue;
            }
            let plan = graph.build_solve_plan(&comp_entities, &comp_constraints);
            let mut solved = BTreeSet::new();

            for step in plan {
                let (active, anchor_first) = match step {
                    decomp::PlanStep::Cluster {
                        entities,
                        anchor_first,
                    } => (entities, anchor_first),
                    decomp::PlanStep::Frontier { entities } => (entities, false),
                };
                let active_set: BTreeSet<usize> = active.iter().copied().collect();
                let mut sub_constraints = Vec::new();
                for &c_idx in &comp_constraints {
                    let edge = &graph.constraints[c_idx];
                    if edge.entities.iter().any(|e| active_set.contains(e))
                        && edge
                            .entities
                            .iter()
                            .all(|e| active_set.contains(e) || solved.contains(e))
                    {
                        sub_constraints.push(c_idx);
                    }
                }
                if sub_constraints.is_empty() {
                    for &e in &active {
                        solved.insert(e);
                    }
                    continue;
                }

                let (sub, b_map) = self.extract_subsystem(values, &sub_constraints);
                let mut fixed_cols = BTreeSet::new();
                let anchor_node = if anchor_first {
                    active.first().copied()
                } else {
                    None
                };
                for (&orig_b, &sub_b) in &b_map {
                    if !active_set.contains(&orig_b) || anchor_node == Some(orig_b) {
                        for k in 0..6 {
                            fixed_cols.insert(6 * sub_b + k);
                        }
                    }
                }

                let mut sub_state = AssemblyState {
                    values: sub.state(),
                };
                solve(&mut sub_state, step_options, |st| {
                    let mut eval = sub.evaluate_state(st);
                    for row in 0..eval.jacobian.rows() {
                        for &col in &fixed_cols {
                            if col < eval.jacobian.cols() {
                                eval.jacobian.set(row, col, 0.0);
                            }
                        }
                    }
                    (eval.residuals, eval.jacobian)
                });

                for (&orig_b, &sub_b) in &b_map {
                    if active_set.contains(&orig_b) {
                        for k in 0..6 {
                            values[6 * orig_b + k] = sub_state.values[6 * sub_b + k];
                        }
                    }
                }
                for &e in &active {
                    solved.insert(e);
                }
            }
        }
    }

    pub(crate) fn minimal_conflicting_subset(
        &self,
        initial_values: &[f64],
        options: &SolveOptions,
        fallback_rows: &[usize],
        owners: &[usize],
    ) -> Vec<usize> {
        let tolerance = rank_threshold(options.tolerance);
        let graph = self.bipartite_graph();
        let components = graph.connected_components();

        let mut is_consistent = |subset: &[usize]| -> bool {
            if subset.is_empty() {
                return true;
            }
            let (mut sub, _) = self.extract_subsystem(initial_values, subset);
            let mut sub_values = sub.state();
            sub.solve_decomposed_state(&mut sub_values, options);
            let mut sub_state = AssemblyState { values: sub_values };
            solve(&mut sub_state, *options, |st| {
                let eval = sub.evaluate_state(st);
                (eval.residuals, eval.jacobian)
            });
            sub.load_state(&sub_state);
            let eval = sub.evaluate_state(&sub_state);
            norm(&eval.residuals) <= tolerance
        };

        for (_, comp_constraints) in components {
            if comp_constraints.is_empty() {
                continue;
            }
            if !is_consistent(&comp_constraints) {
                let mcs = decomp::quick_xplain(&[], &comp_constraints, &mut is_consistent);
                if !mcs.is_empty() {
                    return mcs;
                }
            }
        }

        self.constraint_indices(fallback_rows, owners)
    }

    /// Solve the assembly and leave the bodies at the solution.
    pub fn solve(&mut self, options: &SolveOptions) -> Result<SolveReport, ConstraintError> {
        self.validate()?;
        let initial_values = self.state();
        let mut values = initial_values.clone();
        self.solve_decomposed_state(&mut values, options);

        let mut state = AssemblyState { values };
        let mut report = {
            let system = &*self;
            solve(&mut state, *options, |state| {
                let evaluation = system.evaluate_state(state);
                (evaluation.residuals, evaluation.jacobian)
            })
        };
        self.load_state(&state);

        let evaluation = self.evaluate_state(&state);
        let tolerance = rank_threshold(options.tolerance);
        let independence = RowIndependence::of(&evaluation.jacobian, tolerance);
        let residual = norm(&evaluation.residuals);
        let dof = evaluation.jacobian.cols().saturating_sub(independence.rank);
        let status = if residual > tolerance {
            let rows = if independence.dependent.is_empty() {
                evaluation
                    .residuals
                    .iter()
                    .enumerate()
                    .filter(|(_, value)| value.abs() > tolerance)
                    .map(|(row, _)| row)
                    .collect::<Vec<_>>()
            } else {
                independence.dependent.clone()
            };
            ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints: self.minimal_conflicting_subset(
                    &initial_values,
                    options,
                    &rows,
                    &evaluation.owners,
                ),
            }
        } else if dof > 0 {
            ConstraintStatus::UnderConstrained { dof }
        } else if !independence.dependent.is_empty() {
            ConstraintStatus::OverConstrained {
                redundant_constraints: self
                    .constraint_indices(&independence.dependent, &evaluation.owners),
            }
        } else {
            ConstraintStatus::WellConstrained
        };

        report.residual = residual;
        report.dof = dof;
        report.rank = independence.rank;
        report.status = status;
        Ok(report)
    }

    /// Drag `body`'s origin toward `target_origin` using multi-step trust-radius continuation.
    pub fn drag_solve(
        &mut self,
        body: BodyId3,
        target_origin: Point3,
        options: &SolveOptions,
    ) -> Result<SolveReport, ConstraintError> {
        self.validate()?;
        self.body(body)?;
        ConstraintError::check_point3("target_origin", target_origin)?;

        let initial_values = self.state();
        let mut state = AssemblyState {
            values: initial_values.clone(),
        };
        let base = 6 * body;
        let system = &*self;
        let mut report = drag_solve_tracked(
            &mut state,
            &[base, base + 1, base + 2],
            &[target_origin.x, target_origin.y, target_origin.z],
            *options,
            |s, idx| s.values[idx],
            |state| {
                let evaluation = system.evaluate_state(state);
                (evaluation.residuals, evaluation.jacobian)
            },
        );
        self.load_state(&state);

        let evaluation = self.evaluate_state(&state);
        let tolerance = rank_threshold(options.tolerance);
        let independence = RowIndependence::of(&evaluation.jacobian, tolerance);
        let residual = norm(&evaluation.residuals);
        let dof = evaluation.jacobian.cols().saturating_sub(independence.rank);
        report.residual = residual;
        report.dof = dof;
        report.rank = independence.rank;
        report.status = if residual > tolerance {
            let rows = if independence.dependent.is_empty() {
                evaluation
                    .residuals
                    .iter()
                    .enumerate()
                    .filter(|(_, value)| value.abs() > tolerance)
                    .map(|(row, _)| row)
                    .collect::<Vec<_>>()
            } else {
                independence.dependent.clone()
            };
            ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints: self.minimal_conflicting_subset(
                    &initial_values,
                    options,
                    &rows,
                    &evaluation.owners,
                ),
            }
        } else if dof > 0 {
            ConstraintStatus::UnderConstrained { dof }
        } else if !independence.dependent.is_empty() {
            ConstraintStatus::OverConstrained {
                redundant_constraints: self
                    .constraint_indices(&independence.dependent, &evaluation.owners),
            }
        } else {
            ConstraintStatus::WellConstrained
        };
        Ok(report)
    }
}
