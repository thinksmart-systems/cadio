//! Engineering display preparation, rendering, navigation, and inspection.
//!
//! The Viewer has zero workspace dependencies and provides host-neutral display
//! types and algorithms; `cadio-app` composes Model, Kernel, Exchange, Design,
//! and Viewer together. This crate provides no platform windowing, GPU host,
//! tool implementation, or file-format parser.
//!
//! Implemented so far is the host-neutral presentation slice: an orbit camera
//! with projection ([`CameraState`]), the canonical views it can take
//! ([`NamedView`]), the frame a host paints ([`Frame`]), picking ([`Pick`]) and
//! selection as plain data ([`Selection`]). Any windowing or GPU work does not
//! exist yet.

mod camera;
mod frame;
mod grid;
pub mod instancing;
mod maths;
mod pick;
mod select;
pub mod software_render;
pub mod streaming;
mod view;

use std::fmt;
use std::sync::Arc;

pub use camera::{CameraState, FIELD_OF_VIEW_Y, NamedView, Projected, Projection, Viewport};
pub use frame::{
    AMBIENT, Emphasis, FaceOutline, Frame, FrameItem, Polyline, SceneBand, SceneCurve, SceneEntity,
    boundary_rings, wound_outward,
};
pub use grid::ground_grid;
pub use instancing::{
    DefinitionId, DefinitionMesh, DefinitionMeshBank, InstanceRecord, InstancedScene,
    LocalEdgeSegment, LocalFaceVertex, LodTier, projected_pixel_diameter, select_lod_tier,
};
pub use maths::{Bounds, Point2, Vec3, normal};
pub use pick::{MarqueeMode, Pick, PickFilter, PickKind};
pub use select::Selection;
pub use software_render::{
    SoftwareImage, SoftwareRenderOptions, SoftwareView, render_scene, scene_bounds,
};
pub use view::RenderMode;

/// Identity of one engineering entity, spelled by whoever builds the scene.
///
/// Cheap to clone: the id is a shared string, so a frame can carry it out of the
/// caller's scene without copying text. `cadio-model` owns entity identity in the
/// Engineering Model and will adopt this type once it defines one; until then the
/// viewer carries the smallest identity its frame needs and claims nothing about
/// the model's eventual representation.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityId(Arc<str>);

impl EntityId {
    pub fn new(id: &str) -> Self {
        Self(Arc::from(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for EntityId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for EntityId {
    fn from(id: &str) -> Self {
        Self::new(id)
    }
}

impl fmt::Display for EntityId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}
