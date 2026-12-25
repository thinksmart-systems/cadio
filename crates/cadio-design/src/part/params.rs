//! Internal command parameter codecs and public fluent option/conversion traits for [`super::Part`].

use cadio_model::commands::{
    DefeatureMode, DirectionRef, ExplicitPlane, LimitKind, LoftSectionSpec, PlaneRef, ProfileArc,
    SweepCurve, SweepLaw, SweepPath,
};
use serde_json::{Value, json};

#[cfg(doc)]
use super::Part;
use crate::sketch::{IntoMm, SketchConstraint};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CylinderParams {
    pub radius: f64,
    pub height: f64,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TorusParams {
    pub major_radius: f64,
    pub minor_radius: f64,
    pub inner_radius: Option<f64>,
    pub name: Option<String>,
}

impl TorusParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.torus".to_owned())?;
        Ok(Self {
            major_radius: obj
                .get("major_radius")
                .and_then(Value::as_f64)
                .unwrap_or(10.0),
            minor_radius: obj
                .get("minor_radius")
                .and_then(Value::as_f64)
                .unwrap_or(2.0),
            inner_radius: obj.get("inner_radius").and_then(Value::as_f64),
            name: obj
                .get("name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        })
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("major_radius".to_owned(), json!(self.major_radius));
        map.insert("minor_radius".to_owned(), json!(self.minor_radius));
        if let Some(inner_radius) = self.inner_radius {
            map.insert("inner_radius".to_owned(), json!(inner_radius));
        }
        if let Some(name) = &self.name {
            map.insert("name".to_owned(), json!(name));
        }
        Value::Object(map)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SlotParams {
    pub length: f64,
    pub width: f64,
    pub height: f64,
    pub plane: Option<String>,
    pub name: Option<String>,
}

impl SlotParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.create_slot".to_owned())?;
        Ok(Self {
            length: obj.get("length").and_then(Value::as_f64).unwrap_or(40.0),
            width: obj.get("width").and_then(Value::as_f64).unwrap_or(8.0),
            height: obj.get("height").and_then(Value::as_f64).unwrap_or(20.0),
            plane: obj
                .get("plane")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            name: obj
                .get("name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        })
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("length".to_owned(), json!(self.length));
        map.insert("width".to_owned(), json!(self.width));
        map.insert("height".to_owned(), json!(self.height));
        if let Some(plane) = &self.plane {
            map.insert("plane".to_owned(), json!(plane));
        }
        if let Some(name) = &self.name {
            map.insert("name".to_owned(), json!(name));
        }
        Value::Object(map)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RevolveParams {
    pub inner: f64,
    pub outer: f64,
    pub top: f64,
    pub height: f64,
    pub axis: String,
    pub angle: f64,
    pub name: Option<String>,
}

impl RevolveParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.revolve".to_owned())?;
        Ok(Self {
            inner: obj.get("inner").and_then(Value::as_f64).unwrap_or(1.0),
            outer: obj.get("outer").and_then(Value::as_f64).unwrap_or(3.0),
            top: obj.get("top").and_then(Value::as_f64).unwrap_or(0.0),
            height: obj.get("height").and_then(Value::as_f64).unwrap_or(4.0),
            axis: obj
                .get("axis")
                .and_then(Value::as_str)
                .unwrap_or("z")
                .to_owned(),
            angle: obj.get("angle").and_then(Value::as_f64).unwrap_or(360.0),
            name: obj
                .get("name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        })
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("inner".to_owned(), json!(self.inner));
        map.insert("outer".to_owned(), json!(self.outer));
        map.insert("top".to_owned(), json!(self.top));
        map.insert("height".to_owned(), json!(self.height));
        map.insert("axis".to_owned(), json!(self.axis));
        map.insert("angle".to_owned(), json!(self.angle));
        if let Some(name) = &self.name {
            map.insert("name".to_owned(), json!(name));
        }
        Value::Object(map)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CutHoleParams {
    pub id: Option<String>,
    pub radius: f64,
    pub hole_x: Option<f64>,
    pub hole_y: Option<f64>,
}

impl CutHoleParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.cut_hole".to_owned())?;
        Ok(Self {
            id: obj.get("id").and_then(Value::as_str).map(ToOwned::to_owned),
            radius: obj.get("radius").and_then(Value::as_f64).unwrap_or(4.0),
            hole_x: obj
                .get("hole_x")
                .or_else(|| obj.get("x"))
                .and_then(Value::as_f64),
            hole_y: obj
                .get("hole_y")
                .or_else(|| obj.get("y"))
                .and_then(Value::as_f64),
        })
    }

    pub(crate) fn xy(&self) -> (f64, f64) {
        (self.hole_x.unwrap_or(0.0), self.hole_y.unwrap_or(0.0))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlaceParams {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub spin: f64,
    pub tilt: f64,
    pub roll: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SetHiddenParams {
    pub id: String,
    pub hidden: bool,
}

impl SetHiddenParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.set_hidden".to_owned())?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "doc.set_hidden missing `id`".to_owned())?
            .to_owned();
        let hidden = obj
            .get("hidden")
            .and_then(Value::as_bool)
            .ok_or_else(|| "doc.set_hidden missing `hidden`".to_owned())?;
        Ok(Self { id, hidden })
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "hidden": self.hidden,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SetConstraintsParams {
    pub id: String,
    pub constraints: Vec<SketchConstraint>,
}

impl SetConstraintsParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.set_constraints".to_owned())?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "doc.set_constraints missing `id`".to_owned())?
            .to_owned();
        let arr = obj
            .get("constraints")
            .and_then(Value::as_array)
            .ok_or_else(|| "doc.set_constraints missing `constraints` array".to_owned())?;
        let constraints = arr
            .iter()
            .map(SketchConstraint::from_json)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { id, constraints })
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "constraints": self.constraints.iter().map(|c| c.to_json()).collect::<Vec<_>>(),
        })
    }
}

/// Twist and cross-section scale options for [`Part::sweep_with`].
#[derive(Clone, Debug, PartialEq)]
pub struct SweepOptions {
    /// Total profile twist along the spine, in radians.
    pub twist_radians: f64,
    /// Scale factor at the end of the spine (`1.0` keeps constant size).
    pub end_scale: f64,
    /// Optional continuous twist law `theta(s)` in radians over normalized spine arc length `s in [0, 1]`.
    pub twist_law: Option<SweepLaw>,
    /// Optional continuous strictly-positive scale law `sigma(s)` over `s in [0, 1]`.
    pub scale_law: Option<SweepLaw>,
}

impl Default for SweepOptions {
    fn default() -> Self {
        Self {
            twist_radians: 0.0,
            end_scale: 1.0,
            twist_law: None,
            scale_law: None,
        }
    }
}

impl SweepOptions {
    /// Create default sweep options (`0.0` twist, `1.0` end scale).
    pub fn new() -> Self {
        Self::default()
    }

    /// Set total profile twist along the spine in degrees.
    pub fn twist_degrees(mut self, degrees: f64) -> Self {
        self.twist_radians = degrees.to_radians();
        self
    }

    /// Set total profile twist along the spine in radians.
    pub fn twist_radians(mut self, radians: f64) -> Self {
        self.twist_radians = radians;
        self
    }

    /// Set the scale factor at the end of the spine (`> 0.0`).
    pub fn end_scale(mut self, scale: f64) -> Self {
        self.end_scale = scale;
        self
    }

    /// Set a continuous twist law `theta(s)` in radians over `s in [0, 1]`.
    pub fn twist_law(mut self, law: SweepLaw) -> Self {
        self.twist_law = Some(law);
        self
    }

    /// Set a continuous strictly-positive cross-section scale law `sigma(s)` over `s in [0, 1]`.
    pub fn scale_law(mut self, law: SweepLaw) -> Self {
        self.scale_law = Some(law);
        self
    }
}

/// One section of a [`Part::loft`], referencing a prior feature or an inline 2D profile loop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoftSection {
    spec: LoftSectionSpec,
}

impl LoftSection {
    /// Reference an existing profile, sketch, or extruded feature in the part.
    pub fn feature(id: impl Into<String>) -> Self {
        Self {
            spec: LoftSectionSpec {
                feature: Some(id.into()),
                ..Default::default()
            },
        }
    }

    /// Define an inline closed 2D profile loop on the section plane.
    pub fn points(points: impl IntoIterator<Item = [f64; 2]>) -> Self {
        Self {
            spec: LoftSectionSpec {
                points: Some(points.into_iter().collect()),
                ..Default::default()
            },
        }
    }

    /// Set the section plane (`"xy"`, `"xz"`, `"yz"`, a datum plane name, `Plane`, or `PlaneRef`).
    pub fn plane(mut self, plane: impl IntoPlaneRef) -> Self {
        self.spec.plane = Some(plane.into_plane_ref());
        self
    }

    /// Alias for [`LoftSection::plane`].
    pub fn on(self, plane: impl IntoPlaneRef) -> Self {
        self.plane(plane)
    }

    /// Offset the section along its plane normal.
    pub fn at(mut self, offset: impl IntoMm) -> Self {
        self.spec.at = offset.into_mm();
        self
    }

    /// Mark segment starting at vertex `after` as a circular arc passing through `through`.
    pub fn arc(mut self, after: usize, through: [f64; 2]) -> Self {
        self.spec.arcs.push(ProfileArc { after, through });
        self
    }

    /// Add an inner hole loop to an inline loft section.
    pub fn hole(mut self, hole_points: impl IntoIterator<Item = [f64; 2]>) -> Self {
        self.spec.holes.push(hole_points.into_iter().collect());
        self
    }

    /// Underlying model specification for this loft section.
    pub fn spec(&self) -> &LoftSectionSpec {
        &self.spec
    }

    /// Consume into the underlying [`LoftSectionSpec`].
    pub fn into_spec(self) -> LoftSectionSpec {
        self.spec
    }
}

impl From<LoftSectionSpec> for LoftSection {
    fn from(spec: LoftSectionSpec) -> Self {
        Self { spec }
    }
}

/// Configuration for [`Part::extrude_to_limit`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtrudeToLimitOptions {
    /// Termination rule (`Offset`, `Next`, `ThroughAll`, `Last`, or `UntilGeometry`).
    pub limit: LimitKind,
    /// Primary extrusion distance (`> 0.0` for `LimitKind::Offset`).
    pub offset: f64,
    /// Opposite-direction extrusion distance (`>= 0.0`).
    pub below: f64,
    /// Extrude opposite to the profile plane normal (`-plane.normal`).
    pub reversed: bool,
    /// Thin-wall thickness (`> 0.0` creates a hollow thin-wall profile; `0.0` extrudes solid).
    pub thickness: f64,
    /// Target body feature ID required for `Next`, `ThroughAll`, `Last`, and `UntilGeometry`.
    pub target: Option<String>,
    /// Optional plane override (`"xy"`, `"xz"`, `"yz"`, datum plane, `Plane`, or `PlaneRef`).
    pub plane: Option<PlaneRef>,
    /// Signed offset along the profile plane's normal (`0.0` by default).
    pub at: f64,
    /// Optional feature name.
    pub name: Option<String>,
}

impl ExtrudeToLimitOptions {
    /// Create default options (`LimitKind::Offset`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the termination limit rule.
    pub fn limit(mut self, limit: LimitKind) -> Self {
        self.limit = limit;
        self
    }

    /// Set the primary offset distance.
    pub fn offset(mut self, offset: impl IntoMm) -> Self {
        self.offset = offset.into_mm();
        self
    }

    /// Set the opposite-direction offset distance (`below`).
    pub fn below(mut self, below: impl IntoMm) -> Self {
        self.below = below.into_mm();
        self
    }

    /// Extrude along `-plane.normal` instead of `+plane.normal`.
    pub fn reversed(mut self, reversed: bool) -> Self {
        self.reversed = reversed;
        self
    }

    /// Set thin-wall thickness (`> 0.0` for hollow thin-wall extrusion).
    pub fn thickness(mut self, thickness: impl IntoMm) -> Self {
        self.thickness = thickness.into_mm();
        self
    }

    /// Set the target body feature ID for geometric limit termination.
    pub fn target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Override the extrusion plane.
    pub fn plane(mut self, plane: impl IntoPlaneRef) -> Self {
        self.plane = Some(plane.into_plane_ref());
        self
    }

    /// Set signed offset along the plane normal (`at`).
    pub fn at(mut self, offset: impl IntoMm) -> Self {
        self.at = offset.into_mm();
        self
    }

    /// Set optional display name for the extruded feature.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
}

/// Values accepted as the profile source of [`Part::extrude_to_limit`].
pub trait IntoExtrudeProfile {
    /// Convert into a section specification carrying either `feature` or inline `points`.
    fn into_extrude_profile(self) -> LoftSectionSpec;
}

impl IntoExtrudeProfile for &str {
    fn into_extrude_profile(self) -> LoftSectionSpec {
        LoftSection::feature(self).into_spec()
    }
}

impl IntoExtrudeProfile for String {
    fn into_extrude_profile(self) -> LoftSectionSpec {
        LoftSection::feature(self).into_spec()
    }
}

impl IntoExtrudeProfile for &String {
    fn into_extrude_profile(self) -> LoftSectionSpec {
        LoftSection::feature(self.as_str()).into_spec()
    }
}

impl IntoExtrudeProfile for LoftSection {
    fn into_extrude_profile(self) -> LoftSectionSpec {
        self.into_spec()
    }
}

/// Tangent continuity and guide-curve options for [`Part::loft_with_options`].
#[derive(Clone, Debug, PartialEq)]
pub struct LoftOptions {
    /// Optional start section tangent direction.
    pub start_tangent: Option<DirectionRef>,
    /// Optional end section tangent direction.
    pub end_tangent: Option<DirectionRef>,
    /// Start tangent magnitude scale (`1.0` by default).
    pub start_magnitude: f64,
    /// End tangent magnitude scale (`1.0` by default).
    pub end_magnitude: f64,
    /// Optional 3D guide curves (`sweep_with_guides`).
    pub guides: Vec<SweepCurve>,
    /// Optional feature name.
    pub name: Option<String>,
}

impl Default for LoftOptions {
    fn default() -> Self {
        Self {
            start_tangent: None,
            end_tangent: None,
            start_magnitude: 1.0,
            end_magnitude: 1.0,
            guides: Vec::new(),
            name: None,
        }
    }
}

impl LoftOptions {
    /// Create default loft options (G0/auto, `1.0` magnitudes).
    pub fn new() -> Self {
        Self::default()
    }

    /// Set start section tangent direction.
    pub fn start_tangent(mut self, dir: impl IntoDirectionRef) -> Self {
        self.start_tangent = Some(dir.into_direction_ref());
        self
    }

    /// Set end section tangent direction.
    pub fn end_tangent(mut self, dir: impl IntoDirectionRef) -> Self {
        self.end_tangent = Some(dir.into_direction_ref());
        self
    }

    /// Set start tangent magnitude (`> 0.0`).
    pub fn start_magnitude(mut self, magnitude: f64) -> Self {
        self.start_magnitude = magnitude;
        self
    }

    /// Set end tangent magnitude (`> 0.0`).
    pub fn end_magnitude(mut self, magnitude: f64) -> Self {
        self.end_magnitude = magnitude;
        self
    }

    /// Append a 3D guide curve (`SweepCurve`).
    pub fn guide(mut self, guide: SweepCurve) -> Self {
        self.guides.push(guide);
        self
    }

    /// Append multiple 3D guide curves.
    pub fn guides(mut self, guides: impl IntoIterator<Item = SweepCurve>) -> Self {
        self.guides.extend(guides);
        self
    }

    /// Set optional display name for the lofted feature.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
}

/// Values accepted as a plane reference in [`Part::draft`] and [`LoftSection::plane`].
pub trait IntoPlaneRef {
    /// Convert this value into a [`PlaneRef`].
    fn into_plane_ref(self) -> PlaneRef;
}

impl IntoPlaneRef for PlaneRef {
    fn into_plane_ref(self) -> PlaneRef {
        self
    }
}

impl IntoPlaneRef for &str {
    fn into_plane_ref(self) -> PlaneRef {
        PlaneRef::Named(self.to_owned())
    }
}

impl IntoPlaneRef for String {
    fn into_plane_ref(self) -> PlaneRef {
        PlaneRef::Named(self)
    }
}

impl IntoPlaneRef for &String {
    fn into_plane_ref(self) -> PlaneRef {
        PlaneRef::Named(self.clone())
    }
}

impl IntoPlaneRef for crate::sketch::Plane {
    fn into_plane_ref(self) -> PlaneRef {
        PlaneRef::Named(self.as_str().to_owned())
    }
}

impl IntoPlaneRef for ExplicitPlane {
    fn into_plane_ref(self) -> PlaneRef {
        PlaneRef::Explicit(self)
    }
}

impl IntoPlaneRef for cadio_model::Plane {
    fn into_plane_ref(self) -> PlaneRef {
        PlaneRef::Explicit(ExplicitPlane {
            origin: [self.origin.x, self.origin.y, self.origin.z],
            normal: [self.normal.x, self.normal.y, self.normal.z],
            x_axis: Some([self.x_axis.x, self.x_axis.y, self.x_axis.z]),
        })
    }
}

/// Values accepted as a direction reference in [`Part::draft`].
pub trait IntoDirectionRef {
    /// Convert this value into a [`DirectionRef`].
    fn into_direction_ref(self) -> DirectionRef;
}

impl IntoDirectionRef for DirectionRef {
    fn into_direction_ref(self) -> DirectionRef {
        self
    }
}

impl IntoDirectionRef for &str {
    fn into_direction_ref(self) -> DirectionRef {
        DirectionRef::Named(self.to_owned())
    }
}

impl IntoDirectionRef for String {
    fn into_direction_ref(self) -> DirectionRef {
        DirectionRef::Named(self)
    }
}

impl IntoDirectionRef for &String {
    fn into_direction_ref(self) -> DirectionRef {
        DirectionRef::Named(self.clone())
    }
}

impl IntoDirectionRef for [f64; 3] {
    fn into_direction_ref(self) -> DirectionRef {
        DirectionRef::Vector(self)
    }
}

impl IntoDirectionRef for cadio_model::Vector3 {
    fn into_direction_ref(self) -> DirectionRef {
        DirectionRef::Vector([self.x, self.y, self.z])
    }
}

/// Values accepted as a defeaturing mode in [`Part::defeature`].
pub trait IntoDefeatureMode {
    /// Convert this value into a [`DefeatureMode`], or explain why the mode word is invalid.
    fn try_into_defeature_mode(self) -> Result<DefeatureMode, String>;
}

impl IntoDefeatureMode for DefeatureMode {
    fn try_into_defeature_mode(self) -> Result<DefeatureMode, String> {
        Ok(self)
    }
}

impl IntoDefeatureMode for &str {
    fn try_into_defeature_mode(self) -> Result<DefeatureMode, String> {
        match self {
            "holes" => Ok(DefeatureMode::Holes),
            "chamfers" => Ok(DefeatureMode::Chamfers),
            "pockets" => Ok(DefeatureMode::Pockets),
            "faces" => Ok(DefeatureMode::Faces),
            other => Err(format!(
                "`{other}` is not a defeature mode; write holes, chamfers, pockets or faces"
            )),
        }
    }
}

impl IntoDefeatureMode for String {
    fn try_into_defeature_mode(self) -> Result<DefeatureMode, String> {
        self.as_str().try_into_defeature_mode()
    }
}

impl IntoDefeatureMode for &String {
    fn try_into_defeature_mode(self) -> Result<DefeatureMode, String> {
        self.as_str().try_into_defeature_mode()
    }
}

/// Spine or path input accepted by [`Part::sweep`] and [`Part::sweep_with`].
#[derive(Clone, Debug, PartialEq)]
pub enum SweepSpineInput {
    /// Analytic or NURBS 3D spine curve.
    Curve(SweepCurve),
    /// Legacy 2D polyline string, 3D waypoints, or boxed curve.
    Path(SweepPath),
    /// Feature ID of a solved 3D sketch in the same part.
    Sketch3D(String),
}

/// Values accepted as a spine/path in [`Part::sweep`] and [`Part::sweep_with`].
pub trait IntoSweepPath {
    /// Convert this value into a [`SweepSpineInput`].
    fn into_sweep_path(self) -> SweepSpineInput;
}

impl IntoSweepPath for SweepSpineInput {
    fn into_sweep_path(self) -> SweepSpineInput {
        self
    }
}

impl IntoSweepPath for SweepCurve {
    fn into_sweep_path(self) -> SweepSpineInput {
        SweepSpineInput::Curve(self)
    }
}

impl IntoSweepPath for cadio_model::CurveDef {
    fn into_sweep_path(self) -> SweepSpineInput {
        let curve = SweepCurve::from_curve_def(&self)
            .unwrap_or_else(|err| panic!("invalid sweep curve: {err}"));
        SweepSpineInput::Curve(curve)
    }
}

impl IntoSweepPath for SweepPath {
    fn into_sweep_path(self) -> SweepSpineInput {
        SweepSpineInput::Path(self)
    }
}

impl IntoSweepPath for Vec<[f64; 3]> {
    fn into_sweep_path(self) -> SweepSpineInput {
        SweepSpineInput::Path(SweepPath::Points(self))
    }
}

impl IntoSweepPath for &[[f64; 3]] {
    fn into_sweep_path(self) -> SweepSpineInput {
        SweepSpineInput::Path(SweepPath::Points(self.to_vec()))
    }
}

impl<const N: usize> IntoSweepPath for [[f64; 3]; N] {
    fn into_sweep_path(self) -> SweepSpineInput {
        SweepSpineInput::Path(SweepPath::Points(self.to_vec()))
    }
}

impl IntoSweepPath for &str {
    fn into_sweep_path(self) -> SweepSpineInput {
        SweepSpineInput::Path(SweepPath::Text(self.to_owned()))
    }
}

impl IntoSweepPath for String {
    fn into_sweep_path(self) -> SweepSpineInput {
        SweepSpineInput::Path(SweepPath::Text(self))
    }
}

/// Profile input accepted by [`super::Part::sweep`] and [`super::Part::sweep_with`].
#[derive(Clone, Debug, PartialEq)]
pub enum SweepProfileInput {
    /// Name of a previously declared profile/sketch/body feature on the same part.
    Feature(String),
    /// Inline circular profile centered at the origin (`Profile::circle(r)`).
    Circle { radius: f64 },
    /// Inline hollow annular profile centered at the origin (`Profile::annulus(outer, inner)`).
    Annulus {
        outer_radius: f64,
        inner_radius: f64,
    },
    /// Inline closed outline profile (e.g. `Profile::square_tube`, `Profile::i_beam`, etc.).
    Outline {
        points: Vec<[f64; 2]>,
        arcs: Vec<cadio_model::commands::ProfileArc>,
        holes: Vec<Vec<[f64; 2]>>,
    },
}

/// Conversion into a [`SweepProfileInput`] for [`super::Part::sweep`].
pub trait IntoSweepProfile {
    fn into_sweep_profile(self) -> SweepProfileInput;
}

impl IntoSweepProfile for SweepProfileInput {
    fn into_sweep_profile(self) -> SweepProfileInput {
        self
    }
}

impl IntoSweepProfile for &str {
    fn into_sweep_profile(self) -> SweepProfileInput {
        SweepProfileInput::Feature(self.to_owned())
    }
}

impl IntoSweepProfile for String {
    fn into_sweep_profile(self) -> SweepProfileInput {
        SweepProfileInput::Feature(self)
    }
}

impl IntoSweepProfile for &String {
    fn into_sweep_profile(self) -> SweepProfileInput {
        SweepProfileInput::Feature(self.clone())
    }
}

impl IntoSweepProfile for crate::outline::Profile<crate::outline::Closed> {
    fn into_sweep_profile(self) -> SweepProfileInput {
        if let Some((outer_radius, inner_radius)) = self.annulus_radii() {
            return SweepProfileInput::Annulus {
                outer_radius,
                inner_radius,
            };
        }
        if let Some(radius) = self.circle_radius() {
            return SweepProfileInput::Circle { radius };
        }
        assert!(
            !self.points().is_empty(),
            "inline `Profile<Closed>` in `Part::sweep` must be non-empty"
        );
        SweepProfileInput::Outline {
            points: self.points().to_vec(),
            arcs: self.arcs().to_vec(),
            holes: self.holes().to_vec(),
        }
    }
}

impl IntoSweepProfile for super::BodyRef {
    fn into_sweep_profile(self) -> SweepProfileInput {
        SweepProfileInput::Feature(self.id().to_owned())
    }
}

impl IntoSweepProfile for &super::BodyRef {
    fn into_sweep_profile(self) -> SweepProfileInput {
        SweepProfileInput::Feature(self.id().to_owned())
    }
}

/// Compute a clamped uniform knot vector of length `control_count + degree + 1` on `[0.0, 1.0]`.
pub(crate) fn clamped_uniform_knots(degree: usize, control_count: usize) -> Vec<f64> {
    let total = control_count + degree + 1;
    let mut knots = Vec::with_capacity(total);
    if control_count <= degree {
        knots.resize(total, 0.0);
        return knots;
    }
    let interior = control_count - degree - 1;
    knots.extend(std::iter::repeat_n(0.0, degree + 1));
    for j in 1..=interior {
        knots.push(j as f64 / (interior + 1) as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, degree + 1));
    knots
}

/// Ergonomic convenience constructors for [`SweepCurve`].
pub trait SweepCurveExt {
    /// Construct a clamped uniform B-spline (`weights = 1.0`) from `degree` and `control` points.
    fn nurbs(degree: usize, control: impl Into<Vec<[f64; 3]>>) -> SweepCurve;

    /// Construct a circular arc in the XY plane (`normal = [0, 0, 1]`, `x_axis = [1, 0, 0]`)
    /// with `start` and `span` in radians measured CCW from `+X`, matching `Placement::polar`.
    fn arc_xy(centre: [f64; 3], radius: f64, start: f64, span: f64) -> SweepCurve;
}

impl SweepCurveExt for SweepCurve {
    fn nurbs(degree: usize, control: impl Into<Vec<[f64; 3]>>) -> SweepCurve {
        let control = control.into();
        let n = control.len();
        SweepCurve::Nurbs {
            degree,
            control,
            weights: vec![1.0; n],
            knots: clamped_uniform_knots(degree, n),
        }
    }

    fn arc_xy(centre: [f64; 3], radius: f64, start: f64, span: f64) -> SweepCurve {
        SweepCurve::Circle {
            centre,
            normal: [0.0, 0.0, 1.0],
            x_axis: Some([1.0, 0.0, 0.0]),
            radius,
            start,
            span,
        }
    }
}
