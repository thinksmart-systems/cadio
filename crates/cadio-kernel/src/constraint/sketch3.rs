//! Pure-Rust constrained 3D sketch solver (`SketchSystem3`).
//!
//! Uses a uniform `3 * P` Euclidean state vector across `Line3D`, 3-point `Arc3D`, and
//! `Spline3D` control points, solved via damped Levenberg-Marquardt (`constraint/solver.rs`)
//! with deterministic QR rank/DOF/redundant/conflicting diagnostics and `quick_xplain`
//! minimal conflict isolation.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Axis3D, Plane, Point3, Sketch3D, Sketch3DConstraint, Sketch3DEntity, Sketch3DEntityId,
    Sketch3DPointId, Sketch3DSolveStatus, Sketch3DSolveSummary,
};

use super::decomp;
use super::sketch3_rows::{ResidualRows3, RowBuilder3};
use super::{
    ConstraintError, ConstraintState, ConstraintStatus, RowIndependence, SolveOptions, SolveReport,
    axpy, norm, rank_threshold, solve,
};

/// Flat `3 * P` Euclidean coordinate state moved by damped Gauss-Newton / LM steps.
#[derive(Clone, Debug, PartialEq)]
struct SketchState3 {
    values: Vec<f64>,
}

impl ConstraintState for SketchState3 {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(
            self.values.len(),
            increment.len(),
            "3D sketch state and increment dimensions differ"
        );
        axpy(1.0, increment, &mut self.values);
    }
}

/// Pure-Rust constrained 3D sketch system: points are the `3 * P` variables, entities
/// reference points, and constraints state geometric relations between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SketchSystem3 {
    pub points: Vec<Point3>,
    pub entities: Vec<Sketch3DEntity>,
    pub constraints: Vec<Sketch3DConstraint>,
}

impl SketchSystem3 {
    /// Construct an empty 3D constraint system.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a dense `SketchSystem3` from a neutral [`cadio_model::Sketch3D`], returning
    /// the solver system alongside deterministic point-ID and entity-ID remapping tables.
    pub fn from_sketch3d(
        sketch: &Sketch3D,
    ) -> Result<(Self, Vec<Sketch3DPointId>, Vec<Sketch3DEntityId>), ConstraintError> {
        sketch.validate().map_err(map_sketch3d_error)?;
        let mut point_ids = Vec::with_capacity(sketch.points.len());
        let mut p_to_dense = BTreeMap::new();
        let mut points = Vec::with_capacity(sketch.points.len());
        for (&orig_id, &pt) in &sketch.points {
            let dense = points.len();
            p_to_dense.insert(orig_id, dense);
            point_ids.push(orig_id);
            points.push(pt);
        }

        let mut entity_ids = Vec::with_capacity(sketch.entities.len());
        let mut e_to_dense = BTreeMap::new();
        let mut entities = Vec::with_capacity(sketch.entities.len());
        for (&orig_id, entity) in &sketch.entities {
            let dense = entities.len();
            e_to_dense.insert(orig_id, dense);
            entity_ids.push(orig_id);
            entities.push(remap_entity(entity, &p_to_dense)?);
        }

        let mut constraints = Vec::with_capacity(sketch.constraints.len());
        for c in &sketch.constraints {
            constraints.push(remap_constraint(c, &p_to_dense, &e_to_dense)?);
        }

        Ok((
            Self {
                points,
                entities,
                constraints,
            },
            point_ids,
            entity_ids,
        ))
    }

    /// Solve a neutral [`cadio_model::Sketch3D`] in place and record its [`Sketch3DSolveSummary`].
    pub fn solve_sketch3d(
        sketch: &mut Sketch3D,
        options: &SolveOptions,
    ) -> Result<SolveReport, ConstraintError> {
        let (mut system, point_ids, _) = Self::from_sketch3d(sketch)?;
        let report = system.solve(options)?;
        for (dense, &orig_id) in point_ids.iter().enumerate() {
            sketch.points.insert(orig_id, system.points[dense]);
        }
        sketch.last_solve = Some(summary_from_report(&report));
        Ok(report)
    }

    /// Convert this dense `SketchSystem3` back into a neutral [`cadio_model::Sketch3D`].
    pub fn to_sketch3d(&self) -> Sketch3D {
        Sketch3D {
            points: self.points.iter().copied().enumerate().collect(),
            entities: self.entities.iter().cloned().enumerate().collect(),
            constraints: self.constraints.clone(),
            last_solve: None,
        }
    }

    /// Add a 3D point variable and return its dense handle.
    pub fn add_point(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
    ) -> Result<Sketch3DPointId, ConstraintError> {
        let x = ConstraintError::check_finite("x", x)?;
        let y = ConstraintError::check_finite("y", y)?;
        let z = ConstraintError::check_finite("z", z)?;
        let id = self.points.len();
        self.points.push(Point3::new(x, y, z));
        Ok(id)
    }

    /// Add a 3D point from a [`Point3`].
    pub fn add_point_value(&mut self, point: Point3) -> Result<Sketch3DPointId, ConstraintError> {
        self.add_point(point.x, point.y, point.z)
    }

    /// Read a solved or current 3D point.
    pub fn point(&self, id: Sketch3DPointId) -> Result<Point3, ConstraintError> {
        let point = *self
            .points
            .get(id)
            .ok_or(ConstraintError::InvalidEntityId { id })?;
        ConstraintError::check_point3("point", point)
    }

    /// Add a `Line3D` entity between two point handles.
    pub fn add_line(
        &mut self,
        start: Sketch3DPointId,
        end: Sketch3DPointId,
    ) -> Result<Sketch3DEntityId, ConstraintError> {
        ConstraintError::check_entity_id(start, self.points.len())?;
        ConstraintError::check_entity_id(end, self.points.len())?;
        if start == end {
            return Err(ConstraintError::InvalidLength { value: 0.0 });
        }
        let id = self.entities.len();
        self.entities.push(Sketch3DEntity::Line3D { start, end });
        Ok(id)
    }

    /// Add a 3-point `Arc3D` entity from `start` through `mid` to `end`.
    pub fn add_arc(
        &mut self,
        start: Sketch3DPointId,
        mid: Sketch3DPointId,
        end: Sketch3DPointId,
    ) -> Result<Sketch3DEntityId, ConstraintError> {
        let p0 = self.point(start)?;
        let pm = self.point(mid)?;
        let p1 = self.point(end)?;
        if start == mid || mid == end || start == end {
            return Err(ConstraintError::InvalidRadius { value: 0.0 });
        }
        cadio_model::compute_arc3d_geometry(p0, pm, p1).map_err(map_sketch3d_error)?;
        let id = self.entities.len();
        self.entities
            .push(Sketch3DEntity::Arc3D { start, mid, end });
        Ok(id)
    }

    /// Add a `Spline3D` entity over ordered control points.
    pub fn add_spline(
        &mut self,
        control_points: Vec<Sketch3DPointId>,
        degree: usize,
        closed: bool,
    ) -> Result<Sketch3DEntityId, ConstraintError> {
        if degree == 0 || control_points.len() <= degree || (closed && control_points.len() < 3) {
            return Err(ConstraintError::InvalidLength { value: 0.0 });
        }
        for &pid in &control_points {
            ConstraintError::check_entity_id(pid, self.points.len())?;
        }
        let id = self.entities.len();
        self.entities.push(Sketch3DEntity::Spline3D {
            control_points,
            degree,
            closed,
        });
        Ok(id)
    }

    /// Add a validated 3D geometric constraint and return its 0-based index.
    pub fn add_constraint(
        &mut self,
        constraint: Sketch3DConstraint,
    ) -> Result<usize, ConstraintError> {
        self.validate_constraint(&constraint)?;
        let idx = self.constraints.len();
        self.constraints.push(constraint);
        Ok(idx)
    }

    /// Convenience constraint helpers matching `SketchSystem2`.
    pub fn fix_point(
        &mut self,
        point: Sketch3DPointId,
        target: Point3,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::Fixed { point, target })
    }

    pub fn coincident(
        &mut self,
        a: Sketch3DPointId,
        b: Sketch3DPointId,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::Coincident { a, b })
    }

    pub fn along_axis(
        &mut self,
        line: Sketch3DEntityId,
        axis: Axis3D,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::AlongAxis { line, axis })
    }

    pub fn distance(
        &mut self,
        a: Sketch3DPointId,
        b: Sketch3DPointId,
        value: f64,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::Distance { a, b, value })
    }

    pub fn parallel(
        &mut self,
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::Parallel { a, b })
    }

    pub fn perpendicular(
        &mut self,
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::Perpendicular { a, b })
    }

    pub fn tangent(
        &mut self,
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
        at: Sketch3DPointId,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::Tangent { a, b, at })
    }

    pub fn equal_length(
        &mut self,
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::EqualLength { a, b })
    }

    pub fn on_plane(
        &mut self,
        point: Sketch3DPointId,
        plane: Plane,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::OnPlane { point, plane })
    }

    pub fn angle(
        &mut self,
        a: Sketch3DEntityId,
        b: Sketch3DEntityId,
        degrees: f64,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(Sketch3DConstraint::Angle { a, b, degrees })
    }

    /// Validate all points, entities, and constraints.
    pub fn validate(&self) -> Result<(), ConstraintError> {
        for &pt in &self.points {
            ConstraintError::check_point3("point", pt)?;
        }
        for entity in &self.entities {
            match entity {
                Sketch3DEntity::Line3D { start, end } => {
                    ConstraintError::check_entity_id(*start, self.points.len())?;
                    ConstraintError::check_entity_id(*end, self.points.len())?;
                    if start == end {
                        return Err(ConstraintError::InvalidLength { value: 0.0 });
                    }
                }
                Sketch3DEntity::Arc3D { start, mid, end } => {
                    ConstraintError::check_entity_id(*start, self.points.len())?;
                    ConstraintError::check_entity_id(*mid, self.points.len())?;
                    ConstraintError::check_entity_id(*end, self.points.len())?;
                    if start == mid || mid == end || start == end {
                        return Err(ConstraintError::InvalidRadius { value: 0.0 });
                    }
                }
                Sketch3DEntity::Spline3D {
                    control_points,
                    degree,
                    closed,
                } => {
                    if *degree == 0
                        || control_points.len() <= *degree
                        || (*closed && control_points.len() < 3)
                    {
                        return Err(ConstraintError::InvalidLength { value: 0.0 });
                    }
                    for &pid in control_points {
                        ConstraintError::check_entity_id(pid, self.points.len())?;
                    }
                }
            }
        }
        for c in &self.constraints {
            self.validate_constraint(c)?;
        }
        Ok(())
    }

    fn validate_constraint(&self, c: &Sketch3DConstraint) -> Result<(), ConstraintError> {
        let model = self.to_sketch3d();
        model.validate_constraint(c).map_err(map_sketch3d_error)
    }

    fn state(&self) -> Vec<f64> {
        let mut values = Vec::with_capacity(self.points.len() * 3);
        for p in &self.points {
            values.push(p.x);
            values.push(p.y);
            values.push(p.z);
        }
        values
    }

    fn load_state(&mut self, values: &[f64]) {
        for (idx, point) in self.points.iter_mut().enumerate() {
            let base = 3 * idx;
            point.x = values[base];
            point.y = values[base + 1];
            point.z = values[base + 2];
        }
    }

    pub(super) fn evaluate_state(&self, state: &[f64]) -> ResidualRows3 {
        let mut builder = RowBuilder3::new(self, state);
        for (owner, constraint) in self.constraints.iter().enumerate() {
            builder.constraint(owner, constraint);
        }
        builder.finish()
    }

    /// Number of scalar Jacobian rows emitted by the current constraints.
    pub fn row_count(&self) -> usize {
        self.evaluate_state(&self.state()).residuals.len()
    }

    fn constraint_indices(&self, rows: &[usize], owners: &[usize]) -> Vec<usize> {
        let mut unique = BTreeSet::new();
        for &row in rows {
            if let Some(&owner) = owners.get(row) {
                unique.insert(owner);
            }
        }
        unique.into_iter().collect()
    }

    fn minimal_conflicting_subset(
        &self,
        initial_values: &[f64],
        options: &SolveOptions,
        fallback_rows: &[usize],
        owners: &[usize],
    ) -> Vec<usize> {
        let tolerance = rank_threshold(options.tolerance);
        let all: Vec<usize> = (0..self.constraints.len()).collect();
        let mut is_consistent = |subset: &[usize]| -> bool {
            if subset.is_empty() {
                return true;
            }
            let sub = SketchSystem3 {
                points: self.points.clone(),
                entities: self.entities.clone(),
                constraints: subset
                    .iter()
                    .map(|&i| self.constraints[i].clone())
                    .collect(),
            };
            let mut state = SketchState3 {
                values: initial_values.to_vec(),
            };
            let sub_opts = SolveOptions {
                tolerance: options.tolerance,
                max_iterations: options.max_iterations.min(80),
            };
            solve(&mut state, sub_opts, |st| {
                let eval = sub.evaluate_state(&st.values);
                (eval.residuals, eval.jacobian)
            });
            let eval = sub.evaluate_state(&state.values);
            norm(&eval.residuals) <= tolerance
        };

        if !all.is_empty() && !is_consistent(&all) {
            let mcs = decomp::quick_xplain(&[], &all, &mut is_consistent);
            if !mcs.is_empty() {
                return mcs;
            }
        }
        self.constraint_indices(fallback_rows, owners)
    }

    /// Solve the 3D sketch with default options (`tolerance = 1e-11`, `max_iterations = 100`).
    pub fn solve_default(&mut self) -> Result<SolveReport, ConstraintError> {
        self.solve(&SolveOptions::default())
    }

    /// Solve the 3D sketch, updating all point coordinates in place and returning exact
    /// residual, iteration count, rank, remaining DOF, and status diagnostics.
    pub fn solve(&mut self, options: &SolveOptions) -> Result<SolveReport, ConstraintError> {
        self.validate()?;
        let initial_values = self.state();
        let mut state = SketchState3 {
            values: initial_values.clone(),
        };
        let mut report = {
            let system = &*self;
            solve(&mut state, *options, |st| {
                let eval = system.evaluate_state(&st.values);
                (eval.residuals, eval.jacobian)
            })
        };
        self.load_state(&state.values);

        let evaluation = self.evaluate_state(&state.values);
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
                    .filter(|(_, val)| val.abs() > tolerance)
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
        } else if !independence.dependent.is_empty() && dof == 0 {
            ConstraintStatus::OverConstrained {
                redundant_constraints: self
                    .constraint_indices(&independence.dependent, &evaluation.owners),
            }
        } else if dof > 0 {
            if !independence.dependent.is_empty() {
                ConstraintStatus::OverConstrained {
                    redundant_constraints: self
                        .constraint_indices(&independence.dependent, &evaluation.owners),
                }
            } else {
                ConstraintStatus::UnderConstrained { dof }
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
}

/// Convert a kernel [`SolveReport`] into a neutral persisted [`Sketch3DSolveSummary`].
pub fn summary_from_report(report: &SolveReport) -> Sketch3DSolveSummary {
    let (status, redundant_constraints, conflicting_constraints) = match &report.status {
        ConstraintStatus::WellConstrained => {
            (Sketch3DSolveStatus::WellConstrained, Vec::new(), Vec::new())
        }
        ConstraintStatus::UnderConstrained { .. } => (
            Sketch3DSolveStatus::UnderConstrained,
            Vec::new(),
            Vec::new(),
        ),
        ConstraintStatus::OverConstrained {
            redundant_constraints,
        } => (
            Sketch3DSolveStatus::OverConstrained,
            redundant_constraints.clone(),
            Vec::new(),
        ),
        ConstraintStatus::Inconsistent {
            conflicting_constraints,
            ..
        } => (
            Sketch3DSolveStatus::Inconsistent,
            Vec::new(),
            conflicting_constraints.clone(),
        ),
    };
    Sketch3DSolveSummary {
        status,
        dof: report.dof,
        rank: report.rank,
        residual: report.residual,
        iterations: report.iterations,
        redundant_constraints,
        conflicting_constraints,
    }
}

fn map_sketch3d_error(err: cadio_model::Sketch3DError) -> ConstraintError {
    match err {
        cadio_model::Sketch3DError::NonFinite { what } => ConstraintError::NonFinite {
            what,
            value: f64::NAN,
        },
        cadio_model::Sketch3DError::UnknownPoint { id }
        | cadio_model::Sketch3DError::UnknownEntity { id } => {
            ConstraintError::InvalidEntityId { id }
        }
        cadio_model::Sketch3DError::DegenerateLine { .. }
        | cadio_model::Sketch3DError::InvalidSpline { .. }
        | cadio_model::Sketch3DError::ZeroAxisDirection
        | cadio_model::Sketch3DError::InvalidPlane => ConstraintError::InvalidLength { value: 0.0 },
        cadio_model::Sketch3DError::CollinearArc => ConstraintError::InvalidRadius { value: 0.0 },
        cadio_model::Sketch3DError::InvalidDistance { value } => {
            ConstraintError::InvalidLength { value }
        }
        cadio_model::Sketch3DError::InvalidAngle { degrees } => ConstraintError::InvalidAngle {
            value: degrees.to_radians(),
        },
        cadio_model::Sketch3DError::InvalidConstraintTarget { .. } => {
            ConstraintError::InvalidEntityId { id: usize::MAX }
        }
    }
}

fn remap_point(
    id: Sketch3DPointId,
    map: &BTreeMap<Sketch3DPointId, Sketch3DPointId>,
) -> Result<Sketch3DPointId, ConstraintError> {
    map.get(&id)
        .copied()
        .ok_or(ConstraintError::InvalidEntityId { id })
}

fn remap_entity_id(
    id: Sketch3DEntityId,
    map: &BTreeMap<Sketch3DEntityId, Sketch3DEntityId>,
) -> Result<Sketch3DEntityId, ConstraintError> {
    map.get(&id)
        .copied()
        .ok_or(ConstraintError::InvalidEntityId { id })
}

fn remap_entity(
    entity: &Sketch3DEntity,
    p_map: &BTreeMap<Sketch3DPointId, Sketch3DPointId>,
) -> Result<Sketch3DEntity, ConstraintError> {
    Ok(match entity {
        Sketch3DEntity::Line3D { start, end } => Sketch3DEntity::Line3D {
            start: remap_point(*start, p_map)?,
            end: remap_point(*end, p_map)?,
        },
        Sketch3DEntity::Arc3D { start, mid, end } => Sketch3DEntity::Arc3D {
            start: remap_point(*start, p_map)?,
            mid: remap_point(*mid, p_map)?,
            end: remap_point(*end, p_map)?,
        },
        Sketch3DEntity::Spline3D {
            control_points,
            degree,
            closed,
        } => Sketch3DEntity::Spline3D {
            control_points: control_points
                .iter()
                .map(|&p| remap_point(p, p_map))
                .collect::<Result<Vec<_>, _>>()?,
            degree: *degree,
            closed: *closed,
        },
    })
}

fn remap_constraint(
    constraint: &Sketch3DConstraint,
    p_map: &BTreeMap<Sketch3DPointId, Sketch3DPointId>,
    e_map: &BTreeMap<Sketch3DEntityId, Sketch3DEntityId>,
) -> Result<Sketch3DConstraint, ConstraintError> {
    Ok(match constraint {
        Sketch3DConstraint::Fixed { point, target } => Sketch3DConstraint::Fixed {
            point: remap_point(*point, p_map)?,
            target: *target,
        },
        Sketch3DConstraint::Coincident { a, b } => Sketch3DConstraint::Coincident {
            a: remap_point(*a, p_map)?,
            b: remap_point(*b, p_map)?,
        },
        Sketch3DConstraint::AlongAxis { line, axis } => Sketch3DConstraint::AlongAxis {
            line: remap_entity_id(*line, e_map)?,
            axis: *axis,
        },
        Sketch3DConstraint::Distance { a, b, value } => Sketch3DConstraint::Distance {
            a: remap_point(*a, p_map)?,
            b: remap_point(*b, p_map)?,
            value: *value,
        },
        Sketch3DConstraint::Parallel { a, b } => Sketch3DConstraint::Parallel {
            a: remap_entity_id(*a, e_map)?,
            b: remap_entity_id(*b, e_map)?,
        },
        Sketch3DConstraint::Perpendicular { a, b } => Sketch3DConstraint::Perpendicular {
            a: remap_entity_id(*a, e_map)?,
            b: remap_entity_id(*b, e_map)?,
        },
        Sketch3DConstraint::Tangent { a, b, at } => Sketch3DConstraint::Tangent {
            a: remap_entity_id(*a, e_map)?,
            b: remap_entity_id(*b, e_map)?,
            at: remap_point(*at, p_map)?,
        },
        Sketch3DConstraint::EqualLength { a, b } => Sketch3DConstraint::EqualLength {
            a: remap_entity_id(*a, e_map)?,
            b: remap_entity_id(*b, e_map)?,
        },
        Sketch3DConstraint::OnPlane { point, plane } => Sketch3DConstraint::OnPlane {
            point: remap_point(*point, p_map)?,
            plane: *plane,
        },
        Sketch3DConstraint::Angle { a, b, degrees } => Sketch3DConstraint::Angle {
            a: remap_entity_id(*a, e_map)?,
            b: remap_entity_id(*b, e_map)?,
            degrees: *degrees,
        },
    })
}
