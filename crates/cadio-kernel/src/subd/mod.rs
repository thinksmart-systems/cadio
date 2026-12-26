//! Pure-Rust bidirectional Catmull-Clark Sub-D <-> NURBS B-Rep conversion.
//!
//! - Regular quads (all 4 corners interior valence 4, no creases) convert directly into exact
//!   clamped bicubic B-spline patches (`<= 1e-12` match to the exact Catmull-Clark limit surface).
//! - Quads incident to extraordinary vertices (`valence != 4`) undergo deterministic local
//!   Catmull-Clark refinement and exact limit position / eigenbasis tangent-plane biquartic
//!   patch construction satisfying `G1 <= 0.5 deg` across every extraordinary seam.
//! - All patches are stitched with shared canonical `Edge` curves and exact `PCurve::Line2`
//!   trims into a watertight `Body` (`BodyKind::Solid` for closed cages, `BodyKind::Sheet` for
//!   open cages) gated by [`crate::validate::validate`].
//! - [`nurbs_to_subd_cage`] extracts a conforming quad [`SubdCage`] from NURBS or quad-patch
//!   B-Rep bodies, inverting the limit-position stencil on smooth closed meshes and detecting
//!   sharp creases automatically.

pub mod catmull_clark;
pub mod from_nurbs;
pub mod to_nurbs;

pub use cadio_model::{SubdCage, SubdError};
pub use catmull_clark::{
    SubdTopology, VertexRing, catmull_clark_step, limit_position, limit_tangents,
};
pub use from_nurbs::{NurbsToSubdReport, nurbs_to_subd_cage, subd_cage_to_wire_body};
pub use to_nurbs::{SubdToNurbsOptions, SubdToNurbsReport, subd_to_nurbs_body};
