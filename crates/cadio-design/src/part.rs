//! A part's features, lowered to the document program.
//!
//! One statement per feature, and the statement's own position in the source is captured by
//! `#[track_caller]`: a feature built inside a loop records the line of the `.feature(...)`
//! call on every iteration, and a duplicate id is reported with both lines. The loop's own
//! line is what the source editor reports as the place to change (`crates/cadio-design/src/
//! source.rs`), because one statement builds one feature per iteration.

use std::collections::BTreeMap;
use std::panic::Location;

use cadio_model::commands::{
    BOOLEAN, BlendContinuityMode, BooleanParams, CHAMFER, CONCATENATE_SURFACES, CREATE_BODY,
    CREATE_PROFILE, ChamferParams, Command, ConcatenateSurfacesParams, CreateBodyParams,
    CreateProfileParams, DATUM_AXIS, DATUM_PLANE, DEFEATURE, DELETE_FACES, DRAFT, DatumAxisParams,
    DatumPlaneParams, DefeatureMode, DefeatureParams, DeleteFacesParams, DimensionParams,
    DirectionRef, DraftParams, EXTRUDE_TO_LIMIT, ExplicitPlane, ExtrudeToLimitParams, FILL_N_SIDED,
    FILLET, FILLET_TRITANGENT, FILLET_VARIABLE, FillNSidedParams, FilletParams, FilletRadiusLaw,
    FilletTritangentParams, FilletVariableParams, HEAL, HealParams, LOFT, LimitKind, LoftParams,
    LoftSectionSpec, MIRROR, MOVE_FACES, MirrorParams, MoveFacesParams, NurbsCurveSpec,
    NurbsSurfaceSpec, OFFSET_FACES, OffsetFacesParams, OverflowMode, PARTITION, PartitionKeepMode,
    PartitionParams, PlaneRef, ProfileArc, REPLACE_FACE, ReplaceFaceParams, SWEEP, ShellParams,
    SweepCurve, SweepParams, SweepPath,
};
use cadio_model::{
    Body, Document, DocumentId, NurbsCurve, NurbsSurface, Profile, Record, SourceLocation,
    Tolerance, Unit,
};
use serde_json::{Value, json};

use crate::design::{Duplicate, FeatureError, FeatureId};
use crate::placement::Placement;
use crate::sketch::{ConstraintBuilder, ExtrudedSketch, IntoMm, SketchConstraint};
use crate::unit::mm;

/// Command name for attaching persistent 2D sketch constraints to a profile feature.
pub const SET_CONSTRAINTS: &str = "doc.set_constraints";
/// Command name for creating a cylindrical solid primitive.
pub const CREATE_CYLINDER: &str = "doc.create_cylinder";
/// Command name for creating an extruded slot solid.
pub const CREATE_SLOT: &str = "doc.create_slot";
/// Command name for creating a body of revolution.
pub const REVOLVE: &str = "doc.revolve";
/// Command name for cutting a through hole in a box feature.
pub const CUT_HOLE: &str = "doc.cut_hole";
/// Command name for positioning an existing feature's body.
pub const PLACE: &str = "doc.place";
/// Command name for toggling viewport visibility of a feature.
pub const SET_HIDDEN: &str = "doc.set_hidden";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CylinderParams {
    pub radius: f64,
    pub height: f64,
    pub name: Option<String>,
}

impl CylinderParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.create_cylinder".to_owned())?;
        Ok(Self {
            radius: obj.get("radius").and_then(Value::as_f64).unwrap_or(10.0),
            height: obj.get("height").and_then(Value::as_f64).unwrap_or(20.0),
            name: obj
                .get("name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        })
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("radius".to_owned(), json!(self.radius));
        map.insert("height".to_owned(), json!(self.height));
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

impl PlaceParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.place".to_owned())?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "doc.place missing `id`".to_owned())?
            .to_owned();
        Ok(Self {
            id,
            x: obj.get("x").and_then(Value::as_f64).unwrap_or(0.0),
            y: obj.get("y").and_then(Value::as_f64).unwrap_or(0.0),
            z: obj.get("z").and_then(Value::as_f64).unwrap_or(0.0),
            spin: obj.get("spin").and_then(Value::as_f64).unwrap_or(0.0),
            tilt: obj.get("tilt").and_then(Value::as_f64).unwrap_or(0.0),
            roll: obj.get("roll").and_then(Value::as_f64).unwrap_or(0.0),
        })
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "x": self.x,
            "y": self.y,
            "z": self.z,
            "spin": self.spin,
            "tilt": self.tilt,
            "roll": self.roll,
        })
    }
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

/// Twist and end-scale options for [`Part::sweep_with`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepOptions {
    /// Total profile twist along the spine, in radians.
    pub twist_radians: f64,
    /// Scale factor at the end of the spine (`1.0` keeps constant size).
    pub end_scale: f64,
}

impl Default for SweepOptions {
    fn default() -> Self {
        Self {
            twist_radians: 0.0,
            end_scale: 1.0,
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

/// One lowering step: the command it produces and the parameters it carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Feature {
    pub id: FeatureId,
    pub command: String,
    pub params: Value,
    pub at: SourceLocation,
    /// The entity this statement edits, when it edits one.
    pub target: Option<String>,
}

/// A refusal the source means to keep, with the reason it keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Confirmation {
    pub capability: String,
    pub reason: String,
    pub at: SourceLocation,
}

/// A part being written.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    name: String,
    parameters: BTreeMap<String, String>,
    bindings: BTreeMap<String, String>,
    features: Vec<Feature>,
    rules: Vec<crate::rules::Rule>,
    confirmations: Vec<Confirmation>,
    placement: crate::placement::Placement,
}

impl Part {
    /// A part with a name of its own, which qualifies every feature's identity.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            parameters: BTreeMap::new(),
            bindings: BTreeMap::new(),
            features: Vec::new(),
            rules: Vec::new(),
            confirmations: Vec::new(),
            placement: crate::placement::Placement::origin(),
        }
    }

    /// Declare a named scalar parameter expression on this part.
    pub fn param(mut self, name: impl Into<String>, expr: impl Into<String>) -> Self {
        self.parameters.insert(name.into(), expr.into());
        self
    }

    /// Declare multiple named scalar parameter expressions on this part.
    pub fn params<I, K, V>(mut self, params: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        for (name, expr) in params {
            self.parameters.insert(name.into(), expr.into());
        }
        self
    }

    /// Bind a feature or constraint field (`<feature_id>.<field_path>` or
    /// `<part>/<feature_id>.<field_path>`) to a parameter expression.
    pub fn bind(mut self, target: impl Into<String>, expr: impl Into<String>) -> Self {
        let raw_target = target.into();
        let qualified_target = match cadio_model::parse_binding_target(&raw_target) {
            Some((record_id, field_path)) => {
                format!("{}.{field_path}", self.resolve(record_id))
            }
            None => raw_target,
        };
        self.bindings.insert(qualified_target, expr.into());
        self
    }

    /// The named parameter expressions declared on this part.
    pub fn parameters(&self) -> &BTreeMap<String, String> {
        &self.parameters
    }

    /// The parameter bindings declared on this part.
    pub fn bindings(&self) -> &BTreeMap<String, String> {
        &self.bindings
    }

    /// Say where this part sits in the design. A part that never says sits at the origin.
    pub fn placed(mut self, placement: crate::placement::Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Where this part sits.
    pub fn placement(&self) -> crate::placement::Placement {
        self.placement
    }

    /// Declare a rule about this part. The check answers it against the part's body.
    pub fn rule(mut self, rule: crate::rules::Rule) -> Self {
        self.rules.push(rule);
        self
    }

    /// The rules this part declares.
    pub fn rules(&self) -> &[crate::rules::Rule] {
        &self.rules
    }

    /// Accept a refusal this design means to keep, with the reason it keeps it.
    ///
    /// The reason is printed beside the refusal, so a reader sees the limit and why the design
    /// lives with it rather than discovering a missing feature later.
    #[track_caller]
    pub fn allow_refused(mut self, capability: impl Into<String>, reason: &str) -> Self {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        self.confirmations.push(Confirmation {
            capability: capability.into(),
            reason: reason.to_owned(),
            at,
        });
        self
    }

    /// The refusals this part's source accepts.
    pub fn confirmations(&self) -> &[Confirmation] {
        &self.confirmations
    }

    /// The part's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The features written so far.
    pub fn features(&self) -> &[Feature] {
        &self.features
    }

    /// Declare one feature: its id, the command it lowers to, and that command's parameters.
    ///
    /// The id is required and unique within the part. The duplicate error carries the line of
    /// the statement that had it first and the line of the statement that repeats it, because
    /// a duplicate is a mistake about a place in the source.
    #[track_caller]
    pub fn feature(self, id: &str, command: Command) -> Result<Self, FeatureError> {
        if let Err(reason) = cadio_model::commands::validate(&command) {
            return Err(FeatureError::Invalid(reason));
        }
        self.push_feature(id, command.name(), command.params(), command.target())
    }

    #[track_caller]
    fn push_feature(
        mut self,
        id: &str,
        command: &str,
        params: Value,
        target: Option<String>,
    ) -> Result<Self, FeatureError> {
        let at = SourceLocation::new(Location::caller().file(), Location::caller().line());
        let identity = FeatureId::new(self.name.clone(), id).map_err(|reason| {
            FeatureError::Duplicate(Box::new(Duplicate {
                part: self.name.clone(),
                feature: id.to_owned(),
                first: None,
                second: Some(at.clone()),
                reason,
            }))
        })?;
        if let Some(first) = self.features.iter().find(|feature| feature.id == identity) {
            return Err(FeatureError::Duplicate(Box::new(Duplicate {
                part: self.name.clone(),
                feature: id.to_owned(),
                first: Some(first.at.clone()),
                second: Some(at),
                reason: String::from("an id is unique within its part"),
            })));
        }
        self.features.push(Feature {
            id: identity,
            command: command.to_owned(),
            params,
            at,
            target,
        });
        Ok(self)
    }

    #[track_caller]
    fn push_infallible(
        self,
        id: &str,
        command: &str,
        params: Value,
        target: Option<String>,
    ) -> Self {
        self.push_feature(id, command, params, target)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    #[track_caller]
    fn push_command(self, id: &str, command: Command) -> Self {
        self.feature(id, command)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    pub(crate) fn has_datum_plane(&self, name: &str) -> bool {
        self.features.iter().any(|feature| {
            feature.command == DATUM_PLANE
                && (feature.id.feature() == name
                    || feature.id.qualified() == name
                    || feature
                        .params
                        .get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| n == name))
        })
    }

    #[track_caller]
    fn push_body_params(self, id: &str, params: CreateBodyParams) -> Self {
        if params
            .plane
            .as_deref()
            .is_some_and(|plane| self.has_datum_plane(plane))
        {
            let mut check_params = params.clone();
            check_params.plane = None;
            if let Err(reason) = cadio_model::commands::validate(&Command::CreateBody(check_params))
            {
                panic!("{}", FeatureError::Invalid(reason));
            }
            let value = serde_json::to_value(params).expect("CreateBodyParams serializes");
            return self.push_infallible(id, CREATE_BODY, value, None);
        }
        self.push_command(id, Command::CreateBody(params))
    }

    /// Extrude a centered rectangular box on the XY plane (`doc.create_body`).
    #[track_caller]
    pub fn box_(self, id: &str, width: f64, height: f64, below: f64, above: f64) -> Self {
        self.push_command(id, body_command(width, height, below, above))
    }

    /// Extrude a centered rectangular box on `plane` (`xy`, `xz`, `yz`, or a datum plane name).
    #[track_caller]
    pub fn box_on(
        self,
        id: &str,
        plane: &str,
        width: f64,
        height: f64,
        below: f64,
        above: f64,
    ) -> Self {
        self.push_body_params(
            id,
            CreateBodyParams {
                width,
                height,
                below,
                above,
                name: None,
                plane: Some(plane.to_owned()),
            },
        )
    }

    /// Extrude a named rectangular box on the XY plane (`doc.create_body`).
    #[track_caller]
    pub fn box_named(
        self,
        id: &str,
        name: &str,
        width: f64,
        height: f64,
        below: f64,
        above: f64,
    ) -> Self {
        self.push_command(
            id,
            Command::CreateBody(CreateBodyParams {
                width,
                height,
                below,
                above,
                name: Some(name.to_owned()),
                plane: None,
            }),
        )
    }

    /// Extrude a named rectangular box on `plane` (`xy`, `xz`, `yz`, or a datum plane name).
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    pub fn box_on_named(
        self,
        id: &str,
        plane: &str,
        name: &str,
        width: f64,
        height: f64,
        below: f64,
        above: f64,
    ) -> Self {
        self.push_body_params(
            id,
            CreateBodyParams {
                width,
                height,
                below,
                above,
                name: Some(name.to_owned()),
                plane: Some(plane.to_owned()),
            },
        )
    }

    /// Create a solid cylinder centered at the origin (`doc.create_cylinder`).
    #[track_caller]
    pub fn cylinder(self, id: &str, radius: f64, height: f64) -> Self {
        let params = CylinderParams {
            radius,
            height,
            name: None,
        };
        self.push_infallible(id, CREATE_CYLINDER, params.to_json(), None)
    }

    /// Create a named solid cylinder centered at the origin (`doc.create_cylinder`).
    #[track_caller]
    pub fn cylinder_named(self, id: &str, name: &str, radius: f64, height: f64) -> Self {
        let params = CylinderParams {
            radius,
            height,
            name: Some(name.to_owned()),
        };
        self.push_infallible(id, CREATE_CYLINDER, params.to_json(), None)
    }

    /// Create an extruded rounded slot on the XY plane (`doc.create_slot`).
    #[track_caller]
    pub fn slot(self, id: &str, length: f64, width: f64, height: f64) -> Self {
        let params = SlotParams {
            length,
            width,
            height,
            plane: None,
            name: None,
        };
        self.push_infallible(id, CREATE_SLOT, params.to_json(), None)
    }

    /// Create an extruded rounded slot on `plane` (`xy`, `xz`, `yz`).
    #[track_caller]
    pub fn slot_on(self, id: &str, plane: &str, length: f64, width: f64, height: f64) -> Self {
        let params = SlotParams {
            length,
            width,
            height,
            plane: Some(plane.to_owned()),
            name: None,
        };
        self.push_infallible(id, CREATE_SLOT, params.to_json(), None)
    }

    /// Create a named extruded rounded slot on the XY plane (`doc.create_slot`).
    #[track_caller]
    pub fn slot_named(self, id: &str, name: &str, length: f64, width: f64, height: f64) -> Self {
        let params = SlotParams {
            length,
            width,
            height,
            plane: None,
            name: Some(name.to_owned()),
        };
        self.push_infallible(id, CREATE_SLOT, params.to_json(), None)
    }

    /// Create a named extruded rounded slot on `plane` (`xy`, `xz`, `yz`).
    #[track_caller]
    pub fn slot_on_named(
        self,
        id: &str,
        plane: &str,
        name: &str,
        length: f64,
        width: f64,
        height: f64,
    ) -> Self {
        let params = SlotParams {
            length,
            width,
            height,
            plane: Some(plane.to_owned()),
            name: Some(name.to_owned()),
        };
        self.push_infallible(id, CREATE_SLOT, params.to_json(), None)
    }

    /// Revolve an annular ring profile 360° about the Z axis (`doc.revolve`).
    #[track_caller]
    pub fn revolve(self, id: &str, inner: f64, outer: f64, top: f64, height: f64) -> Self {
        let params = RevolveParams {
            inner,
            outer,
            top,
            height,
            axis: "z".to_owned(),
            angle: 360.0,
            name: None,
        };
        self.push_infallible(id, REVOLVE, params.to_json(), None)
    }

    /// Revolve a named annular ring profile 360° about the Z axis (`doc.revolve`).
    #[track_caller]
    pub fn revolve_named(
        self,
        id: &str,
        name: &str,
        inner: f64,
        outer: f64,
        top: f64,
        height: f64,
    ) -> Self {
        let params = RevolveParams {
            inner,
            outer,
            top,
            height,
            axis: "z".to_owned(),
            angle: 360.0,
            name: Some(name.to_owned()),
        };
        self.push_infallible(id, REVOLVE, params.to_json(), None)
    }

    /// Revolve an annular ring profile with explicit `axis`, `angle`, and optional `name`.
    #[allow(clippy::too_many_arguments)]
    #[track_caller]
    pub fn revolve_about(
        self,
        id: &str,
        axis: &str,
        angle: f64,
        inner: f64,
        outer: f64,
        top: f64,
        height: f64,
        name: Option<&str>,
    ) -> Self {
        let params = RevolveParams {
            inner,
            outer,
            top,
            height,
            axis: axis.to_owned(),
            angle,
            name: name.map(ToOwned::to_owned),
        };
        self.push_infallible(id, REVOLVE, params.to_json(), None)
    }

    /// Cut a centered circular through hole through `target` (`doc.cut_hole`).
    #[track_caller]
    pub fn cut_hole(self, id: &str, target: &str, radius: f64) -> Self {
        let qualified = self.resolve(target);
        let params = json!({
            "id": qualified,
            "radius": radius,
        });
        self.push_infallible(id, CUT_HOLE, params, Some(qualified))
    }

    /// Cut a circular through hole at `(x, y)` through `target` (`doc.cut_hole`).
    #[track_caller]
    pub fn cut_hole_at(self, id: &str, target: &str, x: f64, y: f64, radius: f64) -> Self {
        let qualified = self.resolve(target);
        let params = json!({
            "id": qualified,
            "radius": radius,
            "hole_x": x,
            "hole_y": y,
        });
        self.push_infallible(id, CUT_HOLE, params, Some(qualified))
    }

    /// Round all vertical edges of `target` (`doc.fillet`).
    #[track_caller]
    pub fn fillet(self, id: &str, target: &str, radius: f64) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams::new(qualified, None, radius)),
        )
    }

    /// Round specific `edges` of `target` (`doc.fillet`).
    #[track_caller]
    pub fn fillet_edges(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        radius: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams::new(
                qualified,
                Some(edges.into_iter().collect()),
                radius,
            )),
        )
    }

    /// Round a tangent chain starting from `seed_edge` on `target` (`doc.fillet`).
    #[track_caller]
    pub fn fillet_chain(self, id: &str, target: &str, seed_edge: usize, radius: f64) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams {
                id: qualified,
                seed_edge: Some(seed_edge),
                tangent_chain: true,
                radius,
                ..Default::default()
            }),
        )
    }

    /// Round `edges` of `target` with constant `chordal_width` (`doc.fillet`).
    #[track_caller]
    pub fn fillet_chordal(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        chordal_width: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                chordal_width: Some(chordal_width),
                ..Default::default()
            }),
        )
    }

    /// Round `edges` of `target` by `radius` with explicit `overflow_mode` handling against `keep_edges` (`doc.fillet`).
    #[track_caller]
    pub fn fillet_overflow(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        keep_edges: impl IntoIterator<Item = usize>,
        radius: f64,
        mode: OverflowMode,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Fillet(FilletParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                keep_edges: Some(keep_edges.into_iter().collect()),
                overflow_mode: Some(mode),
                radius,
                ..Default::default()
            }),
        )
    }

    /// Create a constant-radius fillet tangent to `face_a` and `face_b` while removing `face_c_remove` (`doc.fillet_tritangent`).
    #[track_caller]
    pub fn fillet_tritangent(
        self,
        id: &str,
        target: &str,
        face_a: u64,
        face_b: u64,
        face_c_remove: u64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::FilletTritangent(FilletTritangentParams {
                id: qualified,
                face_a,
                face_b,
                face_c_remove,
                name: None,
            }),
        )
    }

    /// Create a named construction datum plane offset from `plane` (`xy`, `xz`, `yz`, or another datum plane) (`doc.create_datum_plane`).
    #[track_caller]
    pub fn datum_plane(self, id: &str, plane: &str, offset: f64) -> Self {
        self.push_command(
            id,
            Command::DatumPlane(DatumPlaneParams {
                plane: Some(plane.to_owned()),
                offset,
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum plane with an explicit display `name` (`doc.create_datum_plane`).
    #[track_caller]
    pub fn datum_plane_named(self, id: &str, name: &str, plane: &str, offset: f64) -> Self {
        self.push_command(
            id,
            Command::DatumPlane(DatumPlaneParams {
                name: Some(name.to_owned()),
                plane: Some(plane.to_owned()),
                offset,
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum plane from an explicit [`cadio_model::Plane`] frame (`doc.create_datum_plane`).
    #[track_caller]
    pub fn datum_plane_frame(self, id: &str, plane: cadio_model::Plane) -> Self {
        self.push_command(
            id,
            Command::DatumPlane(DatumPlaneParams {
                origin: Some([plane.origin.x, plane.origin.y, plane.origin.z]),
                normal: Some([plane.normal.x, plane.normal.y, plane.normal.z]),
                x_axis: Some([plane.x_axis.x, plane.x_axis.y, plane.x_axis.z]),
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum axis from `origin` and `direction` (`doc.create_datum_axis`).
    #[track_caller]
    pub fn datum_axis(self, id: &str, origin: [f64; 3], direction: [f64; 3]) -> Self {
        self.push_command(
            id,
            Command::DatumAxis(DatumAxisParams {
                origin: Some(origin),
                direction: Some(direction),
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum axis with an explicit display `name` (`doc.create_datum_axis`).
    #[track_caller]
    pub fn datum_axis_named(
        self,
        id: &str,
        name: &str,
        origin: [f64; 3],
        direction: [f64; 3],
    ) -> Self {
        self.push_command(
            id,
            Command::DatumAxis(DatumAxisParams {
                name: Some(name.to_owned()),
                origin: Some(origin),
                direction: Some(direction),
                ..Default::default()
            }),
        )
    }

    /// Create a construction datum axis along a named world axis (`x`, `y`, `z`) or datum plane normal (`doc.create_datum_axis`).
    #[track_caller]
    pub fn datum_axis_on(self, id: &str, axis: &str) -> Self {
        self.push_command(
            id,
            Command::DatumAxis(DatumAxisParams {
                axis: Some(axis.to_owned()),
                ..Default::default()
            }),
        )
    }

    /// Chamfer `edges` of `target` by setback `distance` (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        distance: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Chamfer(ChamferParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                distance,
                ..Default::default()
            }),
        )
    }

    /// Chamfer a tangent chain starting from `seed_edge` on `target` (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer_chain(self, id: &str, target: &str, seed_edge: usize, distance: f64) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Chamfer(ChamferParams {
                id: qualified,
                seed_edge: Some(seed_edge),
                tangent_chain: true,
                distance,
                ..Default::default()
            }),
        )
    }

    /// Chamfer `edges` of `target` with asymmetric setbacks `distance_a` (along `face_a`) and `distance_b` (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer_asymmetric(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        face_a: Option<u64>,
        distance_a: f64,
        distance_b: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Chamfer(ChamferParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                distance_a: Some(distance_a),
                distance_b: Some(distance_b),
                face_a,
                ..Default::default()
            }),
        )
    }

    /// Chamfer `edges` of `target` by setback `distance` along `face_a` and bevel `angle_degrees` (`doc.chamfer`).
    #[track_caller]
    pub fn chamfer_distance_angle(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        face_a: Option<u64>,
        distance: f64,
        angle_degrees: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Chamfer(ChamferParams {
                id: qualified,
                edges: Some(edges.into_iter().collect()),
                distance,
                angle: Some(angle_degrees),
                face_a,
                ..Default::default()
            }),
        )
    }

    /// Apply a variable-radius rolling-ball fillet to `edge` of `target` from `r0` to `r1` (`doc.fillet_variable`).
    #[track_caller]
    pub fn fillet_variable(self, id: &str, target: &str, edge: usize, r0: f64, r1: f64) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::FilletVariable(FilletVariableParams {
                id: qualified,
                edge: Some(edge),
                edge_id: None,
                edges: None,
                edge_ids: None,
                r0,
                r1,
                law: None,
                chordal_width: None,
                continuity: None,
            }),
        )
    }

    /// Apply a variable-radius rolling-ball fillet to `edge` of `target` using an explicit [`FilletRadiusLaw`] (`doc.fillet_variable`).
    #[track_caller]
    pub fn fillet_variable_law(
        self,
        id: &str,
        target: &str,
        edge: usize,
        law: FilletRadiusLaw,
    ) -> Self {
        let qualified = self.resolve(target);
        let (r0, r1) = match &law {
            FilletRadiusLaw::Linear { r0, r1 } | FilletRadiusLaw::Smooth { r0, r1 } => (*r0, *r1),
            FilletRadiusLaw::Table { samples } => (
                samples.first().map_or(1.0, |p| p.1),
                samples.last().map_or(1.0, |p| p.1),
            ),
        };
        self.push_command(
            id,
            Command::FilletVariable(FilletVariableParams {
                id: qualified,
                edge: Some(edge),
                edge_id: None,
                edges: None,
                edge_ids: None,
                r0,
                r1,
                law: Some(law),
                chordal_width: None,
                continuity: None,
            }),
        )
    }

    /// Apply a variable-radius rolling-ball fillet to multiple `edges` of `target` using an explicit [`FilletRadiusLaw`] (`doc.fillet_variable`).
    #[track_caller]
    pub fn fillet_variable_edges(
        self,
        id: &str,
        target: &str,
        edges: impl IntoIterator<Item = usize>,
        law: FilletRadiusLaw,
    ) -> Self {
        let qualified = self.resolve(target);
        let (r0, r1) = match &law {
            FilletRadiusLaw::Linear { r0, r1 } | FilletRadiusLaw::Smooth { r0, r1 } => (*r0, *r1),
            FilletRadiusLaw::Table { samples } => (
                samples.first().map_or(1.0, |p| p.1),
                samples.last().map_or(1.0, |p| p.1),
            ),
        };
        self.push_command(
            id,
            Command::FilletVariable(FilletVariableParams {
                id: qualified,
                edge: None,
                edge_id: None,
                edges: Some(edges.into_iter().collect()),
                edge_ids: None,
                r0,
                r1,
                law: Some(law),
                chordal_width: None,
                continuity: None,
            }),
        )
    }

    /// Draft `faces` of `target` about `neutral_plane` along `pull_direction` by `angle_degrees` (`doc.draft`).
    #[track_caller]
    pub fn draft(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = usize>,
        neutral_plane: impl IntoPlaneRef,
        pull_direction: impl IntoDirectionRef,
        angle_degrees: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Draft(DraftParams {
                id: qualified,
                faces: faces.into_iter().collect(),
                face_ids: None,
                neutral_plane: neutral_plane.into_plane_ref(),
                pull_direction: pull_direction.into_direction_ref(),
                angle_degrees,
                unit: None,
            }),
        )
    }

    /// Sweep `profile` along `spine` (`doc.sweep`).
    #[track_caller]
    pub fn sweep(self, id: &str, profile: &str, spine: impl IntoSweepPath) -> Self {
        self.sweep_with(id, profile, spine, SweepOptions::default())
    }

    /// Sweep `profile` along `spine` with twist and end-scale options (`doc.sweep`).
    #[track_caller]
    pub fn sweep_with(
        self,
        id: &str,
        profile: &str,
        spine: impl IntoSweepPath,
        options: SweepOptions,
    ) -> Self {
        let qualified = self.resolve(profile);
        let (path, spine_curve) = match spine.into_sweep_path() {
            SweepSpineInput::Curve(curve) => (None, Some(Box::new(curve))),
            SweepSpineInput::Path(path) => (Some(path), None),
        };
        let twist_radians = if options.twist_radians == 0.0 {
            None
        } else {
            Some(options.twist_radians)
        };
        self.push_command(
            id,
            Command::Sweep(SweepParams {
                profile: Some(qualified),
                path,
                spine: spine_curve,
                twist_radians,
                end_scale: options.end_scale,
                ..Default::default()
            }),
        )
    }

    /// Loft a solid across positioned `sections` (`doc.loft`).
    #[track_caller]
    pub fn loft(self, id: &str, sections: impl IntoIterator<Item = LoftSection>) -> Self {
        self.loft_with_name(id, None, sections)
    }

    /// Loft a named solid across positioned `sections` (`doc.loft`).
    #[track_caller]
    pub fn loft_named(
        self,
        id: &str,
        name: &str,
        sections: impl IntoIterator<Item = LoftSection>,
    ) -> Self {
        self.loft_with_name(id, Some(name), sections)
    }

    /// Loft a solid across positioned `sections` with tangent continuity or guide-curve options (`doc.loft`).
    #[track_caller]
    pub fn loft_with_options(
        self,
        id: &str,
        sections: impl IntoIterator<Item = LoftSection>,
        options: LoftOptions,
    ) -> Self {
        let resolve_plane_name = |plane_ref: Option<PlaneRef>| -> Option<PlaneRef> {
            match plane_ref {
                Some(PlaneRef::Named(plane_name))
                    if self
                        .features
                        .iter()
                        .any(|f| f.command == DATUM_PLANE && f.id.feature() == plane_name) =>
                {
                    Some(PlaneRef::Named(self.resolve(&plane_name)))
                }
                other => other,
            }
        };
        let specs: Vec<LoftSectionSpec> = sections
            .into_iter()
            .map(|section| {
                let mut spec = section.into_spec();
                if let Some(feat) = &spec.feature {
                    spec.feature = Some(self.resolve(feat));
                }
                spec.plane = resolve_plane_name(spec.plane);
                spec
            })
            .collect();
        self.push_command(
            id,
            Command::Loft(LoftParams {
                sections: specs,
                start_tangent: options.start_tangent,
                end_tangent: options.end_tangent,
                start_magnitude: options.start_magnitude,
                end_magnitude: options.end_magnitude,
                guides: options.guides,
                name: options.name,
            }),
        )
    }

    #[track_caller]
    fn loft_with_name(
        self,
        id: &str,
        name: Option<&str>,
        sections: impl IntoIterator<Item = LoftSection>,
    ) -> Self {
        self.loft_with_options(
            id,
            sections,
            LoftOptions {
                name: name.map(ToOwned::to_owned),
                ..Default::default()
            },
        )
    }

    /// Extrude `profile` (feature name or inline [`LoftSection`]) with solid or thin-wall cross-section to a geometric limit (`doc.extrude_to_limit`).
    #[track_caller]
    pub fn extrude_to_limit(
        self,
        id: &str,
        profile: impl IntoExtrudeProfile,
        options: ExtrudeToLimitOptions,
    ) -> Self {
        let spec = profile.into_extrude_profile();
        let profile_ref = spec.feature.map(|f| self.resolve(&f));
        let mut plane = options.plane.or(spec.plane);
        if let Some(PlaneRef::Named(plane_name)) = &plane
            && self
                .features
                .iter()
                .any(|f| f.command == DATUM_PLANE && f.id.feature() == plane_name)
        {
            plane = Some(PlaneRef::Named(self.resolve(plane_name)));
        }
        let at = if options.at != 0.0 {
            options.at
        } else {
            spec.at
        };
        let target = options.target.map(|t| self.resolve(&t));
        self.push_command(
            id,
            Command::ExtrudeToLimit(ExtrudeToLimitParams {
                profile: profile_ref,
                points: spec.points,
                arcs: spec.arcs,
                holes: spec.holes,
                plane,
                at,
                limit: options.limit,
                offset: options.offset,
                below: options.below,
                reversed: options.reversed,
                thickness: options.thickness,
                target,
                name: options.name,
                unit: spec.unit,
            }),
        )
    }

    /// Hollow `target` to `wall` thickness leaving `open` face open (`doc.shell`).
    #[track_caller]
    pub fn shell(self, id: &str, target: &str, wall: f64, open: &str) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Shell(ShellParams {
                id: qualified,
                wall,
                open: Some(open.to_owned()),
            }),
        )
    }

    /// Push or pull `faces` of `target` along their outward surface normals by `distance` (`doc.offset_faces`).
    #[track_caller]
    pub fn offset_faces(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = u64>,
        distance: f64,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::OffsetFaces(OffsetFacesParams {
                id: qualified,
                faces: faces.into_iter().collect(),
                distance,
                name: None,
            }),
        )
    }

    /// Rigidly translate `faces` of `target` by `translation` (`doc.move_faces`).
    #[track_caller]
    pub fn move_faces(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = u64>,
        translation: [f64; 3],
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::MoveFaces(MoveFacesParams {
                id: qualified,
                faces: faces.into_iter().collect(),
                translation,
                name: None,
            }),
        )
    }

    /// Delete `faces` of `target` and close the resulting boundary gap (`doc.delete_faces`).
    #[track_caller]
    pub fn delete_faces(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = u64>,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::DeleteFaces(DeleteFacesParams {
                id: qualified,
                faces: faces.into_iter().collect(),
                name: None,
            }),
        )
    }

    /// Remove recognized features or explicit `faces` from `target` (`doc.defeature`).
    #[track_caller]
    pub fn defeature(
        self,
        id: &str,
        target: &str,
        mode: impl IntoDefeatureMode,
        faces: impl IntoIterator<Item = u64>,
    ) -> Self {
        let parsed_mode = mode
            .try_into_defeature_mode()
            .unwrap_or_else(|reason| panic!("{}", FeatureError::Invalid(reason)));
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Defeature(DefeatureParams {
                id: qualified,
                mode: parsed_mode,
                faces: faces.into_iter().collect(),
                linear_tolerance: None,
                angular_tolerance: None,
                name: None,
            }),
        )
    }

    /// Remove all recognized circular holes from `target` (`doc.defeature` with `mode = holes`).
    #[track_caller]
    pub fn defeature_holes(self, id: &str, target: &str) -> Self {
        self.defeature(id, target, DefeatureMode::Holes, [])
    }

    /// Remove all recognized chamfers from `target` (`doc.defeature` with `mode = chamfers`).
    #[track_caller]
    pub fn defeature_chamfers(self, id: &str, target: &str) -> Self {
        self.defeature(id, target, DefeatureMode::Chamfers, [])
    }

    /// Remove all recognized planar pockets from `target` (`doc.defeature` with `mode = pockets`).
    #[track_caller]
    pub fn defeature_pockets(self, id: &str, target: &str) -> Self {
        self.defeature(id, target, DefeatureMode::Pockets, [])
    }

    /// Remove explicit `faces` via defeaturing on `target` (`doc.defeature` with `mode = faces`).
    #[track_caller]
    pub fn defeature_faces(
        self,
        id: &str,
        target: &str,
        faces: impl IntoIterator<Item = u64>,
    ) -> Self {
        self.defeature(id, target, DefeatureMode::Faces, faces)
    }

    /// Explicitly repair B-Rep topology on `target` under tolerance bounds (`doc.heal`).
    #[track_caller]
    pub fn heal(
        self,
        id: &str,
        target: &str,
        sew_tolerance: f64,
        min_edge_length: f64,
        resync_pcurves: bool,
        fix_orientation: bool,
    ) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Heal(HealParams {
                id: qualified,
                sew_tolerance,
                min_edge_length,
                resync_pcurves,
                fix_orientation,
                preset: None,
                name: None,
            }),
        )
    }

    /// Repair B-Rep topology on `target` using the industrial repair preset (`doc.heal`).
    #[track_caller]
    pub fn heal_industrial(self, id: &str, target: &str) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Heal(HealParams {
                id: qualified,
                preset: Some("industrial".to_owned()),
                ..Default::default()
            }),
        )
    }

    /// Reflect `target` across `plane` (`doc.mirror`), creating a new mirrored feature `id`.
    #[track_caller]
    pub fn mirror(self, id: &str, target: &str, plane: cadio_model::Plane) -> Self {
        self.mirror_with_options(id, None, target, plane)
    }

    /// Reflect `target` across `plane` (`doc.mirror`), attaching display `name`.
    #[track_caller]
    pub fn mirror_named(
        self,
        id: &str,
        name: &str,
        target: &str,
        plane: cadio_model::Plane,
    ) -> Self {
        self.mirror_with_options(id, Some(name), target, plane)
    }

    /// Reflect `target` across a named reference plane (`xy`, `xz`, or `yz`) (`doc.mirror`).
    #[track_caller]
    pub fn mirror_on(self, id: &str, target: &str, plane: &str) -> Self {
        let qualified = self.resolve(target);
        let params = MirrorParams {
            id: qualified.clone(),
            name: None,
            plane: Some(plane.to_owned()),
            origin: None,
            normal: None,
            unit: None,
        };
        let value = serde_json::to_value(params).expect("MirrorParams serializes");
        self.push_infallible(id, MIRROR, value, Some(qualified))
    }

    /// Fallible version of [`Part::mirror`] that validates the mirror plane immediately.
    #[track_caller]
    pub fn try_mirror(
        self,
        id: &str,
        target: &str,
        plane: cadio_model::Plane,
    ) -> Result<Self, FeatureError> {
        let qualified = self.resolve(target);
        let params = mirror_params(qualified.clone(), None, plane);
        let value = serde_json::to_value(&params)
            .map_err(|error| FeatureError::Invalid(error.to_string()))?;
        cadio_model::commands::validate_record(MIRROR, &value).map_err(FeatureError::Invalid)?;
        self.push_feature(id, MIRROR, value, Some(qualified))
    }

    #[track_caller]
    fn mirror_with_options(
        self,
        id: &str,
        name: Option<&str>,
        target: &str,
        plane: cadio_model::Plane,
    ) -> Self {
        let qualified = self.resolve(target);
        let params = mirror_params(qualified.clone(), name, plane);
        let value = serde_json::to_value(params).expect("MirrorParams serializes");
        self.push_infallible(id, MIRROR, value, Some(qualified))
    }

    /// Combine bodies `a` and `b` by boolean union (`doc.boolean`).
    #[track_caller]
    pub fn union(self, id: &str, a: &str, b: &str) -> Self {
        let qa = self.resolve(a);
        let qb = self.resolve(b);
        self.push_command(
            id,
            Command::Boolean(BooleanParams {
                a: qa,
                b: qb,
                operation: "union".to_owned(),
                fuzzy_tolerance: None,
                tools: Vec::new(),
            }),
        )
    }

    /// Combine bodies `a` and `b` by fuzzy-tolerance boolean union (`doc.boolean`).
    #[track_caller]
    pub fn union_fuzzy(self, id: &str, a: &str, b: &str, fuzzy_tolerance: f64) -> Self {
        let qa = self.resolve(a);
        let qb = self.resolve(b);
        self.push_command(
            id,
            Command::Boolean(BooleanParams {
                a: qa,
                b: qb,
                operation: "union".to_owned(),
                fuzzy_tolerance: Some(fuzzy_tolerance),
                tools: Vec::new(),
            }),
        )
    }

    /// Subtract body `b` from body `a` (`doc.boolean` difference).
    #[track_caller]
    pub fn subtract(self, id: &str, a: &str, b: &str) -> Self {
        let qa = self.resolve(a);
        let qb = self.resolve(b);
        self.push_command(
            id,
            Command::Boolean(BooleanParams {
                a: qa,
                b: qb,
                operation: "difference".to_owned(),
                fuzzy_tolerance: None,
                tools: Vec::new(),
            }),
        )
    }

    /// Subtract body `b` from body `a` with fuzzy alignment tolerance (`doc.boolean` difference).
    #[track_caller]
    pub fn subtract_fuzzy(self, id: &str, a: &str, b: &str, fuzzy_tolerance: f64) -> Self {
        let qa = self.resolve(a);
        let qb = self.resolve(b);
        self.push_command(
            id,
            Command::Boolean(BooleanParams {
                a: qa,
                b: qb,
                operation: "difference".to_owned(),
                fuzzy_tolerance: Some(fuzzy_tolerance),
                tools: Vec::new(),
            }),
        )
    }

    /// Intersect bodies `a` and `b` (`doc.boolean` intersection).
    #[track_caller]
    pub fn intersect(self, id: &str, a: &str, b: &str) -> Self {
        let qa = self.resolve(a);
        let qb = self.resolve(b);
        self.push_command(
            id,
            Command::Boolean(BooleanParams {
                a: qa,
                b: qb,
                operation: "intersection".to_owned(),
                fuzzy_tolerance: None,
                tools: Vec::new(),
            }),
        )
    }

    /// Intersect bodies `a` and `b` with fuzzy alignment tolerance (`doc.boolean` intersection).
    #[track_caller]
    pub fn intersect_fuzzy(self, id: &str, a: &str, b: &str, fuzzy_tolerance: f64) -> Self {
        let qa = self.resolve(a);
        let qb = self.resolve(b);
        self.push_command(
            id,
            Command::Boolean(BooleanParams {
                a: qa,
                b: qb,
                operation: "intersection".to_owned(),
                fuzzy_tolerance: Some(fuzzy_tolerance),
                tools: Vec::new(),
            }),
        )
    }

    /// Multi-body boolean (`doc.boolean` with `tools` dispatched via `general_fuse_many`).
    #[track_caller]
    pub fn fuse_many<'a>(
        self,
        id: &str,
        operation: &str,
        a: &str,
        b: &str,
        tools: impl IntoIterator<Item = &'a str>,
        fuzzy_tolerance: Option<f64>,
    ) -> Self {
        let qa = self.resolve(a);
        let qb = self.resolve(b);
        let resolved_tools = tools.into_iter().map(|t| self.resolve(t)).collect();
        self.push_command(
            id,
            Command::Boolean(BooleanParams {
                a: qa,
                b: qb,
                operation: operation.to_owned(),
                fuzzy_tolerance,
                tools: resolved_tools,
            }),
        )
    }

    /// Decompose `bodies` into disjoint cellular regions and selectively retain cells (`doc.partition`).
    #[track_caller]
    pub fn partition<'a>(
        self,
        id: &str,
        bodies: impl IntoIterator<Item = &'a str>,
        keep: PartitionKeepMode,
    ) -> Self {
        self.partition_with(id, bodies, keep, None, false)
    }

    /// Decompose `bodies` into disjoint cellular regions with explicit `fuzzy_tolerance` and
    /// `split_cells` options (`doc.partition`).
    #[track_caller]
    pub fn partition_with<'a>(
        self,
        id: &str,
        bodies: impl IntoIterator<Item = &'a str>,
        keep: PartitionKeepMode,
        fuzzy_tolerance: Option<f64>,
        split_cells: bool,
    ) -> Self {
        let resolved: Vec<String> = bodies.into_iter().map(|b| self.resolve(b)).collect();
        self.push_command(
            id,
            Command::Partition(PartitionParams {
                bodies: resolved,
                keep,
                fuzzy_tolerance,
                split_cells,
            }),
        )
    }

    /// Concatenate NURBS surface `patches` along `u` with `continuity` (`"G1"` or `"G2"`) (`doc.concatenate_surfaces`).
    #[track_caller]
    pub fn concatenate_surfaces(
        self,
        id: &str,
        patches: &[NurbsSurface],
        continuity: &str,
    ) -> Self {
        self.push_command(
            id,
            Command::ConcatenateSurfaces(ConcatenateSurfacesParams {
                patches: patches
                    .iter()
                    .map(NurbsSurfaceSpec::from_nurbs_surface)
                    .collect(),
                continuity: continuity.to_owned(),
                tolerance: None,
                name: None,
            }),
        )
    }

    /// Fill an N-sided boundary loop (`curves` + inward `tangents`) with `G1` NURBS patches (`doc.fill_n_sided`).
    #[track_caller]
    pub fn fill_n_sided(self, id: &str, curves: &[NurbsCurve], tangents: &[[f64; 3]]) -> Self {
        self.push_command(
            id,
            Command::FillNSided(FillNSidedParams {
                curves: curves
                    .iter()
                    .map(NurbsCurveSpec::from_nurbs_curve)
                    .collect(),
                tangents: tangents.to_vec(),
                tolerance: None,
                name: None,
            }),
        )
    }

    /// Position an existing feature's body within this part (`doc.place`).
    #[track_caller]
    pub fn place_feature(self, id: &str, target: &str, placement: Placement) -> Self {
        let qualified = self.resolve(target);
        let offset = placement.offset();
        let params = PlaceParams {
            id: qualified.clone(),
            x: offset[0],
            y: offset[1],
            z: offset[2],
            spin: placement.turn(),
            tilt: placement.tilt(),
            roll: placement.roll(),
        };
        self.push_infallible(id, PLACE, params.to_json(), Some(qualified))
    }

    /// Toggle visibility of `target` (`doc.set_hidden`).
    #[track_caller]
    pub fn hide(self, id: &str, target: &str, hidden: bool) -> Self {
        let qualified = self.resolve(target);
        let params = SetHiddenParams {
            id: qualified.clone(),
            hidden,
        };
        self.push_infallible(id, SET_HIDDEN, params.to_json(), Some(qualified))
    }

    /// Dimension a segment of an existing profile `target` (`doc.dimension`).
    #[track_caller]
    pub fn dimension(self, id: &str, target: &str, segment: usize, kind: &str, value: f64) -> Self {
        let qualified = self.resolve(target);
        self.push_command(
            id,
            Command::Dimension(DimensionParams {
                id: qualified,
                segment,
                kind: kind.to_owned(),
                value,
            }),
        )
    }

    /// Attach persistent 2D sketch constraints to an existing profile `target` (`doc.set_constraints`).
    #[track_caller]
    pub fn set_constraints(
        self,
        id: &str,
        target: &str,
        f: impl FnOnce(&mut ConstraintBuilder),
    ) -> Self {
        let mut builder = ConstraintBuilder::new();
        f(&mut builder);
        let qualified = self.resolve(target);
        let params = SetConstraintsParams {
            id: qualified.clone(),
            constraints: builder.build(),
        };
        self.push_infallible(id, SET_CONSTRAINTS, params.to_json(), Some(qualified))
    }

    /// Add an extruded L2 [`crate::Sketch`] (`doc.create_profile` plus `doc.set_constraints` when constrained).
    #[track_caller]
    pub fn sketch(self, id: &str, sketch: ExtrudedSketch) -> Self {
        let profile = sketch.profile_params().clone();
        let constraints = sketch.constraints().to_vec();
        let mut next = if profile
            .plane
            .as_deref()
            .is_some_and(|plane| self.has_datum_plane(plane))
        {
            let mut check_profile = profile.clone();
            check_profile.plane = None;
            if let Err(reason) =
                cadio_model::commands::validate(&Command::CreateProfile(check_profile))
            {
                panic!("{}", FeatureError::Invalid(reason));
            }
            let value = serde_json::to_value(profile).expect("CreateProfileParams serializes");
            self.push_infallible(id, CREATE_PROFILE, value, None)
        } else {
            self.push_command(id, Command::CreateProfile(profile))
        };
        if !constraints.is_empty() {
            let qualified = next.resolve(id);
            let params = SetConstraintsParams {
                id: qualified.clone(),
                constraints,
            };
            let constraint_id = format!("{id}#constraints");
            next = next.push_infallible(
                &constraint_id,
                SET_CONSTRAINTS,
                params.to_json(),
                Some(qualified),
            );
        }
        next
    }

    fn raw_program(&self, units: Unit) -> Document {
        let mut document = Document::new(
            DocumentId::new(self.name.clone()).expect("a part name is a document id"),
            self.name.clone(),
            units,
        );
        document.parameters = self.parameters.clone();
        document.bindings = self.bindings.clone();
        for record in self.lower() {
            document.push(record);
        }
        document
    }

    /// The document this part lowers to, in the given unit.
    ///
    /// The record id is the feature's qualified identity, so the program, the check result, a
    /// refusal and a patch all quote the same string.
    pub fn program(&self, units: Unit) -> Document {
        let mut document = self.raw_program(units);
        if !document.parameters.is_empty() || !document.bindings.is_empty() {
            let _ = document.resolve_bindings();
        }
        document
    }

    /// Lower this part to a document and validate parameters, bindings, and constraints.
    pub fn try_program(&self, units: Unit) -> Result<Document, String> {
        let mut document = self.raw_program(units);
        if !document.parameters.is_empty() || !document.bindings.is_empty() {
            document.resolve_bindings().map_err(|err| err.to_string())?;
        }
        validate_document_constraints(&document.program)?;
        validate_document_records(&document.program)?;
        Ok(document)
    }

    /// Validate parameters, bindings, and sketch constraints without building geometry.
    pub fn validate(&self) -> Result<(), String> {
        self.try_program(Unit::Millimetre).map(|_| ())
    }

    /// The body this part builds: its features, applied in order.
    ///
    /// The first body-building feature gives a body, and each later one acts on what is there:
    /// a boolean combines two of the part's bodies, a fillet rounds a body the part built, and
    /// the part's solid is what the last body-building feature leaves. A feature a command
    /// names is resolved within the part, so a source writes `frame/wall` and the check asks
    /// about the same body the program does.
    ///
    /// A command the kernel's closure does not reach is refused in the kernel's own words, so
    /// a rule about that body is answered as refused rather than passing on a shape nobody
    /// measured.
    pub fn body(&self) -> Result<Body, crate::rules::Refusal> {
        self.body_with(None).map(|build| build.body)
    }

    /// The body, and how much of it this run had to build.
    ///
    /// With a cache, a feature whose command, parameters and consumed bodies are unchanged is
    /// answered from what it built last time; a feature whose input changed misses and is built
    /// again, and every feature downstream of it misses too, because its key carries theirs.
    pub fn body_with(
        &self,
        cache: Option<&crate::cache::Cache>,
    ) -> Result<crate::cache::Build, crate::rules::Refusal> {
        let mut resolved_features = self.features.clone();
        if !self.parameters.is_empty() || !self.bindings.is_empty() {
            let mut doc = self.raw_program(Unit::Millimetre);
            if let Err(err) = doc.resolve_bindings() {
                return Err(crate::rules::Refusal {
                    capability: "parameters".to_owned(),
                    entity: self.name.clone(),
                    reason: err.to_string(),
                    at: None,
                });
            }
            for (feature, record) in resolved_features.iter_mut().zip(doc.program.iter()) {
                feature.params = record.params.clone();
            }
        }
        let mut built: BTreeMap<String, (Body, u64)> = BTreeMap::new();
        let mut datum_planes: BTreeMap<String, cadio_model::Plane> = BTreeMap::new();
        let mut datum_axes: BTreeMap<String, ([f64; 3], [f64; 3])> = BTreeMap::new();
        let mut datum_keys: BTreeMap<String, u64> = BTreeMap::new();
        let mut profiles: BTreeMap<String, (Profile, cadio_model::Plane)> = BTreeMap::new();
        let mut profile_keys: BTreeMap<String, u64> = BTreeMap::new();
        let mut current: Option<Body> = None;
        let mut reused = 0usize;
        let mut rebuilt = 0usize;
        for feature in &resolved_features {
            if feature.command.as_str() == SET_CONSTRAINTS {
                let params = SetConstraintsParams::from_json(&feature.params).map_err(|error| {
                    self.refusal(
                        "params",
                        feature,
                        format!("`{}`: {error}", feature.id.qualified()),
                    )
                })?;
                if let Err(reason) =
                    validate_constraints(&feature.id.qualified(), &params.constraints)
                {
                    return Err(self.refusal(SET_CONSTRAINTS, feature, reason));
                }
                continue;
            }
            if matches!(
                feature.command.as_str(),
                cadio_model::commands::DIMENSION | SET_HIDDEN
            ) {
                continue;
            }
            if feature.command.as_str() == DATUM_PLANE {
                cadio_model::commands::validate_record(DATUM_PLANE, &feature.params)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let params: DatumPlaneParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                let plane = resolve_datum_plane(&datum_planes, &params, &self.name)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let parent_keys = self.datum_parents(feature, &datum_keys);
                let key = crate::cache::key(
                    cadio_kernel::VERSION,
                    &parent_keys,
                    &feature.command,
                    &feature.params,
                );
                register_datum_plane(
                    &mut datum_planes,
                    &mut datum_keys,
                    feature,
                    params.name.as_deref(),
                    plane,
                    key,
                );
                continue;
            }
            if feature.command.as_str() == DATUM_AXIS {
                cadio_model::commands::validate_record(DATUM_AXIS, &feature.params)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let params: DatumAxisParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                let axis = resolve_datum_axis(&datum_axes, &datum_planes, &params, &self.name)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let parent_keys = self.datum_parents(feature, &datum_keys);
                let key = crate::cache::key(
                    cadio_kernel::VERSION,
                    &parent_keys,
                    &feature.command,
                    &feature.params,
                );
                register_datum_axis(
                    &mut datum_axes,
                    &mut datum_keys,
                    feature,
                    params.name.as_deref(),
                    axis,
                    key,
                );
                continue;
            }
            let identity = feature.id.qualified();
            let key = crate::cache::key(
                cadio_kernel::VERSION,
                &self.parents(feature, &built, &datum_keys, &profile_keys)?,
                &feature.command,
                &feature.params,
            );
            if let Ok(Some(prof_entry)) =
                extract_feature_profile(feature, &datum_planes, &self.name)
            {
                profiles.insert(identity.clone(), prof_entry);
                profile_keys.insert(identity.clone(), key);
            }
            let record_built = |built: &mut BTreeMap<String, (Body, u64)>,
                                current: &mut Option<Body>,
                                body: Body| {
                built.insert(identity.clone(), (body.clone(), key));
                if let Some(target) = &feature.target
                    && matches!(
                        feature.command.as_str(),
                        FILLET
                            | CHAMFER
                            | FILLET_VARIABLE
                            | DRAFT
                            | OFFSET_FACES
                            | MOVE_FACES
                            | REPLACE_FACE
                            | DELETE_FACES
                            | DEFEATURE
                            | HEAL
                            | CUT_HOLE
                            | PLACE
                    )
                {
                    built.insert(self.resolve(target), (body.clone(), key));
                }
                *current = Some(body);
            };
            if let Some(body) = cache.and_then(|cache| cache.get(key)) {
                reused += 1;
                record_built(&mut built, &mut current, body);
                continue;
            }
            // Nobody else builds this key while this run does: a second process that missed the
            // same entry waits, then answers from what the first one wrote.
            let _guard = cache.map(|cache| cache.guard(key));
            if let Some(body) = cache.and_then(|cache| cache.get(key)) {
                reused += 1;
                record_built(&mut built, &mut current, body);
                continue;
            }
            let body = match feature.command.as_str() {
                CREATE_BODY => self.extrude_box(feature, &datum_planes)?,
                CREATE_PROFILE => self.extrude_outline(feature, &datum_planes)?,
                CREATE_CYLINDER => {
                    let params = CylinderParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    cadio_kernel::extrude(
                        &cadio_model::Profile::circle(params.radius),
                        cadio_kernel::Limit::offset(params.height * 0.5),
                        cadio_kernel::Limit::offset(params.height * 0.5),
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                CREATE_SLOT => {
                    let params = SlotParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    let plane =
                        resolve_plane_word(&datum_planes, params.plane.as_deref(), &self.name)
                            .map_err(|reason| self.refusal("plane", feature, reason))?;
                    cadio_kernel::extrude_on(
                        &cadio_model::Profile::slot(params.length, params.width),
                        plane,
                        cadio_kernel::Limit::offset(params.height * 0.5),
                        cadio_kernel::Limit::offset(params.height * 0.5),
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                REVOLVE => {
                    let params = RevolveParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    if (params.angle - 360.0).abs() > 1e-9 {
                        return Err(self.refusal(
                            &feature.command,
                            feature,
                            "only a full turn is revolved; a partial turn needs caps at both ends \
                             of the sweep, which is a different construction"
                                .to_owned(),
                        ));
                    }
                    let axis = cadio_model::Axis::parse(&params.axis).ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            format!(
                                "`{}` is not an axis to revolve about; write x, y or z",
                                params.axis
                            ),
                        )
                    })?;
                    let top = if params.top > 0.0 {
                        params.top
                    } else {
                        params.outer
                    };
                    cadio_kernel::revolve(
                        &cadio_kernel::revolve::ring_profile(
                            params.inner,
                            params.outer,
                            top,
                            params.height,
                        ),
                        cadio_kernel::revolve::plane_for(axis),
                        axis,
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                CUT_HOLE => {
                    let params = CutHoleParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    let target_id = params.id.as_deref().ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            format!("`{}` requires a target `id`", feature.id.qualified()),
                        )
                    })?;
                    let target = self.built_body(&built, feature, target_id)?;
                    let (hx, hy) = params.xy();
                    cadio_kernel::cut_through_hole(
                        target,
                        cadio_kernel::Hole::at(hx, hy, params.radius),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                PLACE => {
                    let params = PlaceParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    Placement::at(mm(params.x), mm(params.y), mm(params.z))
                        .turned(params.spin)
                        .tilted(params.tilt)
                        .rolled(params.roll)
                        .apply(target)
                }
                BOOLEAN => {
                    cadio_model::commands::validate_record(BOOLEAN, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: BooleanParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let operation = cadio_model::commands::boolean_word(&params.operation)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let operation = match operation {
                        "union" => cadio_kernel::capability::BooleanOperation::Union,
                        "difference" => cadio_kernel::capability::BooleanOperation::Removal,
                        _ => cadio_kernel::capability::BooleanOperation::Intersection,
                    };
                    let a = self.built_body(&built, feature, &params.a)?;
                    let b = self.built_body(&built, feature, &params.b)?;
                    let fuse_options = cadio_kernel::fuse::FuseOptions {
                        fuzzy_tolerance: params.fuzzy_tolerance,
                        ..Default::default()
                    };
                    if !params.tools.is_empty() {
                        let mut bodies = vec![a, b];
                        for tool_name in &params.tools {
                            bodies.push(self.built_body(&built, feature, tool_name)?);
                        }
                        cadio_kernel::fuse::general_fuse_many(
                            &bodies,
                            operation,
                            fuse_options,
                            Tolerance::default(),
                        )
                        .map(|result| result.body)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                    } else if params.fuzzy_tolerance.is_some() {
                        cadio_kernel::fuse::general_fuse_with_options(
                            a,
                            b,
                            operation,
                            fuse_options,
                            Tolerance::default(),
                        )
                        .map(|result| result.body)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                    } else {
                        match cadio_kernel::solid_boolean::combine_bodies(
                            a,
                            b,
                            operation,
                            Tolerance::default(),
                        ) {
                            Ok(body) => body,
                            Err(cadio_kernel::KernelError::Unsupported { .. }) => {
                                cadio_kernel::fuse::general_fuse(
                                    a,
                                    b,
                                    operation,
                                    Tolerance::default(),
                                )
                                .map(|result| result.body)
                                .map_err(|error| {
                                    self.refusal(&feature.command, feature, error.to_string())
                                })?
                            }
                            Err(error) => {
                                return Err(self.refusal(
                                    &feature.command,
                                    feature,
                                    error.to_string(),
                                ));
                            }
                        }
                    }
                }
                cadio_model::commands::SHELL => {
                    let params: ShellParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    cadio_kernel::shell::shell(target, &params, Tolerance::default()).map_err(
                        |error| self.refusal(&feature.command, feature, error.to_string()),
                    )?
                }
                FILLET => {
                    let params: FilletParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    self.eval_fillet(feature, target, &params)?
                }
                CHAMFER => {
                    cadio_model::commands::validate_record(CHAMFER, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: ChamferParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    self.eval_chamfer(feature, target, &params)?
                }
                FILLET_TRITANGENT => {
                    cadio_model::commands::validate_record(FILLET_TRITANGENT, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: FilletTritangentParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_a = resolve_face_selector(target, params.face_a)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let face_b = resolve_face_selector(target, params.face_b)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let face_c_remove = resolve_face_selector(target, params.face_c_remove)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let mut body = cadio_kernel::blend::fillet_tritangent(
                        target,
                        face_a,
                        face_b,
                        face_c_remove,
                        Tolerance::default(),
                    )
                    .map(|res| res.body)
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?;
                    cadio_kernel::pcurve::fill_pcurves(&mut body);
                    body
                }
                FILLET_VARIABLE => {
                    cadio_model::commands::validate_record(FILLET_VARIABLE, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: FilletVariableParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let mut target_edges = Vec::new();
                    if params.edge.is_some() || params.edge_id.is_some() {
                        let eid = resolve_single_edge(target, params.edge, params.edge_id)
                            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                        target_edges.push(eid);
                    }
                    if params.edges.is_some() || params.edge_ids.is_some() {
                        let extra = resolve_edge_list(
                            target,
                            params.edges.as_deref(),
                            params.edge_ids.as_deref(),
                            None,
                            false,
                            None,
                        )
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                        for eid in extra {
                            if !target_edges.contains(&eid) {
                                target_edges.push(eid);
                            }
                        }
                    }
                    let law = match &params.law {
                        Some(FilletRadiusLaw::Linear { r0, r1 }) => {
                            cadio_kernel::blend::RadiusLaw::Linear {
                                start: *r0,
                                end: *r1,
                            }
                        }
                        Some(FilletRadiusLaw::Smooth { r0, r1 }) => {
                            cadio_kernel::blend::RadiusLaw::Smooth {
                                start: *r0,
                                end: *r1,
                            }
                        }
                        Some(FilletRadiusLaw::Table { samples }) => {
                            cadio_kernel::blend::RadiusLaw::Table(samples.clone())
                        }
                        None => cadio_kernel::blend::RadiusLaw::Linear {
                            start: params.r0,
                            end: params.r1,
                        },
                    };
                    let mut body = if let Some(chordal_width) = params.chordal_width {
                        cadio_kernel::blend::fillet_edges_chordal(
                            target,
                            &target_edges,
                            chordal_width,
                            Tolerance::default(),
                        )
                        .map(|res| res.body)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                    } else if params.continuity == Some(BlendContinuityMode::G2) {
                        cadio_kernel::blend::fillet_edges_variable_with_continuity(
                            target,
                            &target_edges,
                            law.clone(),
                            cadio_kernel::blend::BlendContinuity::G2Curvature,
                            Tolerance::default(),
                        )
                        .map(|res| res.body)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                    } else {
                        match cadio_kernel::blend::fillet_edges_variable(
                            target,
                            &target_edges,
                            law.clone(),
                            Tolerance::default(),
                        ) {
                            Ok(res) => res.body,
                            Err(primary_err) if target_edges.len() == 1 => {
                                let edge_id = target_edges[0];
                                match law {
                                    cadio_kernel::blend::RadiusLaw::Linear { start, end }
                                    | cadio_kernel::blend::RadiusLaw::Smooth { start, end } => {
                                        cadio_kernel::fillet_variable::fillet_edge_variable(
                                            target,
                                            edge_id,
                                            start,
                                            end,
                                            Tolerance::default(),
                                        )
                                        .map(|res| res.body)
                                        .map_err(|_| {
                                            self.refusal(
                                                &feature.command,
                                                feature,
                                                primary_err.to_string(),
                                            )
                                        })?
                                    }
                                    _ => {
                                        return Err(self.refusal(
                                            &feature.command,
                                            feature,
                                            primary_err.to_string(),
                                        ));
                                    }
                                }
                            }
                            Err(primary_err) => {
                                return Err(self.refusal(
                                    &feature.command,
                                    feature,
                                    primary_err.to_string(),
                                ));
                            }
                        }
                    };
                    cadio_kernel::pcurve::fill_pcurves(&mut body);
                    body
                }
                DRAFT => {
                    cadio_model::commands::validate_record(DRAFT, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: DraftParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_ids =
                        resolve_face_list(target, &params.faces, params.face_ids.as_deref())
                            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let neutral_plane = resolve_plane_ref(
                        &datum_planes,
                        &params.neutral_plane,
                        params.unit.as_deref(),
                        &self.name,
                    )
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let pull_direction = resolve_direction_ref(
                        &datum_axes,
                        &datum_planes,
                        &params.pull_direction,
                        &self.name,
                    )
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    cadio_kernel::draft::draft_faces(
                        target,
                        &face_ids,
                        neutral_plane,
                        pull_direction,
                        params.angle_degrees.to_radians(),
                        Tolerance::default(),
                    )
                    .map(|res| res.body)
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                SWEEP => {
                    cadio_model::commands::validate_record(SWEEP, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: SweepParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    self.eval_sweep(feature, &params, &profiles, &datum_planes)?
                }
                LOFT => {
                    cadio_model::commands::validate_record(LOFT, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: LoftParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    self.eval_loft(feature, &params, &profiles, &datum_planes, &datum_axes)?
                }
                EXTRUDE_TO_LIMIT => {
                    cadio_model::commands::validate_record(EXTRUDE_TO_LIMIT, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: ExtrudeToLimitParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    self.eval_extrude_to_limit(feature, &params, &profiles, &datum_planes, &built)?
                }
                OFFSET_FACES => {
                    cadio_model::commands::validate_record(OFFSET_FACES, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: OffsetFacesParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_ids = resolve_face_selectors(target, &params.faces)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    cadio_kernel::direct::offset_faces(target, &face_ids, params.distance).map_err(
                        |error| self.refusal(&feature.command, feature, error.to_string()),
                    )?
                }
                MOVE_FACES => {
                    cadio_model::commands::validate_record(MOVE_FACES, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: MoveFacesParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_ids = resolve_face_selectors(target, &params.faces)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let translation = cadio_model::Vector3::new(
                        params.translation[0],
                        params.translation[1],
                        params.translation[2],
                    );
                    cadio_kernel::direct::move_faces(target, &face_ids, translation).map_err(
                        |error| self.refusal(&feature.command, feature, error.to_string()),
                    )?
                }
                REPLACE_FACE => {
                    cadio_model::commands::validate_record(REPLACE_FACE, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: ReplaceFaceParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_id = resolve_face_selector(target, params.face)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let surface = params
                        .surface
                        .to_surface_def()
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    cadio_kernel::direct::replace_face(target, face_id, surface, params.sense)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                }
                DELETE_FACES => {
                    cadio_model::commands::validate_record(DELETE_FACES, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: DeleteFacesParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_ids = resolve_face_selectors(target, &params.faces)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    cadio_kernel::direct::delete_faces(target, &face_ids).map_err(|error| {
                        self.refusal(&feature.command, feature, error.to_string())
                    })?
                }
                DEFEATURE => {
                    cadio_model::commands::validate_record(DEFEATURE, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: DefeatureParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let mut tolerance = target.tolerance;
                    if let Some(linear) = params.linear_tolerance {
                        tolerance.linear = linear;
                    }
                    if let Some(angular) = params.angular_tolerance {
                        tolerance.angular = angular;
                    }
                    match params.mode {
                        DefeatureMode::Holes => {
                            cadio_kernel::recognition::defeature_holes(target, tolerance)
                        }
                        DefeatureMode::Chamfers => {
                            cadio_kernel::recognition::defeature_chamfers(target, tolerance)
                        }
                        DefeatureMode::Pockets => {
                            cadio_kernel::recognition::defeature_pockets(target, tolerance)
                        }
                        DefeatureMode::Faces => {
                            let face_ids = resolve_face_selectors(target, &params.faces).map_err(
                                |reason| self.refusal(&feature.command, feature, reason),
                            )?;
                            cadio_kernel::recognition::defeature_faces(target, &face_ids)
                        }
                    }
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                HEAL => {
                    cadio_model::commands::validate_record(HEAL, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: HealParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let options = if params.preset.as_deref() == Some("industrial") {
                        cadio_kernel::heal::HealOptions::industrial()
                    } else {
                        cadio_kernel::heal::HealOptions {
                            sew_tolerance: params.sew_tolerance,
                            min_edge_length: params.min_edge_length,
                            resync_pcurves: params.resync_pcurves,
                            fix_orientation: params.fix_orientation,
                            canonicalize_surfaces: false,
                            ..Default::default()
                        }
                    };
                    let (healed, _report) = cadio_kernel::heal::heal_body(target, options)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?;
                    healed
                }
                CONCATENATE_SURFACES => {
                    cadio_model::commands::validate_record(CONCATENATE_SURFACES, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: ConcatenateSurfacesParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let surfaces = params
                        .patches
                        .iter()
                        .map(NurbsSurfaceSpec::to_nurbs_surface)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let continuity = match params.continuity.as_str() {
                        "G2" => cadio_kernel::nurbs_ops::Continuity::G2,
                        _ => cadio_kernel::nurbs_ops::Continuity::G1,
                    };
                    let tol = params.tolerance.unwrap_or(Tolerance::default().linear);
                    let joined =
                        cadio_kernel::nurbs_ops::concatenate_surfaces_u(&surfaces, continuity, tol)
                            .map_err(|error| {
                                self.refusal(&feature.command, feature, error.to_string())
                            })?;
                    nurbs_surfaces_to_sheet_body(&[joined], Tolerance::default())
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?
                }
                FILL_N_SIDED => {
                    cadio_model::commands::validate_record(FILL_N_SIDED, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: FillNSidedParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    let curves = params
                        .curves
                        .iter()
                        .map(NurbsCurveSpec::to_nurbs_curve)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let tangents: Vec<cadio_model::Vector3> = params
                        .tangents
                        .iter()
                        .map(|[x, y, z]| cadio_model::Vector3::new(*x, *y, *z))
                        .collect();
                    let tol = params.tolerance.unwrap_or(Tolerance::default().linear);
                    let patches =
                        cadio_kernel::nurbs_ops::fill_n_sided_patch(&curves, &tangents, tol)
                            .map_err(|error| {
                                self.refusal(&feature.command, feature, error.to_string())
                            })?;
                    nurbs_surfaces_to_sheet_body(&patches, Tolerance::default())
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?
                }
                MIRROR => {
                    let params: MirrorParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let mirror_plane = resolve_mirror_plane(&params, &datum_planes, &self.name)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let mut mirrored = target.mirrored(mirror_plane);
                    cadio_kernel::pcurve::fill_pcurves(&mut mirrored);
                    mirrored
                }
                PARTITION => {
                    cadio_model::commands::validate_record(PARTITION, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: PartitionParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let mut body_refs = Vec::with_capacity(params.bodies.len());
                    for id in &params.bodies {
                        body_refs.push(self.built_body(&built, feature, id)?);
                    }
                    let tol = Tolerance::default();
                    let opts = cadio_kernel::fuse::FuseOptions {
                        fuzzy_tolerance: params.fuzzy_tolerance,
                        ..cadio_kernel::fuse::FuseOptions::default()
                    };
                    let res = cadio_kernel::cellular_partition::partition_mixed_bodies(
                        &body_refs, opts, tol,
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?;
                    let rule = match &params.keep {
                        PartitionKeepMode::AllVolumes => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepAllVolumes
                        }
                        PartitionKeepMode::OnlyVolumes => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepOnlyVolumes
                        }
                        PartitionKeepMode::Sheets => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepSheets
                        }
                        PartitionKeepMode::Wires => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepWires
                        }
                        PartitionKeepMode::KeepOrigins { indices } => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepOrigins(
                                indices.iter().copied().collect(),
                            )
                        }
                        PartitionKeepMode::ExcludeOrigins { indices } => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::ExcludeOrigins(
                                indices.iter().copied().collect(),
                            )
                        }
                    };
                    let mut body =
                        cadio_kernel::cellular_partition::select_cells(&res, &[rule], tol)
                            .map_err(|error| {
                                self.refusal(&feature.command, feature, error.to_string())
                            })?;
                    cadio_kernel::pcurve::fill_pcurves(&mut body);
                    body
                }
                other => {
                    return Err(self.refusal(
                        other,
                        feature,
                        format!(
                            "`{}` is a command the design source does not build a body from yet",
                            feature.id.qualified()
                        ),
                    ));
                }
            };
            if let Some(cache) = cache {
                cache.put(key, &body);
            }
            rebuilt += 1;
            record_built(&mut built, &mut current, body);
        }
        current
            .map(|body| crate::cache::Build {
                // A part is turned about its own origin and then moved, by the same rule that
                // places an instance of it.
                body: self.placement.apply(&body),
                reused,
                rebuilt,
            })
            .ok_or_else(|| crate::rules::Refusal {
                capability: "build".to_owned(),
                entity: self.name.clone(),
                reason: "the part declares no feature".to_owned(),
                at: None,
            })
    }

    fn datum_parents(&self, feature: &Feature, datum_keys: &BTreeMap<String, u64>) -> Vec<u64> {
        let mut keys = Vec::new();
        let mut push_name = |name: &str| {
            if let Some(&k) = datum_keys
                .get(name)
                .or_else(|| datum_keys.get(&self.resolve(name)))
            {
                keys.push(k);
            }
        };
        match feature.command.as_str() {
            DATUM_PLANE => {
                if let Ok(params) =
                    serde_json::from_value::<DatumPlaneParams>(feature.params.clone())
                    && let Some(plane) = params.plane.as_deref()
                {
                    push_name(plane);
                }
            }
            DATUM_AXIS => {
                if let Ok(params) =
                    serde_json::from_value::<DatumAxisParams>(feature.params.clone())
                    && let Some(axis) = params.axis.as_deref()
                {
                    push_name(axis);
                }
            }
            _ => {}
        }
        keys
    }

    /// The keys of the bodies, profiles, and datums this feature reads.
    fn parents(
        &self,
        feature: &Feature,
        built: &BTreeMap<String, (Body, u64)>,
        datum_keys: &BTreeMap<String, u64>,
        profile_keys: &BTreeMap<String, u64>,
    ) -> Result<Vec<u64>, crate::rules::Refusal> {
        let mut keys = Vec::new();
        let mut body_names: Vec<String> = Vec::new();
        let push_datum = |name: &str, keys: &mut Vec<u64>| {
            if let Some(&k) = datum_keys
                .get(name)
                .or_else(|| datum_keys.get(&self.resolve(name)))
            {
                keys.push(k);
            }
        };
        match feature.command.as_str() {
            CREATE_BODY => {
                if let Ok(params) =
                    serde_json::from_value::<CreateBodyParams>(feature.params.clone())
                    && let Some(plane) = params.plane.as_deref()
                {
                    push_datum(plane, &mut keys);
                }
            }
            CREATE_PROFILE => {
                if let Ok(params) =
                    serde_json::from_value::<CreateProfileParams>(feature.params.clone())
                    && let Some(plane) = params.plane.as_deref()
                {
                    push_datum(plane, &mut keys);
                }
            }
            CREATE_SLOT => {
                if let Ok(params) = SlotParams::from_json(&feature.params)
                    && let Some(plane) = params.plane.as_deref()
                {
                    push_datum(plane, &mut keys);
                }
            }
            BOOLEAN => {
                let params: BooleanParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.a);
                body_names.push(params.b);
                body_names.extend(params.tools);
            }
            PARTITION => {
                let params: PartitionParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.extend(params.bodies);
            }
            FILLET => {
                let params: FilletParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            CHAMFER => {
                let params: ChamferParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            FILLET_VARIABLE | FILLET_TRITANGENT => {
                if let Some(id) = feature.params.get("id").and_then(Value::as_str) {
                    body_names.push(id.to_owned());
                }
            }
            DRAFT => {
                let params: DraftParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
                if let PlaneRef::Named(plane) = &params.neutral_plane {
                    push_datum(plane, &mut keys);
                }
                if let DirectionRef::Named(dir) = &params.pull_direction {
                    push_datum(dir, &mut keys);
                }
            }
            SWEEP => {
                let params: SweepParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                if let Some(target) = params.profile.as_deref().or(params.on.as_deref()) {
                    if let Some(&k) = profile_keys
                        .get(&self.resolve(target))
                        .or_else(|| profile_keys.get(target))
                    {
                        keys.push(k);
                    } else {
                        body_names.push(target.to_owned());
                    }
                }
                if let Some(PlaneRef::Named(plane)) = &params.plane {
                    push_datum(plane, &mut keys);
                }
            }
            LOFT => {
                let params: LoftParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                for section in &params.sections {
                    if let Some(feat) = &section.feature {
                        if let Some(&k) = profile_keys
                            .get(&self.resolve(feat))
                            .or_else(|| profile_keys.get(feat))
                        {
                            keys.push(k);
                        } else {
                            body_names.push(feat.clone());
                        }
                    }
                    if let Some(PlaneRef::Named(plane)) = &section.plane {
                        push_datum(plane, &mut keys);
                    }
                }
                if let Some(DirectionRef::Named(dir)) = &params.start_tangent {
                    push_datum(dir, &mut keys);
                }
                if let Some(DirectionRef::Named(dir)) = &params.end_tangent {
                    push_datum(dir, &mut keys);
                }
            }
            EXTRUDE_TO_LIMIT => {
                let params: ExtrudeToLimitParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                    self.refusal(
                        "params",
                        feature,
                        format!("`{}`: {error}", feature.id.qualified()),
                    )
                })?;
                if let Some(feat) = &params.profile {
                    if let Some(&k) = profile_keys
                        .get(&self.resolve(feat))
                        .or_else(|| profile_keys.get(feat))
                    {
                        keys.push(k);
                    } else {
                        body_names.push(feat.clone());
                    }
                }
                if let Some(target) = &params.target {
                    body_names.push(target.clone());
                }
                if let Some(PlaneRef::Named(plane)) = &params.plane {
                    push_datum(plane, &mut keys);
                }
            }
            cadio_model::commands::SHELL => {
                let params: ShellParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            OFFSET_FACES => {
                let params: OffsetFacesParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            MOVE_FACES => {
                let params: MoveFacesParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            REPLACE_FACE => {
                let params: ReplaceFaceParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            DELETE_FACES => {
                let params: DeleteFacesParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            DEFEATURE => {
                let params: DefeatureParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            HEAL => {
                let params: HealParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            CUT_HOLE => {
                let params = CutHoleParams::from_json(&feature.params).map_err(|error| {
                    self.refusal(
                        "params",
                        feature,
                        format!("`{}`: {error}", feature.id.qualified()),
                    )
                })?;
                if let Some(id) = params.id {
                    body_names.push(id);
                }
            }
            PLACE => {
                let params = PlaceParams::from_json(&feature.params).map_err(|error| {
                    self.refusal(
                        "params",
                        feature,
                        format!("`{}`: {error}", feature.id.qualified()),
                    )
                })?;
                body_names.push(params.id);
            }
            MIRROR => {
                let params: MirrorParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
                if let Some(plane) = params.plane.as_deref() {
                    push_datum(plane, &mut keys);
                }
            }
            _ => {}
        }
        for name in &body_names {
            let key = built
                .get(&self.resolve(name))
                .map(|(_, key)| *key)
                .ok_or_else(|| {
                    self.refusal(
                        &feature.command,
                        feature,
                        format!(
                            "`{name}` is not a body `{}` built before `{}`",
                            self.name,
                            feature.id.qualified()
                        ),
                    )
                })?;
            keys.push(key);
        }
        Ok(keys)
    }

    fn eval_chamfer(
        &self,
        feature: &Feature,
        target: &Body,
        params: &ChamferParams,
    ) -> Result<Body, crate::rules::Refusal> {
        let edges = resolve_edge_list(
            target,
            params.edges.as_deref(),
            params.edge_ids.as_deref(),
            params.seed_edge,
            params.tangent_chain,
            params.angle_tolerance,
        )
        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        let default_face_a = |edge_id: cadio_model::EntityId| {
            target
                .index()
                .faces_of_edge(edge_id)
                .iter()
                .copied()
                .min_by_key(|f| f.value())
                .ok_or_else(|| {
                    format!("edge {} has no adjacent face for `face_a`", edge_id.value())
                })
        };
        let result = if let (Some(d_a), Some(d_b)) = (params.distance_a, params.distance_b) {
            let face_a = match params.face_a {
                Some(sel) => resolve_face_selector(target, sel),
                None => default_face_a(edges[0]),
            }
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
            cadio_kernel::blend::chamfer_edges_asymmetric(
                target,
                &edges,
                face_a,
                d_a,
                d_b,
                Tolerance::default(),
            )
        } else if let Some(angle_deg) = params.angle {
            let face_a = match params.face_a {
                Some(sel) => resolve_face_selector(target, sel),
                None => default_face_a(edges[0]),
            }
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
            cadio_kernel::blend::chamfer_edges_distance_angle(
                target,
                &edges,
                face_a,
                params.distance,
                angle_deg.to_radians(),
                Tolerance::default(),
            )
        } else {
            cadio_kernel::blend::chamfer_edges(
                target,
                &edges,
                params.distance,
                Tolerance::default(),
            )
        };
        result
            .map(|res| res.body)
            .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
    }

    fn eval_fillet(
        &self,
        feature: &Feature,
        target: &Body,
        params: &FilletParams,
    ) -> Result<Body, crate::rules::Refusal> {
        let force_general = params.seed_edge.is_some()
            || params.tangent_chain
            || params.edge_ids.is_some()
            || params.chordal_width.is_some()
            || params.overflow_mode.is_some()
            || params.keep_edges.is_some()
            || params.keep_edge_ids.is_some()
            || params.continuity == Some(BlendContinuityMode::G2);
        if force_general {
            let edges = if params.edges.is_none()
                && params.edge_ids.is_none()
                && params.seed_edge.is_none()
            {
                let vertical = vertical_edges(target);
                if vertical.is_empty() {
                    return Err(self.refusal(
                        &feature.command,
                        feature,
                        "the body has no vertical edge to round".to_owned(),
                    ));
                }
                vertical
            } else {
                resolve_edge_list(
                    target,
                    params.edges.as_deref(),
                    params.edge_ids.as_deref(),
                    params.seed_edge,
                    params.tangent_chain,
                    params.angle_tolerance,
                )
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?
            };
            let result = if let Some(chordal_width) = params.chordal_width {
                cadio_kernel::blend::fillet_edges_chordal(
                    target,
                    &edges,
                    chordal_width,
                    Tolerance::default(),
                )
            } else if let Some(mode) = params.overflow_mode {
                let keep_edges = resolve_edge_list(
                    target,
                    params.keep_edges.as_deref(),
                    params.keep_edge_ids.as_deref(),
                    None,
                    false,
                    None,
                )
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let kernel_mode = match mode {
                    OverflowMode::TrimAtKeepEdge => {
                        cadio_kernel::blend::OverflowMode::TrimAtKeepEdge
                    }
                    OverflowMode::RollOverKeepEdge => {
                        cadio_kernel::blend::OverflowMode::RollOverKeepEdge
                    }
                };
                cadio_kernel::blend::fillet_edges_with_overflow(
                    target,
                    &edges,
                    &keep_edges,
                    params.radius,
                    kernel_mode,
                    Tolerance::default(),
                )
            } else if params.continuity == Some(BlendContinuityMode::G2) {
                cadio_kernel::blend::fillet_edges_g2(
                    target,
                    &edges,
                    params.radius,
                    Tolerance::default(),
                )
            } else {
                cadio_kernel::blend::fillet_edges(
                    target,
                    &edges,
                    params.radius,
                    Tolerance::default(),
                )
            };
            return result
                .map(|res| res.body)
                .map_err(|error| self.refusal(&feature.command, feature, error.to_string()));
        }

        let vertical = vertical_edges(target);
        if params.edges.is_none() || params.radius == 0.0 {
            let chosen: Vec<cadio_model::EntityId> = match &params.edges {
                Some(indices) => indices
                    .iter()
                    .filter_map(|index| vertical.get(*index).copied())
                    .collect(),
                None => vertical,
            };
            if chosen.is_empty() {
                return Err(self.refusal(
                    &feature.command,
                    feature,
                    "the body has no vertical edge to round".to_owned(),
                ));
            }
            return cadio_kernel::fillet::fillet_vertical_edges(target, &chosen, params.radius)
                .map_err(|error| self.refusal(&feature.command, feature, error.to_string()));
        }

        let indices = params.edges.as_deref().unwrap_or(&[]);
        if target.sweep.is_some() && indices.iter().all(|&idx| idx < vertical.len()) {
            let chosen_vertical: Vec<cadio_model::EntityId> = indices
                .iter()
                .filter_map(|index| vertical.get(*index).copied())
                .collect();
            match cadio_kernel::fillet::fillet_vertical_edges(
                target,
                &chosen_vertical,
                params.radius,
            ) {
                Ok(body) => return Ok(body),
                Err(cadio_kernel::KernelError::Unsupported { .. }) => {}
                Err(error) => {
                    return Err(self.refusal(&feature.command, feature, error.to_string()));
                }
            }
        }

        let edges = resolve_edge_list(target, Some(indices), None, None, false, None)
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        cadio_kernel::blend::fillet_edges(target, &edges, params.radius, Tolerance::default())
            .map(|res| res.body)
            .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
    }

    fn eval_sweep(
        &self,
        feature: &Feature,
        params: &SweepParams,
        profiles: &BTreeMap<String, (Profile, cadio_model::Plane)>,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
    ) -> Result<Body, crate::rules::Refusal> {
        let (profile, default_plane) = if let Some(source) = &params.source {
            profile_from_recipe(&source.command, &source.params, datum_planes, &self.name)
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?
        } else {
            let target_name = params
                .profile
                .as_deref()
                .or(params.on.as_deref())
                .ok_or_else(|| {
                    self.refusal(
                        &feature.command,
                        feature,
                        "a sweep names the profile or outline it carries, and this one names none"
                            .to_owned(),
                    )
                })?;
            profiles
                .get(&self.resolve(target_name))
                .or_else(|| profiles.get(target_name))
                .cloned()
                .ok_or_else(|| {
                    self.refusal(
                        &feature.command,
                        feature,
                        format!(
                            "`{target_name}` is not a profile `{}` built before `{}`",
                            self.name,
                            feature.id.qualified()
                        ),
                    )
                })?
        };
        let scale = unit_scale_factor(params.unit.as_deref())
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        let plane = match &params.plane {
            Some(plane_ref) => {
                resolve_plane_ref(datum_planes, plane_ref, params.unit.as_deref(), &self.name)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?
            }
            None => default_plane,
        };
        let twist_radians = params
            .twist_radians
            .or_else(|| params.twist_degrees.map(f64::to_radians))
            .unwrap_or(0.0);
        let options = cadio_kernel::loft::SweepOptions {
            twist_radians,
            end_scale: params.end_scale,
        };

        if let Some(spine) = &params.spine {
            let curve = spine
                .to_curve_def()
                .and_then(|c| scale_curve_def(&c, scale))
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
            return cadio_kernel::loft::sweep_along_curve(
                &profile,
                &curve,
                options,
                Tolerance::default(),
            )
            .map_err(|error| self.refusal(&feature.command, feature, error.to_string()));
        }

        let Some(path) = &params.path else {
            return Err(self.refusal(
                &feature.command,
                feature,
                "a sweep needs a `path` or `spine` curve".to_owned(),
            ));
        };
        match path {
            SweepPath::Curve(curve) => {
                let curve = curve
                    .to_curve_def()
                    .and_then(|c| scale_curve_def(&c, scale))
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                cadio_kernel::loft::sweep_along_curve(
                    &profile,
                    &curve,
                    options,
                    Tolerance::default(),
                )
                .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
            }
            SweepPath::Points(points) => {
                if points.len() == 2 {
                    let p0 = cadio_model::Point3::new(
                        points[0][0] * scale,
                        points[0][1] * scale,
                        points[0][2] * scale,
                    );
                    let p1 = cadio_model::Point3::new(
                        points[1][0] * scale,
                        points[1][1] * scale,
                        points[1][2] * scale,
                    );
                    let curve = cadio_model::CurveDef::line(p0, p1);
                    cadio_kernel::loft::sweep_along_curve(
                        &profile,
                        &curve,
                        options,
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
                } else {
                    if twist_radians != 0.0 || (params.end_scale - 1.0).abs() > 1e-12 {
                        return Err(self.refusal(
                            &feature.command,
                            feature,
                            "twist and end_scale require a 2-point line or analytic/NURBS spine curve"
                                .to_owned(),
                        ));
                    }
                    let pts: Vec<cadio_model::Point3> = points
                        .iter()
                        .map(|[x, y, z]| cadio_model::Point3::new(x * scale, y * scale, z * scale))
                        .collect();
                    cadio_kernel::sweep::sweep_along(
                        &profile,
                        &pts,
                        plane.normal,
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
                }
            }
            SweepPath::Text(text) => {
                if twist_radians != 0.0 || (params.end_scale - 1.0).abs() > 1e-12 {
                    return Err(self.refusal(
                        &feature.command,
                        feature,
                        "twist and end_scale require a 3D spine curve".to_owned(),
                    ));
                }
                let pts = parse_sweep_text_path(text, &plane, scale)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                cadio_kernel::sweep::sweep_along(&profile, &pts, plane.normal, Tolerance::default())
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
            }
        }
    }

    fn eval_loft(
        &self,
        feature: &Feature,
        params: &LoftParams,
        profiles: &BTreeMap<String, (Profile, cadio_model::Plane)>,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
        datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    ) -> Result<Body, crate::rules::Refusal> {
        let mut sections = Vec::with_capacity(params.sections.len());
        for spec in &params.sections {
            let scale = unit_scale_factor(spec.unit.as_deref())
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
            let (profile, default_plane) = if let Some(feat) = &spec.feature {
                profiles
                    .get(&self.resolve(feat))
                    .or_else(|| profiles.get(feat))
                    .cloned()
                    .ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            format!(
                                "`{feat}` is not a profile `{}` built before `{}`",
                                self.name,
                                feature.id.qualified()
                            ),
                        )
                    })?
            } else if let Some(points) = &spec.points {
                let profile = build_profile_from_outline(points, &spec.arcs, &spec.holes)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                (profile, cadio_model::Plane::xy())
            } else {
                return Err(self.refusal(
                    &feature.command,
                    feature,
                    "loft section must specify either `feature` or inline `points`".to_owned(),
                ));
            };
            let base_plane = match &spec.plane {
                Some(plane_ref) => {
                    resolve_plane_ref(datum_planes, plane_ref, spec.unit.as_deref(), &self.name)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?
                }
                None => default_plane,
            };
            let plane = cadio_model::Plane {
                origin: base_plane.origin + base_plane.normal * (spec.at * scale),
                ..base_plane
            };
            sections.push(cadio_kernel::loft::LoftSection::new(profile, plane));
        }
        if !params.guides.is_empty() {
            let mut guides = Vec::with_capacity(params.guides.len());
            for guide in &params.guides {
                guides.push(
                    guide
                        .to_curve_def()
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?,
                );
            }
            let first = sections[0].plane.origin;
            let last = sections[sections.len() - 1].plane.origin;
            let spine = cadio_model::CurveDef::line(first, last);
            return cadio_kernel::sweep::sweep_with_guides(
                &sections[0].profile,
                &spine,
                &guides,
                Tolerance::default(),
            )
            .map_err(|error| self.refusal(&feature.command, feature, error.to_string()));
        }
        let start_tangent = params
            .start_tangent
            .as_ref()
            .map(|d| resolve_direction_ref(datum_axes, datum_planes, d, &self.name))
            .transpose()
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        let end_tangent = params
            .end_tangent
            .as_ref()
            .map(|d| resolve_direction_ref(datum_axes, datum_planes, d, &self.name))
            .transpose()
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        let options = cadio_kernel::loft::LoftOptions {
            start_tangent,
            end_tangent,
            start_magnitude: params.start_magnitude,
            end_magnitude: params.end_magnitude,
        };
        cadio_kernel::loft::loft_sections_with_options(&sections, options, Tolerance::default())
            .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
    }

    fn eval_extrude_to_limit(
        &self,
        feature: &Feature,
        params: &ExtrudeToLimitParams,
        profiles: &BTreeMap<String, (Profile, cadio_model::Plane)>,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
        built: &BTreeMap<String, (Body, u64)>,
    ) -> Result<Body, crate::rules::Refusal> {
        let scale = unit_scale_factor(params.unit.as_deref())
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        let (profile, default_plane) = if let Some(feat) = &params.profile {
            profiles
                .get(&self.resolve(feat))
                .or_else(|| profiles.get(feat))
                .cloned()
                .ok_or_else(|| {
                    self.refusal(
                        &feature.command,
                        feature,
                        format!(
                            "`{feat}` is not a profile `{}` built before `{}`",
                            self.name,
                            feature.id.qualified()
                        ),
                    )
                })?
        } else if let Some(points) = &params.points {
            let profile = build_profile_from_outline(points, &params.arcs, &params.holes)
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
            (profile, cadio_model::Plane::xy())
        } else {
            return Err(self.refusal(
                &feature.command,
                feature,
                "extrude_to_limit must specify either `profile` or inline `points`".to_owned(),
            ));
        };
        let base_plane = match &params.plane {
            Some(plane_ref) => {
                resolve_plane_ref(datum_planes, plane_ref, params.unit.as_deref(), &self.name)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?
            }
            None => default_plane,
        };
        let plane = cadio_model::Plane {
            origin: base_plane.origin + base_plane.normal * (params.at * scale),
            ..base_plane
        };
        let target = match &params.target {
            Some(target_id) => Some(self.built_body(built, feature, target_id)?),
            None => None,
        };
        let kernel_kind = match params.limit {
            LimitKind::Offset => cadio_kernel::LimitKind::OffsetFromProfile,
            LimitKind::Next => cadio_kernel::LimitKind::NextAlongAxis,
            LimitKind::ThroughAll => cadio_kernel::LimitKind::ThroughNextAlongAxis,
            LimitKind::Last => cadio_kernel::LimitKind::LastAlongAxis,
            LimitKind::UntilGeometry => cadio_kernel::LimitKind::UntilGeometry,
        };
        let thickness = params.thickness * scale;
        let primary = cadio_kernel::Limit {
            kind: kernel_kind,
            offset: params.offset * scale,
            reversed: false,
            thickness,
        };
        let secondary = cadio_kernel::Limit {
            kind: cadio_kernel::LimitKind::OffsetFromProfile,
            offset: params.below * scale,
            reversed: false,
            thickness,
        };
        let (limit_a, limit_b) = if params.reversed {
            (primary, secondary)
        } else {
            (secondary, primary)
        };
        cadio_kernel::extrude::extrude_to_limit(
            &profile,
            plane,
            limit_a,
            limit_b,
            target,
            Tolerance::default(),
        )
        .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
    }

    fn refusal(
        &self,
        capability: &str,
        feature: &Feature,
        reason: String,
    ) -> crate::rules::Refusal {
        crate::rules::Refusal {
            capability: capability.to_owned(),
            entity: self.name.clone(),
            reason,
            at: Some(feature.at.clone()),
        }
    }

    /// A feature name resolved within this part: `wall` and `frame/wall` name one body.
    fn resolve(&self, name: &str) -> String {
        if name.contains('/') {
            name.to_owned()
        } else {
            format!("{}/{name}", self.name)
        }
    }

    fn built_body<'a>(
        &self,
        built: &'a BTreeMap<String, (Body, u64)>,
        feature: &Feature,
        name: &str,
    ) -> Result<&'a Body, crate::rules::Refusal> {
        built
            .get(&self.resolve(name))
            .map(|(body, _)| body)
            .ok_or_else(|| {
                self.refusal(
                    &feature.command,
                    feature,
                    format!(
                        "`{name}` is not a body `{}` built before `{}`",
                        self.name,
                        feature.id.qualified()
                    ),
                )
            })
    }

    /// A body from a drawn outline: its points, the segments that bulge, and the holes inside it.
    fn extrude_outline(
        &self,
        feature: &Feature,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
    ) -> Result<Body, crate::rules::Refusal> {
        let params: CreateProfileParams =
            serde_json::from_value(feature.params.clone()).map_err(|error| {
                self.refusal(
                    "params",
                    feature,
                    format!("`{}`: {error}", feature.id.qualified()),
                )
            })?;
        let profile = build_profile_from_outline(&params.points, &params.arcs, &params.holes)
            .map_err(|reason| self.refusal("outline", feature, reason))?;
        let plane = resolve_plane_word(datum_planes, params.plane.as_deref(), &self.name)
            .map_err(|reason| self.refusal("plane", feature, reason))?;
        // The plane's height along its own normal: a tool written `at` a face's height cuts
        // there rather than through the origin.
        let plane = cadio_model::Plane {
            origin: plane.origin + plane.normal * params.at,
            ..plane
        };
        cadio_kernel::extrude_on(
            &profile,
            plane,
            cadio_kernel::Limit::offset(params.below),
            cadio_kernel::Limit::offset(params.above),
            Tolerance::default(),
        )
        .map_err(|error| self.refusal("extrude", feature, error.to_string()))
    }

    fn extrude_box(
        &self,
        feature: &Feature,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
    ) -> Result<Body, crate::rules::Refusal> {
        let params: CreateBodyParams =
            serde_json::from_value(feature.params.clone()).map_err(|error| {
                self.refusal(
                    "params",
                    feature,
                    format!("`{}`: {error}", feature.id.qualified()),
                )
            })?;
        // The plane the source names is the plane the body is swept on, so the check answers
        // about the body the program describes.
        let plane = resolve_plane_word(datum_planes, params.plane.as_deref(), &self.name)
            .map_err(|reason| self.refusal("plane", feature, reason))?;
        cadio_kernel::extrude_on(
            &Profile::rectangle(params.width, params.height),
            plane,
            cadio_kernel::Limit::offset(params.below),
            cadio_kernel::Limit::offset(params.above),
            Tolerance::default(),
        )
        .map_err(|error| self.refusal("extrude", feature, error.to_string()))
    }

    /// Lower this part to its records, each naming its own identity and line.
    ///
    /// This is lowering, not export: a record is what the program holds, and `Checked` is
    /// what an export takes.
    pub fn lower(&self) -> Vec<Record> {
        self.features
            .iter()
            .map(|feature| {
                let mut record = Record::new(
                    feature.id.qualified(),
                    feature.command.clone(),
                    feature.params.clone(),
                )
                .at(feature.at.clone());
                // An edit names the entity it changed, the way a recorded session's edit does,
                // so a reader and a replay both know this record creates nothing.
                if let Some(target) = &feature.target {
                    record
                        .resolved
                        .insert("target".to_owned(), vec![target.clone()]);
                }
                record
            })
            .collect()
    }

    /// The canonical text this part lowers to.
    pub fn text(&self, units: Unit) -> String {
        self.program(units).to_text()
    }
}

/// A `CreateBody` command for a rectangle, which is what most parts start from.
pub fn body_command(width: f64, height: f64, below: f64, above: f64) -> Command {
    Command::CreateBody(CreateBodyParams {
        width,
        height,
        below,
        above,
        name: None,
        plane: None,
    })
}

fn unit_scale_factor(unit: Option<&str>) -> Result<f64, String> {
    match unit {
        None => Ok(1.0),
        Some(raw) => match Unit::parse(raw) {
            Some(Unit::Millimetre) => Ok(1.0),
            Some(Unit::Centimetre) => Ok(10.0),
            Some(Unit::Metre) => Ok(1000.0),
            Some(Unit::Inch) => Ok(25.4),
            None => Err(format!("`{raw}` is not a unit; write mm, cm, m or in")),
        },
    }
}

fn qualify_in_part(part_name: &str, name: &str) -> String {
    if name.contains('/') {
        name.to_owned()
    } else {
        format!("{part_name}/{name}")
    }
}

fn resolve_plane_word(
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    word: Option<&str>,
    part_name: &str,
) -> Result<cadio_model::Plane, String> {
    let Some(name) = word else {
        return Ok(cadio_model::Plane::xy());
    };
    if let Some(plane) = datum_planes
        .get(name)
        .or_else(|| datum_planes.get(&qualify_in_part(part_name, name)))
    {
        return Ok(*plane);
    }
    cadio_model::commands::plane(Some(name))
}

fn resolve_plane_ref(
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    plane_ref: &PlaneRef,
    unit: Option<&str>,
    part_name: &str,
) -> Result<cadio_model::Plane, String> {
    match plane_ref {
        PlaneRef::Named(name) => resolve_plane_word(datum_planes, Some(name.as_str()), part_name),
        PlaneRef::Explicit(explicit) => {
            let scale = unit_scale_factor(unit)?;
            let origin = cadio_model::Point3::new(
                explicit.origin[0] * scale,
                explicit.origin[1] * scale,
                explicit.origin[2] * scale,
            );
            let normal = cadio_model::Vector3::new(
                explicit.normal[0],
                explicit.normal[1],
                explicit.normal[2],
            );
            let normal_unit = normal
                .normalized()
                .ok_or_else(|| "plane normal must be finite and non-zero".to_owned())?;
            let x_axis = explicit
                .x_axis
                .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
                .unwrap_or_else(|| {
                    let helper = if normal_unit.x.abs() < 0.9 {
                        cadio_model::Vector3::new(1.0, 0.0, 0.0)
                    } else {
                        cadio_model::Vector3::new(0.0, 1.0, 0.0)
                    };
                    normal_unit.cross(helper)
                });
            Ok(cadio_model::Plane::new(origin, normal_unit, x_axis))
        }
    }
}

fn resolve_direction_ref(
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    dir_ref: &DirectionRef,
    part_name: &str,
) -> Result<cadio_model::Vector3, String> {
    match dir_ref {
        DirectionRef::Vector(vec) => cadio_model::Vector3::new(vec[0], vec[1], vec[2])
            .normalized()
            .ok_or_else(|| "direction vector must be finite and non-zero".to_owned()),
        DirectionRef::Named(name) => {
            if let Some((_, dir)) = datum_axes
                .get(name.as_str())
                .or_else(|| datum_axes.get(&qualify_in_part(part_name, name)))
            {
                return cadio_model::Vector3::new(dir[0], dir[1], dir[2])
                    .normalized()
                    .ok_or_else(|| format!("datum axis `{name}` has zero direction"));
            }
            if let Some(plane) = datum_planes
                .get(name.as_str())
                .or_else(|| datum_planes.get(&qualify_in_part(part_name, name)))
            {
                return plane
                    .normal
                    .normalized()
                    .ok_or_else(|| format!("datum plane `{name}` has zero normal"));
            }
            match name.as_str() {
                "x" | "X" => Ok(cadio_model::Vector3::new(1.0, 0.0, 0.0)),
                "y" | "Y" => Ok(cadio_model::Vector3::new(0.0, 1.0, 0.0)),
                "z" | "Z" => Ok(cadio_model::Vector3::new(0.0, 0.0, 1.0)),
                other => Err(format!(
                    "`{other}` is not a direction or datum axis; write x, y, z, or a datum name"
                )),
            }
        }
    }
}

fn resolve_datum_plane(
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    params: &DatumPlaneParams,
    part_name: &str,
) -> Result<cadio_model::Plane, String> {
    let scale = unit_scale_factor(params.unit.as_deref())?;
    let base = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
    let normal = params
        .normal
        .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
        .unwrap_or(base.normal)
        .normalized()
        .ok_or_else(|| "datum plane normal must be finite and non-zero".to_owned())?;
    let x_axis = params
        .x_axis
        .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
        .unwrap_or(base.x_axis);
    let base_origin = params
        .origin
        .map(|[x, y, z]| cadio_model::Point3::new(x * scale, y * scale, z * scale))
        .unwrap_or(base.origin);
    let origin = base_origin + normal * (params.offset * scale);
    Ok(cadio_model::Plane::new(origin, normal, x_axis))
}

fn resolve_datum_axis(
    datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    params: &DatumAxisParams,
    part_name: &str,
) -> Result<([f64; 3], [f64; 3]), String> {
    let scale = unit_scale_factor(params.unit.as_deref())?;
    let (default_origin, default_dir) = if let Some(axis_name) = params.axis.as_deref() {
        if let Some((orig, dir)) = datum_axes
            .get(axis_name)
            .or_else(|| datum_axes.get(&qualify_in_part(part_name, axis_name)))
        {
            (*orig, *dir)
        } else if let Some(plane) = datum_planes
            .get(axis_name)
            .or_else(|| datum_planes.get(&qualify_in_part(part_name, axis_name)))
        {
            (
                [plane.origin.x, plane.origin.y, plane.origin.z],
                [plane.normal.x, plane.normal.y, plane.normal.z],
            )
        } else {
            match axis_name {
                "x" | "X" => ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                "y" | "Y" => ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                "z" | "Z" => ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
                other => {
                    return Err(format!(
                        "`{other}` is not a datum axis or plane; write x, y, z, or a datum name"
                    ));
                }
            }
        }
    } else {
        ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0])
    };
    let origin = params
        .origin
        .map(|[x, y, z]| [x * scale, y * scale, z * scale])
        .unwrap_or(default_origin);
    let raw_dir = params.direction.unwrap_or(default_dir);
    let unit_dir = cadio_model::Vector3::new(raw_dir[0], raw_dir[1], raw_dir[2])
        .normalized()
        .ok_or_else(|| "datum axis direction must be finite and non-zero".to_owned())?;
    Ok((origin, [unit_dir.x, unit_dir.y, unit_dir.z]))
}

fn register_datum_plane(
    datum_planes: &mut BTreeMap<String, cadio_model::Plane>,
    datum_keys: &mut BTreeMap<String, u64>,
    feature: &Feature,
    display_name: Option<&str>,
    plane: cadio_model::Plane,
    key: u64,
) {
    datum_planes.insert(feature.id.qualified(), plane);
    datum_planes.insert(feature.id.feature().to_owned(), plane);
    datum_keys.insert(feature.id.qualified(), key);
    datum_keys.insert(feature.id.feature().to_owned(), key);
    if let Some(name) = display_name {
        datum_planes.insert(name.to_owned(), plane);
        datum_keys.insert(name.to_owned(), key);
    }
}

fn register_datum_axis(
    datum_axes: &mut BTreeMap<String, ([f64; 3], [f64; 3])>,
    datum_keys: &mut BTreeMap<String, u64>,
    feature: &Feature,
    display_name: Option<&str>,
    axis: ([f64; 3], [f64; 3]),
    key: u64,
) {
    datum_axes.insert(feature.id.qualified(), axis);
    datum_axes.insert(feature.id.feature().to_owned(), axis);
    datum_keys.insert(feature.id.qualified(), key);
    datum_keys.insert(feature.id.feature().to_owned(), key);
    if let Some(name) = display_name {
        datum_axes.insert(name.to_owned(), axis);
        datum_keys.insert(name.to_owned(), key);
    }
}

fn resolve_edge_list(
    body: &Body,
    edges: Option<&[usize]>,
    edge_ids: Option<&[u64]>,
    seed_edge: Option<usize>,
    tangent_chain: bool,
    angle_tolerance: Option<f64>,
) -> Result<Vec<cadio_model::EntityId>, String> {
    let mut seeds = Vec::new();
    if let Some(ids) = edge_ids {
        for &raw in ids {
            let eid = cadio_model::EntityId::new(raw);
            if body.edge(eid).is_none() {
                return Err(format!("edge id {raw} does not exist on target body"));
            }
            if !seeds.contains(&eid) {
                seeds.push(eid);
            }
        }
    }
    if let Some(indices) = edges {
        for &idx in indices {
            let edge = body.edges.get(idx).ok_or_else(|| {
                format!("edge index {idx} out of range ({} edges)", body.edges.len())
            })?;
            if !seeds.contains(&edge.id) {
                seeds.push(edge.id);
            }
        }
    }
    if let Some(seed_idx) = seed_edge {
        let edge = body.edges.get(seed_idx).ok_or_else(|| {
            format!(
                "seed_edge index {seed_idx} out of range ({} edges)",
                body.edges.len()
            )
        })?;
        if !seeds.contains(&edge.id) {
            seeds.push(edge.id);
        }
    }
    if seeds.is_empty() {
        return Err("no edges selected".to_owned());
    }
    if !tangent_chain {
        return Ok(seeds);
    }
    let tol = angle_tolerance.unwrap_or(1e-6);
    let mut expanded = Vec::new();
    for seed in seeds {
        for eid in cadio_kernel::blend::propagate_tangent_chain(body, seed, tol) {
            if !expanded.contains(&eid) {
                expanded.push(eid);
            }
        }
    }
    Ok(expanded)
}

fn resolve_single_edge(
    body: &Body,
    edge: Option<usize>,
    edge_id: Option<u64>,
) -> Result<cadio_model::EntityId, String> {
    if let Some(raw) = edge_id {
        let eid = cadio_model::EntityId::new(raw);
        if body.edge(eid).is_none() {
            return Err(format!("edge id {raw} does not exist on target body"));
        }
        return Ok(eid);
    }
    if let Some(idx) = edge {
        return body
            .edges
            .get(idx)
            .map(|e| e.id)
            .ok_or_else(|| format!("edge index {idx} out of range ({} edges)", body.edges.len()));
    }
    Err("variable fillet selects no edge".to_owned())
}

fn resolve_face_list(
    body: &Body,
    faces: &[usize],
    face_ids: Option<&[u64]>,
) -> Result<Vec<cadio_model::EntityId>, String> {
    let all_faces: Vec<&cadio_model::Face> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .collect();
    let mut resolved = Vec::new();
    if let Some(ids) = face_ids {
        for &raw in ids {
            let fid = cadio_model::EntityId::new(raw);
            if !all_faces.iter().any(|face| face.id == fid) {
                return Err(format!("face id {raw} does not exist on target body"));
            }
            if !resolved.contains(&fid) {
                resolved.push(fid);
            }
        }
    }
    for &idx in faces {
        let face = all_faces
            .get(idx)
            .ok_or_else(|| format!("face index {idx} out of range ({} faces)", all_faces.len()))?;
        if !resolved.contains(&face.id) {
            resolved.push(face.id);
        }
    }
    if resolved.is_empty() {
        return Err("no faces selected".to_owned());
    }
    Ok(resolved)
}

fn resolve_face_selector(body: &Body, selector: u64) -> Result<cadio_model::EntityId, String> {
    let all_faces: Vec<&cadio_model::Face> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .collect();
    if let Some(face) = all_faces.iter().find(|face| face.id.value() == selector) {
        return Ok(face.id);
    }
    if let Ok(idx) = usize::try_from(selector)
        && let Some(face) = all_faces.get(idx)
    {
        return Ok(face.id);
    }
    Err(format!(
        "face selector {selector} does not match a face id or index ({} faces)",
        all_faces.len()
    ))
}

fn resolve_face_selectors(
    body: &Body,
    selectors: &[u64],
) -> Result<Vec<cadio_model::EntityId>, String> {
    if selectors.is_empty() {
        return Err("no faces selected".to_owned());
    }
    let mut resolved = Vec::with_capacity(selectors.len());
    for &selector in selectors {
        let fid = resolve_face_selector(body, selector)?;
        if !resolved.contains(&fid) {
            resolved.push(fid);
        }
    }
    Ok(resolved)
}

fn build_profile_from_outline(
    points: &[[f64; 2]],
    arcs: &[ProfileArc],
    holes: &[Vec<[f64; 2]>],
) -> Result<Profile, String> {
    let pts: Vec<cadio_model::Point2> = points
        .iter()
        .map(|point| cadio_model::Point2::new(point[0], point[1]))
        .collect();
    let segments = (0..pts.len())
        .map(|index| {
            let from = pts[index];
            let to = pts[(index + 1) % pts.len()];
            match arcs.iter().find(|arc| arc.after == index) {
                Some(arc) => cadio_model::Segment::arc_through(
                    from,
                    cadio_model::Point2::new(arc.through[0], arc.through[1]),
                    to,
                ),
                None => Ok(cadio_model::Segment::Line { from, to }),
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|problem| problem.words().to_owned())?;
    let mut profile = Profile::from_segments(segments);
    if !holes.is_empty() {
        let hole_loops = holes
            .iter()
            .map(|hole| {
                if hole.len() < 3 {
                    return Err(if hole.is_empty() {
                        cadio_model::ProfileError::Empty.words().to_owned()
                    } else {
                        cadio_model::ProfileError::NoArea.words().to_owned()
                    });
                }
                let corners: Vec<cadio_model::Point2> = hole
                    .iter()
                    .map(|point| cadio_model::Point2::new(point[0], point[1]))
                    .collect();
                Ok((0..corners.len())
                    .map(|index| cadio_model::Segment::Line {
                        from: corners[index],
                        to: corners[(index + 1) % corners.len()],
                    })
                    .collect::<Vec<_>>())
            })
            .collect::<Result<Vec<_>, _>>()?;
        profile = profile.with_holes(hole_loops);
    }
    profile
        .check()
        .map_err(|problem| problem.words().to_owned())?;
    Ok(profile)
}

fn extract_feature_profile(
    feature: &Feature,
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    part_name: &str,
) -> Result<Option<(Profile, cadio_model::Plane)>, String> {
    profile_from_recipe(&feature.command, &feature.params, datum_planes, part_name)
        .map(Some)
        .or_else(|err| {
            if matches!(
                feature.command.as_str(),
                CREATE_BODY | CREATE_PROFILE | CREATE_CYLINDER | CREATE_SLOT
            ) {
                Err(err)
            } else {
                Ok(None)
            }
        })
}

fn profile_from_recipe(
    command: &str,
    params_val: &Value,
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    part_name: &str,
) -> Result<(Profile, cadio_model::Plane), String> {
    match command {
        CREATE_BODY => {
            let params: CreateBodyParams =
                serde_json::from_value(params_val.clone()).map_err(|e| e.to_string())?;
            let plane = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
            Ok((Profile::rectangle(params.width, params.height), plane))
        }
        CREATE_PROFILE => {
            let params: CreateProfileParams =
                serde_json::from_value(params_val.clone()).map_err(|e| e.to_string())?;
            let profile = build_profile_from_outline(&params.points, &params.arcs, &params.holes)?;
            let base = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
            let plane = cadio_model::Plane {
                origin: base.origin + base.normal * params.at,
                ..base
            };
            Ok((profile, plane))
        }
        CREATE_CYLINDER => {
            let params = CylinderParams::from_json(params_val)?;
            Ok((Profile::circle(params.radius), cadio_model::Plane::xy()))
        }
        CREATE_SLOT => {
            let params = SlotParams::from_json(params_val)?;
            let plane = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
            Ok((Profile::slot(params.length, params.width), plane))
        }
        other => Err(format!("`{other}` does not define a 2D profile")),
    }
}

fn scale_curve_def(
    curve: &cadio_model::CurveDef,
    scale: f64,
) -> Result<cadio_model::CurveDef, String> {
    if (scale - 1.0).abs() <= f64::EPSILON {
        return Ok(curve.clone());
    }
    let scale_pt =
        |p: cadio_model::Point3| cadio_model::Point3::new(p.x * scale, p.y * scale, p.z * scale);
    match curve {
        cadio_model::CurveDef::Line {
            origin,
            direction,
            length,
        } => Ok(cadio_model::CurveDef::Line {
            origin: scale_pt(*origin),
            direction: *direction,
            length: length * scale,
        }),
        cadio_model::CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Ok(cadio_model::CurveDef::Circle {
            centre: scale_pt(*centre),
            normal: *normal,
            radius: radius * scale,
            start: *start,
            span: *span,
        }),
        cadio_model::CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Ok(cadio_model::CurveDef::Ellipse {
            centre: scale_pt(*centre),
            normal: *normal,
            x_axis: *x_axis,
            major: major * scale,
            minor: minor * scale,
            start: *start,
            span: *span,
        }),
        cadio_model::CurveDef::Nurbs(nurbs) => {
            let mut scaled = nurbs.clone();
            scaled.control = scaled.control.into_iter().map(scale_pt).collect();
            scaled.validate().map_err(|e| e.to_string())?;
            Ok(cadio_model::CurveDef::Nurbs(scaled))
        }
        cadio_model::CurveDef::CylinderSeam { .. } => {
            Err("cylinder seam curves cannot be used as a sweep spine".to_owned())
        }
    }
}

fn parse_sweep_text_path(
    text: &str,
    plane: &cadio_model::Plane,
    scale: f64,
) -> Result<Vec<cadio_model::Point3>, String> {
    let mut points = Vec::new();
    for pair in text.split_whitespace() {
        let Some((xs, ys)) = pair.split_once(',') else {
            return Err(format!("invalid sweep path waypoint `{pair}`"));
        };
        let x: f64 = xs
            .parse()
            .map_err(|_| format!("invalid x coordinate in `{pair}`"))?;
        let y: f64 = ys
            .parse()
            .map_err(|_| format!("invalid y coordinate in `{pair}`"))?;
        points.push(plane.point_at(x * scale, y * scale, 0.0));
    }
    if points.len() < 2 {
        return Err("sweep path needs at least two waypoints".to_owned());
    }
    Ok(points)
}

fn mirror_params(id: String, name: Option<&str>, plane: cadio_model::Plane) -> MirrorParams {
    MirrorParams {
        id,
        name: name.map(ToOwned::to_owned),
        plane: None,
        origin: Some([plane.origin.x, plane.origin.y, plane.origin.z]),
        normal: Some([plane.normal.x, plane.normal.y, plane.normal.z]),
        unit: None,
    }
}

fn resolve_mirror_plane(
    params: &MirrorParams,
    datum_planes: &BTreeMap<String, cadio_model::Plane>,
    part_name: &str,
) -> Result<cadio_model::Plane, String> {
    let base = resolve_plane_word(datum_planes, params.plane.as_deref(), part_name)?;
    let unit_scale = unit_scale_factor(params.unit.as_deref())?;
    let origin = params
        .origin
        .map(|[x, y, z]| cadio_model::Point3::new(x * unit_scale, y * unit_scale, z * unit_scale))
        .unwrap_or(base.origin);
    let normal = params
        .normal
        .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
        .unwrap_or(base.normal);
    if !origin.x.is_finite() || !origin.y.is_finite() || !origin.z.is_finite() {
        return Err("mirror plane origin must have finite coordinates".to_owned());
    }
    if normal.normalized().is_none() {
        return Err("mirror plane normal must be finite and non-zero".to_owned());
    }
    Ok(cadio_model::Plane::new(origin, normal, base.x_axis))
}

fn validate_document_records(records: &[Record]) -> Result<(), String> {
    let mut datum_names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for record in records {
        match record.command.as_str() {
            DATUM_PLANE => {
                cadio_model::commands::validate_record(DATUM_PLANE, &record.params)
                    .map_err(|err| format!("`{}`: {err}", record.id))?;
                datum_names.insert(record.id.clone());
                if let Some((_, feat)) = record.id.split_once('/') {
                    datum_names.insert(feat.to_owned());
                }
                if let Some(name) = record.params.get("name").and_then(Value::as_str) {
                    datum_names.insert(name.to_owned());
                }
            }
            MIRROR => {
                let mut params = record.params.clone();
                if let Some(plane) = params.get("plane").and_then(Value::as_str)
                    && datum_names.contains(plane)
                    && let Some(obj) = params.as_object_mut()
                {
                    obj.remove("plane");
                }
                cadio_model::commands::validate_record(MIRROR, &params)
                    .map_err(|err| format!("`{}`: {err}", record.id))?;
            }
            DATUM_AXIS | CHAMFER | FILLET_VARIABLE | FILLET_TRITANGENT | DRAFT | SWEEP | LOFT
            | EXTRUDE_TO_LIMIT | FILLET | OFFSET_FACES | MOVE_FACES | REPLACE_FACE
            | DELETE_FACES | DEFEATURE | HEAL | CONCATENATE_SURFACES | FILL_N_SIDED | PARTITION => {
                cadio_model::commands::validate_record(&record.command, &record.params)
                    .map_err(|err| format!("`{}`: {err}", record.id))?;
            }
            CREATE_BODY | CREATE_PROFILE => {
                let mut params = record.params.clone();
                if let Some(plane) = params.get("plane").and_then(Value::as_str)
                    && datum_names.contains(plane)
                    && let Some(obj) = params.as_object_mut()
                {
                    obj.remove("plane");
                }
                cadio_model::commands::validate_record(&record.command, &params)
                    .map_err(|err| format!("`{}`: {err}", record.id))?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_document_constraints(records: &[Record]) -> Result<(), String> {
    for record in records {
        if record.command == SET_CONSTRAINTS {
            let params = SetConstraintsParams::from_json(&record.params)
                .map_err(|err| format!("`{}`: {err}", record.id))?;
            validate_constraints(&record.id, &params.constraints)?;
        }
    }
    Ok(())
}

fn validate_constraints(record_id: &str, constraints: &[SketchConstraint]) -> Result<(), String> {
    for constraint in constraints {
        if let crate::sketch::ConstraintKind::Radius { arc, value } = constraint.kind
            && (!value.is_finite() || value <= 0.0)
        {
            return Err(format!(
                "`{record_id}`: radius constraint on arc {arc} must be positive and finite, got {value}"
            ));
        }
    }
    Ok(())
}

/// The edges a fillet may round on a swept body: the straight ones running along the sweep.
fn vertical_edges(body: &Body) -> Vec<cadio_model::EntityId> {
    body.edges
        .iter()
        .filter(|edge| {
            matches!(
                body.curves.get(edge.curve.0),
                Some(cadio_model::CurveDef::Line { direction, .. })
                    if direction.z.abs() > 0.999
            )
        })
        .map(|edge| edge.id)
        .collect()
}

/// Build a `BodyKind::Sheet` from one or more NURBS surface patches with boundary loops and pcurves.
fn nurbs_surfaces_to_sheet_body(
    surfaces: &[NurbsSurface],
    tolerance: Tolerance,
) -> Result<Body, String> {
    cadio_kernel::shell::sheet_body_from_surfaces(surfaces, tolerance)
}

#[cfg(test)]
mod s4_g2_tests {
    use super::*;
    use crate::eval::eval_rust_dsl;
    use crate::lift::lift_document;

    #[test]
    fn lift_and_eval_round_trip_preserves_g2_fillet_and_variable_fillet() {
        let g1_part = Part::new("g1")
            .box_("b1", 20.0, 20.0, 5.0, 5.0)
            .fillet_edges("f1", "b1", [0], 2.0);
        let g1_body = g1_part.body().expect("g1 body");

        let g2_part = Part::new("g2")
            .box_("b1", 20.0, 20.0, 5.0, 5.0)
            .feature(
                "f1",
                Command::Fillet(FilletParams {
                    id: "b1".to_owned(),
                    edges: Some(vec![0]),
                    radius: 2.0,
                    continuity: Some(BlendContinuityMode::G2),
                    ..Default::default()
                }),
            )
            .expect("f1 g2")
            .feature(
                "fv1",
                Command::FilletVariable(FilletVariableParams {
                    id: "b1".to_owned(),
                    edge: Some(1),
                    r0: 1.0,
                    r1: 2.0,
                    continuity: Some(BlendContinuityMode::G2),
                    ..Default::default()
                }),
            )
            .expect("fv1 g2");
        let g2_body = g2_part.body().expect("g2 body");
        cadio_kernel::validate::validate(&g2_body).expect("valid g2 part body");
        assert_ne!(g1_body.shells, g2_body.shells);

        let doc = g2_part.program(cadio_model::Unit::Millimetre);
        let lifted = lift_document(&doc);
        assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
        assert!(
            lifted.source.contains("BlendContinuityMode::G2"),
            "lifted source should preserve BlendContinuityMode::G2:\n{}",
            lifted.source
        );
        let evaluated = eval_rust_dsl(&lifted.source).expect("eval lifted g2");
        let round_tripped_body = evaluated.parts[0].body().expect("round-tripped body");
        assert_eq!(
            round_tripped_body.shells, g2_body.shells,
            "lifted + evaluated G2 body should match original Part::body()"
        );
    }
}
