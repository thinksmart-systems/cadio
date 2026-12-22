//! Signed principal axes and named mechanical anchors for parts and assemblies.

use cadio_model::{TopologyAnchor, Vector3};

use crate::placement::Placement;
use crate::sketch::IntoMm;

/// Signed principal coordinate axis for mechanical anchors and circular patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    /// Positive X axis `[1, 0, 0]`.
    X,
    /// Positive Y axis `[0, 1, 0]`.
    Y,
    /// Positive Z axis `[0, 0, 1]`.
    Z,
    /// Negative X axis `[-1, 0, 0]`.
    NegX,
    /// Negative Y axis `[0, -1, 0]`.
    NegY,
    /// Negative Z axis `[0, 0, -1]`.
    NegZ,
}

impl Axis {
    /// Unit direction vector for this axis.
    pub const fn unit_vector(self) -> [f64; 3] {
        match self {
            Axis::X => [1.0, 0.0, 0.0],
            Axis::Y => [0.0, 1.0, 0.0],
            Axis::Z => [0.0, 0.0, 1.0],
            Axis::NegX => [-1.0, 0.0, 0.0],
            Axis::NegY => [0.0, -1.0, 0.0],
            Axis::NegZ => [0.0, 0.0, -1.0],
        }
    }

    /// Map this signed axis to the unsigned [`cadio_model::Axis`].
    pub const fn into_model_axis(self) -> cadio_model::Axis {
        match self {
            Axis::X | Axis::NegX => cadio_model::Axis::X,
            Axis::Y | Axis::NegY => cadio_model::Axis::Y,
            Axis::Z | Axis::NegZ => cadio_model::Axis::Z,
        }
    }
}

impl From<cadio_model::Axis> for Axis {
    fn from(axis: cadio_model::Axis) -> Self {
        match axis {
            cadio_model::Axis::X => Axis::X,
            cadio_model::Axis::Y => Axis::Y,
            cadio_model::Axis::Z => Axis::Z,
        }
    }
}

/// Conversion into [`cadio_model::Axis`] for selector queries accepting either
/// [`cadio_design::Axis`](Axis) or [`cadio_model::Axis`].
pub trait IntoModelAxis {
    /// Convert into an unsigned model axis.
    fn into_model_axis(self) -> cadio_model::Axis;
}

impl IntoModelAxis for Axis {
    fn into_model_axis(self) -> cadio_model::Axis {
        Axis::into_model_axis(self)
    }
}

impl IntoModelAxis for cadio_model::Axis {
    fn into_model_axis(self) -> cadio_model::Axis {
        self
    }
}

/// Conversion into a 3D direction vector for anchors and circular patterns.
pub trait IntoAxisDir {
    /// Convert into a 3D direction vector.
    fn into_axis_dir(self) -> [f64; 3];
}

impl IntoAxisDir for Axis {
    fn into_axis_dir(self) -> [f64; 3] {
        self.unit_vector()
    }
}

impl IntoAxisDir for cadio_model::Axis {
    fn into_axis_dir(self) -> [f64; 3] {
        Axis::from(self).unit_vector()
    }
}

impl IntoAxisDir for [f64; 3] {
    fn into_axis_dir(self) -> [f64; 3] {
        self
    }
}

/// Conversion into a 3D origin in millimetres (`[Length; 3]` or `[f64; 3]`).
pub trait IntoOriginMm {
    /// Convert into `[x, y, z]` coordinates in millimetres.
    fn into_origin_mm(self) -> [f64; 3];
}

impl<T: IntoMm> IntoOriginMm for [T; 3] {
    fn into_origin_mm(self) -> [f64; 3] {
        let [x, y, z] = self;
        [x.into_mm(), y.into_mm(), z.into_mm()]
    }
}

/// Normalize a 3D direction vector, returning `None` if zero or non-finite.
pub fn normalize_dir(dir: [f64; 3]) -> Option<[f64; 3]> {
    if !dir.iter().all(|v| v.is_finite()) {
        return None;
    }
    let v = Vector3::new(dir[0], dir[1], dir[2]).normalized()?;
    Some([clean_zero(v.x), clean_zero(v.y), clean_zero(v.z)])
}

/// Compute a deterministic unit reference axis orthogonal to `normal`.
///
/// For `Axis::Z` (`[0, 0, 1]`) and `Axis::Y` (`[0, 1, 0]`), this returns `[1, 0, 0]`;
/// for `Axis::X` (`[1, 0, 0]`), this returns `[0, 1, 0]`.
pub fn orthonormal_ref_axis(normal: [f64; 3]) -> [f64; 3] {
    let n = normalize_dir(normal).unwrap_or([0.0, 0.0, 1.0]);
    let candidate = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let dot = candidate[0] * n[0] + candidate[1] * n[1] + candidate[2] * n[2];
    let proj = [
        candidate[0] - dot * n[0],
        candidate[1] - dot * n[1],
        candidate[2] - dot * n[2],
    ];
    normalize_dir(proj).unwrap_or([0.0, 1.0, 0.0])
}

/// A named mechanical anchor declared on a [`crate::Part`] or [`crate::Assembly`].
///
/// Carries a local origin (mm), unit primary axis (`normal`), and deterministic
/// orthonormal reference axis (`ref_axis`), lowering directly to a [`TopologyAnchor`]
/// once bound to a concrete assembly occurrence.
#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    /// Local anchor identifier within its declaring part or sub-assembly.
    pub id: String,
    /// Anchor origin in local coordinates (millimetres).
    pub origin: [f64; 3],
    /// Unit primary axis (mate / joint axis) in local coordinates.
    pub normal: [f64; 3],
    /// Unit reference axis orthogonal to `normal` in local coordinates.
    pub ref_axis: [f64; 3],
}

impl Anchor {
    /// Construct a validated mechanical anchor with auto-computed orthonormal `ref_axis`.
    pub fn new(
        id: impl Into<String>,
        origin: impl IntoOriginMm,
        axis: impl IntoAxisDir,
    ) -> Result<Self, String> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err("anchor id must not be empty".to_owned());
        }
        let origin = origin.into_origin_mm();
        if !origin.iter().all(|v| v.is_finite()) {
            return Err(format!("anchor `{id}` origin must be finite"));
        }
        let normal = normalize_dir(axis.into_axis_dir())
            .ok_or_else(|| format!("anchor `{id}` axis must be finite and non-zero"))?;
        let ref_axis = orthonormal_ref_axis(normal);
        Ok(Self {
            id,
            origin: origin.map(clean_zero),
            normal,
            ref_axis,
        })
    }

    /// Construct a validated mechanical anchor with an explicit `ref_axis`.
    pub fn with_ref_axis(
        id: impl Into<String>,
        origin: [f64; 3],
        normal: [f64; 3],
        ref_axis: [f64; 3],
    ) -> Self {
        Self {
            id: id.into(),
            origin: origin.map(clean_zero),
            normal: normal.map(clean_zero),
            ref_axis: ref_axis.map(clean_zero),
        }
    }

    /// Lower this anchor to a [`TopologyAnchor`] bound to `entity`.
    pub fn to_topology_anchor(&self, entity: impl Into<String>) -> TopologyAnchor {
        TopologyAnchor::new(
            entity,
            self.origin,
            self.normal,
            self.ref_axis,
            self.id.clone(),
        )
    }

    /// Express this anchor after applying `placement`.
    pub fn transformed_by(&self, placement: Placement) -> Self {
        Self {
            id: self.id.clone(),
            origin: placement.transform_point(self.origin).map(clean_zero),
            normal: placement.transform_vector(self.normal).map(clean_zero),
            ref_axis: placement.transform_vector(self.ref_axis).map(clean_zero),
        }
    }

    /// Express this anchor in the local frame of an entity positioned at `placement`.
    pub fn inverse_transformed_by(&self, placement: Placement) -> Self {
        let inv = placement.inverse();
        self.transformed_by(inv)
    }
}

fn clean_zero(value: f64) -> f64 {
    if value.abs() < 1e-12 { 0.0 } else { value }
}
