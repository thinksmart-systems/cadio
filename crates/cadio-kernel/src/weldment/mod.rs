//! Structural weldment operations: miter/butt trimming, saddle coping, and cut measurement.
//!
//! All operations return closed, manifold [`cadio_model::Body`] solids verified by
//! [`crate::validate::validate`], using deterministic ordered collections (`BTreeMap`/`BTreeSet`).

use serde::{Deserialize, Serialize};

mod cope;
mod measure;
mod shell_utils;
mod trim;

pub use cope::cope_member_to_body;
pub use measure::{canonicalize_cut_treatments, measure_cut_member, profile_preserves_transform};
pub use trim::{
    build_weld_member_body, gusset_plate_spec, infer_butt_plane, infer_cope_keep_anchor,
    infer_member_keep_anchor, infer_miter_pair_anchors, infer_profile_spec, member_local_frame,
    miter_bisecting_plane, rect_plate_spec, required_miter_stock_extensions, trim_member_butt,
    trim_member_butt_to_body, trim_member_miter, trim_miter_pair, trim_miter_pair_from_members,
};

/// Canonical end-treatment classification for one end of a cut structural member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EndTreatment {
    /// Planar end cut perpendicular to the member's spine axis.
    Square,
    /// Planar end cut angled relative to the member's spine axis.
    Miter {
        /// Angle in degrees between the end face outward normal and the outward spine direction.
        angle_deg: f64,
        /// Unit outward normal of the miter cut plane.
        normal: [f64; 3],
    },
    /// Planar butt end trimmed flush against a mating member's planar face.
    Butt,
    /// Curved saddle cope cut against a cylindrical, toroidal, or curved primary member.
    Cope {
        /// Nominal radius of the mating curved surface (outer cylinder radius or torus minor radius).
        target_radius_mm: f64,
        /// Intersection angle in degrees between the member spine and the primary axis (in `(0, 90]`).
        intersection_angle_deg: f64,
        /// Canonical unit direction of the primary member's axis.
        axis: [f64; 3],
        /// Reference origin on the mating primary axis/center (for lateral offset grouping).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_origin: Option<[f64; 3]>,
        /// Major radius in millimetres when coping against a toroidal primary member.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_torus_major_radius_mm: Option<f64>,
        /// Unit symmetry axis (bend normal) of the toroidal primary member, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_torus_normal: Option<[f64; 3]>,
    },
}

/// Deterministic cut-list measurement for a trimmed or coped structural member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CutMemberMeasurement {
    /// Total cut length of the structural member along its spine direction, in millimetres.
    pub cut_length_mm: f64,
    /// Minimum projection coordinate along the unit spine direction.
    pub min_proj_mm: f64,
    /// Maximum projection coordinate along the unit spine direction.
    pub max_proj_mm: f64,
    /// End treatment at the `min_proj_mm` end (outward direction `-spine_dir`).
    pub start_treatment: EndTreatment,
    /// End treatment at the `max_proj_mm` end (outward direction `+spine_dir`).
    pub end_treatment: EndTreatment,
}
