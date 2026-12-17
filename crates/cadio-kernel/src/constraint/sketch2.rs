use std::collections::{BTreeMap, BTreeSet};

use super::decomp;
use super::sketch2_rows::{ResidualRows, RowBuilder};
use super::solver::drag_solve_tracked;
use super::{
    ConstraintError, ConstraintState, ConstraintStatus, DenseMatrix, Point2, RowIndependence,
    SolveOptions, SolveReport, axpy, norm, rank_threshold, solve,
};

/// A handle to a point in a [`SketchSystem2`].
pub type PointId2 = usize;
/// A handle to a point in a [`SketchSystem2`].
pub type SketchPointId = PointId2;
/// A handle to a circle in a [`SketchSystem2`].
pub type CircleId2 = usize;
/// A handle to a line in a [`SketchSystem2`].
pub type LineId2 = usize;
/// Another name for [`PointId2`].
pub type Point2Id = PointId2;
/// Another name for [`CircleId2`].
pub type Circle2Id = CircleId2;
/// Another name for [`LineId2`].
pub type Line2Id = LineId2;
/// Another name for [`CircleId2`].
pub type SketchCircleId = CircleId2;
/// Another name for [`LineId2`].
pub type SketchLineId = LineId2;

/// A circle stored by centre and radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle2 {
    pub cx: f64,
    pub cy: f64,
    pub r: f64,
}

impl Circle2 {
    pub const fn new(cx: f64, cy: f64, r: f64) -> Self {
        Self { cx, cy, r }
    }

    pub fn center(self) -> Point2 {
        Point2::new(self.cx, self.cy)
    }

    pub fn radius(self) -> f64 {
        self.r
    }
}

/// A line between two point handles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line2 {
    pub a: PointId2,
    pub b: PointId2,
}

impl Line2 {
    pub const fn new(a: PointId2, b: PointId2) -> Self {
        Self { a, b }
    }

    pub fn endpoints(self) -> (PointId2, PointId2) {
        (self.a, self.b)
    }
}

/// One of the sixteen planar sketch relations.
#[derive(Clone, Debug, PartialEq)]
pub enum SketchConstraint2 {
    FixedPoint2 {
        point: PointId2,
        target: Point2,
    },
    Coincident2 {
        a: PointId2,
        b: PointId2,
    },
    Distance2 {
        a: PointId2,
        b: PointId2,
        distance: f64,
    },
    Horizontal {
        line: LineId2,
    },
    Vertical {
        line: LineId2,
    },
    Parallel2 {
        a: LineId2,
        b: LineId2,
    },
    Perpendicular2 {
        a: LineId2,
        b: LineId2,
    },
    Angle2 {
        a: LineId2,
        b: LineId2,
        angle: f64,
    },
    PointOnLine2 {
        point: PointId2,
        line: LineId2,
    },
    PointOnCircle2 {
        point: PointId2,
        circle: CircleId2,
    },
    TangentLineCircle2 {
        line: LineId2,
        circle: CircleId2,
    },
    TangentCircleCircle2 {
        a: CircleId2,
        b: CircleId2,
    },
    EqualLength2 {
        a: LineId2,
        b: LineId2,
    },
    EqualRadius2 {
        a: CircleId2,
        b: CircleId2,
    },
    Midpoint2 {
        point: PointId2,
        line: LineId2,
    },
    Symmetric2 {
        a: PointId2,
        b: PointId2,
        line: LineId2,
    },
}

/// Another name for [`SketchConstraint2`].
pub type Constraint2 = SketchConstraint2;
/// Another name for [`SketchConstraint2`].
pub type SketchConstraint2Kind = SketchConstraint2;

impl SketchConstraint2 {
    pub fn fixed_point(point: PointId2, target: Point2) -> Self {
        Self::FixedPoint2 { point, target }
    }

    pub fn coincident(a: PointId2, b: PointId2) -> Self {
        Self::Coincident2 { a, b }
    }

    pub fn distance(a: PointId2, b: PointId2, distance: f64) -> Self {
        Self::Distance2 { a, b, distance }
    }

    pub fn horizontal(line: LineId2) -> Self {
        Self::Horizontal { line }
    }

    pub fn vertical(line: LineId2) -> Self {
        Self::Vertical { line }
    }

    pub fn parallel(a: LineId2, b: LineId2) -> Self {
        Self::Parallel2 { a, b }
    }

    pub fn perpendicular(a: LineId2, b: LineId2) -> Self {
        Self::Perpendicular2 { a, b }
    }

    pub fn angle(a: LineId2, b: LineId2, angle: f64) -> Self {
        Self::Angle2 { a, b, angle }
    }

    pub fn point_on_line(point: PointId2, line: LineId2) -> Self {
        Self::PointOnLine2 { point, line }
    }

    pub fn point_on_circle(point: PointId2, circle: CircleId2) -> Self {
        Self::PointOnCircle2 { point, circle }
    }

    pub fn tangent_line_circle(line: LineId2, circle: CircleId2) -> Self {
        Self::TangentLineCircle2 { line, circle }
    }

    pub fn tangent_circle_circle(a: CircleId2, b: CircleId2) -> Self {
        Self::TangentCircleCircle2 { a, b }
    }

    pub fn equal_length(a: LineId2, b: LineId2) -> Self {
        Self::EqualLength2 { a, b }
    }

    pub fn equal_radius(a: CircleId2, b: CircleId2) -> Self {
        Self::EqualRadius2 { a, b }
    }

    pub fn midpoint(point: PointId2, line: LineId2) -> Self {
        Self::Midpoint2 { point, line }
    }

    pub fn symmetric(a: PointId2, b: PointId2, line: LineId2) -> Self {
        Self::Symmetric2 { a, b, line }
    }
}

/// A planar sketch: points and circles are the variables, lines refer to points, and
/// constraints state the relations between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SketchSystem2 {
    pub points: Vec<Point2>,
    pub circles: Vec<Circle2>,
    pub lines: Vec<Line2>,
    pub constraints: Vec<SketchConstraint2>,
}

/// The planar state the solver moves, keeping every circle radius positive.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SketchState {
    pub(super) values: Vec<f64>,
    pub(super) point_count: usize,
}

impl ConstraintState for SketchState {
    fn apply_increment(&mut self, increment: &[f64]) {
        assert_eq!(
            self.values.len(),
            increment.len(),
            "sketch state and increment dimensions differ"
        );
        axpy(1.0, increment, &mut self.values);
        let base = 2 * self.point_count;
        for radius in (base + 2..self.values.len()).step_by(3) {
            if !self.values[radius].is_finite() || self.values[radius] <= 0.0 {
                self.values[radius] = f64::MIN_POSITIVE;
            }
        }
    }
}

impl SketchSystem2 {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_point(&mut self, x: f64, y: f64) -> Result<PointId2, ConstraintError> {
        let x = ConstraintError::check_finite("x", x)?;
        let y = ConstraintError::check_finite("y", y)?;
        let id = self.points.len();
        self.points.push(Point2::new(x, y));
        Ok(id)
    }

    pub fn add_point_value(&mut self, point: Point2) -> Result<PointId2, ConstraintError> {
        self.add_point(point.x, point.y)
    }

    pub fn point(&self, id: PointId2) -> Result<Point2, ConstraintError> {
        let point = *self
            .points
            .get(id)
            .ok_or(ConstraintError::InvalidEntityId { id })?;
        ConstraintError::check_finite("point x", point.x)?;
        ConstraintError::check_finite("point y", point.y)?;
        Ok(point)
    }

    pub fn point_opt(&self, id: PointId2) -> Option<Point2> {
        self.point(id).ok()
    }

    pub fn get_point(&self, id: PointId2) -> Result<Point2, ConstraintError> {
        self.point(id)
    }

    pub fn points(&self) -> &[Point2] {
        &self.points
    }

    pub fn set_point(&mut self, id: PointId2, point: Point2) -> Result<(), ConstraintError> {
        self.point(id)?;
        ConstraintError::check_finite("point x", point.x)?;
        ConstraintError::check_finite("point y", point.y)?;
        self.points[id] = point;
        Ok(())
    }

    pub fn set_point_xy(&mut self, id: PointId2, x: f64, y: f64) -> Result<(), ConstraintError> {
        self.set_point(id, Point2::new(x, y))
    }

    pub fn add_circle(&mut self, cx: f64, cy: f64, r: f64) -> Result<CircleId2, ConstraintError> {
        let cx = ConstraintError::check_finite("circle centre x", cx)?;
        let cy = ConstraintError::check_finite("circle centre y", cy)?;
        let r = ConstraintError::check_radius(r)?;
        let id = self.circles.len();
        self.circles.push(Circle2::new(cx, cy, r));
        Ok(id)
    }

    pub fn add_circle_at(
        &mut self,
        center: Point2,
        radius: f64,
    ) -> Result<CircleId2, ConstraintError> {
        self.add_circle(center.x, center.y, radius)
    }

    pub fn circle(&self, id: CircleId2) -> Result<Circle2, ConstraintError> {
        let circle = *self
            .circles
            .get(id)
            .ok_or(ConstraintError::InvalidEntityId { id })?;
        ConstraintError::check_finite("circle centre x", circle.cx)?;
        ConstraintError::check_finite("circle centre y", circle.cy)?;
        ConstraintError::check_radius(circle.r)?;
        Ok(circle)
    }

    pub fn circle_opt(&self, id: CircleId2) -> Option<Circle2> {
        self.circle(id).ok()
    }

    pub fn get_circle(&self, id: CircleId2) -> Result<Circle2, ConstraintError> {
        self.circle(id)
    }

    pub fn circle_center(&self, id: CircleId2) -> Result<Point2, ConstraintError> {
        Ok(self.circle(id)?.center())
    }

    pub fn circle_radius(&self, id: CircleId2) -> Result<f64, ConstraintError> {
        Ok(self.circle(id)?.radius())
    }

    pub fn circle_center_radius(&self, id: CircleId2) -> Result<(Point2, f64), ConstraintError> {
        let circle = self.circle(id)?;
        Ok((circle.center(), circle.radius()))
    }

    pub fn circles(&self) -> &[Circle2] {
        &self.circles
    }

    pub fn set_circle(&mut self, id: CircleId2, circle: Circle2) -> Result<(), ConstraintError> {
        self.circle(id)?;
        ConstraintError::check_finite("circle centre x", circle.cx)?;
        ConstraintError::check_finite("circle centre y", circle.cy)?;
        ConstraintError::check_radius(circle.r)?;
        self.circles[id] = circle;
        Ok(())
    }

    pub fn add_line(&mut self, a: PointId2, b: PointId2) -> Result<LineId2, ConstraintError> {
        self.point(a)?;
        self.point(b)?;
        let id = self.lines.len();
        self.lines.push(Line2::new(a, b));
        Ok(id)
    }

    pub fn line(&self, id: LineId2) -> Result<Line2, ConstraintError> {
        let line = *self
            .lines
            .get(id)
            .ok_or(ConstraintError::InvalidEntityId { id })?;
        self.point(line.a)?;
        self.point(line.b)?;
        Ok(line)
    }

    pub fn line_endpoints(&self, id: LineId2) -> Result<(PointId2, PointId2), ConstraintError> {
        Ok(self.line(id)?.endpoints())
    }

    pub fn get_line(&self, id: LineId2) -> Result<Line2, ConstraintError> {
        self.line(id)
    }

    pub fn lines(&self) -> &[Line2] {
        &self.lines
    }

    pub fn add_constraint(
        &mut self,
        constraint: SketchConstraint2,
    ) -> Result<usize, ConstraintError> {
        self.validate_constraint(&constraint)?;
        let index = self.constraints.len();
        self.constraints.push(constraint);
        Ok(index)
    }

    pub fn constrain(&mut self, constraint: SketchConstraint2) -> Result<usize, ConstraintError> {
        self.add_constraint(constraint)
    }

    pub fn constraints(&self) -> &[SketchConstraint2] {
        &self.constraints
    }

    pub fn clear_constraints(&mut self) {
        self.constraints.clear();
    }

    pub fn fixed_point(
        &mut self,
        point: PointId2,
        target: Point2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::fixed_point(point, target))
    }

    pub fn coincident(&mut self, a: PointId2, b: PointId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::coincident(a, b))
    }

    pub fn distance(
        &mut self,
        a: PointId2,
        b: PointId2,
        distance: f64,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::distance(a, b, distance))
    }

    pub fn horizontal(&mut self, line: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::horizontal(line))
    }

    pub fn vertical(&mut self, line: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::vertical(line))
    }

    pub fn parallel(&mut self, a: LineId2, b: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::parallel(a, b))
    }

    pub fn perpendicular(&mut self, a: LineId2, b: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::perpendicular(a, b))
    }

    pub fn angle(&mut self, a: LineId2, b: LineId2, angle: f64) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::angle(a, b, angle))
    }

    pub fn point_on_line(
        &mut self,
        point: PointId2,
        line: LineId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::point_on_line(point, line))
    }

    pub fn point_on_circle(
        &mut self,
        point: PointId2,
        circle: CircleId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::point_on_circle(point, circle))
    }

    pub fn tangent_line_circle(
        &mut self,
        line: LineId2,
        circle: CircleId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::tangent_line_circle(line, circle))
    }

    pub fn tangent_circle_circle(
        &mut self,
        a: CircleId2,
        b: CircleId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::tangent_circle_circle(a, b))
    }

    pub fn equal_length(&mut self, a: LineId2, b: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::equal_length(a, b))
    }

    pub fn equal_radius(&mut self, a: CircleId2, b: CircleId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::equal_radius(a, b))
    }

    pub fn midpoint(&mut self, point: PointId2, line: LineId2) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::midpoint(point, line))
    }

    pub fn symmetric(
        &mut self,
        a: PointId2,
        b: PointId2,
        line: LineId2,
    ) -> Result<usize, ConstraintError> {
        self.add_constraint(SketchConstraint2::symmetric(a, b, line))
    }

    fn validate(&self) -> Result<(), ConstraintError> {
        for point in &self.points {
            ConstraintError::check_finite("point x", point.x)?;
            ConstraintError::check_finite("point y", point.y)?;
        }
        for circle in &self.circles {
            ConstraintError::check_finite("circle centre x", circle.cx)?;
            ConstraintError::check_finite("circle centre y", circle.cy)?;
            ConstraintError::check_radius(circle.r)?;
        }
        for line in &self.lines {
            self.point(line.a)?;
            self.point(line.b)?;
        }
        for constraint in &self.constraints {
            self.validate_constraint(constraint)?;
        }
        Ok(())
    }

    fn validate_constraint(&self, constraint: &SketchConstraint2) -> Result<(), ConstraintError> {
        match constraint {
            SketchConstraint2::FixedPoint2 { point, target } => {
                self.point(*point)?;
                ConstraintError::check_finite("target x", target.x)?;
                ConstraintError::check_finite("target y", target.y)?;
            }
            SketchConstraint2::Coincident2 { a, b } => {
                self.point(*a)?;
                self.point(*b)?;
            }
            SketchConstraint2::Distance2 { a, b, distance } => {
                self.point(*a)?;
                self.point(*b)?;
                ConstraintError::check_length(*distance)?;
            }
            SketchConstraint2::Horizontal { line } => {
                self.line(*line)?;
            }
            SketchConstraint2::Vertical { line } => {
                self.line(*line)?;
            }
            SketchConstraint2::Parallel2 { a, b }
            | SketchConstraint2::Perpendicular2 { a, b }
            | SketchConstraint2::EqualLength2 { a, b } => {
                self.line(*a)?;
                self.line(*b)?;
            }
            SketchConstraint2::Angle2 { a, b, angle } => {
                self.line(*a)?;
                self.line(*b)?;
                ConstraintError::check_angle(*angle)?;
            }
            SketchConstraint2::PointOnLine2 { point, line } => {
                self.point(*point)?;
                self.line(*line)?;
            }
            SketchConstraint2::PointOnCircle2 { point, circle } => {
                self.point(*point)?;
                self.circle(*circle)?;
            }
            SketchConstraint2::TangentLineCircle2 { line, circle } => {
                self.line(*line)?;
                self.circle(*circle)?;
            }
            SketchConstraint2::TangentCircleCircle2 { a, b } => {
                self.circle(*a)?;
                self.circle(*b)?;
            }
            SketchConstraint2::EqualRadius2 { a, b } => {
                self.circle(*a)?;
                self.circle(*b)?;
            }
            SketchConstraint2::Midpoint2 { point, line } => {
                self.point(*point)?;
                self.line(*line)?;
            }
            SketchConstraint2::Symmetric2 { a, b, line } => {
                self.point(*a)?;
                self.point(*b)?;
                self.line(*line)?;
            }
        }
        Ok(())
    }

    pub(super) fn state(&self) -> Vec<f64> {
        let mut state = Vec::with_capacity(2 * self.points.len() + 3 * self.circles.len());
        for point in &self.points {
            state.push(point.x);
            state.push(point.y);
        }
        for circle in &self.circles {
            state.push(circle.cx);
            state.push(circle.cy);
            state.push(circle.r);
        }
        state
    }

    fn load_state(&mut self, state: &[f64]) {
        for (id, point) in self.points.iter_mut().enumerate() {
            point.x = state[2 * id];
            point.y = state[2 * id + 1];
        }
        let base = 2 * self.points.len();
        for (id, circle) in self.circles.iter_mut().enumerate() {
            circle.cx = state[base + 3 * id];
            circle.cy = state[base + 3 * id + 1];
            circle.r = state[base + 3 * id + 2];
        }
    }

    pub(super) fn evaluate_state(&self, state: &[f64]) -> ResidualRows {
        let mut rows = RowBuilder {
            system: self,
            state,
            residuals: Vec::new(),
            jacobian: Vec::new(),
            owners: Vec::new(),
        };
        for (owner, constraint) in self.constraints.iter().enumerate() {
            rows.constraint(owner, constraint);
        }
        let jacobian = if rows.jacobian.is_empty() {
            DenseMatrix::zeros(0, state.len())
        } else {
            DenseMatrix::from_rows(&rows.jacobian)
        };
        ResidualRows {
            residuals: rows.residuals,
            jacobian,
            owners: rows.owners,
        }
    }

    fn constraint_indices(&self, rows: &[usize], owners: &[usize]) -> Vec<usize> {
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
        constraint: &SketchConstraint2,
    ) -> (BTreeSet<usize>, usize, bool) {
        let p_count = self.points.len();
        let mut entities = BTreeSet::new();
        let add_line = |line_id: LineId2, set: &mut BTreeSet<usize>| {
            let line = self.lines[line_id];
            set.insert(line.a);
            set.insert(line.b);
        };
        let (eq_count, is_ground) = match constraint {
            SketchConstraint2::FixedPoint2 { point, .. } => {
                entities.insert(*point);
                (2, true)
            }
            SketchConstraint2::Coincident2 { a, b } => {
                entities.insert(*a);
                entities.insert(*b);
                (2, false)
            }
            SketchConstraint2::Distance2 { a, b, .. } => {
                entities.insert(*a);
                entities.insert(*b);
                (1, false)
            }
            SketchConstraint2::Horizontal { line } | SketchConstraint2::Vertical { line } => {
                add_line(*line, &mut entities);
                (1, false)
            }
            SketchConstraint2::Parallel2 { a, b }
            | SketchConstraint2::Perpendicular2 { a, b }
            | SketchConstraint2::Angle2 { a, b, .. }
            | SketchConstraint2::EqualLength2 { a, b } => {
                add_line(*a, &mut entities);
                add_line(*b, &mut entities);
                (1, false)
            }
            SketchConstraint2::PointOnLine2 { point, line } => {
                entities.insert(*point);
                add_line(*line, &mut entities);
                (1, false)
            }
            SketchConstraint2::PointOnCircle2 { point, circle } => {
                entities.insert(*point);
                entities.insert(p_count + *circle);
                (1, false)
            }
            SketchConstraint2::TangentLineCircle2 { line, circle } => {
                add_line(*line, &mut entities);
                entities.insert(p_count + *circle);
                (1, false)
            }
            SketchConstraint2::TangentCircleCircle2 { a, b }
            | SketchConstraint2::EqualRadius2 { a, b } => {
                entities.insert(p_count + *a);
                entities.insert(p_count + *b);
                (1, false)
            }
            SketchConstraint2::Midpoint2 { point, line } => {
                entities.insert(*point);
                add_line(*line, &mut entities);
                (2, false)
            }
            SketchConstraint2::Symmetric2 { a, b, line } => {
                entities.insert(*a);
                entities.insert(*b);
                add_line(*line, &mut entities);
                (2, false)
            }
        };
        (entities, eq_count, is_ground)
    }

    fn bipartite_graph(&self) -> decomp::BipartiteGraph {
        let mut entity_dofs = vec![2; self.points.len()];
        entity_dofs.resize(self.points.len() + self.circles.len(), 3);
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
            rigidity_dof: 3,
        }
    }

    fn extract_subsystem(
        &self,
        values: &[f64],
        constraint_indices: &[usize],
    ) -> (
        SketchSystem2,
        BTreeMap<usize, usize>,
        BTreeMap<usize, usize>,
    ) {
        let mut point_set = BTreeSet::new();
        let mut circle_set = BTreeSet::new();
        let mut line_set = BTreeSet::new();

        for &c_idx in constraint_indices {
            match &self.constraints[c_idx] {
                SketchConstraint2::FixedPoint2 { point, .. } => {
                    point_set.insert(*point);
                }
                SketchConstraint2::Coincident2 { a, b }
                | SketchConstraint2::Distance2 { a, b, .. } => {
                    point_set.insert(*a);
                    point_set.insert(*b);
                }
                SketchConstraint2::Horizontal { line } | SketchConstraint2::Vertical { line } => {
                    line_set.insert(*line);
                }
                SketchConstraint2::Parallel2 { a, b }
                | SketchConstraint2::Perpendicular2 { a, b }
                | SketchConstraint2::Angle2 { a, b, .. }
                | SketchConstraint2::EqualLength2 { a, b } => {
                    line_set.insert(*a);
                    line_set.insert(*b);
                }
                SketchConstraint2::PointOnLine2 { point, line }
                | SketchConstraint2::Midpoint2 { point, line } => {
                    point_set.insert(*point);
                    line_set.insert(*line);
                }
                SketchConstraint2::PointOnCircle2 { point, circle } => {
                    point_set.insert(*point);
                    circle_set.insert(*circle);
                }
                SketchConstraint2::TangentLineCircle2 { line, circle } => {
                    line_set.insert(*line);
                    circle_set.insert(*circle);
                }
                SketchConstraint2::TangentCircleCircle2 { a, b }
                | SketchConstraint2::EqualRadius2 { a, b } => {
                    circle_set.insert(*a);
                    circle_set.insert(*b);
                }
                SketchConstraint2::Symmetric2 { a, b, line } => {
                    point_set.insert(*a);
                    point_set.insert(*b);
                    line_set.insert(*line);
                }
            }
        }
        for &l_id in &line_set {
            let line = self.lines[l_id];
            point_set.insert(line.a);
            point_set.insert(line.b);
        }

        let mut sub = SketchSystem2::new();
        let mut p_map = BTreeMap::new();
        for p in point_set {
            let new_id = sub.points.len();
            sub.points
                .push(Point2::new(values[2 * p], values[2 * p + 1]));
            p_map.insert(p, new_id);
        }
        let base = 2 * self.points.len();
        let mut c_map = BTreeMap::new();
        for c in circle_set {
            let new_id = sub.circles.len();
            sub.circles.push(Circle2::new(
                values[base + 3 * c],
                values[base + 3 * c + 1],
                values[base + 3 * c + 2],
            ));
            c_map.insert(c, new_id);
        }
        let mut l_map = BTreeMap::new();
        for l in line_set {
            let line = self.lines[l];
            let new_id = sub.lines.len();
            sub.lines.push(Line2 {
                a: p_map[&line.a],
                b: p_map[&line.b],
            });
            l_map.insert(l, new_id);
        }

        for &c_idx in constraint_indices {
            let remapped = match self.constraints[c_idx].clone() {
                SketchConstraint2::FixedPoint2 { point, target } => {
                    SketchConstraint2::FixedPoint2 {
                        point: p_map[&point],
                        target,
                    }
                }
                SketchConstraint2::Coincident2 { a, b } => SketchConstraint2::Coincident2 {
                    a: p_map[&a],
                    b: p_map[&b],
                },
                SketchConstraint2::Distance2 { a, b, distance } => SketchConstraint2::Distance2 {
                    a: p_map[&a],
                    b: p_map[&b],
                    distance,
                },
                SketchConstraint2::Horizontal { line } => {
                    SketchConstraint2::Horizontal { line: l_map[&line] }
                }
                SketchConstraint2::Vertical { line } => {
                    SketchConstraint2::Vertical { line: l_map[&line] }
                }
                SketchConstraint2::Parallel2 { a, b } => SketchConstraint2::Parallel2 {
                    a: l_map[&a],
                    b: l_map[&b],
                },
                SketchConstraint2::Perpendicular2 { a, b } => SketchConstraint2::Perpendicular2 {
                    a: l_map[&a],
                    b: l_map[&b],
                },
                SketchConstraint2::Angle2 { a, b, angle } => SketchConstraint2::Angle2 {
                    a: l_map[&a],
                    b: l_map[&b],
                    angle,
                },
                SketchConstraint2::PointOnLine2 { point, line } => {
                    SketchConstraint2::PointOnLine2 {
                        point: p_map[&point],
                        line: l_map[&line],
                    }
                }
                SketchConstraint2::PointOnCircle2 { point, circle } => {
                    SketchConstraint2::PointOnCircle2 {
                        point: p_map[&point],
                        circle: c_map[&circle],
                    }
                }
                SketchConstraint2::TangentLineCircle2 { line, circle } => {
                    SketchConstraint2::TangentLineCircle2 {
                        line: l_map[&line],
                        circle: c_map[&circle],
                    }
                }
                SketchConstraint2::TangentCircleCircle2 { a, b } => {
                    SketchConstraint2::TangentCircleCircle2 {
                        a: c_map[&a],
                        b: c_map[&b],
                    }
                }
                SketchConstraint2::EqualLength2 { a, b } => SketchConstraint2::EqualLength2 {
                    a: l_map[&a],
                    b: l_map[&b],
                },
                SketchConstraint2::EqualRadius2 { a, b } => SketchConstraint2::EqualRadius2 {
                    a: c_map[&a],
                    b: c_map[&b],
                },
                SketchConstraint2::Midpoint2 { point, line } => SketchConstraint2::Midpoint2 {
                    point: p_map[&point],
                    line: l_map[&line],
                },
                SketchConstraint2::Symmetric2 { a, b, line } => SketchConstraint2::Symmetric2 {
                    a: p_map[&a],
                    b: p_map[&b],
                    line: l_map[&line],
                },
            };
            sub.constraints.push(remapped);
        }

        (sub, p_map, c_map)
    }

    fn solve_decomposed_state(&self, values: &mut [f64], options: &SolveOptions) {
        let entity_count = self.points.len() + self.circles.len();
        if entity_count < 8 && self.constraints.len() < 8 {
            return;
        }
        let graph = self.bipartite_graph();
        let components = graph.connected_components();
        let p_count = self.points.len();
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

                let (sub, p_map, c_map) = self.extract_subsystem(values, &sub_constraints);
                let mut fixed_cols = BTreeSet::new();
                let anchor_node = if anchor_first {
                    active.first().copied()
                } else {
                    None
                };

                for (&orig_p, &sub_p) in &p_map {
                    if !active_set.contains(&orig_p) || anchor_node == Some(orig_p) {
                        fixed_cols.insert(2 * sub_p);
                        fixed_cols.insert(2 * sub_p + 1);
                    }
                }
                let sub_base = 2 * sub.points.len();
                for (&orig_c, &sub_c) in &c_map {
                    if !active_set.contains(&(p_count + orig_c))
                        || anchor_node == Some(p_count + orig_c)
                    {
                        fixed_cols.insert(sub_base + 3 * sub_c);
                        fixed_cols.insert(sub_base + 3 * sub_c + 1);
                        fixed_cols.insert(sub_base + 3 * sub_c + 2);
                    }
                }

                let mut sub_state = SketchState {
                    values: sub.state(),
                    point_count: sub.points.len(),
                };
                solve(&mut sub_state, step_options, |st| {
                    let mut eval = sub.evaluate_state(&st.values);
                    for row in 0..eval.jacobian.rows() {
                        for &col in &fixed_cols {
                            if col < eval.jacobian.cols() {
                                eval.jacobian.set(row, col, 0.0);
                            }
                        }
                    }
                    (eval.residuals, eval.jacobian)
                });

                for (&orig_p, &sub_p) in &p_map {
                    if active_set.contains(&orig_p) {
                        values[2 * orig_p] = sub_state.values[2 * sub_p];
                        values[2 * orig_p + 1] = sub_state.values[2 * sub_p + 1];
                    }
                }
                let full_base = 2 * self.points.len();
                for (&orig_c, &sub_c) in &c_map {
                    if active_set.contains(&(p_count + orig_c)) {
                        values[full_base + 3 * orig_c] = sub_state.values[sub_base + 3 * sub_c];
                        values[full_base + 3 * orig_c + 1] =
                            sub_state.values[sub_base + 3 * sub_c + 1];
                        values[full_base + 3 * orig_c + 2] =
                            sub_state.values[sub_base + 3 * sub_c + 2];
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
            let (mut sub, _, _) = self.extract_subsystem(initial_values, subset);
            let mut sub_values = sub.state();
            sub.solve_decomposed_state(&mut sub_values, options);
            let mut sub_state = SketchState {
                values: sub_values,
                point_count: sub.points.len(),
            };
            solve(&mut sub_state, *options, |st| {
                let eval = sub.evaluate_state(&st.values);
                (eval.residuals, eval.jacobian)
            });
            sub.load_state(&sub_state.values);
            let eval = sub.evaluate_state(&sub_state.values);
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

    /// Solve the sketch and leave the points and circles at the solution.
    pub fn solve(&mut self, options: &SolveOptions) -> Result<SolveReport, ConstraintError> {
        self.validate()?;
        let initial_values = self.state();
        let mut values = initial_values.clone();
        self.solve_decomposed_state(&mut values, options);

        let mut state = SketchState {
            values,
            point_count: self.points.len(),
        };
        let mut report = {
            let system = &*self;
            solve(&mut state, *options, |state| {
                let evaluation = system.evaluate_state(&state.values);
                (evaluation.residuals, evaluation.jacobian)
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

    /// Drag `point` toward `target` using multi-step trust-radius continuation to avoid branch-flipping.
    pub fn drag_solve(
        &mut self,
        point: PointId2,
        target: Point2,
        options: &SolveOptions,
    ) -> Result<SolveReport, ConstraintError> {
        self.validate()?;
        self.point(point)?;
        ConstraintError::check_finite("target x", target.x)?;
        ConstraintError::check_finite("target y", target.y)?;

        let initial_values = self.state();
        let mut state = SketchState {
            values: initial_values.clone(),
            point_count: self.points.len(),
        };
        let system = &*self;
        let mut report = drag_solve_tracked(
            &mut state,
            &[2 * point, 2 * point + 1],
            &[target.x, target.y],
            *options,
            |s, idx| s.values[idx],
            |state| {
                let evaluation = system.evaluate_state(&state.values);
                (evaluation.residuals, evaluation.jacobian)
            },
        );
        self.load_state(&state.values);

        let evaluation = self.evaluate_state(&state.values);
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
