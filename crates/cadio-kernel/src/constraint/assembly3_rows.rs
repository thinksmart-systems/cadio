use super::assembly3::{AssemblyConstraint3, BodyId3};
pub(super) use super::solver::{multiply_rotation, rotation_increment};
use super::{ConstraintState, DenseMatrix, Point3, Vector3};

pub(crate) struct AssemblyRowsResult {
    pub(crate) residuals: Vec<f64>,
    pub(crate) jacobian: DenseMatrix,
    pub(crate) owners: Vec<usize>,
}

/// The state the assembly solver moves: origins are additive and rotations use exp/log.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AssemblyState {
    pub(crate) values: Vec<f64>,
}

impl ConstraintState for AssemblyState {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(
            self.values.len(),
            increment.len(),
            "assembly state and increment dimensions differ"
        );
        for body in 0..(self.values.len() / 6) {
            let base = 6 * body;
            self.values[base] += increment[base];
            self.values[base + 1] += increment[base + 1];
            self.values[base + 2] += increment[base + 2];

            let delta = rotation_increment(Vector3::new(
                increment[base + 3],
                increment[base + 4],
                increment[base + 5],
            ));
            let current = rotation_increment(Vector3::new(
                self.values[base + 3],
                self.values[base + 4],
                self.values[base + 5],
            ));
            let updated = multiply_rotation(delta, current);
            let next = rotation_vector_from_matrix(updated);
            self.values[base + 3] = next[0];
            self.values[base + 4] = next[1];
            self.values[base + 5] = next[2];
        }
    }
}

/// A world-space vector together with its derivative with respect to every state variable.
#[derive(Clone, Debug)]
struct AssemblyVector {
    value: Vector3,
    columns: Vec<Vector3>,
}

impl AssemblyVector {
    fn zero(size: usize) -> Self {
        Self {
            value: Vector3::ZERO,
            columns: vec![Vector3::ZERO; size],
        }
    }

    fn sub(&self, other: &Self) -> Self {
        Self {
            value: self.value - other.value,
            columns: self
                .columns
                .iter()
                .zip(&other.columns)
                .map(|(left, right)| *left - *right)
                .collect(),
        }
    }

    fn scale(&self, factor: f64) -> Self {
        Self {
            value: self.value * factor,
            columns: self.columns.iter().map(|column| *column * factor).collect(),
        }
    }

    fn dot(&self, other: &Self) -> AssemblyScalar {
        AssemblyScalar {
            value: self.value.dot(other.value),
            columns: self
                .columns
                .iter()
                .zip(&other.columns)
                .map(|(left, right)| left.dot(other.value) + self.value.dot(*right))
                .collect(),
        }
    }

    fn cross(&self, other: &Self) -> Self {
        Self {
            value: self.value.cross(other.value),
            columns: self
                .columns
                .iter()
                .zip(&other.columns)
                .map(|(left, right)| left.cross(other.value) + self.value.cross(*right))
                .collect(),
        }
    }

    fn norm(&self) -> AssemblyScalar {
        let value = self.value.length();
        let columns = if value > 0.0 && value.is_finite() {
            self.columns
                .iter()
                .map(|column| column.dot(self.value) / value)
                .collect()
        } else {
            vec![0.0; self.columns.len()]
        };
        AssemblyScalar { value, columns }
    }

    fn normalized(&self) -> Option<Self> {
        let length = self.value.length();
        if length <= 0.0 || !length.is_finite() {
            return None;
        }
        let inverse = 1.0 / length;
        let inverse_cube = inverse * inverse * inverse;
        Some(Self {
            value: self.value * inverse,
            columns: self
                .columns
                .iter()
                .map(|column| {
                    *column * inverse - self.value * (self.value.dot(*column) * inverse_cube)
                })
                .collect(),
        })
    }
}

#[derive(Clone, Debug)]
struct AssemblyScalar {
    value: f64,
    columns: Vec<f64>,
}

pub(super) struct AssemblyRowBuilder<'a> {
    pub(super) state: &'a AssemblyState,
    pub(super) residuals: Vec<f64>,
    pub(super) jacobian: Vec<Vec<f64>>,
    pub(super) owners: Vec<usize>,
}

impl AssemblyRowBuilder<'_> {
    fn frame(&self, body: BodyId3) -> (Point3, [[f64; 3]; 3]) {
        let base = 6 * body;
        let origin = Point3::new(
            self.state.values[base],
            self.state.values[base + 1],
            self.state.values[base + 2],
        );
        let rotation = rotation_increment(Vector3::new(
            self.state.values[base + 3],
            self.state.values[base + 4],
            self.state.values[base + 5],
        ));
        (origin, rotation)
    }

    fn world_point(&self, body: BodyId3, local: Point3) -> AssemblyVector {
        let (origin, rotation) = self.frame(body);
        let relative = multiply_matrix_vector(rotation, Vector3::from(local));
        let mut columns = vec![Vector3::ZERO; self.state.values.len()];
        let base = 6 * body;
        columns[base] = Vector3::new(1.0, 0.0, 0.0);
        columns[base + 1] = Vector3::new(0.0, 1.0, 0.0);
        columns[base + 2] = Vector3::new(0.0, 0.0, 1.0);
        for axis in 0..3 {
            columns[base + 3 + axis] = axis_vector(axis).cross(relative);
        }
        AssemblyVector {
            value: Vector3::from(origin) + relative,
            columns,
        }
    }

    fn world_direction(&self, body: BodyId3, local: Vector3) -> AssemblyVector {
        let (_, rotation) = self.frame(body);
        let value = multiply_matrix_vector(rotation, local);
        let mut columns = vec![Vector3::ZERO; self.state.values.len()];
        let base = 6 * body;
        for axis in 0..3 {
            columns[base + 3 + axis] = axis_vector(axis).cross(value);
        }
        AssemblyVector { value, columns }
    }

    fn push_vector(&mut self, owner: usize, vector: &AssemblyVector) {
        for component in 0..3 {
            self.push_component(owner, vector, component);
        }
    }

    fn push_component(&mut self, owner: usize, vector: &AssemblyVector, component: usize) {
        self.push_component_with_offset(owner, vector, component, 0.0);
    }

    fn push_component_with_offset(
        &mut self,
        owner: usize,
        vector: &AssemblyVector,
        component: usize,
        offset: f64,
    ) {
        let mut row = vec![0.0; self.state.values.len()];
        for (column, derivative) in vector.columns.iter().enumerate() {
            row[column] = axis_component(*derivative, component);
        }
        self.residuals
            .push(axis_component(vector.value, component) + offset);
        self.jacobian.push(row);
        self.owners.push(owner);
    }

    fn push_scalar(&mut self, owner: usize, scalar: &AssemblyScalar) {
        self.residuals.push(scalar.value);
        self.jacobian.push(scalar.columns.clone());
        self.owners.push(owner);
    }

    fn normalized(&self, vector: AssemblyVector) -> AssemblyVector {
        vector
            .normalized()
            .unwrap_or_else(|| AssemblyVector::zero(self.state.values.len()))
    }

    pub(super) fn constraint(&mut self, owner: usize, constraint: &AssemblyConstraint3) {
        match constraint {
            AssemblyConstraint3::FixedBody3 {
                body,
                target_origin,
                target_rotation,
            } => {
                let (origin, rotation) = self.frame(*body);
                let mut origin_columns = vec![Vector3::ZERO; self.state.values.len()];
                let base = 6 * body;
                origin_columns[base] = Vector3::new(1.0, 0.0, 0.0);
                origin_columns[base + 1] = Vector3::new(0.0, 1.0, 0.0);
                origin_columns[base + 2] = Vector3::new(0.0, 0.0, 1.0);
                let origin_error = AssemblyVector {
                    value: Vector3::from(origin) - Vector3::from(*target_origin),
                    columns: origin_columns,
                };
                self.push_vector(owner, &origin_error);

                let target = rotation_increment(Vector3::new(
                    target_rotation[0],
                    target_rotation[1],
                    target_rotation[2],
                ));
                let error = multiply_rotation(target, transpose_rotation(rotation));
                let error_vector = rotation_vector_from_matrix(error);
                let inverse = right_jacobian_inverse(Vector3::new(
                    error_vector[0],
                    error_vector[1],
                    error_vector[2],
                ));
                let mut columns = vec![Vector3::ZERO; self.state.values.len()];
                for axis in 0..3 {
                    columns[base + 3 + axis] =
                        multiply_matrix_vector(inverse, axis_vector(axis)) * -1.0;
                }
                let rotation_error = AssemblyVector {
                    value: Vector3::new(error_vector[0], error_vector[1], error_vector[2]),
                    columns,
                };
                self.push_vector(owner, &rotation_error);
            }
            AssemblyConstraint3::CoincidentPoint3 {
                a,
                local_a,
                b,
                local_b,
            } => {
                let first = self.world_point(*a, *local_a);
                let second = self.world_point(*b, *local_b);
                let difference = first.sub(&second);
                self.push_vector(owner, &difference);
            }
            AssemblyConstraint3::Coaxial3 {
                a,
                point_a,
                axis_a,
                b,
                point_b,
                axis_b,
            } => {
                let direction_a = self.normalized(self.world_direction(*a, *axis_a));
                let direction_b = self.normalized(self.world_direction(*b, *axis_b));
                let cross = direction_a.cross(&direction_b);
                let dominant = dominant_component(direction_a.value);
                self.push_component(owner, &cross, component_after(dominant, 1));
                self.push_component(owner, &cross, component_after(dominant, 2));

                let point_first = self.world_point(*a, *point_a);
                let point_second = self.world_point(*b, *point_b);
                let offset = point_first.sub(&point_second);
                let offset_cross = offset.cross(&direction_b);
                let dominant = dominant_component(direction_b.value);
                self.push_component(owner, &offset_cross, component_after(dominant, 1));
                self.push_component(owner, &offset_cross, component_after(dominant, 2));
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
                let normal_first = self.normalized(self.world_direction(*a, *normal_a));
                let normal_second = self.normalized(self.world_direction(*b, *normal_b));
                if let Some(aligned) = aligned {
                    let sign = if *aligned { 1.0 } else { -1.0 };
                    let difference = normal_first.sub(&normal_second.scale(sign));
                    let dominant = dominant_component(normal_first.value);
                    let first = component_after(dominant, 1);
                    let second = component_after(dominant, 2);
                    let alignment = normal_first.dot(&normal_second).value * sign;
                    if alignment >= 0.0 {
                        self.push_component(owner, &difference, first);
                        self.push_component(owner, &difference, second);
                    } else {
                        // The antipodal normal is a saddle: the tangent components are zero there.
                        // A positive offset in one component keeps the residual non-zero and its
                        // Jacobian (the derivative of that component) non-zero, so the solver
                        // rotates the body out of the wrong-side root.
                        self.push_component_with_offset(owner, &difference, first, 2.0);
                        self.push_component(owner, &difference, second);
                    }
                } else {
                    let cross = normal_first.cross(&normal_second);
                    let dominant = dominant_component(normal_first.value);
                    self.push_component(owner, &cross, component_after(dominant, 1));
                    self.push_component(owner, &cross, component_after(dominant, 2));
                }

                let point_first = self.world_point(*a, *point_a);
                let point_second = self.world_point(*b, *point_b);
                let difference = point_first.sub(&point_second);
                let projection = difference.dot(&normal_second);
                self.push_scalar(
                    owner,
                    &AssemblyScalar {
                        value: projection.value - offset,
                        columns: projection.columns,
                    },
                );
            }
            AssemblyConstraint3::Distance3 {
                a,
                local_a,
                b,
                local_b,
                distance,
            } => {
                let first = self.world_point(*a, *local_a);
                let second = self.world_point(*b, *local_b);
                let difference = first.sub(&second);
                let length = difference.norm();
                self.push_scalar(
                    owner,
                    &AssemblyScalar {
                        value: length.value - distance,
                        columns: length.columns,
                    },
                );
            }
            AssemblyConstraint3::Angle3 {
                a,
                direction_a,
                b,
                direction_b,
                angle,
            } => {
                let first = self.normalized(self.world_direction(*a, *direction_a));
                let second = self.normalized(self.world_direction(*b, *direction_b));
                let cross = first.cross(&second);
                let cross_norm = cross.norm();
                let dot = first.dot(&second);
                let value = cross_norm.value.atan2(dot.value);
                let denominator = cross_norm.value * cross_norm.value + dot.value * dot.value;
                let mut columns = vec![0.0; dot.columns.len()];
                if cross_norm.value > 1e-12 {
                    for (column, (cross_derivative, dot_derivative)) in
                        cross_norm.columns.iter().zip(&dot.columns).enumerate()
                    {
                        columns[column] = (dot.value * cross_derivative
                            - cross_norm.value * dot_derivative)
                            / denominator;
                    }
                } else {
                    let residual = value - angle;
                    if residual.abs() > 1e-12 {
                        let direction = first
                            .value
                            .normalized()
                            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
                        let tangent = orthogonal_unit(direction);
                        let sign = if value <= *angle { 1.0 } else { -1.0 };
                        let base_a = 6 * *a;
                        let base_b = 6 * *b;
                        if *a == *b {
                            for axis in 0..3 {
                                columns[base_a + 3 + axis] = sign * axis_component(tangent, axis);
                            }
                        } else {
                            for axis in 0..3 {
                                let component = 0.5 * sign * axis_component(tangent, axis);
                                columns[base_a + 3 + axis] = component;
                                columns[base_b + 3 + axis] = -component;
                            }
                        }
                    }
                }
                self.push_scalar(
                    owner,
                    &AssemblyScalar {
                        value: value - angle,
                        columns,
                    },
                );
            }
            AssemblyConstraint3::ParallelAxis3 {
                a,
                direction_a,
                b,
                direction_b,
            } => {
                let first = self.normalized(self.world_direction(*a, *direction_a));
                let second = self.normalized(self.world_direction(*b, *direction_b));
                let cross = first.cross(&second);
                let dominant = dominant_component(first.value);
                self.push_component(owner, &cross, component_after(dominant, 1));
                self.push_component(owner, &cross, component_after(dominant, 2));
            }
            AssemblyConstraint3::PerpendicularAxis3 {
                a,
                direction_a,
                b,
                direction_b,
            } => {
                let first = self.normalized(self.world_direction(*a, *direction_a));
                let second = self.normalized(self.world_direction(*b, *direction_b));
                let dot = first.dot(&second);
                self.push_scalar(owner, &dot);
            }
        }
    }
}

pub(super) fn axis_vector(index: usize) -> Vector3 {
    match index {
        0 => Vector3::new(1.0, 0.0, 0.0),
        1 => Vector3::new(0.0, 1.0, 0.0),
        _ => Vector3::new(0.0, 0.0, 1.0),
    }
}

pub(super) fn axis_component(vector: Vector3, component: usize) -> f64 {
    match component {
        0 => vector.x,
        1 => vector.y,
        _ => vector.z,
    }
}

pub(super) fn component_after(component: usize, offset: usize) -> usize {
    (component + offset) % 3
}

pub(super) fn dominant_component(vector: Vector3) -> usize {
    let components = [vector.x.abs(), vector.y.abs(), vector.z.abs()];
    let mut dominant = 0;
    for index in 1..3 {
        if components[index] > components[dominant] {
            dominant = index;
        }
    }
    dominant
}

/// A deterministic unit vector perpendicular to `vector`.
pub(super) fn orthogonal_unit(vector: Vector3) -> Vector3 {
    let components = [vector.x.abs(), vector.y.abs(), vector.z.abs()];
    let mut least = 0;
    for index in 1..3 {
        if components[index] < components[least] {
            least = index;
        }
    }
    let reference = axis_vector((least + 1) % 3);
    vector
        .cross(reference)
        .normalized()
        .unwrap_or_else(|| axis_vector((least + 2) % 3))
}

pub(super) fn multiply_matrix_vector(matrix: [[f64; 3]; 3], vector: Vector3) -> Vector3 {
    Vector3::new(
        matrix[0][0] * vector.x + matrix[0][1] * vector.y + matrix[0][2] * vector.z,
        matrix[1][0] * vector.x + matrix[1][1] * vector.y + matrix[1][2] * vector.z,
        matrix[2][0] * vector.x + matrix[2][1] * vector.y + matrix[2][2] * vector.z,
    )
}

pub(super) fn transpose_rotation(matrix: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    [
        [matrix[0][0], matrix[1][0], matrix[2][0]],
        [matrix[0][1], matrix[1][1], matrix[2][1]],
        [matrix[0][2], matrix[1][2], matrix[2][2]],
    ]
}

pub(super) fn skew_matrix(vector: Vector3) -> [[f64; 3]; 3] {
    [
        [0.0, -vector.z, vector.y],
        [vector.z, 0.0, -vector.x],
        [-vector.y, vector.x, 0.0],
    ]
}

pub(super) fn right_jacobian_inverse(vector: Vector3) -> [[f64; 3]; 3] {
    let theta = vector.length();
    let skew = skew_matrix(vector);
    let squared = multiply_rotation(skew, skew);
    let coefficient = if theta < 1e-8 {
        1.0 / 12.0
    } else {
        let half = 0.5 * theta;
        (1.0 - half / half.tan()) / (theta * theta)
    };
    let mut inverse = [[0.0; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            inverse[row][column] = (if row == column { 1.0 } else { 0.0 })
                + 0.5 * skew[row][column]
                + coefficient * squared[row][column];
        }
    }
    inverse
}

/// The rotation vector of a rotation matrix, by the SO(3) logarithm.
pub(super) fn rotation_vector_from_matrix(matrix: [[f64; 3]; 3]) -> [f64; 3] {
    let trace = matrix[0][0] + matrix[1][1] + matrix[2][2];
    let cosine = ((trace - 1.0) * 0.5).clamp(-1.0, 1.0);
    let skew = Vector3::new(
        matrix[2][1] - matrix[1][2],
        matrix[0][2] - matrix[2][0],
        matrix[1][0] - matrix[0][1],
    );
    let sine = 0.5 * skew.length();
    let angle = sine.atan2(cosine);

    if angle < 1e-10 {
        return [0.5 * skew.x, 0.5 * skew.y, 0.5 * skew.z];
    }

    if std::f64::consts::PI - angle < 1e-6 {
        let xx = ((matrix[0][0] + 1.0) * 0.5).max(0.0);
        let yy = ((matrix[1][1] + 1.0) * 0.5).max(0.0);
        let zz = ((matrix[2][2] + 1.0) * 0.5).max(0.0);
        let mut axis = if xx >= yy && xx >= zz {
            let x = xx.sqrt();
            if x <= 1e-12 {
                Vector3::new(1.0, 0.0, 0.0)
            } else {
                Vector3::new(
                    x,
                    (matrix[0][1] + matrix[1][0]) / (4.0 * x),
                    (matrix[0][2] + matrix[2][0]) / (4.0 * x),
                )
            }
        } else if yy >= zz {
            let y = yy.sqrt();
            if y <= 1e-12 {
                Vector3::new(0.0, 1.0, 0.0)
            } else {
                Vector3::new(
                    (matrix[0][1] + matrix[1][0]) / (4.0 * y),
                    y,
                    (matrix[1][2] + matrix[2][1]) / (4.0 * y),
                )
            }
        } else {
            let z = zz.sqrt();
            if z <= 1e-12 {
                Vector3::new(0.0, 0.0, 1.0)
            } else {
                Vector3::new(
                    (matrix[0][2] + matrix[2][0]) / (4.0 * z),
                    (matrix[1][2] + matrix[2][1]) / (4.0 * z),
                    z,
                )
            }
        };
        if skew.dot(axis) < 0.0 {
            axis = axis * -1.0;
        }
        let axis = axis.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        return [axis.x * angle, axis.y * angle, axis.z * angle];
    }

    let scale = 2.0 * angle.sin();
    [
        (matrix[2][1] - matrix[1][2]) / scale * angle,
        (matrix[0][2] - matrix[2][0]) / scale * angle,
        (matrix[1][0] - matrix[0][1]) / scale * angle,
    ]
}
