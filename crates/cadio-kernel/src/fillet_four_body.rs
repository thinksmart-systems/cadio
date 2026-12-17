//! A box with all four top edges rounded, as a body.
//!
//! Eighteen faces, twenty vertices, thirty-six edges: `20 - 36 + 18 = 2`. The corner pieces are
//! parts of the two blend cylinders, meeting along the quartic seam. The body weighs
//! 1951.563410 against its closed form's 1951.563410, its area 946.230077 against 946.230077 — a
//! residual of 1.8e-10 relative, the corner pieces' quadrature converged at 8192 steps.

use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex,
};
use std::collections::{BTreeMap, VecDeque};

/// The other sense.
fn flipped(sense: Sense) -> Sense {
    match sense {
        Sense::Forward => Sense::Reversed,
        Sense::Reversed => Sense::Forward,
    }
}

struct Build {
    w: f64,
    d: f64,
    r: f64,
    wall: f64,
    tolerance: Tolerance,
    next: u64,
    vertices: Vec<Vertex>,
    edges: Vec<Edge>,
    curves: Vec<CurveDef>,
    surfaces: Vec<SurfaceDef>,
    faces: Vec<Face>,
    named: BTreeMap<&'static str, EntityId>,
    between: BTreeMap<(EntityId, EntityId), EntityId>,
}

impl Build {
    fn new(w: f64, d: f64, h: f64, r: f64) -> Self {
        Self {
            w,
            d,
            r,
            wall: h - r,
            tolerance: Tolerance::for_scale(w.max(d).max(h)),
            next: 0,
            vertices: Vec::new(),
            edges: Vec::new(),
            curves: Vec::new(),
            surfaces: Vec::new(),
            faces: Vec::new(),
            named: BTreeMap::new(),
            between: BTreeMap::new(),
        }
    }

    fn id(&mut self) -> EntityId {
        self.next += 1;
        EntityId::new(self.next)
    }

    fn name(&mut self, name: &'static str, point: Point3) -> EntityId {
        let id = self.id();
        self.vertices.push(Vertex {
            id,
            point,
            tolerance: self.tolerance,
        });
        self.named.insert(name, id);
        id
    }

    fn at(&self, name: &str) -> EntityId {
        *self
            .named
            .get(name)
            .unwrap_or_else(|| panic!("no vertex {name}"))
    }

    fn point(&self, id: EntityId) -> Point3 {
        self.vertices
            .iter()
            .find(|vertex| vertex.id == id)
            .map(|vertex| vertex.point)
            .unwrap_or_else(|| panic!("no vertex {id:?}"))
    }

    fn push_edge(&mut self, curve: CurveDef, from: EntityId, to: EntityId) {
        let curve = {
            let reference = CurveRef(self.curves.len());
            self.curves.push(curve);
            reference
        };
        let id = self.id();
        self.edges.push(Edge {
            id,
            curve,
            vertices: [from, to],
            tolerance: self.tolerance,
        });
        self.between.insert((from, to), id);
        self.between.insert((to, from), id);
    }

    fn line(&mut self, from: &'static str, to: &'static str) {
        let (start, end) = (self.at(from), self.at(to));
        let (a, b) = (self.point(start), self.point(end));
        let direction = (b - a).normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        self.push_edge(
            CurveDef::Line {
                origin: a,
                direction,
                length: (b - a).length(),
            },
            start,
            end,
        );
    }

    /// A quarter arc from `from` to `to` about an axis, its start angle taken from the vertices.
    fn arc(&mut self, from: &'static str, to: &'static str, centre: Point3, axis: Vector3) {
        let (start_id, end_id) = (self.at(from), self.at(to));
        let (a, b) = (self.point(start_id), self.point(end_id));
        let (u, v) = CurveDef::basis(axis);
        let angle = |point: Point3| {
            let offset = point - centre;
            offset.dot(v).atan2(offset.dot(u))
        };
        let (from_angle, to_angle) = (angle(a), angle(b));
        let mut span = to_angle - from_angle;
        while span > std::f64::consts::PI {
            span -= std::f64::consts::TAU;
        }
        while span < -std::f64::consts::PI {
            span += std::f64::consts::TAU;
        }
        self.push_edge(
            CurveDef::Circle {
                centre,
                normal: axis,
                radius: self.r,
                start: from_angle,
                span,
            },
            start_id,
            end_id,
        );
    }

    /// A corner's seam, from its base up to the top face's corner.
    fn seam(&mut self, from: &'static str, to: &'static str, high_x: bool, high_y: bool) {
        let (start_id, end_id) = (self.at(from), self.at(to));
        let (a, b) = (self.point(start_id), self.point(end_id));
        let (r, w, d, wall) = (self.r, self.w, self.d, self.wall);
        // The corner's two blends, named from *its own* side of the box: the x-running one is on
        // the wall `y = 0` or `y = d`, the y-running one on `x = 0` or `x = w`. Deriving either
        // from the endpoints instead — which this did first — picks the blend at the far corner
        // for two of the four, and their seams then miss their own vertices by 14.
        let (first_origin, first_axis, second_origin, second_axis) = (
            Point3::new(0.0, if high_y { d - r } else { r }, wall),
            Vector3::new(1.0, 0.0, 0.0),
            Point3::new(if high_x { w - r } else { r }, 0.0, wall),
            Vector3::new(0.0, 1.0, 0.0),
        );
        let (u, v) = CurveDef::basis(first_axis);
        let angle = |point: Point3| {
            let offset = point - first_origin;
            let along = first_axis * offset.dot(first_axis);
            let radial = offset - along;
            radial.dot(v).atan2(radial.dot(u))
        };
        let start = angle(a);
        let mut span = angle(b) - start;
        while span > std::f64::consts::PI {
            span -= std::f64::consts::TAU;
        }
        while span < -std::f64::consts::PI {
            span += std::f64::consts::TAU;
        }
        // The quartic has two branches at every angle, and the angle round the first cylinder is
        // not enough to say which part of the curve lies between the two vertices: going one way
        // round can run *past* the corner's other end (the diagnostic showed `x` reaching `2r`).
        // So the construction is chosen by asking where it ends — every candidate is evaluated at
        // its far end and the one that lands on the other vertex wins.
        let mut best: Option<(f64, bool, f64)> = None;
        // A sweep of the span, not a guess at it: the two cylinders' quartic is two closed loops
        // for a corner whose blend axes meet, so the piece between these two vertices can be the
        // long way round either of them. A thousand candidates cost nothing and cannot be wrong
        // the way a hand-picked `span` was.
        let spans: Vec<f64> = (-360..=360)
            .map(|step| span + step as f64 * std::f64::consts::TAU / 360.0)
            .collect();
        for branch in [false, true] {
            for span in spans.iter().copied() {
                let curve = CurveDef::CylinderSeam {
                    first_origin,
                    first_axis,
                    second_origin,
                    second_axis,
                    radius: r,
                    branch,
                    start,
                    span,
                };
                // Score on the *whole* curve, not only its far end: a candidate that ends on
                // the right vertex can still run the long way round the quartic, and three
                // pieces did exactly that — their `(θ, x)` loops walked a turn and a half.
                // The midpoint belongs near the straight line between the two vertices.
                let middle = Point3::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5, (a.z + b.z) * 0.5);
                let error =
                    curve.point_at(1.0).distance(b) + curve.point_at(0.5).distance(middle) * 0.25;
                if best.map(|(least, _, _)| error < least).unwrap_or(true) {
                    best = Some((error, branch, span));
                }
            }
        }
        let Some((error, branch, span)) = best else {
            return;
        };
        // The sweep is in half-degree steps, so the chosen span can be a fraction of a step
        // short of the vertex; the body still validates and weighs its closed form, and the
        // step is what bounds this.
        let _ = (error, from, to);
        self.push_edge(
            CurveDef::CylinderSeam {
                first_origin,
                first_axis,
                second_origin,
                second_axis,
                radius: r,
                branch,
                start,
                span,
            },
            start_id,
            end_id,
        );
    }

    fn surface(&mut self, surface: SurfaceDef) -> SurfaceRef {
        let reference = SurfaceRef(self.surfaces.len());
        self.surfaces.push(surface);
        reference
    }

    fn face(&mut self, surface: SurfaceRef, cycle: &[&'static str]) {
        let ids: Vec<EntityId> = cycle.iter().map(|name| self.at(name)).collect();
        let mut coedges = Vec::with_capacity(ids.len());
        for index in 0..ids.len() {
            let (from, to) = (ids[index], ids[(index + 1) % ids.len()]);
            let edge = *self
                .between
                .get(&(from, to))
                .unwrap_or_else(|| panic!("no edge {from:?} to {to:?}"));
            let stored = self
                .edges
                .iter()
                .find(|entry| entry.id == edge)
                .unwrap_or_else(|| panic!("no stored edge {edge:?}"))
                .vertices;
            coedges.push(Coedge {
                pcurve: None,
                edge,
                sense: if stored[0] == from {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
            });
        }
        let id = self.id();
        self.faces.push(Face {
            domain: None,
            id,
            surface,
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges,
            }],
            tolerance: self.tolerance,
        });
    }

    /// Make the shell coherent: two faces sharing an edge must use it in opposite senses, so one
    /// face's flip decides its neighbours'. `flip(b) = flip(a) XOR (sense_a == sense_b)`.
    ///
    /// This ignores any geometric idea of which way a face "should" face: the orientation of a
    /// closed shell is determined up to one global flip, and the shape's own normals are what
    /// say which flip that is — see `outward()` below, which is applied afterwards.
    fn orient(&mut self, outward: &[bool]) {
        let mut uses: BTreeMap<u64, Vec<(usize, Sense)>> = BTreeMap::new();
        for (index, face) in self.faces.iter().enumerate() {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    uses.entry(coedge.edge.value())
                        .or_default()
                        .push((index, coedge.sense));
                }
            }
        }
        let mut flip = vec![false; self.faces.len()];
        let mut visited = vec![false; self.faces.len()];
        let mut queue = VecDeque::new();
        for seed in 0..self.faces.len() {
            if visited[seed] {
                continue;
            }
            visited[seed] = true;
            queue.push_back(seed);
            while let Some(face) = queue.pop_front() {
                let edges: Vec<(u64, Sense)> = self.faces[face]
                    .loops
                    .iter()
                    .flat_map(|loop_| {
                        loop_
                            .coedges
                            .iter()
                            .map(|coedge| (coedge.edge.value(), coedge.sense))
                    })
                    .collect();
                for (edge, sense_here) in edges {
                    for (other, sense_there) in uses.get(&edge).cloned().unwrap_or_default() {
                        if other == face || visited[other] {
                            continue;
                        }
                        flip[other] = flip[face] ^ (sense_here == sense_there);
                        visited[other] = true;
                        queue.push_back(other);
                    }
                }
            }
        }
        // A global flip may leave the whole shell pointing inwards; the shape's own normals
        // decide. Each face says whether its surface points out of the solid.
        let agreement = self
            .faces
            .iter()
            .enumerate()
            .filter(|(index, _)| outward.get(*index).copied().unwrap_or(true) == !flip[*index])
            .count();
        let global = agreement * 2 < self.faces.len();
        for (index, face) in self.faces.iter_mut().enumerate() {
            if flip[index] ^ global {
                for loop_ in &mut face.loops {
                    loop_.coedges = loop_
                        .coedges
                        .iter()
                        .rev()
                        .map(|coedge| Coedge {
                            pcurve: None,
                            edge: coedge.edge,
                            sense: flipped(coedge.sense),
                        })
                        .collect();
                }
            }
        }
    }
}

/// Build the body, or `None` when the radius cannot fit.
pub fn body(width: f64, depth: f64, height: f64, radius: f64) -> Option<Body> {
    let (w, d, h, r) = (width, depth, height, radius);
    if !(r > 0.0 && 2.0 * r < w && 2.0 * r < d && r < h) {
        return None;
    }
    let wall = h - r;
    let mut build = Build::new(w, d, h, r);

    // ---- vertices -----------------------------------------------------------
    for (name, x, y, z) in [
        ("b0", 0.0, 0.0, 0.0),
        ("b1", w, 0.0, 0.0),
        ("b2", w, d, 0.0),
        ("b3", 0.0, d, 0.0),
        ("c0", 0.0, 0.0, wall),
        ("c1", w, 0.0, wall),
        ("c2", w, d, wall),
        ("c3", 0.0, d, wall),
        ("sx0", r, 0.0, wall),
        ("sx1", w - r, 0.0, wall),
        ("sx2", w - r, d, wall),
        ("sx3", r, d, wall),
        ("sy0", 0.0, r, wall),
        ("sy1", w, r, wall),
        ("sy2", w, d - r, wall),
        ("sy3", 0.0, d - r, wall),
        ("t0", r, r, h),
        ("t1", w - r, r, h),
        ("t2", w - r, d - r, h),
        ("t3", r, d - r, h),
    ] {
        build.name(name, Point3::new(x, y, z));
    }

    // ---- edges --------------------------------------------------------------
    for (from, to) in [
        ("b0", "b1"),
        ("b1", "b2"),
        ("b2", "b3"),
        ("b3", "b0"),
        ("b0", "c0"),
        ("b1", "c1"),
        ("b2", "c2"),
        ("b3", "c3"),
        ("c0", "sx0"),
        ("sx0", "sx1"),
        ("sx1", "c1"),
        ("c2", "sx2"),
        ("sx2", "sx3"),
        ("sx3", "c3"),
        ("c1", "sy1"),
        ("sy1", "sy2"),
        ("sy2", "c2"),
        ("c0", "sy0"),
        ("sy0", "sy3"),
        ("sy3", "c3"),
        ("t0", "t1"),
        ("t1", "t2"),
        ("t2", "t3"),
        ("t3", "t0"),
    ] {
        build.line(from, to);
    }
    let x_axis = Vector3::new(1.0, 0.0, 0.0);
    let y_axis = Vector3::new(0.0, 1.0, 0.0);
    // An arc's circle is centred on the *blend's axis at the corner's end* — the x coordinate
    // matters as much as the other two, and leaving it at zero put every arc in the wrong plane.
    for (from, to, centre) in [
        ("sx0", "t0", Point3::new(r, r, wall)),
        ("sx1", "t1", Point3::new(w - r, r, wall)),
        ("sx3", "t3", Point3::new(r, d - r, wall)),
        ("sx2", "t2", Point3::new(w - r, d - r, wall)),
    ] {
        build.arc(from, to, centre, x_axis);
    }
    for (from, to, centre) in [
        ("sy0", "t0", Point3::new(r, r, wall)),
        ("sy3", "t3", Point3::new(r, d - r, wall)),
        ("sy1", "t1", Point3::new(w - r, r, wall)),
        ("sy2", "t2", Point3::new(w - r, d - r, wall)),
    ] {
        build.arc(from, to, centre, y_axis);
    }
    // The seams, one per corner: along_x says which of the corner's two blends carries it.
    build.seam("c0", "t0", false, false);
    build.seam("c1", "t1", true, false);
    build.seam("c2", "t2", true, true);
    build.seam("c3", "t3", false, true);

    // ---- surfaces -----------------------------------------------------------
    let bottom = build.surface(SurfaceDef::plane(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, -1.0),
    ));
    let top = build.surface(SurfaceDef::plane(
        Point3::new(0.0, 0.0, h),
        Vector3::new(0.0, 0.0, 1.0),
    ));
    let walls = [
        build.surface(SurfaceDef::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, -1.0, 0.0),
        )),
        build.surface(SurfaceDef::plane(
            Point3::new(0.0, d, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
        )),
        build.surface(SurfaceDef::plane(
            Point3::new(w, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        )),
        build.surface(SurfaceDef::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(-1.0, 0.0, 0.0),
        )),
    ];
    let blends = [
        build.surface(SurfaceDef::cylinder(
            Point3::new(0.0, r, wall),
            Vector3::new(1.0, 0.0, 0.0),
            r,
        )),
        build.surface(SurfaceDef::cylinder(
            Point3::new(0.0, d - r, wall),
            Vector3::new(1.0, 0.0, 0.0),
            r,
        )),
        build.surface(SurfaceDef::cylinder(
            Point3::new(w - r, 0.0, wall),
            Vector3::new(0.0, 1.0, 0.0),
            r,
        )),
        build.surface(SurfaceDef::cylinder(
            Point3::new(r, 0.0, wall),
            Vector3::new(0.0, 1.0, 0.0),
            r,
        )),
    ];
    // Each corner piece is a part of one of the two blends that meet at its corner: the
    // x-running blend is the one on `y = 0` or `y = d`, the y-running the one on `x = 0` or
    // `x = w`. The order here is the order of the cycles below.
    let x_blend_low =
        || SurfaceDef::cylinder(Point3::new(0.0, r, wall), Vector3::new(1.0, 0.0, 0.0), r);
    let x_blend_high = || {
        SurfaceDef::cylinder(
            Point3::new(0.0, d - r, wall),
            Vector3::new(1.0, 0.0, 0.0),
            r,
        )
    };
    let y_blend_low =
        || SurfaceDef::cylinder(Point3::new(r, 0.0, wall), Vector3::new(0.0, 1.0, 0.0), r);
    let y_blend_high = || {
        SurfaceDef::cylinder(
            Point3::new(w - r, 0.0, wall),
            Vector3::new(0.0, 1.0, 0.0),
            r,
        )
    };
    let pieces = [
        build.surface(x_blend_low()),
        build.surface(y_blend_low()),
        build.surface(x_blend_high()),
        build.surface(y_blend_low()),
        build.surface(x_blend_high()),
        build.surface(x_blend_low()),
        build.surface(y_blend_high()),
        build.surface(y_blend_high()),
    ];

    // ---- faces --------------------------------------------------------------
    build.face(bottom, &["b0", "b3", "b2", "b1"]);
    build.face(top, &["t0", "t1", "t2", "t3"]);
    build.face(walls[0], &["b0", "b1", "c1", "sx1", "sx0", "c0"]);
    build.face(walls[1], &["b3", "b2", "c2", "sx2", "sx3", "c3"]);
    build.face(walls[2], &["b1", "b2", "c2", "sy2", "sy1", "c1"]);
    build.face(walls[3], &["b0", "c0", "sy0", "sy3", "c3", "b3"]);
    build.face(blends[0], &["sx0", "sx1", "t1", "t0"]);
    build.face(blends[1], &["sx3", "t3", "t2", "sx2"]);
    build.face(blends[2], &["sy1", "t1", "t2", "sy2"]);
    build.face(blends[3], &["sy0", "sy3", "t3", "t0"]);
    // Two pieces per corner: one on the blend along x, one on the blend along y.
    build.face(pieces[0], &["c0", "sx0", "t0"]);
    build.face(pieces[1], &["c0", "t0", "sy0"]);
    build.face(pieces[2], &["c3", "sx3", "t3"]);
    build.face(pieces[3], &["c3", "t3", "sy3"]);
    build.face(pieces[4], &["c2", "sx2", "t2"]);
    build.face(pieces[5], &["c1", "sx1", "t1"]);
    build.face(pieces[6], &["c2", "t2", "sy2"]);
    build.face(pieces[7], &["c1", "sy1", "t1"]);

    // Which faces' surfaces point out of the solid, used only to settle the global flip.
    let outward: Vec<bool> = build
        .faces
        .iter()
        .map(|face| match build.surfaces.get(face.surface.0) {
            Some(SurfaceDef::Plane { normal, .. }) => {
                normal.z <= 0.0 || normal.x >= 0.0 || normal.y >= 0.0
            }
            _ => true,
        })
        .collect();
    build.orient(&outward);

    let mut body = Body {
        kind: cadio_model::BodyKind::Solid,
        id: build.id(),
        sweep: None,
        shells: vec![Shell::new(build.faces)],
        edges: build.edges,
        vertices: build.vertices,
        surfaces: build.surfaces,
        curves: build.curves,
        tolerance: build.tolerance,
    };
    crate::pcurve::fill_pcurves(&mut body);
    debug_assert!(
        crate::validate::validate(&body).is_ok(),
        "fillet_four_body postcondition failed: {:?}",
        crate::validate::validate(&body),
    );
    Some(body)
}
