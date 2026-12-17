use super::*;

pub(super) fn closed_rim(
    c0: &CurveDef,
    c1: &CurveDef,
    mut edges: [(EntityId, Sense); 2],
    tolerance: Tolerance,
) -> Result<(SurfaceDef, Vec<Loop>), KernelError> {
    if let (
        CurveDef::Circle {
            centre: cen0,
            normal: n0,
            radius: r0,
            ..
        },
        CurveDef::Circle {
            centre: cen1,
            normal: n1,
            radius: r1,
            ..
        },
    ) = (c0, c1)
    {
        let ax = n0.normalized().ok_or(KernelError::Degenerate {
            what: "zero rim axis",
        })?;
        let other = n1.normalized().ok_or(KernelError::Degenerate {
            what: "zero offset rim axis",
        })?;
        if ax.cross(other).length() > tolerance.angular() {
            return Err(KernelError::Degenerate {
                what: "nonparallel circular rims",
            });
        }
        let axial = (*cen1 - *cen0).dot(ax);
        // A planar annulus has a hole. On a tube the two circles are opposite ends.
        let planar = axial.abs() <= tolerance.linear();
        let surface = if planar {
            if r1 > r0 {
                edges.swap(0, 1);
            }
            SurfaceDef::plane(*cen0, ax)
        } else if (r0 - r1).abs() <= tolerance.linear() {
            SurfaceDef::cylinder(*cen0, ax, *r0)
        } else {
            let slope = (r1 - r0) / axial;
            let apex = *cen0 + ax * (-*r0 / slope);
            SurfaceDef::cone(apex, ax, slope)
        };
        let loops = edges
            .into_iter()
            .enumerate()
            .map(|(i, (edge, sense))| Loop {
                internal: planar && i == 1,
                split: None,
                coedges: vec![Coedge {
                    edge,
                    sense,
                    pcurve: None,
                }],
            })
            .collect();
        return Ok((surface, loops));
    }
    Err(KernelError::unsupported(
        Capability::Boolean(BooleanOperation::Removal),
        "closed rim curve is not a circle",
    ))
}

/// A removed plane still trims a crossing wall. Where the wall touches it
/// tangentially there is no intersection after offset. That rim travels with
/// the retained wall and is bridged back to the original opening.
pub(super) fn tangent_contacts(
    body: &Body,
    openings: &BTreeSet<EntityId>,
    tolerance: Tolerance,
) -> Result<BTreeSet<(EntityId, EntityId)>, KernelError> {
    let adj = Adjacency::build(body);
    let mut released = BTreeSet::new();
    for cap in body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| openings.contains(&f.id))
    {
        let SurfaceDef::Plane { normal, .. } = req_surface(body, cap.surface)? else {
            continue;
        };
        let axis = *normal * cap.sense.sign();
        for c in cap.loops.iter().flat_map(|l| &l.coedges) {
            let Some(wall) = adj
                .edge_faces
                .get(&c.edge)
                .and_then(|ids| ids.iter().find(|id| !openings.contains(id)))
                .and_then(|id| find_face(body, *id))
            else {
                continue;
            };
            let surface = req_surface(body, wall.surface)?;
            let curve = req_curve(body, req_edge(body, c.edge)?.curve)?;
            if (0..=4).all(|i| {
                let n = surface_normal_at(surface, wall.sense, curve.point_at(f64::from(i) / 4.));
                n.dot(axis) > 0. && n.cross(axis).length() <= tolerance.angular()
            }) {
                released.insert((cap.id, c.edge));
            }
        }
    }
    Ok(released)
}
