use super::curved::{build_open_rim_surface, orient_rim_wall_sense};
use super::offset::{
    OffsetIncidence, compute_offset_edge_curve, compute_offset_vertex, fill_nurbs_trim_pcurves,
};
use super::offset_surface::offset_surface_def;
use super::rim::closed_rim;
use super::*;

/// Thicken an open `BodyKind::Sheet` into a watertight `BodyKind::Solid`.
///
/// Positive `thickness` thickens along the sheet's outward normal; negative `thickness` thickens
/// along the opposite direction.
pub fn thicken_sheet(
    sheet: &Body,
    thickness: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if sheet.kind != BodyKind::Sheet {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "thicken_sheet requires a BodyKind::Sheet",
        ));
    }
    if sheet.shells.is_empty() || sheet.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "sheet body has no faces",
        });
    }
    if !thickness.is_finite() || thickness == 0.0 {
        return Err(KernelError::Degenerate {
            what: "thickness must be finite and non-zero",
        });
    }
    check_tolerance(tolerance)?;

    let sheet_faces: Vec<&Face> = sheet.shells.iter().flat_map(|s| &s.faces).collect();
    let mut base_offsets: Vec<(EntityId, SurfaceDef, Sense, Option<Domain>)> =
        Vec::with_capacity(sheet_faces.len());
    for face in &sheet_faces {
        let surface = sheet
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?;
        let (off_surf, off_dom) = offset_surface_def(sheet, face, surface, thickness, tolerance)?;
        base_offsets.push((face.id, off_surf, face.sense, off_dom));
    }

    // Recompute offset vertex positions and offset curves.
    let adj = Adjacency::build(sheet);
    let empty_released = BTreeSet::new();
    let incidence = OffsetIncidence::build(sheet, &empty_released);
    let mut new_vertex_pts: BTreeMap<EntityId, Point3> = BTreeMap::new();
    for vertex in &sheet.vertices {
        let pt = compute_offset_vertex(
            sheet,
            vertex,
            &incidence.faces,
            incidence.for_vertex(vertex.id),
            &base_offsets,
            thickness,
            tolerance,
        )?;
        new_vertex_pts.insert(vertex.id, pt);
    }

    let mut off_curves: BTreeMap<EntityId, CurveDef> = BTreeMap::new();
    for edge in &sheet.edges {
        let curve = compute_offset_edge_curve(
            sheet,
            edge,
            &incidence.faces,
            incidence.for_edge(edge.id),
            &base_offsets,
            &new_vertex_pts,
            thickness,
            tolerance,
        )?;
        off_curves.insert(edge.id, curve);
    }

    // Build unified solid using sequential Builder IDs.
    let mut b = SolidAssembler::new(tolerance);
    let mut base_v_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut off_v_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for vertex in &sheet.vertices {
        let bv = b.add_vertex(vertex.point);
        let ov = b.add_vertex(*new_vertex_pts.get(&vertex.id).ok_or(
            KernelError::InvalidTopology {
                check: "missing offset vertex",
            },
        )?);
        base_v_map.insert(vertex.id, bv);
        off_v_map.insert(vertex.id, ov);
    }

    let mut base_e_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    let mut off_e_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for edge in &sheet.edges {
        let orig_curve = sheet
            .curve(edge.curve)
            .ok_or(KernelError::InvalidTopology {
                check: "missing edge curve",
            })?
            .clone();
        let bv0 = base_v_map[&edge.vertices[0]];
        let bv1 = base_v_map[&edge.vertices[1]];
        let be = b.add_edge(orig_curve, [bv0, bv1]);
        base_e_map.insert(edge.id, be);

        let off_curve = off_curves[&edge.id].clone();
        let ov0 = off_v_map[&edge.vertices[0]];
        let ov1 = off_v_map[&edge.vertices[1]];
        let oe = b.add_edge(off_curve, [ov0, ov1]);
        off_e_map.insert(edge.id, oe);
    }

    // Orient base and offset faces oppositely so outward normals point out of the solid.
    let flip_base = thickness > 0.0;
    let flip_off = thickness < 0.0;

    for (idx, face) in sheet_faces.iter().enumerate() {
        let base_surf = sheet
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "missing face surface",
            })?
            .clone();
        let base_sense = if flip_base {
            flip_sense(face.sense)
        } else {
            face.sense
        };
        let base_loops = remap_loops(&face.loops, &base_e_map, flip_base);
        b.add_face(base_surf, base_sense, base_loops, face.domain);

        let (_, off_surf, _, off_dom) = &base_offsets[idx];
        let off_sense = if flip_off {
            flip_sense(face.sense)
        } else {
            face.sense
        };
        let off_loops = offset_loops(&face.loops, &off_e_map, flip_off);
        b.add_face(off_surf.clone(), off_sense, off_loops, *off_dom);
    }

    // Bridge every 1-use boundary rim edge with a side-wall face.
    // Side edges connecting base_v <-> off_v are shared by adjacent rim walls.
    let mut side_edges: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for (edge_id, face_ids) in &adj.edge_faces {
        if face_ids.len() != 1 {
            continue;
        }
        let orig_edge = sheet.edge(*edge_id).ok_or(KernelError::InvalidTopology {
            check: "missing rim edge",
        })?;
        // Find the coedge sense on the single adjacent sheet face.
        let adj_face = find_face(sheet, face_ids[0]).ok_or(KernelError::InvalidTopology {
            check: "missing adjacent face",
        })?;
        let sheet_coedge_sense =
            find_coedge_sense(adj_face, *edge_id).ok_or(KernelError::InvalidTopology {
                check: "missing coedge on rim",
            })?;
        // In the solid, `base_face` has `remap_loops(..., flip_base)` and `off_face` has
        // `remap_loops(..., flip_off)`.
        // When `thickness > 0` (`flip_base = true, flip_off = false`):
        // - `base_face` uses `base_e` with `flip_sense(sheet_coedge_sense)`
        // - `off_face` uses `off_e` with `sheet_coedge_sense`
        // So the side-wall face MUST use `base_e` with `sheet_coedge_sense` and `off_e` with
        // `flip_sense(sheet_coedge_sense)`.
        // When `thickness < 0` (`flip_base = false, flip_off = true`):
        // - `base_face` uses `base_e` with `sheet_coedge_sense`
        // - `off_face` uses `off_e` with `flip_sense(sheet_coedge_sense)`
        // So the side-wall face MUST use `base_e` with `flip_sense(sheet_coedge_sense)` and
        // `off_e` with `sheet_coedge_sense`.
        let base_e = base_e_map[edge_id];
        let off_e = off_e_map[edge_id];
        let base_sense = if flip_base {
            sheet_coedge_sense
        } else {
            flip_sense(sheet_coedge_sense)
        };
        let off_sense = if flip_off {
            sheet_coedge_sense
        } else {
            flip_sense(sheet_coedge_sense)
        };

        let [v0, v1] = orig_edge.vertices;
        let is_closed_edge = v0 == v1;
        if is_closed_edge {
            // Closed circular rim (e.g. spherical cap or cylinder rim).
            let orig_curve = req_curve(sheet, orig_edge.curve)?;
            let (wall_surf, loops) = closed_rim(
                orig_curve,
                &off_curves[edge_id],
                [(base_e, base_sense), (off_e, off_sense)],
                tolerance,
            )?;
            let wall_sense = orient_rim_wall_sense(
                &wall_surf,
                orig_curve,
                &off_curves[edge_id],
                adj_face,
                sheet_coedge_sense,
                sheet,
            )?;
            b.add_face(wall_surf, wall_sense, loops, None);
        } else {
            // Open edge: 4-coedge quad loop.
            let p_b0 = req_vertex(sheet, v0)?;
            let p_b1 = req_vertex(sheet, v1)?;
            let se0 = *side_edges.entry(v0).or_insert_with(|| {
                b.add_edge(
                    CurveDef::line(p_b0, new_vertex_pts[&v0]),
                    [base_v_map[&v0], off_v_map[&v0]],
                )
            });
            let se1 = *side_edges.entry(v1).or_insert_with(|| {
                b.add_edge(
                    CurveDef::line(p_b1, new_vertex_pts[&v1]),
                    [base_v_map[&v1], off_v_map[&v1]],
                )
            });

            // Build coedge chain:
            // If `base_sense == Forward`: v0 -> v1 (base_e, F), then v1 -> v1_off (se1, F),
            //   then v1_off -> v0_off (off_e, R), then v0_off -> v0 (se0, R).
            // If `base_sense == Reversed`: v1 -> v0 (base_e, R), then v0 -> v0_off (se0, F),
            //   then v0_off -> v1_off (off_e, F), then v1_off -> v1 (se1, R).
            let coedges = if base_sense == Sense::Forward {
                vec![
                    Coedge {
                        edge: base_e,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: se1,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: off_e,
                        sense: off_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: se0,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ]
            } else {
                vec![
                    Coedge {
                        edge: base_e,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: se0,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: off_e,
                        sense: off_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: se1,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ]
            };

            let c0 = req_curve(sheet, orig_edge.curve)?;
            let c1 = &off_curves[edge_id];
            let (wall_surf, wall_dom) = build_open_rim_surface(
                c0,
                c1,
                p_b0,
                p_b1,
                new_vertex_pts[&v0],
                new_vertex_pts[&v1],
                tolerance,
            )?;
            let wall_sense =
                orient_rim_wall_sense(&wall_surf, c0, c1, adj_face, sheet_coedge_sense, sheet)?;
            b.add_face(
                wall_surf,
                wall_sense,
                vec![Loop {
                    internal: false,
                    split: None,
                    coedges,
                }],
                wall_dom,
            );
        }
    }

    let mut out = b.finish(BodyKind::Solid);
    pcurve::fill_pcurves(&mut out);
    fill_nurbs_trim_pcurves(&mut out);
    map_validation(validate(&out))?;
    Ok(out)
}

/// Build an open `BodyKind::Sheet` from one or more NURBS surface patches.
///
/// Each patch becomes a four-sided face carried by the patch's own surface, its boundary loops
/// taken at the patch's `u`/`v` domain and their pcurves restated by [`crate::pcurve`]. Nothing is
/// approximated: a patch that does not validate is refused in the patch's own words.
pub fn sheet_body_from_surfaces(
    surfaces: &[NurbsSurface],
    tolerance: Tolerance,
) -> Result<Body, String> {
    if surfaces.is_empty() {
        return Err("cannot build a sheet body from zero NURBS surfaces".to_owned());
    }
    let mut builder = Builder::new();
    let mut body_surfaces = Vec::with_capacity(surfaces.len());
    let mut curves = Vec::with_capacity(surfaces.len() * 4);
    let mut edges = Vec::with_capacity(surfaces.len() * 4);
    let mut vertices = Vec::with_capacity(surfaces.len() * 4);
    let mut faces = Vec::with_capacity(surfaces.len());

    for surf in surfaces {
        surf.validate().map_err(|error| error.to_string())?;
        let nu = surf.control.len();
        let nv = surf.control[0].len();
        let u0 = *surf.knots_u.first().ok_or("empty u knots")?;
        let u1 = *surf.knots_u.last().ok_or("empty u knots")?;
        let v0 = *surf.knots_v.first().ok_or("empty v knots")?;
        let v1 = *surf.knots_v.last().ok_or("empty v knots")?;

        let v00 = builder.id();
        let v10 = builder.id();
        let v11 = builder.id();
        let v01 = builder.id();
        for (id, u, v) in [(v00, u0, v0), (v10, u1, v0), (v11, u1, v1), (v01, u0, v1)] {
            vertices.push(Vertex {
                id,
                point: crate::nurbs::evaluate(surf, u, v).0,
                tolerance,
            });
        }

        let c_bot = cadio_model::nurbs::NurbsCurve::new(
            surf.degree_u,
            (0..nu).map(|i| surf.control[i][0]).collect(),
            (0..nu).map(|i| surf.weights[i][0]).collect(),
            surf.knots_u.clone(),
        )
        .map_err(|error| error.to_string())?;
        let c_right = cadio_model::nurbs::NurbsCurve::new(
            surf.degree_v,
            surf.control[nu - 1].clone(),
            surf.weights[nu - 1].clone(),
            surf.knots_v.clone(),
        )
        .map_err(|error| error.to_string())?;
        let c_top = cadio_model::nurbs::NurbsCurve::new(
            surf.degree_u,
            (0..nu).map(|i| surf.control[i][nv - 1]).collect(),
            (0..nu).map(|i| surf.weights[i][nv - 1]).collect(),
            surf.knots_u.clone(),
        )
        .map_err(|error| error.to_string())?;
        let c_left = cadio_model::nurbs::NurbsCurve::new(
            surf.degree_v,
            surf.control[0].clone(),
            surf.weights[0].clone(),
            surf.knots_v.clone(),
        )
        .map_err(|error| error.to_string())?;

        let mut push_edge = |curve: cadio_model::nurbs::NurbsCurve, a: EntityId, b: EntityId| {
            let cref = CurveRef(curves.len());
            curves.push(CurveDef::Nurbs(curve));
            let eid = builder.id();
            edges.push(Edge {
                id: eid,
                curve: cref,
                vertices: [a, b],
                tolerance,
            });
            eid
        };

        let e_bot = push_edge(c_bot, v00, v10);
        let e_right = push_edge(c_right, v10, v11);
        let e_top = push_edge(c_top, v01, v11);
        let e_left = push_edge(c_left, v00, v01);

        let sref = SurfaceRef(body_surfaces.len());
        body_surfaces.push(SurfaceDef::Nurbs(Box::new(surf.clone())));

        faces.push(Face {
            id: builder.id(),
            surface: sref,
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    Coedge {
                        edge: e_bot,
                        sense: Sense::Forward,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(u0, v0),
                            to: Point2::new(u1, v0),
                        }),
                    },
                    Coedge {
                        edge: e_right,
                        sense: Sense::Forward,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(u1, v0),
                            to: Point2::new(u1, v1),
                        }),
                    },
                    Coedge {
                        edge: e_top,
                        sense: Sense::Reversed,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(u0, v1),
                            to: Point2::new(u1, v1),
                        }),
                    },
                    Coedge {
                        edge: e_left,
                        sense: Sense::Reversed,
                        pcurve: Some(PCurve::Line2 {
                            from: Point2::new(u0, v0),
                            to: Point2::new(u0, v1),
                        }),
                    },
                ],
            }],
            domain: Some(Domain::new(u0, u1, v0, v1)),
            tolerance,
        });
    }

    let mut body = Body {
        id: builder.id(),
        kind: BodyKind::Sheet,
        shells: vec![Shell::new(faces)],
        vertices,
        edges,
        surfaces: body_surfaces,
        curves,
        tolerance,
        sweep: None,
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}
