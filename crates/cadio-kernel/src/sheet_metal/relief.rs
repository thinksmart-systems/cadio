//! Shared sheet metal flange-tree planner, edge selector resolution, and corner relief geometry.
//!
//! Computes one canonical topological/geometric layout ([`ResolvedSheetMetal`]) consumed identically
//! by the 3D folded B-Rep builder (`flange.rs`) and the 2D flat-pattern unfolder (`unfold.rs`).

use std::collections::BTreeMap;

use cadio_model::sheet_metal::{
    BendDirection, BendSpec, CornerReliefKind, CornerReliefSpec, SheetMetalModel,
};
use cadio_model::{Plane, Point2, Point3, Turn, Vector2, Vector3};

use crate::capability::Capability;
use crate::error::KernelError;

use super::bend_table::{BendMetrics, bend_metrics_for};

/// One oriented boundary segment in a flange's local 2D `(u, v)` coordinate system.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BoundaryEdge {
    /// Straight free sheet edge (`from -> to`, material on the left).
    FreeLine { from: Point2, to: Point2 },
    /// Circular-arc free sheet edge (e.g. concave `Obround` corner relief wall).
    FreeArc {
        centre: Point2,
        radius: f64,
        from: Point2,
        to: Point2,
        turn: Turn,
    },
    /// Open bend portal leaving a parent flange into child bend `bend_id`.
    BendExit {
        bend_id: String,
        from: Point2,
        to: Point2,
    },
    /// Open bend portal entering a child flange from parent bend `bend_id`.
    BendEntry {
        bend_id: String,
        from: Point2,
        to: Point2,
    },
}

impl BoundaryEdge {
    pub(crate) fn start(&self) -> Point2 {
        match *self {
            Self::FreeLine { from, .. }
            | Self::FreeArc { from, .. }
            | Self::BendExit { from, .. }
            | Self::BendEntry { from, .. } => from,
        }
    }

    pub(crate) fn end(&self) -> Point2 {
        match *self {
            Self::FreeLine { to, .. }
            | Self::FreeArc { to, .. }
            | Self::BendExit { to, .. }
            | Self::BendEntry { to, .. } => to,
        }
    }
}

/// One 2D segment in a corner relief pocket contour (in local flange coordinates).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LocalReliefSegment {
    Line {
        from: Point2,
        to: Point2,
    },
    Arc {
        centre: Point2,
        radius: f64,
        from: Point2,
        to: Point2,
        turn: Turn,
    },
}

/// Resolved corner relief pocket associated with a flange and bend(s).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ResolvedRelief {
    pub(crate) flange_id: String,
    pub(crate) bend_id: String,
    pub(crate) kind: CornerReliefKind,
    /// Closed 2D pocket contour in `flange_id`'s local `(u, v)` coordinates.
    pub(crate) contour: Vec<LocalReliefSegment>,
}

/// Orthonormal right-handed 3D frame for a planar flange.
///
/// Bottom planar face lies on `z_local = 0` (`-normal`), top face on `z_local = t` (`+normal`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FlangeFrame3D {
    pub(crate) origin: Point3,
    pub(crate) x_axis: Vector3,
    pub(crate) y_axis: Vector3,
    pub(crate) normal: Vector3,
}

impl FlangeFrame3D {
    pub(crate) fn from_plane(plane: Plane) -> Self {
        let normal = plane
            .normal
            .normalized()
            .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        let x_axis = plane
            .x_axis
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let y_axis = normal
            .cross(x_axis)
            .normalized()
            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
        Self {
            origin: plane.origin,
            x_axis,
            y_axis,
            normal,
        }
    }

    pub(crate) fn point_at(&self, u: f64, v: f64, z: f64) -> Point3 {
        self.origin + self.x_axis * u + self.y_axis * v + self.normal * z
    }

    pub(crate) fn dir_at(&self, du: f64, dv: f64) -> Vector3 {
        self.x_axis * du + self.y_axis * dv
    }
}

/// Rigid right-handed 2D affine frame mapping a flange's local `(u, v)` into global flat space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FlatFrame2D {
    pub(crate) origin: Point2,
    pub(crate) u_axis: Vector2,
    pub(crate) v_axis: Vector2,
}

impl FlatFrame2D {
    pub(crate) fn identity() -> Self {
        Self {
            origin: Point2::new(0.0, 0.0),
            u_axis: Vector2::new(1.0, 0.0),
            v_axis: Vector2::new(0.0, 1.0),
        }
    }

    pub(crate) fn point_at(&self, p: Point2) -> Point2 {
        Point2::new(
            self.origin.x + self.u_axis.x * p.x + self.v_axis.x * p.y,
            self.origin.y + self.u_axis.y * p.x + self.v_axis.y * p.y,
        )
    }
}

/// Resolved flange node in the sheet metal tree.
#[derive(Clone, Debug)]
pub(crate) struct ResolvedFlange {
    #[allow(dead_code)]
    pub(crate) id: String,
    pub(crate) frame_3d: FlangeFrame3D,
    pub(crate) frame_2d: FlatFrame2D,
    /// Closed CCW outer boundary loop in local `(u, v)` coordinates.
    pub(crate) boundary: Vec<BoundaryEdge>,
    /// CW interior holes in local `(u, v)` coordinates.
    pub(crate) holes: Vec<Vec<Point2>>,
    /// Corner relief pockets cut into this flange.
    pub(crate) reliefs: Vec<ResolvedRelief>,
}

/// Resolved bend connecting `parent_flange` to `child_flange`.
#[derive(Clone, Debug)]
pub(crate) struct ResolvedBend {
    pub(crate) id: String,
    pub(crate) parent_flange: String,
    pub(crate) child_flange: String,
    pub(crate) direction: BendDirection,
    pub(crate) metrics: BendMetrics,
    /// Parent portal endpoints `(p0, p1)` in parent's local 2D frame (CCW along parent outer loop).
    pub(crate) parent_p0: Point2,
    pub(crate) parent_p1: Point2,
    /// Unfolded bend centerline endpoints in global flat-pattern 2D space.
    pub(crate) flat_centerline_start: Point2,
    pub(crate) flat_centerline_end: Point2,
    /// Unfolded bend allowance strip polygon (4 CCW vertices) in global flat-pattern 2D space.
    pub(crate) flat_strip_quad: [Point2; 4],
}

/// Complete resolved sheet metal geometry tree ready for 3D B-Rep build and 2D unfolding.
#[derive(Clone, Debug)]
pub(crate) struct ResolvedSheetMetal {
    pub(crate) thickness_mm: f64,
    /// Flanges in deterministic topological parent-before-child order (`"base"` first).
    pub(crate) flange_order: Vec<String>,
    pub(crate) flanges: BTreeMap<String, ResolvedFlange>,
    /// Bends keyed by `bend_id` in deterministic `BTreeMap` order.
    pub(crate) bends: BTreeMap<String, ResolvedBend>,
}

#[derive(Clone)]
struct EdgeAttachment {
    spec: BendSpec,
    metrics: BendMetrics,
}

/// Resolve a [`SheetMetalModel`] into its exact flange-and-bend layout in both 3D and 2D flat space.
pub(crate) fn resolve_sheet_metal(
    model: &SheetMetalModel,
) -> Result<ResolvedSheetMetal, KernelError> {
    validate_model_params(model)?;

    let base_plane = resolve_base_plane(model.base.plane.as_deref())?;
    let base_raw: Vec<Point2> = model
        .base
        .resolved_points()
        .map_err(|_| KernelError::Degenerate {
            what: "invalid base flange outline",
        })?
        .into_iter()
        .map(|p| Point2::new(p[0], p[1]))
        .collect();
    if signed_area2(&base_raw) <= 1e-9 {
        return Err(KernelError::Degenerate {
            what: "base flange outline must have positive counter-clockwise area",
        });
    }

    let base_holes: Vec<Vec<Point2>> = model
        .base
        .holes
        .iter()
        .map(|h| {
            let mut pts: Vec<Point2> = h.iter().map(|p| Point2::new(p[0], p[1])).collect();
            if signed_area2(&pts) > 0.0 {
                pts.reverse();
            }
            pts
        })
        .collect();

    // Group bends by parent flange preserving input order inside each parent.
    let mut children_by_parent: BTreeMap<String, Vec<BendSpec>> = BTreeMap::new();
    for bend in &model.bends {
        children_by_parent
            .entry(bend.parent_flange.clone())
            .or_default()
            .push(bend.clone());
    }

    let mut flange_order = Vec::new();
    let mut flanges: BTreeMap<String, ResolvedFlange> = BTreeMap::new();
    let mut bends: BTreeMap<String, ResolvedBend> = BTreeMap::new();

    build_flange_recursive(
        "base",
        None,
        &base_raw,
        base_holes,
        FlangeFrame3D::from_plane(base_plane),
        FlatFrame2D::identity(),
        model.thickness_mm,
        &children_by_parent,
        &mut flange_order,
        &mut flanges,
        &mut bends,
    )?;

    Ok(ResolvedSheetMetal {
        thickness_mm: model.thickness_mm,
        flange_order,
        flanges,
        bends,
    })
}

fn validate_model_params(model: &SheetMetalModel) -> Result<(), KernelError> {
    if !model.thickness_mm.is_finite() || model.thickness_mm <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "sheet metal thickness_mm must be finite and > 0",
        });
    }
    if !model.default_k_factor.is_finite()
        || model.default_k_factor <= 0.0
        || model.default_k_factor > 1.0
    {
        return Err(KernelError::unsupported(
            Capability::Thickness,
            format!(
                "sheet metal k_factor ({}) must be finite and in (0.0, 1.0]",
                model.default_k_factor
            ),
        ));
    }
    if !model.default_inside_radius_mm.is_finite() || model.default_inside_radius_mm < 0.0 {
        return Err(KernelError::Degenerate {
            what: "sheet metal inside_radius_mm must be finite and >= 0",
        });
    }
    for bend in &model.bends {
        let _ = bend_metrics_for(bend, model.thickness_mm)?;
        if !bend.flange_length_mm.is_finite() || bend.flange_length_mm <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "sheet metal flange_length_mm must be finite and > 0",
            });
        }
        if let Some(relief) = &bend.relief {
            relief
                .validate()
                .map_err(|reason| KernelError::unsupported(Capability::Thickness, reason))?;
        }
    }
    model
        .validate()
        .map_err(|reason| KernelError::unsupported(Capability::Thickness, reason))?;
    Ok(())
}

fn resolve_base_plane(name: Option<&str>) -> Result<Plane, KernelError> {
    cadio_model::commands::plane(name)
        .map_err(|reason| KernelError::unsupported(Capability::Thickness, reason))
}

#[allow(clippy::too_many_arguments)]
fn build_flange_recursive(
    flange_id: &str,
    entry_bend: Option<(&str, usize)>,
    raw_vertices: &[Point2],
    holes: Vec<Vec<Point2>>,
    frame_3d: FlangeFrame3D,
    frame_2d: FlatFrame2D,
    thickness_mm: f64,
    children_by_parent: &BTreeMap<String, Vec<BendSpec>>,
    flange_order: &mut Vec<String>,
    flanges: &mut BTreeMap<String, ResolvedFlange>,
    bends: &mut BTreeMap<String, ResolvedBend>,
) -> Result<(), KernelError> {
    let m = raw_vertices.len();
    if m < 3 {
        return Err(KernelError::Degenerate {
            what: "flange outline must have at least 3 vertices",
        });
    }

    let is_child = entry_bend.is_some();
    let entry_edge_idx = entry_bend.map(|(_, idx)| idx);

    // Map each child bend onto its parent polygon edge index.
    let mut edge_bends: BTreeMap<usize, EdgeAttachment> = BTreeMap::new();
    if let Some(child_specs) = children_by_parent.get(flange_id) {
        for spec in child_specs {
            let edge_idx = resolve_edge_selector(
                flange_id,
                &spec.edge_selector,
                raw_vertices,
                is_child,
                entry_edge_idx,
            )
            .map_err(|err| {
                KernelError::unsupported(
                    Capability::Thickness,
                    format!("bend `{}`: {err}", spec.id),
                )
            })?;
            if Some(edge_idx) == entry_edge_idx {
                return Err(KernelError::unsupported(
                    Capability::Thickness,
                    format!(
                        "bend `{}` cannot attach to entry bend edge of child flange `{flange_id}`",
                        spec.id
                    ),
                ));
            }
            if let Some(existing) = edge_bends.get(&edge_idx) {
                return Err(KernelError::unsupported(
                    Capability::Thickness,
                    format!(
                        "flange `{flange_id}` edge `{}` already carries bend `{}`; cannot attach `{}`",
                        spec.edge_selector, existing.spec.id, spec.id
                    ),
                ));
            }
            let metrics = bend_metrics_for(spec, thickness_mm)?;
            edge_bends.insert(
                edge_idx,
                EdgeAttachment {
                    spec: spec.clone(),
                    metrics,
                },
            );
        }
    }

    // Compute per-edge inward OSSB inset and unit edge/inward directions.
    let mut edge_dirs = Vec::with_capacity(m);
    let mut inward_dirs = Vec::with_capacity(m);
    let mut edge_insets = Vec::with_capacity(m);
    for i in 0..m {
        let a = raw_vertices[i];
        let b = raw_vertices[(i + 1) % m];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len = (dx * dx + dy * dy).sqrt();
        if len <= 1e-6 {
            return Err(KernelError::Degenerate {
                what: "flange polygon contains a zero-length edge",
            });
        }
        let dir = Vector2::new(dx / len, dy / len);
        // For CCW outer loop, interior lies to the LEFT of dir: (-dir.y, dir.x).
        let inward = Vector2::new(-dir.y, dir.x);
        let inset = edge_bends
            .get(&i)
            .map_or(0.0, |att| att.metrics.outside_setback_mm);
        edge_dirs.push(dir);
        inward_dirs.push(inward);
        edge_insets.push(inset);
    }

    // Intersect adjacent inset lines to get trimmed flange corner vertices `trim_v[i]`.
    let mut trim_v = Vec::with_capacity(m);
    for i in 0..m {
        let prev = (i + m - 1) % m;
        let p_prev = offset_point(raw_vertices[prev], inward_dirs[prev], edge_insets[prev]);
        let p_curr = offset_point(raw_vertices[i], inward_dirs[i], edge_insets[i]);
        let corner = intersect_lines_2d(p_prev, edge_dirs[prev], p_curr, edge_dirs[i]).ok_or(
            KernelError::Degenerate {
                what: "adjacent flange edges are collinear or degenerate after bend setback",
            },
        )?;
        trim_v.push(corner);
    }

    // Validate surviving trimmed edge spans are positive and preserve CCW orientation.
    if signed_area2(&trim_v) <= 1e-6 {
        return Err(KernelError::unsupported(
            Capability::Thickness,
            format!("bend setbacks collapse flange `{flange_id}` to zero or negative flat area"),
        ));
    }
    let mut trim_lengths = Vec::with_capacity(m);
    for i in 0..m {
        let a = trim_v[i];
        let b = trim_v[(i + 1) % m];
        let seg = Vector2::new(b.x - a.x, b.y - a.y);
        let proj = seg.x * edge_dirs[i].x + seg.y * edge_dirs[i].y;
        if proj <= 1e-4 {
            return Err(KernelError::unsupported(
                Capability::Thickness,
                format!(
                    "bend setbacks on flange `{flange_id}` leave non-positive edge length ({proj:.4} mm)"
                ),
            ));
        }
        trim_lengths.push(proj);
    }

    // Plan corner transitions at each corner `i` (between incoming edge `prev` and outgoing edge `i`).
    let mut corner_trim_prev = vec![0.0f64; m]; // retreat from trim_v[i] back along edge `prev`
    let mut corner_trim_curr = vec![0.0f64; m]; // advance from trim_v[i] forward along edge `i`
    let mut corner_segments: Vec<Vec<BoundaryEdge>> = vec![Vec::new(); m];
    let mut reliefs: Vec<ResolvedRelief> = Vec::new();

    for i in 0..m {
        let prev = (i + m - 1) % m;
        let prev_att = edge_bends.get(&prev);
        let curr_att = edge_bends.get(&i);

        match (prev_att, curr_att) {
            (Some(att_p), Some(att_c)) => {
                // Two adjacent bends meet at corner `i`: always cut a clean corner relief pocket
                // so the two 3D bends never collide at their tangent intersection.
                let spec = att_p.spec.relief.or(att_c.spec.relief).unwrap_or_else(|| {
                    CornerReliefSpec::defaults_for(
                        CornerReliefKind::Tear,
                        thickness_mm,
                        att_p.spec.inside_radius_mm.max(att_c.spec.inside_radius_mm),
                    )
                });
                let (d_prev, d_curr) = match spec.kind {
                    CornerReliefKind::Tear => {
                        let gap = spec.width_mm.max(0.25 * thickness_mm).max(0.15);
                        (
                            gap + att_p.spec.end_offset_mm,
                            gap + att_c.spec.start_offset_mm,
                        )
                    }
                    CornerReliefKind::Rectangular | CornerReliefKind::Obround => (
                        spec.width_mm.max(0.2) + att_p.spec.end_offset_mm,
                        spec.depth_mm.max(0.2) + att_c.spec.start_offset_mm,
                    ),
                };
                corner_trim_prev[i] = d_prev;
                corner_trim_curr[i] = d_curr;

                let c = trim_v[i];
                let p_in = offset_point(c, edge_dirs[prev], -d_prev);
                let p_out = offset_point(c, edge_dirs[i], d_curr);
                let p_corner = offset_point(p_in, edge_dirs[i], d_curr);
                let (segs, pocket) =
                    build_corner_relief_segments(c, p_in, p_corner, p_out, spec.kind)?;
                corner_segments[i] = segs;
                reliefs.push(ResolvedRelief {
                    flange_id: flange_id.to_owned(),
                    bend_id: att_c.spec.id.clone(),
                    kind: spec.kind,
                    contour: pocket,
                });
            }
            (None, Some(att_c)) => {
                // Incoming edge `prev` is free (or entry), outgoing edge `i` is a bend.
                let start_off = att_c.spec.start_offset_mm;
                let use_relief = att_c
                    .spec
                    .relief
                    .filter(|r| r.end.includes_start())
                    .filter(|_| Some(prev) != entry_edge_idx);
                if let Some(spec) = use_relief {
                    let (w_r, d_r) = effective_relief_dims(spec, thickness_mm);
                    let d_along_bend = start_off + w_r;
                    let d_back_prev = d_r;
                    corner_trim_prev[i] = d_back_prev;
                    corner_trim_curr[i] = d_along_bend;

                    let c = trim_v[i];
                    let p_in = offset_point(c, edge_dirs[prev], -d_back_prev);
                    let p_out = offset_point(c, edge_dirs[i], d_along_bend);
                    let p_corner = offset_point(p_in, edge_dirs[i], d_along_bend);
                    let (segs, pocket) =
                        build_corner_relief_segments(c, p_in, p_corner, p_out, spec.kind)?;
                    corner_segments[i] = segs;
                    reliefs.push(ResolvedRelief {
                        flange_id: flange_id.to_owned(),
                        bend_id: att_c.spec.id.clone(),
                        kind: spec.kind,
                        contour: pocket,
                    });
                } else if start_off > 1e-6 {
                    // Partial-width flange without explicit relief depth: step along the tangent line.
                    corner_trim_curr[i] = start_off;
                    let c = trim_v[i];
                    let p_out = offset_point(c, edge_dirs[i], start_off);
                    corner_segments[i] = vec![BoundaryEdge::FreeLine { from: c, to: p_out }];
                }
            }
            (Some(att_p), None) => {
                // Incoming edge `prev` is a bend, outgoing edge `i` is free (or entry).
                let end_off = att_p.spec.end_offset_mm;
                let use_relief = att_p
                    .spec
                    .relief
                    .filter(|r| r.end.includes_end())
                    .filter(|_| Some(i) != entry_edge_idx);
                if let Some(spec) = use_relief {
                    let (w_r, d_r) = effective_relief_dims(spec, thickness_mm);
                    let d_along_bend = end_off + w_r;
                    let d_along_next = d_r;
                    corner_trim_prev[i] = d_along_bend;
                    corner_trim_curr[i] = d_along_next;

                    let c = trim_v[i];
                    let p_in = offset_point(c, edge_dirs[prev], -d_along_bend);
                    let p_out = offset_point(c, edge_dirs[i], d_along_next);
                    let p_corner = offset_point(p_in, edge_dirs[i], d_along_next);
                    let (segs, pocket) =
                        build_corner_relief_segments(c, p_in, p_corner, p_out, spec.kind)?;
                    corner_segments[i] = segs;
                    reliefs.push(ResolvedRelief {
                        flange_id: flange_id.to_owned(),
                        bend_id: att_p.spec.id.clone(),
                        kind: spec.kind,
                        contour: pocket,
                    });
                } else if end_off > 1e-6 {
                    corner_trim_prev[i] = end_off;
                    let c = trim_v[i];
                    let p_in = offset_point(c, edge_dirs[prev], -end_off);
                    corner_segments[i] = vec![BoundaryEdge::FreeLine { from: p_in, to: c }];
                }
            }
            (None, None) => {}
        }
    }

    // Verify every edge retains strictly positive length after corner trims.
    let mut boundary: Vec<BoundaryEdge> = Vec::new();
    let mut child_portals: Vec<(EdgeAttachment, Point2, Point2)> = Vec::new();

    for i in 0..m {
        let next = (i + 1) % m;
        let used = corner_trim_curr[i] + corner_trim_prev[next];
        let remaining = trim_lengths[i] - used;
        if remaining <= 1e-4 {
            return Err(KernelError::unsupported(
                Capability::Thickness,
                format!(
                    "corner reliefs or offsets on flange `{flange_id}` edge {i} exceed available edge length ({remaining:.4} mm left)"
                ),
            ));
        }

        // Emit corner transition arriving at edge `i`.
        boundary.extend(corner_segments[i].iter().cloned());

        let seg_start = offset_point(trim_v[i], edge_dirs[i], corner_trim_curr[i]);
        let seg_end = offset_point(trim_v[next], edge_dirs[i], -corner_trim_prev[next]);

        if let Some(att) = edge_bends.get(&i) {
            boundary.push(BoundaryEdge::BendExit {
                bend_id: att.spec.id.clone(),
                from: seg_start,
                to: seg_end,
            });
            child_portals.push((att.clone(), seg_start, seg_end));
        } else if let Some((entry_id, entry_idx)) = entry_bend
            && i == entry_idx
        {
            boundary.push(BoundaryEdge::BendEntry {
                bend_id: entry_id.to_owned(),
                from: seg_start,
                to: seg_end,
            });
        } else {
            boundary.push(BoundaryEdge::FreeLine {
                from: seg_start,
                to: seg_end,
            });
        }
    }

    flange_order.push(flange_id.to_owned());
    flanges.insert(
        flange_id.to_owned(),
        ResolvedFlange {
            id: flange_id.to_owned(),
            frame_3d,
            frame_2d,
            boundary,
            holes,
            reliefs,
        },
    );

    // Recurse into each child bend attached to this flange in deterministic portal order.
    for (att, p0, p1) in child_portals {
        let portal_width = p0.distance(p1);
        let child_leg_flat = att.spec.flange_length_mm - att.metrics.outside_setback_mm;
        if child_leg_flat <= 1e-4 {
            return Err(KernelError::unsupported(
                Capability::Thickness,
                format!(
                    "bend `{}` flange_length_mm ({:.4}) must exceed outside setback OSSB ({:.4})",
                    att.spec.id, att.spec.flange_length_mm, att.metrics.outside_setback_mm
                ),
            ));
        }

        // 3D child flange frame derived from exact cylindrical bend kinematics.
        let child_frame_3d = compute_child_frame_3d(
            &frame_3d,
            p0,
            p1,
            thickness_mm,
            att.spec.direction,
            &att.metrics,
        );

        // 2D flat-pattern child frame and bend allowance strip.
        let g0 = frame_2d.point_at(p0);
        let g1 = frame_2d.point_at(p1);
        let e2 = Vector2::new((g1.x - g0.x) / portal_width, (g1.y - g0.y) / portal_width);
        // Outward normal of CCW segment g0 -> g1 in 2D is (e2.y, -e2.x).
        let out2 = Vector2::new(e2.y, -e2.x);
        let ba = att.metrics.bend_allowance_mm;
        let mid_start = Point2::new(g0.x + out2.x * (0.5 * ba), g0.y + out2.y * (0.5 * ba));
        let mid_end = Point2::new(g1.x + out2.x * (0.5 * ba), g1.y + out2.y * (0.5 * ba));
        let c0_2d = Point2::new(g0.x + out2.x * ba, g0.y + out2.y * ba);
        let c1_2d = Point2::new(g1.x + out2.x * ba, g1.y + out2.y * ba);
        let child_frame_2d = FlatFrame2D {
            origin: c0_2d,
            u_axis: out2,
            v_axis: e2,
        };

        bends.insert(
            att.spec.id.clone(),
            ResolvedBend {
                id: att.spec.id.clone(),
                parent_flange: flange_id.to_owned(),
                child_flange: att.spec.id.clone(),
                direction: att.spec.direction,
                metrics: att.metrics,
                parent_p0: p0,
                parent_p1: p1,
                flat_centerline_start: mid_start,
                flat_centerline_end: mid_end,
                flat_strip_quad: [g0, c0_2d, c1_2d, g1],
            },
        );

        // Child flange local rectangle: u in [0, child_leg_flat], v in [0, portal_width].
        // Edge 0: start_side (0,0)->(L,0), Edge 1: outer (L,0)->(L,W),
        // Edge 2: end_side (L,W)->(0,W), Edge 3: BendEntry (0,W)->(0,0).
        let child_raw = [
            Point2::new(0.0, 0.0),
            Point2::new(child_leg_flat, 0.0),
            Point2::new(child_leg_flat, portal_width),
            Point2::new(0.0, portal_width),
        ];

        build_flange_recursive(
            &att.spec.id,
            Some((&att.spec.id, 3)),
            &child_raw,
            Vec::new(),
            child_frame_3d,
            child_frame_2d,
            thickness_mm,
            children_by_parent,
            flange_order,
            flanges,
            bends,
        )?;
    }

    Ok(())
}

/// Exact cylindrical bend kinematics mapping parent portal `(p0 -> p1)` to child frame at `phi = theta`.
fn compute_child_frame_3d(
    parent: &FlangeFrame3D,
    p0: Point2,
    p1: Point2,
    thickness_mm: f64,
    direction: BendDirection,
    metrics: &BendMetrics,
) -> FlangeFrame3D {
    let e_vec = parent.dir_at(p1.x - p0.x, p1.y - p0.y);
    let e_dir = e_vec.normalized().unwrap_or(parent.y_axis);
    let n = parent.normal;
    // Outward in-plane normal perpendicular to CCW edge e_dir is e_dir × n.
    let out = e_dir.cross(n).normalized().unwrap_or(parent.x_axis);
    let (sin_t, cos_t) = metrics.angle_rad.sin_cos();
    let r_i = metrics.inside_radius_mm;
    let r_o = metrics.outside_radius_mm;
    let p0_bot = parent.point_at(p0.x, p0.y, 0.0);

    match direction {
        BendDirection::Up => {
            // Cylinder axis passes through C = p0_bot + (t + R_i) * n.
            // Radial vector from C toward outer (bottom) surface: r(phi) = -cos(phi)*n + sin(phi)*out.
            let center = p0_bot + n * (thickness_mm + r_i);
            let r_theta = n * (-cos_t) + out * sin_t;
            let c_bot_0 = center + r_theta * r_o;
            let out_prime = n * sin_t + out * cos_t;
            let n_prime = r_theta * -1.0;
            FlangeFrame3D {
                origin: c_bot_0,
                x_axis: out_prime.normalized().unwrap_or(out_prime),
                y_axis: e_dir,
                normal: n_prime.normalized().unwrap_or(n_prime),
            }
        }
        BendDirection::Down => {
            // Cylinder axis passes through C = p0_bot - R_i * n.
            // Radial vector from C toward outer (top) surface: r(phi) = cos(phi)*n + sin(phi)*out.
            let center = p0_bot + n * (-r_i);
            let r_theta = n * cos_t + out * sin_t;
            // Child bottom face sits at radius R_i along r_theta.
            let c_bot_0 = center + r_theta * r_i;
            let out_prime = n * (-sin_t) + out * cos_t;
            let n_prime = r_theta;
            FlangeFrame3D {
                origin: c_bot_0,
                x_axis: out_prime.normalized().unwrap_or(out_prime),
                y_axis: e_dir,
                normal: n_prime.normalized().unwrap_or(n_prime),
            }
        }
    }
}

fn effective_relief_dims(spec: CornerReliefSpec, thickness_mm: f64) -> (f64, f64) {
    match spec.kind {
        CornerReliefKind::Tear => (
            spec.width_mm.max(0.25 * thickness_mm).max(0.15),
            spec.depth_mm.max(0.5 * thickness_mm).max(0.25),
        ),
        CornerReliefKind::Rectangular | CornerReliefKind::Obround => {
            (spec.width_mm.max(0.1), spec.depth_mm.max(0.1))
        }
    }
}

/// Build the corner relief boundary segments (`p_in -> p_out` along the flange CCW boundary) and
/// the matching closed relief pocket contour for DXF layer `RELIEF_CUT`.
fn build_corner_relief_segments(
    corner: Point2,
    p_in: Point2,
    p_corner: Point2,
    p_out: Point2,
    kind: CornerReliefKind,
) -> Result<(Vec<BoundaryEdge>, Vec<LocalReliefSegment>), KernelError> {
    let v_in = Vector2::new(p_corner.x - p_in.x, p_corner.y - p_in.y);
    let v_out = Vector2::new(p_out.x - p_corner.x, p_out.y - p_corner.y);
    let len_in = (v_in.x * v_in.x + v_in.y * v_in.y).sqrt();
    let len_out = (v_out.x * v_out.x + v_out.y * v_out.y).sqrt();
    if len_in <= 1e-6 || len_out <= 1e-6 {
        return Err(KernelError::Degenerate {
            what: "corner relief dimensions collapsed to zero length",
        });
    }

    match kind {
        CornerReliefKind::Rectangular => {
            let boundary = vec![
                BoundaryEdge::FreeLine {
                    from: p_in,
                    to: p_corner,
                },
                BoundaryEdge::FreeLine {
                    from: p_corner,
                    to: p_out,
                },
            ];
            let pocket = vec![
                LocalReliefSegment::Line {
                    from: p_in,
                    to: corner,
                },
                LocalReliefSegment::Line {
                    from: corner,
                    to: p_out,
                },
                LocalReliefSegment::Line {
                    from: p_out,
                    to: p_corner,
                },
                LocalReliefSegment::Line {
                    from: p_corner,
                    to: p_in,
                },
            ];
            Ok((boundary, pocket))
        }
        CornerReliefKind::Tear => {
            let boundary = vec![BoundaryEdge::FreeLine {
                from: p_in,
                to: p_out,
            }];
            let pocket = vec![
                LocalReliefSegment::Line {
                    from: p_in,
                    to: corner,
                },
                LocalReliefSegment::Line {
                    from: corner,
                    to: p_out,
                },
                LocalReliefSegment::Line {
                    from: p_out,
                    to: p_in,
                },
            ];
            Ok((boundary, pocket))
        }
        CornerReliefKind::Obround => {
            let d_in = Vector2::new(v_in.x / len_in, v_in.y / len_in);
            let d_out = Vector2::new(v_out.x / len_out, v_out.y / len_out);
            let cross = d_in.x * d_out.y - d_in.y * d_out.x;
            let dot = (d_in.x * d_out.x + d_in.y * d_out.y).clamp(-1.0, 1.0);
            // Interior corner angle between (-d_in) and (+d_out)
            let half_angle = 0.5 * (-dot).acos();
            let tan_half = half_angle.tan();
            if cross.abs() <= 1e-6 || tan_half <= 1e-6 {
                // Nearly collinear: fall back to clean rectangular step.
                return build_corner_relief_segments(
                    corner,
                    p_in,
                    p_corner,
                    p_out,
                    CornerReliefKind::Rectangular,
                );
            }
            let max_setback = 0.45 * len_in.min(len_out);
            let radius = max_setback * tan_half;
            let setback = radius / tan_half;
            let a = Point2::new(p_corner.x - d_in.x * setback, p_corner.y - d_in.y * setback);
            let b = Point2::new(
                p_corner.x + d_out.x * setback,
                p_corner.y + d_out.y * setback,
            );
            // Right-hand normal to d_in points into the empty relief pocket when cross < 0.
            let turn = if cross < 0.0 { Turn::Cw } else { Turn::Ccw };
            let perp = if cross < 0.0 {
                Vector2::new(d_in.y, -d_in.x)
            } else {
                Vector2::new(-d_in.y, d_in.x)
            };
            let centre = Point2::new(a.x + perp.x * radius, a.y + perp.y * radius);

            let boundary = vec![
                BoundaryEdge::FreeLine { from: p_in, to: a },
                BoundaryEdge::FreeArc {
                    centre,
                    radius,
                    from: a,
                    to: b,
                    turn,
                },
                BoundaryEdge::FreeLine { from: b, to: p_out },
            ];
            let pocket = vec![
                LocalReliefSegment::Line {
                    from: p_in,
                    to: corner,
                },
                LocalReliefSegment::Line {
                    from: corner,
                    to: p_out,
                },
                LocalReliefSegment::Line { from: p_out, to: b },
                LocalReliefSegment::Arc {
                    centre,
                    radius,
                    from: b,
                    to: a,
                    turn: match turn {
                        Turn::Cw => Turn::Ccw,
                        Turn::Ccw => Turn::Cw,
                    },
                },
                LocalReliefSegment::Line { from: a, to: p_in },
            ];
            Ok((boundary, pocket))
        }
    }
}

fn resolve_edge_selector(
    flange_id: &str,
    selector: &str,
    raw_vertices: &[Point2],
    is_child: bool,
    entry_edge_idx: Option<usize>,
) -> Result<usize, KernelError> {
    let norm = selector.trim().to_ascii_lowercase();
    if let Some(idx_str) = norm.strip_prefix("edge:") {
        let idx = idx_str.parse::<usize>().map_err(|_| {
            KernelError::unsupported(
                Capability::Thickness,
                format!("invalid edge index selector `{selector}` on flange `{flange_id}`"),
            )
        })?;
        if idx >= raw_vertices.len() {
            return Err(KernelError::unsupported(
                Capability::Thickness,
                format!(
                    "edge selector `{selector}` out of range on flange `{flange_id}` (has {} edges)",
                    raw_vertices.len()
                ),
            ));
        }
        return Ok(idx);
    }

    if is_child {
        match norm.as_str() {
            "outer" | "tip" | "free" | "pos_x" | "right" => return Ok(1),
            "start_side" | "left_side" | "neg_y" | "bottom" => return Ok(0),
            "end_side" | "right_side" | "pos_y" | "top" => return Ok(2),
            _ => {}
        }
    }

    let target_outward = match norm.as_str() {
        "pos_x" | "right" | "east" => Some(Vector2::new(1.0, 0.0)),
        "neg_x" | "left" | "west" => Some(Vector2::new(-1.0, 0.0)),
        "pos_y" | "top" | "back" | "north" => Some(Vector2::new(0.0, 1.0)),
        "neg_y" | "bottom" | "front" | "south" => Some(Vector2::new(0.0, -1.0)),
        _ => None,
    };

    if let Some(target) = target_outward {
        let m = raw_vertices.len();
        let mut best: Option<(usize, f64, f64)> = None;
        for i in 0..m {
            if Some(i) == entry_edge_idx {
                continue;
            }
            let a = raw_vertices[i];
            let b = raw_vertices[(i + 1) % m];
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let len = (dx * dx + dy * dy).sqrt();
            if len <= 1e-9 {
                continue;
            }
            let out = Vector2::new(dy / len, -dx / len);
            let align = out.x * target.x + out.y * target.y;
            if align > 0.9 {
                let mid_proj = 0.5 * (a.x + b.x) * target.x + 0.5 * (a.y + b.y) * target.y;
                if best.is_none_or(|(_, best_align, best_proj)| {
                    align > best_align + 1e-6
                        || ((align - best_align).abs() <= 1e-6 && mid_proj > best_proj)
                }) {
                    best = Some((i, align, mid_proj));
                }
            }
        }
        if let Some((idx, _, _)) = best {
            return Ok(idx);
        }
    }

    Err(KernelError::unsupported(
        Capability::Thickness,
        format!("unresolved edge selector `{selector}` on flange `{flange_id}`"),
    ))
}

fn offset_point(p: Point2, dir: Vector2, dist: f64) -> Point2 {
    Point2::new(p.x + dir.x * dist, p.y + dir.y * dist)
}

fn intersect_lines_2d(p1: Point2, d1: Vector2, p2: Point2, d2: Vector2) -> Option<Point2> {
    let det = d1.x * d2.y - d1.y * d2.x;
    if det.abs() <= 1e-10 {
        return None;
    }
    let rx = p2.x - p1.x;
    let ry = p2.y - p1.y;
    let t = (rx * d2.y - ry * d2.x) / det;
    Some(Point2::new(p1.x + d1.x * t, p1.y + d1.y * t))
}

pub(crate) fn signed_area2(pts: &[Point2]) -> f64 {
    let n = pts.len();
    let mut sum = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += a.x * b.y - b.x * a.y;
    }
    sum
}
