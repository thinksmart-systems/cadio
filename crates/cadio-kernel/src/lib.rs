//! Precise geometry, topology algorithms, and modeling for Cadio.
//!
//! The kernel decides what it can do before it does it: a request outside the
//! capability closure is refused with a name, never approximated. See
//! `openspec/changes/deliver-precise-kernel/`.

/// The kernel's own version, which a cached body's key carries: geometry built by one kernel is
/// not a body another kernel promised.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A hash of this crate's sources, so a change to the geometry code invalidates a cache even
/// when nobody bumped the version.
pub const BUILD: &str = env!("CADIO_BUILD");

pub mod bezier2d;
pub mod blend;
pub mod blend_lab;
pub mod boolean;
pub mod cam;
pub mod capability;
pub mod cell_tracker;
pub mod cellular_partition;
pub mod classify;
pub mod compare;
pub mod conformance;
pub mod constraint;
pub mod contact;
pub mod csg;
pub mod curvature_comb;
pub mod dfm;
pub mod direct;
pub mod draft;
pub mod error;
pub mod extrude;
pub mod face_split;
pub mod facts;
pub mod fairing;
pub mod fea;
pub mod fillet;
pub mod fillet_four;
pub mod fillet_four_body;
pub mod fillet_top;
pub mod fillet_variable;
pub mod fuse;
pub mod gap;
pub mod gear;
pub mod heal;
pub mod hlr;
pub mod interference;
pub mod intersect;
#[cfg(kani)]
mod kani_proofs;
pub mod kinematics;
pub mod loft;
pub mod mass;
pub mod mold;
pub mod nurbs;
pub mod nurbs_intersect;
pub mod nurbs_ops;
pub mod overlap;
pub mod pcurve;
pub mod pmi;
pub mod profiles;
pub mod recognition;
pub mod revolve;
pub mod routing;
pub mod selector;
pub mod sheet_metal;
pub mod shell;
pub mod sketch3d_wire;
pub mod sketch_edit;
pub mod solid_boolean;
mod solid_boundary;
pub mod spatial;
pub mod sphere;
pub mod spring;
pub mod ssi;
pub mod subd;
pub mod surface_eval;
pub mod sweep;
pub mod swept;
pub mod tessellate;
pub mod thread;
pub mod tnp_bench;
pub mod torus;
pub mod trim;
pub mod validate;
pub mod wall;
pub mod weldment;

pub use bezier2d::{
    FlattenedCurve2d, SampledLoop2d, SvgArcCenterParam, flatten_cubic_bezier_2d,
    flatten_nurbs_curve_2d, flatten_quadratic_bezier_2d, sample_cw_circle_2d,
    sample_ellipse_arc_2d, sample_loop_to_polygon_2d, svg_arc_to_center_param,
};
pub use boolean::{Hole, Rod, cut, cut_through_hole, union_through_rod};
pub use capability::{
    Bedrock, BooleanOperation, Capability, Evidence, Limit, LimitKind, Support, bedrock_matrix,
    matrix,
};
pub use cell_tracker::{
    CellKind, CellSignature, CellTracker, CurveKind, SurfaceKind, signatures_of,
};
pub use curvature_comb::{
    CombSample, CombStrand, CombStrandKind, CurvatureComb, CurvatureCombOptions, CurvatureMetric,
    sample_body_comb, sample_edge_comb, sample_face_comb,
};
pub use error::KernelError;
pub use extrude::{extrude, extrude_on};
pub use fea::{
    EARLY_WARNING_DISCLAIMER, FaceLoad, FaceLoadKind, FeaConvergence, FeaError, FeaMaterial,
    FeaMeshConfig, FeaMeshStats, FeaNodeResult, FeaRequest, FeaResult, FeaSurfaceVertex,
    solve_static_stress,
};
pub use intersect::{IntersectError, IntersectionCurve, surface_intersection};
pub use nurbs_intersect::free_form_intersection;
pub use profiles::{
    BooleanOperation as ProfileBoolean, combine as combine_profiles, combine_pieces,
    intersect_profiles, subtract_profiles, union_profiles,
};
pub use revolve::revolve;
pub use sketch_edit::{
    CornerTrim, SketchEditError, chamfer_corner, extend_to_first_intersection, fillet_corner,
};
pub use tessellate::{Triangle, is_closed, mesh_volume, tessellate, tessellate_faces};
pub use torus::{torus, torus_tube};

/// An orthonormal pair perpendicular to `axis`, from the model's own rule for a circle's frame.
pub fn curve_basis(axis: cadio_model::Vector3) -> (cadio_model::Vector3, cadio_model::Vector3) {
    cadio_model::CurveDef::basis(axis)
}
