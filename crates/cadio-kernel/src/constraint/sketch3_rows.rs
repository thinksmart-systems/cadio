//! Residual and Jacobian row evaluation for [`super::sketch3::SketchSystem3`].
//!
//! Collinearity constraints (`AlongAxis`, `Parallel`, `Tangent`) project onto a local 2D
//! orthonormal frame perpendicular to the reference direction so each contributes strictly
//! `2` independent rows rather than a rank-deficient 3-row cross product.

use std::collections::BTreeMap;

use cadio_model::{
    CurveDef, Point3, Sketch3DConstraint, Sketch3DEntity, Sketch3DEntityId, Sketch3DPointId,
    Vector3, compute_arc3d_geometry,
};

use super::DenseMatrix;
use super::sketch3::SketchSystem3;

/// Evaluated residual vector, analytical/high-precision Jacobian, and per-row constraint owner.
pub(super) struct ResidualRows3 {
    pub(super) residuals: Vec<f64>,
    pub(super) jacobian: DenseMatrix,
    pub(super) owners: Vec<usize>,
}

/// Endpoint side of an entity participating in a [`Sketch3DConstraint::Tangent`] join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntityEnd {
    Start,
    End,
}

/// Builds scalar equations on the flat `3 * P` Euclidean state vector `[x0, y0, z0, x1, ...]`.
pub(super) struct RowBuilder3<'a> {
    pub(super) system: &'a SketchSystem3,
    pub(super) state: &'a [f64],
    pub(super) residuals: Vec<f64>,
    pub(super) jacobian: Vec<Vec<f64>>,
    pub(super) owners: Vec<usize>,
    coincident_parent: BTreeMap<Sketch3DPointId, Sketch3DPointId>,
}

impl<'a> RowBuilder3<'a> {
    pub(super) fn new(system: &'a SketchSystem3, state: &'a [f64]) -> Self {
        let coincident_parent = build_coincident_classes(system);
        Self {
            system,
            state,
            residuals: Vec::new(),
            jacobian: Vec::new(),
            owners: Vec::new(),
            coincident_parent,
        }
    }

    pub(super) fn finish(self) -> ResidualRows3 {
        let cols = self.state.len();
        let jacobian = if self.jacobian.is_empty() {
            DenseMatrix::zeros(0, cols)
        } else {
            DenseMatrix::from_rows(&self.jacobian)
        };
        ResidualRows3 {
            residuals: self.residuals,
            jacobian,
            owners: self.owners,
        }
    }

    fn point(&self, id: Sketch3DPointId) -> Point3 {
        let base = 3 * id;
        Point3::new(self.state[base], self.state[base + 1], self.state[base + 2])
    }

    fn point_vars(&self, id: Sketch3DPointId) -> (usize, usize, usize) {
        let base = 3 * id;
        (base, base + 1, base + 2)
    }

    fn push(&mut self, owner: usize, residual: f64, terms: &[(usize, f64)]) {
        let mut row = vec![0.0; self.state.len()];
        for &(col, deriv) in terms {
            row[col] += deriv;
        }
        self.residuals.push(residual);
        self.jacobian.push(row);
        self.owners.push(owner);
    }

    fn push_point_vec(&self, id: Sketch3DPointId, grad: Vector3, terms: &mut Vec<(usize, f64)>) {
        let (ix, iy, iz) = self.point_vars(id);
        terms.push((ix, grad.x));
        terms.push((iy, grad.y));
        terms.push((iz, grad.z));
    }

    fn push_pair_vec(
        &self,
        start: Sketch3DPointId,
        end: Sketch3DPointId,
        grad_dir: Vector3,
        terms: &mut Vec<(usize, f64)>,
    ) {
        self.push_point_vec(start, grad_dir * -1.0, terms);
        self.push_point_vec(end, grad_dir, terms);
    }

    fn entity_direction_endpoints(
        &self,
        entity_id: Sketch3DEntityId,
    ) -> (Sketch3DPointId, Sketch3DPointId) {
        match &self.system.entities[entity_id] {
            Sketch3DEntity::Line3D { start, end } => (*start, *end),
            Sketch3DEntity::Spline3D { control_points, .. } => {
                (control_points[0], control_points[control_points.len() - 1])
            }
            Sketch3DEntity::Arc3D { start, end, .. } => (*start, *end),
        }
    }

    fn find_class(&self, mut id: Sketch3DPointId) -> Sketch3DPointId {
        while let Some(&parent) = self.coincident_parent.get(&id) {
            if parent == id {
                break;
            }
            id = parent;
        }
        id
    }

    fn resolve_tangent_end(&self, entity_id: Sketch3DEntityId, at: Sketch3DPointId) -> EntityEnd {
        let Some((s_id, e_id)) = self.system.entities[entity_id].endpoints() else {
            return EntityEnd::Start;
        };
        if at == s_id {
            return EntityEnd::Start;
        }
        if at == e_id {
            return EntityEnd::End;
        }
        let target_class = self.find_class(at);
        if self.find_class(s_id) == target_class {
            return EntityEnd::Start;
        }
        if self.find_class(e_id) == target_class {
            return EntityEnd::End;
        }
        let p_at = self.point(at);
        if self.point(s_id).distance(p_at) <= self.point(e_id).distance(p_at) {
            EntityEnd::Start
        } else {
            EntityEnd::End
        }
    }

    /// Evaluate the unit tangent vector of `entity_id` at `end` given a point lookup closure.
    fn eval_unit_tangent(
        &self,
        entity_id: Sketch3DEntityId,
        end: EntityEnd,
        pt: &impl Fn(Sketch3DPointId) -> Point3,
    ) -> Vector3 {
        match &self.system.entities[entity_id] {
            Sketch3DEntity::Line3D { start, end: e } => {
                let d = pt(*e) - pt(*start);
                d.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0))
            }
            Sketch3DEntity::Arc3D { start, mid, end: e } => {
                let (p0, pm, p1) = (pt(*start), pt(*mid), pt(*e));
                if let Ok(geom) = compute_arc3d_geometry(p0, pm, p1) {
                    match end {
                        EntityEnd::Start => geom.start_tangent,
                        EntityEnd::End => geom.end_tangent,
                    }
                } else {
                    (p1 - p0)
                        .normalized()
                        .unwrap_or(Vector3::new(1.0, 0.0, 0.0))
                }
            }
            Sketch3DEntity::Spline3D { control_points, .. } => {
                let n = control_points.len();
                let d = match end {
                    EntityEnd::Start => pt(control_points[1]) - pt(control_points[0]),
                    EntityEnd::End => pt(control_points[n - 1]) - pt(control_points[n - 2]),
                };
                d.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0))
            }
        }
    }

    /// Point IDs whose coordinates influence `eval_unit_tangent(entity_id, end)`.
    fn tangent_support_points(
        &self,
        entity_id: Sketch3DEntityId,
        end: EntityEnd,
    ) -> Vec<Sketch3DPointId> {
        match &self.system.entities[entity_id] {
            Sketch3DEntity::Line3D { start, end: e } => vec![*start, *e],
            Sketch3DEntity::Arc3D { start, mid, end: e } => vec![*start, *mid, *e],
            Sketch3DEntity::Spline3D { control_points, .. } => {
                let n = control_points.len();
                match end {
                    EntityEnd::Start => vec![control_points[0], control_points[1]],
                    EntityEnd::End => vec![control_points[n - 2], control_points[n - 1]],
                }
            }
        }
    }

    /// Evaluate the arc/line length of `entity_id` given a point lookup closure.
    fn eval_entity_length(
        &self,
        entity_id: Sketch3DEntityId,
        pt: &impl Fn(Sketch3DPointId) -> Point3,
    ) -> f64 {
        match &self.system.entities[entity_id] {
            Sketch3DEntity::Line3D { start, end } => pt(*start).distance(pt(*end)),
            Sketch3DEntity::Arc3D { start, mid, end } => {
                let (p0, pm, p1) = (pt(*start), pt(*mid), pt(*end));
                compute_arc3d_geometry(p0, pm, p1)
                    .map(|g| g.length)
                    .unwrap_or_else(|_| p0.distance(pm) + pm.distance(p1))
            }
            Sketch3DEntity::Spline3D { control_points, .. } => control_points
                .windows(2)
                .map(|w| pt(w[0]).distance(pt(w[1])))
                .sum(),
        }
    }

    /// Push the 2-row orthonormal-frame collinearity residual for two unit vectors `(ta, tb)`
    /// whose supporting point coordinates are differentiated analytically when `Line`/`Spline`
    /// and via fixed-frame central differences when `Arc3D`.
    fn push_tangent_rows(
        &mut self,
        owner: usize,
        a: Sketch3DEntityId,
        end_a: EntityEnd,
        b: Sketch3DEntityId,
        end_b: EntityEnd,
    ) {
        let base_pt = |id: Sketch3DPointId| self.point(id);
        let ta = self.eval_unit_tangent(a, end_a, &base_pt);
        let tb = self.eval_unit_tangent(b, end_b, &base_pt);
        let (w1, w2) = CurveDef::basis(ta);
        let cross = ta.cross(tb);
        let r1 = w1.dot(cross);
        let r2 = w2.dot(cross);

        // Collect deduplicated support points across both entities.
        let mut pts = self.tangent_support_points(a, end_a);
        for pid in self.tangent_support_points(b, end_b) {
            if !pts.contains(&pid) {
                pts.push(pid);
            }
        }

        let both_linear = !matches!(self.system.entities[a], Sketch3DEntity::Arc3D { .. })
            && !matches!(self.system.entities[b], Sketch3DEntity::Arc3D { .. });

        if both_linear {
            let (sa, ea) = tangent_pair_points(&self.system.entities[a], end_a);
            let (sb, eb) = tangent_pair_points(&self.system.entities[b], end_b);
            let da = self.point(ea) - self.point(sa);
            let db = self.point(eb) - self.point(sb);
            let la = da.length();
            let lb = db.length();
            for (w, res) in [(w1, r1), (w2, r2)] {
                let mut terms = Vec::with_capacity(12);
                if la > 1e-15 {
                    let qa = tb.cross(w);
                    let ga = (qa - ta * qa.dot(ta)) * (1.0 / la);
                    self.push_pair_vec(sa, ea, ga, &mut terms);
                }
                if lb > 1e-15 {
                    let qb = w.cross(ta);
                    let gb = (qb - tb * qb.dot(tb)) * (1.0 / lb);
                    self.push_pair_vec(sb, eb, gb, &mut terms);
                }
                self.push(owner, res, &terms);
            }
            return;
        }

        // Fixed-frame central difference (`h = 1e-7`, O(h^2) ~ 1e-14) over the active arc/join
        // points while holding the projection frame `(w1, w2)` strictly constant so the
        // Gauss-Newton gradient matches `0.5 * ||ta x tb||^2` exactly.
        const H: f64 = 1e-7;
        let mut terms1 = Vec::with_capacity(pts.len() * 3);
        let mut terms2 = Vec::with_capacity(pts.len() * 3);
        for pid in pts {
            let (ix, iy, iz) = self.point_vars(pid);
            for (axis, col) in [(0usize, ix), (1usize, iy), (2usize, iz)] {
                let eval_at = |delta: f64| -> (f64, f64) {
                    let perturbed = |q: Sketch3DPointId| -> Point3 {
                        let mut p = self.point(q);
                        if q == pid {
                            match axis {
                                0 => p.x += delta,
                                1 => p.y += delta,
                                _ => p.z += delta,
                            }
                        }
                        p
                    };
                    let t_a = self.eval_unit_tangent(a, end_a, &perturbed);
                    let t_b = self.eval_unit_tangent(b, end_b, &perturbed);
                    let c = t_a.cross(t_b);
                    (w1.dot(c), w2.dot(c))
                };
                let (p1, p2) = eval_at(H);
                let (m1, m2) = eval_at(-H);
                terms1.push((col, (p1 - m1) / (2.0 * H)));
                terms2.push((col, (p2 - m2) / (2.0 * H)));
            }
        }
        self.push(owner, r1, &terms1);
        self.push(owner, r2, &terms2);
    }

    fn push_length_gradient(
        &self,
        entity_id: Sketch3DEntityId,
        sign: f64,
        terms: &mut Vec<(usize, f64)>,
    ) {
        match &self.system.entities[entity_id] {
            Sketch3DEntity::Line3D { start, end } => {
                let d = self.point(*end) - self.point(*start);
                let len = d.length();
                if len > 1e-15 {
                    self.push_pair_vec(*start, *end, d * (sign / len), terms);
                }
            }
            Sketch3DEntity::Arc3D { start, mid, end } => {
                const H: f64 = 1e-7;
                for pid in [*start, *mid, *end] {
                    let (ix, iy, iz) = self.point_vars(pid);
                    for (axis, col) in [(0usize, ix), (1usize, iy), (2usize, iz)] {
                        let eval_len = |delta: f64| -> f64 {
                            let perturbed = |q: Sketch3DPointId| -> Point3 {
                                let mut p = self.point(q);
                                if q == pid {
                                    match axis {
                                        0 => p.x += delta,
                                        1 => p.y += delta,
                                        _ => p.z += delta,
                                    }
                                }
                                p
                            };
                            self.eval_entity_length(entity_id, &perturbed)
                        };
                        let dl = (eval_len(H) - eval_len(-H)) / (2.0 * H);
                        terms.push((col, sign * dl));
                    }
                }
            }
            Sketch3DEntity::Spline3D { .. } => {}
        }
    }

    /// Append the residual and Jacobian rows for one 3D sketch constraint.
    pub(super) fn constraint(&mut self, owner: usize, constraint: &Sketch3DConstraint) {
        match constraint {
            Sketch3DConstraint::Fixed { point, target } => {
                let p = self.point(*point);
                let (ix, iy, iz) = self.point_vars(*point);
                self.push(owner, p.x - target.x, &[(ix, 1.0)]);
                self.push(owner, p.y - target.y, &[(iy, 1.0)]);
                self.push(owner, p.z - target.z, &[(iz, 1.0)]);
            }
            Sketch3DConstraint::Coincident { a, b } => {
                let pa = self.point(*a);
                let pb = self.point(*b);
                let (ax, ay, az) = self.point_vars(*a);
                let (bx, by, bz) = self.point_vars(*b);
                self.push(owner, pa.x - pb.x, &[(ax, 1.0), (bx, -1.0)]);
                self.push(owner, pa.y - pb.y, &[(ay, 1.0), (by, -1.0)]);
                self.push(owner, pa.z - pb.z, &[(az, 1.0), (bz, -1.0)]);
            }
            Sketch3DConstraint::AlongAxis { line, axis } => {
                let (s, e) = self.entity_direction_endpoints(*line);
                let d = self.point(e) - self.point(s);
                let a_hat = axis.unit_vector().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
                let (u, v) = CurveDef::basis(a_hat);
                let mut terms_u = Vec::with_capacity(6);
                self.push_pair_vec(s, e, u, &mut terms_u);
                self.push(owner, d.dot(u), &terms_u);
                let mut terms_v = Vec::with_capacity(6);
                self.push_pair_vec(s, e, v, &mut terms_v);
                self.push(owner, d.dot(v), &terms_v);
            }
            Sketch3DConstraint::Distance { a, b, value } => {
                let d = self.point(*b) - self.point(*a);
                let len = d.length();
                let grad = if len > 1e-15 {
                    d * (1.0 / len)
                } else {
                    Vector3::new(1.0, 0.0, 0.0)
                };
                let mut terms = Vec::with_capacity(6);
                self.push_pair_vec(*a, *b, grad, &mut terms);
                self.push(owner, len - *value, &terms);
            }
            Sketch3DConstraint::Parallel { a, b } => {
                let (sa, ea) = self.entity_direction_endpoints(*a);
                let (sb, eb) = self.entity_direction_endpoints(*b);
                let da = self.point(ea) - self.point(sa);
                let db = self.point(eb) - self.point(sb);
                let la = da.length();
                let lb = db.length();
                let ua = da.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
                let ub = db.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
                let (w1, w2) = CurveDef::basis(ua);
                let cross = ua.cross(ub);
                for w in [w1, w2] {
                    let res = w.dot(cross);
                    let mut terms = Vec::with_capacity(12);
                    if la > 1e-15 {
                        let qa = ub.cross(w);
                        let ga = (qa - ua * qa.dot(ua)) * (1.0 / la);
                        self.push_pair_vec(sa, ea, ga, &mut terms);
                    }
                    if lb > 1e-15 {
                        let qb = w.cross(ua);
                        let gb = (qb - ub * qb.dot(ub)) * (1.0 / lb);
                        self.push_pair_vec(sb, eb, gb, &mut terms);
                    }
                    self.push(owner, res, &terms);
                }
            }
            Sketch3DConstraint::Perpendicular { a, b } => {
                let (sa, ea) = self.entity_direction_endpoints(*a);
                let (sb, eb) = self.entity_direction_endpoints(*b);
                let da = self.point(ea) - self.point(sa);
                let db = self.point(eb) - self.point(sb);
                let la = da.length();
                let lb = db.length();
                let ua = da.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
                let ub = db.normalized().unwrap_or(Vector3::new(0.0, 1.0, 0.0));
                let dot_ab = ua.dot(ub);
                let mut terms = Vec::with_capacity(12);
                if la > 1e-15 {
                    let ga = (ub - ua * dot_ab) * (1.0 / la);
                    self.push_pair_vec(sa, ea, ga, &mut terms);
                }
                if lb > 1e-15 {
                    let gb = (ua - ub * dot_ab) * (1.0 / lb);
                    self.push_pair_vec(sb, eb, gb, &mut terms);
                }
                self.push(owner, dot_ab, &terms);
            }
            Sketch3DConstraint::Tangent { a, b, at } => {
                let end_a = self.resolve_tangent_end(*a, *at);
                let end_b = self.resolve_tangent_end(*b, *at);
                self.push_tangent_rows(owner, *a, end_a, *b, end_b);
            }
            Sketch3DConstraint::EqualLength { a, b } => {
                let base_pt = |id: Sketch3DPointId| self.point(id);
                let la = self.eval_entity_length(*a, &base_pt);
                let lb = self.eval_entity_length(*b, &base_pt);
                let mut terms = Vec::with_capacity(18);
                self.push_length_gradient(*a, 1.0, &mut terms);
                self.push_length_gradient(*b, -1.0, &mut terms);
                self.push(owner, la - lb, &terms);
            }
            Sketch3DConstraint::OnPlane { point, plane } => {
                let p = self.point(*point);
                let n = plane
                    .normal
                    .normalized()
                    .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                let res = (p - plane.origin).dot(n);
                let mut terms = Vec::with_capacity(3);
                self.push_point_vec(*point, n, &mut terms);
                self.push(owner, res, &terms);
            }
            Sketch3DConstraint::Angle { a, b, degrees } => {
                let (sa, ea) = self.entity_direction_endpoints(*a);
                let (sb, eb) = self.entity_direction_endpoints(*b);
                let da = self.point(ea) - self.point(sa);
                let db = self.point(eb) - self.point(sb);
                let la = da.length();
                let lb = db.length();
                let ua = da.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
                let ub = db.normalized().unwrap_or(Vector3::new(0.0, 1.0, 0.0));
                let dot_ab = ua.dot(ub);
                let target_cos = degrees.to_radians().cos();
                let mut terms = Vec::with_capacity(12);
                if la > 1e-15 {
                    let ga = (ub - ua * dot_ab) * (1.0 / la);
                    self.push_pair_vec(sa, ea, ga, &mut terms);
                }
                if lb > 1e-15 {
                    let gb = (ua - ub * dot_ab) * (1.0 / lb);
                    self.push_pair_vec(sb, eb, gb, &mut terms);
                }
                self.push(owner, dot_ab - target_cos, &terms);
            }
        }
    }
}

fn tangent_pair_points(
    entity: &Sketch3DEntity,
    end: EntityEnd,
) -> (Sketch3DPointId, Sketch3DPointId) {
    match entity {
        Sketch3DEntity::Line3D { start, end } => (*start, *end),
        Sketch3DEntity::Spline3D { control_points, .. } => {
            let n = control_points.len();
            match end {
                EntityEnd::Start => (control_points[0], control_points[1]),
                EntityEnd::End => (control_points[n - 2], control_points[n - 1]),
            }
        }
        Sketch3DEntity::Arc3D { start, end, .. } => (*start, *end),
    }
}

fn build_coincident_classes(system: &SketchSystem3) -> BTreeMap<Sketch3DPointId, Sketch3DPointId> {
    let mut parent: BTreeMap<Sketch3DPointId, Sketch3DPointId> =
        (0..system.points.len()).map(|i| (i, i)).collect();
    fn find(
        parent: &mut BTreeMap<Sketch3DPointId, Sketch3DPointId>,
        x: Sketch3DPointId,
    ) -> Sketch3DPointId {
        let mut cur = x;
        while let Some(&p) = parent.get(&cur) {
            if p == cur {
                break;
            }
            cur = p;
        }
        parent.insert(x, cur);
        cur
    }
    for c in &system.constraints {
        if let Sketch3DConstraint::Coincident { a, b } = *c {
            let ra = find(&mut parent, a);
            let rb = find(&mut parent, b);
            if ra != rb {
                let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
                parent.insert(hi, lo);
            }
        }
    }
    parent
}
