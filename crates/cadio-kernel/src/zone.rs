//! The patches two **crossing** rims cut a cylinder into, and the faces they become.

use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, PCurve, Point2, Point3, Sense,
    SurfaceDef, SurfaceRef, Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;

/// One patch: the arc below and the arc above. The arcs are the intersection curves' own points, the same
/// for both surfaces that meet there; the parameter pair is read per face, in that face's own frame.
pub type Patch = (Vec<Point3>, Vec<Point3>);

/// The arced patches two crossing rims cut a cylinder into.
pub fn crossing_patches(
    surface: &SurfaceDef,
    first: &[Point3],
    second: &[Point3],
) -> Option<Vec<Patch>> {
    let SurfaceDef::Cylinder {
        origin,
        axis,
        radius,
    } = surface
    else {
        return None;
    };
    let axis = axis.normalized()?;
    // The frame a pcurve is written in, so a rim read here and a rim read from the topology are the
    // same run: one basis for a cylinder's angle across the whole kernel (`CurveDef::basis`).
    let (right, up) = CurveDef::basis(axis);
    let origin_vector = Vector3::from(*origin);
    let period = std::f64::consts::TAU;
    let angle_of = |point: &Point3| {
        let offset = Vector3::from(*point) - origin_vector;
        offset.dot(up).atan2(offset.dot(right))
    };
    let axial_of = |point: &Point3| (Vector3::from(*point) - origin_vector).dot(axis);
    let read = |points: &[Point3]| -> Vec<(f64, f64)> {
        let mut read: Vec<(f64, f64)> = points
            .iter()
            .map(|point| (angle_of(point), axial_of(point)))
            .collect();
        read.sort_by(|one, other| one.0.total_cmp(&other.0));
        for index in 1..read.len() {
            while read[index].0 - read[index - 1].0 > std::f64::consts::PI {
                read[index].0 -= period;
            }
        }
        read.sort_by(|one, other| one.0.total_cmp(&other.0));
        read
    };
    let along = |rim: &[(f64, f64)], angle: f64| -> f64 {
        let count = rim.len();
        let start = rim[0].0;
        let mut here = angle;
        while here < start {
            here += period;
        }
        while here >= start + period {
            here -= period;
        }
        let mut previous = (start, rim[0].1);
        for step in 1..=count {
            let (raw, z) = rim[step % count];
            let mut next = raw;
            if step == count {
                next = start + period;
            }
            while next <= previous.0 {
                next += period;
            }
            if here >= previous.0 && here <= next {
                let fraction = (here - previous.0) / (next - previous.0);
                return previous.1 + (z - previous.1) * fraction;
            }
            previous = (next, z);
        }
        rim[0].1
    };
    let one_read = read(first);
    let two_read = read(second);
    if one_read.len() < 4 || two_read.len() < 4 {
        return None;
    }
    let start_angle = one_read[0].0;
    let count = 128;
    let step = period / count as f64;
    let mut crossings: Vec<f64> = Vec::new();
    let mut previous = along(&one_read, start_angle) - along(&two_read, start_angle);
    for index in 1..=count {
        let angle = start_angle + step * index as f64;
        let current = along(&one_read, angle) - along(&two_read, angle);
        if current == 0.0 || previous.signum() != current.signum() {
            let fresh = crossings.last().is_none_or(|last| {
                let apart = (angle - last).abs();
                apart.min(period - apart) > step * 1.5
            });
            if fresh {
                crossings.push(angle);
            }
        }
        previous = current;
    }
    if crossings.len() > 1 {
        let apart = (crossings[0] + period - crossings[crossings.len() - 1]).abs();
        if apart <= step * 1.5 {
            crossings.pop();
        }
    }
    if crossings.len() < 2 || !crossings.len().is_multiple_of(2) {
        return None;
    }
    let place = |angle: f64, z: f64| -> Point3 {
        let point = origin_vector
            + right * (*radius * angle.cos())
            + up * (*radius * angle.sin())
            + axis * z;
        Point3::new(point.x, point.y, point.z)
    };
    // The crossing points, put into **both** curves: the two surfaces that meet here build their
    // patches from the same arcs, so the arcs must be the intersection's own points. The point is the
    // middle of the closest pair of samples, which depends on the curves alone — a point placed in one
    // surface's angular frame would differ from the other surface's by a fraction of a chord, and the
    // rim would then not be shared (140 edges used once).
    let mut one = first.to_vec();
    let mut two = second.to_vec();
    let mut cuts: Vec<(usize, usize, Point3)> = Vec::new();
    for angle in &crossings {
        let guess = place(
            *angle,
            (along(&one_read, *angle) + along(&two_read, *angle)) / 2.0,
        );
        let here = closest(&one, guess);
        let there = closest(&two, guess);
        let (from, to) = (one[here], two[there]);
        let crossing_point = Point3::new(
            (from.x + to.x) / 2.0,
            (from.y + to.y) / 2.0,
            (from.z + to.z) / 2.0,
        );
        one[here] = crossing_point;
        two[there] = crossing_point;
        cuts.push((here, there, crossing_point));
    }
    // The arc between two crossings is the part of the curve whose points lie **between** them in
    // angle. The crossing points are now the curves' own closest pair, so both surfaces that meet here
    // cut the same curve at the same index and build the same arcs.
    let inside = |theta: f64, from: f64, to: f64| -> bool {
        let mut here = theta;
        while here < from {
            here += period;
        }
        while here > from + period {
            here -= period;
        }
        here <= to + 1e-9
    };
    let score = |arc: &[Point3], from: f64, to: f64| {
        arc.iter()
            .filter(|point| inside(angle_of(point), from, to))
            .count()
    };
    let walk = |points: &[Point3], start: usize, stop: usize, forward: bool| -> Vec<Point3> {
        let total = points.len();
        let mut out = vec![points[start]];
        let mut index = start;
        for _ in 0..total {
            index = if forward {
                (index + 1) % total
            } else {
                (index + total - 1) % total
            };
            out.push(points[index]);
            if index == stop {
                break;
            }
        }
        out
    };
    let mut patches = Vec::new();
    for index in 0..cuts.len() {
        let (start_one, start_two, _) = cuts[index];
        let (stop_one, stop_two, _) = cuts[(index + 1) % cuts.len()];
        let from = crossings[index];
        let to = if index + 1 < crossings.len() {
            crossings[index + 1]
        } else {
            crossings[0] + period
        };
        // Which way to walk off the crossing is decided by where the very next point lies: scoring
        // whole walks lets both intervals pick the same direction, which builds one arc twice.
        let pick = |points: &[Point3], start: usize, stop: usize| -> Vec<Point3> {
            let total = points.len();
            let next = (start + 1) % total;
            let forward = inside(angle_of(&points[next]), from, to);
            let walked = walk(points, start, stop, forward);
            if walked
                .last()
                .is_some_and(|last| last.distance(points[stop]) < 1e-12)
            {
                return walked;
            }
            let other = walk(points, start, stop, !forward);
            if score(&walked, from, to) >= score(&other, from, to) {
                walked
            } else {
                other
            }
        };
        let mut first_arc = pick(&one, start_one, stop_one);
        let mut second_arc = pick(&two, start_two, stop_two);
        if first_arc.len() < 2 || second_arc.len() < 2 {
            return None;
        }
        let middle = (from + to) / 2.0;
        if along(&one_read, middle) > along(&two_read, middle) {
            std::mem::swap(&mut first_arc, &mut second_arc);
        }
        patches.push((first_arc, second_arc));
    }
    Some(patches)
}

fn closest(points: &[Point3], target: Point3) -> usize {
    let mut best = (f64::INFINITY, 0);
    for (index, point) in points.iter().enumerate() {
        let apart = point.distance(target);
        if apart < best.0 {
            best = (apart, index);
        }
    }
    best.1
}

/// The arcs already built, shared by every face that walks one.
#[derive(Default)]
pub struct Arcs {
    arcs: Vec<Arc>,
}

struct Arc {
    ends: (Point3, Point3),
    /// The arc's own middle: the two arcs of one patch share their ends but never their middle, so
    /// an arc is told apart from its neighbour by where it bulges.
    middle: Point3,
    edges: Vec<EntityId>,
    walked: bool,
}

/// The faces for a set of patches, each arc's edges shared between its neighbours.
pub fn add_patches(
    body: &mut Body,
    arcs: &mut Arcs,
    surface: &SurfaceDef,
    sense: Sense,
    patches: &[Patch],
) -> Result<(), KernelError> {
    let surface_ref = SurfaceRef(body.surfaces.len());
    body.surfaces.push(surface.clone());
    // The parameter pair of a point is read in **this** face's frame: the arcs are shared by the two
    // surfaces that meet there, but each surface has its own (angle, height).
    let frame = match surface {
        SurfaceDef::Cylinder { origin, axis, .. } => {
            let axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let (right, up) = CurveDef::basis(axis);
            Some((Vector3::from(*origin), right, up, axis))
        }
        _ => None,
    };
    let uv_of = |point: &Point3| -> Option<(f64, f64)> {
        let (origin, right, up, axis) = frame?;
        let offset = Vector3::from(*point) - origin;
        Some((offset.dot(up).atan2(offset.dot(right)), offset.dot(axis)))
    };
    for (below, above) in patches {
        let (Some(below_uv), Some(above_uv)) = (
            below.iter().map(uv_of).collect::<Option<Vec<(f64, f64)>>>(),
            above.iter().map(uv_of).collect::<Option<Vec<(f64, f64)>>>(),
        ) else {
            return Err(KernelError::unsupported(
                Capability::MassProperties,
                "a patch on a surface whose parameter pair this closure cannot read".to_owned(),
            ));
        };
        let below: Vec<(Point3, (f64, f64))> = below.iter().copied().zip(below_uv).collect();
        let above: Vec<(Point3, (f64, f64))> = above.iter().copied().zip(above_uv).collect();
        // A rim may carry the crossing point twice: the curve already had a sample there, and a repeated
        // point would make a zero-length edge that no neighbour can pair.
        let tidy = |rim: &[(Point3, (f64, f64))]| -> Vec<(Point3, (f64, f64))> {
            let mut out: Vec<(Point3, (f64, f64))> = Vec::new();
            for entry in rim {
                if out
                    .last()
                    .is_none_or(|last: &(Point3, (f64, f64))| last.0.distance(entry.0) > 1e-12)
                {
                    out.push(*entry);
                }
            }
            out
        };
        let below = tidy(&below);
        let above = tidy(&above);
        if below.len() < 2 || above.len() < 2 {
            return Err(KernelError::unsupported(
                Capability::MassProperties,
                "a patch's rim has fewer than two distinct points".to_owned(),
            ));
        }
        // A loop runs so that the face's material is on its left, and in the face's **own parameter
        // domain** that is a sign: for a cylinder, `∂θ × ∂h` points along −radial, so a face whose
        // material is inside the cylinder must run clockwise in (θ, h). The sign is read from the loop's
        // own (θ, h) polygon — a 3D normal does not exist here, because the band wraps round the axis
        // and its boundary polygon's normal cancels. Two faces of one lobe then walk their shared rims in
        // opposite senses, which is what `validate` asks for.
        let mut uv_polygon: Vec<(f64, f64)> = below.iter().map(|(_, uv)| *uv).collect();
        uv_polygon.extend(above.iter().rev().map(|(_, uv)| *uv));
        for index in 1..uv_polygon.len() {
            while uv_polygon[index].0 - uv_polygon[index - 1].0 > std::f64::consts::PI {
                uv_polygon[index].0 -= std::f64::consts::TAU;
            }
            while uv_polygon[index].0 - uv_polygon[index - 1].0 < -std::f64::consts::PI {
                uv_polygon[index].0 += std::f64::consts::TAU;
            }
        }
        let mut twice_area = 0.0_f64;
        for index in 0..uv_polygon.len() {
            let here = uv_polygon[index];
            let next = uv_polygon[(index + 1) % uv_polygon.len()];
            twice_area += here.0 * next.1 - next.0 * here.1;
        }
        // Whether these arcs are already walked by the other face of the lobe: that face set the loop's
        // direction, and this one has to run the **other** way round or the shell has an edge used twice
        // in one sense. Only the first face asks its own (θ, h) domain which way round to run.
        let already = arcs.arcs.iter().any(|candidate| {
            candidate.ends.0.distance(below[0].0) < 1e-6
                && candidate.ends.1.distance(below[below.len() - 1].0) < 1e-6
        });
        let turn_round = if already { true } else { twice_area > 0.0 };
        let (below, above) = if turn_round {
            (above.clone(), below.clone())
        } else {
            (below, above)
        };

        let mut coedges: Vec<Coedge> = Vec::new();
        let mut split = 0usize;
        for (rim, rim_index) in [(&below, 0usize), (&above, 1usize)] {
            let points: Vec<Point3> = rim.iter().map(|(point, _)| *point).collect();
            let index = arc_index(body, &mut arcs.arcs, &points)?;
            let forward = !arcs.arcs[index].walked;
            arcs.arcs[index].walked = true;
            // A shared arc is walked forwards by the first face that asks for it and backwards by the
            // second; `sense` is the face's own direction, and the two together say which way this face
            // runs each edge.
            let coedge_sense = if forward { sense } else { flip(sense) };
            let mut walked: Vec<Coedge> = arcs.arcs[index]
                .edges
                .iter()
                .zip(rim.windows(2))
                .map(|(edge, pair)| Coedge {
                    // The pcurve runs the way its **edge** runs, which is the order the arc was built
                    // in — the first face's. A face that walks the arc the other way states the pairs
                    // the other way round, and `sense` is what reads the rim backwards, once, when it
                    // walks it (docs/adr/0037). Keying this to `sense` instead would turn the rim round
                    // for a reversed face and leave it alone for a forward one, which is not what the
                    // edge did.
                    pcurve: Some(chord(pair[0].1, pair[1].1, forward)),
                    edge: *edge,
                    sense: coedge_sense,
                })
                .collect();
            if rim_index == 1 {
                walked.reverse();
                for coedge in &mut walked {
                    coedge.sense = flip(coedge.sense);
                }
            }
            coedges.extend(walked);
            if rim_index == 0 {
                split = coedges.len();
            }
        }
        if turn_round {
            // The loop now starts on the other rim; its turn index moves with it.
            split = coedges.len() - split;
        }
        let id = EntityId::new(9_800 + body.shells[0].faces.len() as u64);
        body.shells[0].faces.push(Face {
            domain: None,
            id,
            surface: surface_ref,
            sense,
            loops: vec![Loop {
                internal: false,
                coedges,
                split: Some(split),
            }],
            tolerance: body.tolerance,
        });
    }
    Ok(())
}

/// The rim a patch's two samples make in a cylinder's `(θ, h)`, in the direction its **edge** runs.
///
/// A patch is a sampled crossing, so its edges are the chords between the samples: the rim this face
/// sees is the run through the same pairs, stated as the line they make. The order is the edge's, never
/// the coedge's: `sense` reads the pcurve backwards the same way it reads the 3D curve backwards, and
/// applying it here as well would turn the rim round twice (docs/adr/0037).
fn chord(from: (f64, f64), to: (f64, f64), along_the_edge: bool) -> PCurve {
    let (from, to) = if along_the_edge {
        (from, to)
    } else {
        (to, from)
    };
    PCurve::Line2 {
        from: Point2::new(from.0, from.1),
        to: Point2::new(to.0, to.1),
    }
}

fn flip(sense: Sense) -> Sense {
    match sense {
        Sense::Forward => Sense::Reversed,
        Sense::Reversed => Sense::Forward,
    }
}

fn arc_index(body: &mut Body, arcs: &mut Vec<Arc>, arc: &[Point3]) -> Result<usize, KernelError> {
    if arc.len() < 2 {
        return Err(KernelError::unsupported(
            Capability::MassProperties,
            "an arc of a patch has fewer than two points".to_owned(),
        ));
    }
    let (first, last) = (arc[0], arc[arc.len() - 1]);
    let middle = arc[arc.len() / 2];
    if let Some(found) = arcs.iter().position(|candidate| {
        candidate.edges.len() + 1 == arc.len()
            && candidate.middle.distance(middle) < 1e-6
            && ((candidate.ends.0.distance(first) < 1e-6 && candidate.ends.1.distance(last) < 1e-6)
                || (candidate.ends.0.distance(last) < 1e-6
                    && candidate.ends.1.distance(first) < 1e-6))
    }) {
        return Ok(found);
    }
    let mut edges = Vec::new();
    for pair in arc.windows(2) {
        let delta = Vector3::from(pair[1]) - Vector3::from(pair[0]);
        let length = delta.length();
        if length <= 1e-12 {
            continue;
        }
        let start = EntityId::new(9_100 + body.vertices.len() as u64);
        let end = EntityId::new(9_100 + body.vertices.len() as u64 + 1);
        body.vertices.push(Vertex {
            id: start,
            point: pair[0],
            tolerance: body.tolerance,
        });
        body.vertices.push(Vertex {
            id: end,
            point: pair[1],
            tolerance: body.tolerance,
        });
        body.curves.push(CurveDef::Line {
            origin: pair[0],
            direction: delta * (1.0 / length),
            length,
        });
        let edge = EntityId::new(9_500 + body.edges.len() as u64);
        body.edges.push(Edge {
            id: edge,
            curve: CurveRef(body.curves.len() - 1),
            vertices: [start, end],
            tolerance: body.tolerance,
        });
        edges.push(edge);
    }
    arcs.push(Arc {
        ends: (first, last),
        middle,
        edges,
        walked: false,
    });
    Ok(arcs.len() - 1)
}

/// Weld the edges two faces built separately for the same rim.
///
/// A face's coedges are its own entities, so when two faces walk the same rim each builds its own edges:
/// the geometry is one, the topology is two, and the shell then has edges used more than twice. Welding
/// pairs them by their endpoints — the reversed pair for the face that walks it the other way round — so
/// one edge is used by exactly the two faces that share it.
pub fn weld(body: &mut Body) {
    let rounded = |point: Point3| {
        (
            (point.x * 1e6).round() as i64,
            (point.y * 1e6).round() as i64,
            (point.z * 1e6).round() as i64,
        )
    };
    let point_of = |body: &Body, id: EntityId| -> Option<Point3> {
        body.vertices
            .iter()
            .find(|vertex| vertex.id == id)
            .map(|vertex| vertex.point)
    };
    // One vertex per place: the chord endpoints are built per face, so without this the body has two
    // vertices for every edge end and its Euler characteristic is nowhere near the one a closed shell
    // implies.
    let mut canonical: std::collections::BTreeMap<(i64, i64, i64), EntityId> =
        std::collections::BTreeMap::new();
    let mut vertex_map: std::collections::BTreeMap<EntityId, EntityId> =
        std::collections::BTreeMap::new();
    for vertex in body.vertices.iter() {
        let key = rounded(vertex.point);
        let kept_id = *canonical.entry(key).or_insert(vertex.id);
        vertex_map.insert(vertex.id, kept_id);
    }
    for edge in body.edges.iter_mut() {
        for end in &mut edge.vertices {
            if let Some(found) = vertex_map.get(end) {
                *end = *found;
            }
        }
    }
    // Keep one vertex per place and only those the edges still name.
    let keep: std::collections::BTreeSet<EntityId> = canonical.values().copied().collect();
    let before = body.vertices.len();
    body.vertices.retain(|vertex| keep.contains(&vertex.id));
    if std::env::var("CADIO_WELD_TRACE").is_ok() {
        eprintln!(
            "weld: vertices {before} -> {}, edges {}",
            body.vertices.len(),
            body.edges.len()
        );
    }

    type Key = (i64, i64, i64);
    type Edge = (Key, Key);
    let mut kept: std::collections::BTreeMap<Edge, EntityId> = std::collections::BTreeMap::new();
    let mut replace: Vec<(EntityId, EntityId, bool)> = Vec::new();
    for face in body.shells.iter().flat_map(|shell| shell.faces.clone()) {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                let Some(edge) = body
                    .edges
                    .iter()
                    .find(|edge| edge.id == coedge.edge)
                    .cloned()
                else {
                    continue;
                };
                let (Some(start), Some(end)) = (
                    point_of(body, edge.vertices[0]),
                    point_of(body, edge.vertices[1]),
                ) else {
                    continue;
                };
                let (one, two) = (rounded(start), rounded(end));
                if let Some(found) = kept.get(&(one, two)) {
                    if *found != edge.id {
                        replace.push((edge.id, *found, false));
                    }
                } else if let Some(found) = kept.get(&(two, one)) {
                    if *found != edge.id {
                        replace.push((edge.id, *found, true));
                    }
                } else {
                    kept.insert((one, two), edge.id);
                }
            }
        }
    }
    for (from, to, flip_it) in &replace {
        for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
            for loop_ in &mut face.loops {
                for coedge in &mut loop_.coedges {
                    if coedge.edge == *from {
                        coedge.edge = *to;
                        if *flip_it {
                            // The kept edge runs the other way from the one this coedge was reading, so
                            // the sense flips *and* the stated rim turns with it: the pcurve runs the way
                            // its edge runs, and the edge now runs the other way (docs/adr/0037).
                            coedge.sense = flip_sense(coedge.sense);
                            if let Some(PCurve::Line2 { from, to }) = &mut coedge.pcurve {
                                std::mem::swap(from, to);
                            }
                        }
                    }
                }
            }
        }
        body.edges.retain(|edge| edge.id != *from);
    }
}

fn flip_sense(sense: Sense) -> Sense {
    flip(sense)
}
