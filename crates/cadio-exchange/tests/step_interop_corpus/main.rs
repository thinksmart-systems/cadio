//! Independent STEP AP214/AP242 interoperability corpus & heal-to-reexport verification.
//!
//! All STEP payloads in this suite are independently authored in-repo (per `docs/provenance.md`)
//! to exercise real-world third-party CAD idioms without external copyrighted assets:
//! (a) Multi-body hierarchical assembly (`NEXT_ASSEMBLY_USAGE_OCCURRENCE`,
//!     `ITEM_DEFINED_TRANSFORMATION`, `DRAUGHTING_PRE_DEFINED_COLOUR`, `COLOUR_RGB`, named bodies).
//! (b) Inch / centimetre cross-unit `CONVERSION_BASED_UNIT` + `PLANE_ANGLE_MEASURE` header &
//!     geometry scaling.
//! (c) Complex-instance rational `B_SPLINE_SURFACE_WITH_KNOTS` + `RATIONAL_B_SPLINE_SURFACE` +
//!     `PCURVE` + `SEAM_CURVE` periodic cylindrical/toroidal blends.
//! (d) Dirty imported shells (micro-gap seams, duplicate/unshared boundary vertices, tiny sliver
//!     faces) repaired via `cadio_kernel::heal::heal_body` -> secondary feature edits -> closed
//!     B-Rep mass validation -> re-export valid STEP & 3MF.
#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]

mod core_corpus;
mod dirty_corpus_100;
mod heal_and_bounds;
mod industrial_roundtrip;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use cadio_kernel::{Limit, extrude};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Point3,
    Profile, Sense, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) struct TempFile(PathBuf);

impl TempFile {
    pub(crate) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("cadio-step-interop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self(dir.join(format!("{n}_{name}")))
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn coedge_pcurve_count(body: &Body) -> (usize, usize) {
    let mut stated = 0usize;
    let mut total = 0usize;
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
            total += 1;
            if coedge.pcurve.is_some() {
                stated += 1;
            }
        }
    }
    (stated, total)
}

pub(crate) fn build_box_with_sliver(w: f64, h: f64, d: f64, sliver_w: f64, tol: Tolerance) -> Body {
    let mut base = extrude(
        &Profile::rectangle(w, h),
        Limit::offset(d * 0.5),
        Limit::offset(d * 0.5),
        tol,
    )
    .expect("base");
    // Attach a 4-edge sliver face (width `sliver_w` in X, length `d` in Z) sharing one vertical
    // edge of the box as an open-rim defect to test `collapse_sliver_faces` + `sew_edges`.
    let hx = w * 0.5;
    let hy = h * 0.5;
    let hz = d * 0.5;
    let mut next_id = base
        .vertices
        .iter()
        .map(|v| v.id.value())
        .chain(base.edges.iter().map(|e| e.id.value()))
        .chain(
            base.shells
                .iter()
                .flat_map(|s| s.faces.iter().map(|f| f.id.value())),
        )
        .max()
        .unwrap_or(100)
        + 1;
    let mut take_id = || {
        let id = EntityId::new(next_id);
        next_id += 1;
        id
    };
    let p = [
        Point3::new(hx, hy, -hz),
        Point3::new(hx + sliver_w, hy, -hz),
        Point3::new(hx + sliver_w, hy, hz),
        Point3::new(hx, hy, hz),
    ];
    let vids: Vec<EntityId> = p
        .iter()
        .map(|&pt| {
            let id = take_id();
            base.vertices.push(Vertex {
                id,
                point: pt,
                tolerance: tol,
            });
            id
        })
        .collect();
    let mut coedges = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        let a = p[i];
        let b = p[j];
        let c_idx = CurveRef(base.curves.len());
        base.curves.push(CurveDef::Line {
            origin: a,
            direction: (b - a)
                .normalized()
                .unwrap_or_else(|| Vector3::new(1.0, 0.0, 0.0)),
            length: a.distance(b),
        });
        let eid = take_id();
        base.edges.push(Edge {
            id: eid,
            curve: c_idx,
            vertices: [vids[i], vids[j]],
            tolerance: tol,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: None,
        });
    }
    let s_idx = SurfaceRef(base.surfaces.len());
    base.surfaces.push(SurfaceDef::Plane {
        origin: p[0],
        normal: Vector3::new(0.0, 1.0, 0.0),
    });
    base.shells[0].faces.push(Face {
        id: take_id(),
        surface: s_idx,
        sense: Sense::Forward,
        domain: Some(Domain::new(0.0, sliver_w, 0.0, d)),
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges,
        }],
        tolerance: tol,
    });
    base.kind = BodyKind::Sheet;
    base
}
