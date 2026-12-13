//! Parametric 2D sketch builder and 10-constraint vocabulary (L2 DSL).
//!
//! A [`Sketch`] collects a plane, optional offset and name, a closed loop of 2D
//! points (plus optional arcs, holes, and segment dimensions), and optional
//! geometric/dimensional constraints matching `doc.set_constraints`. Calling
//! [`Sketch::extrude`] or [`Sketch::extrude_symmetric`] produces an
//! [`ExtrudedSketch`] ready to pass to [`crate::Part::sketch`].

use cadio_model::commands::{CreateProfileParams, ProfileArc, ProfileDimension};
use serde_json::{Value, json};

use crate::unit::{Length, Millimetre};

/// Orthogonal reference plane a sketch or box is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    XY,
    XZ,
    YZ,
}

impl Plane {
    /// Canonical lowercase name accepted by `cadio_model::commands`.
    pub fn as_str(self) -> &'static str {
        match self {
            Plane::XY => "xy",
            Plane::XZ => "xz",
            Plane::YZ => "yz",
        }
    }

    /// Parse a plane word (`xy`, `xz`, `yz`), defaulting `None` to `Plane::XY`.
    pub fn parse(word: Option<&str>) -> Result<Self, String> {
        match word.unwrap_or("xy") {
            "xy" => Ok(Plane::XY),
            "xz" => Ok(Plane::XZ),
            "yz" => Ok(Plane::YZ),
            other => Err(format!(
                "`{other}` is not a plane to draw on; write xy, xz or yz"
            )),
        }
    }
}

/// Scalar millimetre value accepted by sketch builders (`f64` or `Length<Millimetre>`).
pub trait IntoMm {
    fn into_mm(self) -> f64;
}

impl IntoMm for f64 {
    fn into_mm(self) -> f64 {
        self
    }
}

impl IntoMm for Length<Millimetre> {
    fn into_mm(self) -> f64 {
        self.value()
    }
}

/// Target arc for a [`ConstraintKind::Concentric`] constraint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArcTarget {
    /// Another arc segment inside the active sketch (`arcs` segment index).
    SketchArc(usize),
    /// A projected 3D circular edge center on the sketch plane.
    ProjectedCircle { index: usize, center: [f64; 2] },
}

impl ArcTarget {
    /// Target an arc segment inside the active sketch by segment index.
    pub fn sketch_arc(segment: usize) -> Self {
        Self::SketchArc(segment)
    }

    /// Target a projected 3D circular edge center on the sketch plane.
    pub fn projected_circle(index: usize, center: [f64; 2]) -> Self {
        Self::ProjectedCircle { index, center }
    }

    pub(crate) fn to_json(self) -> Value {
        match self {
            ArcTarget::SketchArc(segment) => json!({ "sketch_arc": segment }),
            ArcTarget::ProjectedCircle { index, center } => json!({
                "projected_circle": {
                    "index": index,
                    "center": { "x": center[0], "y": center[1] },
                }
            }),
        }
    }

    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "concentric target must be an object".to_owned())?;
        if let Some(seg) = obj.get("sketch_arc").and_then(Value::as_u64) {
            return Ok(ArcTarget::SketchArc(seg as usize));
        }
        if let Some(proj) = obj.get("projected_circle").and_then(Value::as_object) {
            let index = proj
                .get("index")
                .and_then(Value::as_u64)
                .ok_or_else(|| "projected_circle missing `index`".to_owned())?
                as usize;
            let center_val = proj
                .get("center")
                .ok_or_else(|| "projected_circle missing `center`".to_owned())?;
            let center = if let Some(cobj) = center_val.as_object() {
                let x = cobj
                    .get("x")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "projected_circle center missing `x`".to_owned())?;
                let y = cobj
                    .get("y")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "projected_circle center missing `y`".to_owned())?;
                [x, y]
            } else if let Some(arr) = center_val.as_array()
                && arr.len() == 2
                && let (Some(x), Some(y)) = (arr[0].as_f64(), arr[1].as_f64())
            {
                [x, y]
            } else {
                return Err("projected_circle `center` must be `{x, y}` or `[x, y]`".to_owned());
            };
            return Ok(ArcTarget::ProjectedCircle { index, center });
        }
        Err("unknown concentric `ArcTarget` variant".to_owned())
    }
}

/// All 10 2D sketch constraint kinds matching the `doc.set_constraints` schema.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ConstraintKind {
    Fixed { vertex: usize, x: f64, y: f64 },
    Horizontal { segment: usize },
    Vertical { segment: usize },
    Distance { a: usize, b: usize, value: f64 },
    Parallel { a: usize, b: usize },
    Perpendicular { a: usize, b: usize },
    Equal { a: usize, b: usize },
    Concentric { a: usize, b: ArcTarget },
    Tangent { line: usize, arc: usize },
    Radius { arc: usize, value: f64 },
}

/// A persisted 2D sketch constraint attached to a sketch or `doc.set_constraints` record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SketchConstraint {
    pub kind: ConstraintKind,
}

impl SketchConstraint {
    /// Wrap a [`ConstraintKind`].
    pub fn new(kind: ConstraintKind) -> Self {
        Self { kind }
    }

    pub(crate) fn to_json(self) -> Value {
        match self.kind {
            ConstraintKind::Fixed { vertex, x, y } => json!({
                "kind": "fixed",
                "vertex": vertex,
                "x": x,
                "y": y,
            }),
            ConstraintKind::Horizontal { segment } => json!({
                "kind": "horizontal",
                "segment": segment,
            }),
            ConstraintKind::Vertical { segment } => json!({
                "kind": "vertical",
                "segment": segment,
            }),
            ConstraintKind::Distance { a, b, value } => json!({
                "kind": "distance",
                "a": a,
                "b": b,
                "value": value,
            }),
            ConstraintKind::Parallel { a, b } => json!({
                "kind": "parallel",
                "a": a,
                "b": b,
            }),
            ConstraintKind::Perpendicular { a, b } => json!({
                "kind": "perpendicular",
                "a": a,
                "b": b,
            }),
            ConstraintKind::Equal { a, b } => json!({
                "kind": "equal",
                "a": a,
                "b": b,
            }),
            ConstraintKind::Concentric { a, b } => json!({
                "kind": "concentric",
                "a": a,
                "b": b.to_json(),
            }),
            ConstraintKind::Tangent { line, arc } => json!({
                "kind": "tangent",
                "line": line,
                "arc": arc,
            }),
            ConstraintKind::Radius { arc, value } => json!({
                "kind": "radius",
                "arc": arc,
                "value": value,
            }),
        }
    }

    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "constraint entry must be an object".to_owned())?;
        let kind = obj
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| "constraint entry missing `kind`".to_owned())?;
        let usize_field = |key: &str| -> Result<usize, String> {
            obj.get(key)
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .ok_or_else(|| format!("constraint `{kind}` missing integer `{key}`"))
        };
        let f64_field = |key: &str| -> Result<f64, String> {
            obj.get(key)
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("constraint `{kind}` missing number `{key}`"))
        };
        let parsed = match kind {
            "fixed" => ConstraintKind::Fixed {
                vertex: usize_field("vertex")?,
                x: f64_field("x")?,
                y: f64_field("y")?,
            },
            "horizontal" => ConstraintKind::Horizontal {
                segment: usize_field("segment")?,
            },
            "vertical" => ConstraintKind::Vertical {
                segment: usize_field("segment")?,
            },
            "distance" => ConstraintKind::Distance {
                a: usize_field("a")?,
                b: usize_field("b")?,
                value: f64_field("value")?,
            },
            "parallel" => ConstraintKind::Parallel {
                a: usize_field("a")?,
                b: usize_field("b")?,
            },
            "perpendicular" => ConstraintKind::Perpendicular {
                a: usize_field("a")?,
                b: usize_field("b")?,
            },
            "equal" => ConstraintKind::Equal {
                a: usize_field("a")?,
                b: usize_field("b")?,
            },
            "concentric" => {
                let a = usize_field("a")?;
                let b_val = obj
                    .get("b")
                    .ok_or_else(|| "constraint `concentric` missing `b`".to_owned())?;
                ConstraintKind::Concentric {
                    a,
                    b: ArcTarget::from_json(b_val)?,
                }
            }
            "tangent" => ConstraintKind::Tangent {
                line: usize_field("line")?,
                arc: usize_field("arc")?,
            },
            "radius" => ConstraintKind::Radius {
                arc: usize_field("arc")?,
                value: f64_field("value")?,
            },
            other => return Err(format!("unknown sketch constraint kind `{other}`")),
        };
        Ok(Self { kind: parsed })
    }
}

/// Chainable constraint builder passed to [`Sketch::constrain`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConstraintBuilder {
    constraints: Vec<SketchConstraint>,
}

impl ConstraintBuilder {
    /// Create an empty constraint builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Pin `vertex` to `(x, y)` in sketch coordinates.
    pub fn fixed(&mut self, vertex: usize, x: f64, y: f64) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Fixed {
                vertex,
                x,
                y,
            }));
        self
    }

    /// Constrain `segment` to lie horizontally along sketch X.
    pub fn horizontal(&mut self, segment: usize) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Horizontal {
                segment,
            }));
        self
    }

    /// Constrain `segment` to lie vertically along sketch Y.
    pub fn vertical(&mut self, segment: usize) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Vertical { segment }));
        self
    }

    /// Constrain the distance between vertices `a` and `b` to `value`.
    pub fn distance(&mut self, a: usize, b: usize, value: f64) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Distance {
                a,
                b,
                value,
            }));
        self
    }

    /// Constrain segments `a` and `b` to be parallel.
    pub fn parallel(&mut self, a: usize, b: usize) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Parallel { a, b }));
        self
    }

    /// Constrain segments `a` and `b` to be perpendicular.
    pub fn perpendicular(&mut self, a: usize, b: usize) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Perpendicular {
                a,
                b,
            }));
        self
    }

    /// Constrain segments `a` and `b` to have equal length or radius.
    pub fn equal(&mut self, a: usize, b: usize) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Equal { a, b }));
        self
    }

    /// Constrain arc `a` to be concentric with `b`.
    pub fn concentric(&mut self, a: usize, b: ArcTarget) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Concentric { a, b }));
        self
    }

    /// Constrain arc `a` to be concentric with another sketch arc `b_arc`.
    pub fn concentric_arc(&mut self, a: usize, b_arc: usize) -> &mut Self {
        self.concentric(a, ArcTarget::SketchArc(b_arc))
    }

    /// Constrain arc `a` to be concentric with a projected circular edge.
    pub fn concentric_circle(&mut self, a: usize, index: usize, center: [f64; 2]) -> &mut Self {
        self.concentric(a, ArcTarget::ProjectedCircle { index, center })
    }

    /// Constrain straight segment `line` to be tangent to arc segment `arc`.
    pub fn tangent(&mut self, line: usize, arc: usize) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Tangent { line, arc }));
        self
    }

    /// Constrain arc segment `arc` to have radius `value`.
    pub fn radius(&mut self, arc: usize, value: f64) -> &mut Self {
        self.constraints
            .push(SketchConstraint::new(ConstraintKind::Radius { arc, value }));
        self
    }

    /// The accumulated constraints in declaration order.
    pub fn build(self) -> Vec<SketchConstraint> {
        self.constraints
    }
}

/// Parametric 2D sketch builder (L2 DSL).
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch {
    plane: Plane,
    datum_plane: Option<String>,
    at: f64,
    name: Option<String>,
    projections: Vec<cadio_model::sketch::ProfileProjection>,
    points: Vec<[f64; 2]>,
    arcs: Vec<ProfileArc>,
    dimensions: Vec<ProfileDimension>,
    holes: Vec<Vec<[f64; 2]>>,
    width: f64,
    height: f64,
    constraints: Vec<SketchConstraint>,
}

impl Sketch {
    /// Start a sketch on the given reference plane.
    pub fn on(plane: Plane) -> Self {
        Self {
            plane,
            datum_plane: None,
            at: 0.0,
            name: None,
            projections: Vec::new(),
            points: Vec::new(),
            arcs: Vec::new(),
            dimensions: Vec::new(),
            holes: Vec::new(),
            width: 0.0,
            height: 0.0,
            constraints: Vec::new(),
        }
    }

    /// Start a sketch on a named construction datum plane (or `"xy"`, `"xz"`, `"yz"`).
    pub fn on_datum(name: impl Into<String>) -> Self {
        let mut sk = Self::on(Plane::XY);
        sk.datum_plane = Some(name.into());
        sk
    }

    /// Start a sketch on `Plane::XY`.
    pub fn xy() -> Self {
        Self::on(Plane::XY)
    }

    /// Start a sketch on `Plane::XZ`.
    pub fn xz() -> Self {
        Self::on(Plane::XZ)
    }

    /// Start a sketch on `Plane::YZ`.
    pub fn yz() -> Self {
        Self::on(Plane::YZ)
    }

    /// Attach a human-readable feature display name.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Offset the sketch plane along its normal.
    pub fn at(mut self, offset: impl IntoMm) -> Self {
        self.at = offset.into_mm();
        self
    }

    /// Set the outer closed loop vertices in order.
    pub fn points(mut self, points: impl IntoIterator<Item = [f64; 2]>) -> Self {
        self.points = points.into_iter().collect();
        self
    }

    /// Alias for [`Sketch::points`] stating the closed outer boundary.
    pub fn closed_loop(self, points: impl IntoIterator<Item = [f64; 2]>) -> Self {
        self.points(points)
    }

    /// Drive optional start and end vertices of this outline from a source edge.
    pub fn project_edge(
        mut self,
        entity: &str,
        edge: u64,
        start: Option<usize>,
        end: Option<usize>,
    ) -> Self {
        self.projections
            .push(cadio_model::sketch::ProfileProjection {
                entity: entity.to_owned(),
                edge,
                vertices: [start, end],
            });
        self
    }

    /// Mark segment starting at vertex `after` as a circular arc passing through `through`.
    pub fn arc(mut self, after: usize, through: [f64; 2]) -> Self {
        self.arcs.push(ProfileArc { after, through });
        self
    }

    /// Add an inner hole loop to the profile.
    pub fn hole(mut self, hole_points: impl IntoIterator<Item = [f64; 2]>) -> Self {
        self.holes.push(hole_points.into_iter().collect());
        self
    }

    /// Override bounding width/height metadata on the profile.
    pub fn size(mut self, width: impl IntoMm, height: impl IntoMm) -> Self {
        self.width = width.into_mm();
        self.height = height.into_mm();
        self
    }

    /// Attach a profile segment dimension (`length` or `radius`).
    pub fn dimension(
        mut self,
        segment: usize,
        kind: impl Into<String>,
        value: impl IntoMm,
    ) -> Self {
        self.dimensions.push(ProfileDimension {
            segment,
            kind: kind.into(),
            value: value.into_mm(),
        });
        self
    }

    /// Declare 2D geometric and dimensional constraints for this sketch.
    pub fn constrain(mut self, f: impl FnOnce(&mut ConstraintBuilder)) -> Self {
        let mut builder = ConstraintBuilder::new();
        f(&mut builder);
        self.constraints.extend(builder.build());
        self
    }

    /// Extrude the sketch by `below` against the normal and `above` along the normal.
    pub fn extrude(self, below: impl IntoMm, above: impl IntoMm) -> ExtrudedSketch {
        ExtrudedSketch {
            profile: CreateProfileParams {
                projections: self.projections,
                points: self.points,
                arcs: self.arcs,
                dimensions: self.dimensions,
                holes: self.holes,
                width: self.width,
                height: self.height,
                below: below.into_mm(),
                above: above.into_mm(),
                plane: Some(
                    self.datum_plane
                        .unwrap_or_else(|| self.plane.as_str().to_owned()),
                ),
                at: self.at,
                name: self.name,
            },
            constraints: self.constraints,
        }
    }

    /// Extrude the sketch symmetrically by `thickness * 0.5` on each side.
    pub fn extrude_symmetric(self, thickness: impl IntoMm) -> ExtrudedSketch {
        let half = thickness.into_mm() * 0.5;
        self.extrude(half, half)
    }
}

/// An extruded sketch carrying both profile geometry and any attached 2D constraints.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtrudedSketch {
    profile: CreateProfileParams,
    constraints: Vec<SketchConstraint>,
}

impl ExtrudedSketch {
    /// Underlying `doc.create_profile` parameters.
    pub fn profile_params(&self) -> &CreateProfileParams {
        &self.profile
    }

    /// Attached `doc.set_constraints` rules, if any.
    pub fn constraints(&self) -> &[SketchConstraint] {
        &self.constraints
    }
}
