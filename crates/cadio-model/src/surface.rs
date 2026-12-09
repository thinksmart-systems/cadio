//! Surface definitions a face can be trimmed on.
//!
//! Analytic surfaces stay first-class — a plane is a plane, not a degenerate spline — and a
//! free-form surface is boxed beside them so the enum stays small enough to copy cheaply
//! where a caller only needs the analytic cases.

use crate::geometry::{Point3, Vector3};
use crate::nurbs::NurbsSurface;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum SurfaceDef {
    /// A plane through `origin` with unit `normal`.
    Plane { origin: Point3, normal: Vector3 },
    /// A cylinder about `axis` through `origin`, unbounded along the axis.
    Cylinder {
        origin: Point3,
        axis: Vector3,
        radius: f64,
    },
    /// A cone with its apex at `apex`, about `axis`, whose radius at a distance `t`
    /// along the axis from the apex is `slope * t`.
    ///
    /// The slope is signed, so one nappe is described for either side of the apex: a
    /// patch above the apex has a positive slope, one below it a negative slope. The
    /// surface's own normal points away from the axis, which is the outward side of the
    /// solid the cone bounds when the material is inside it.
    Cone {
        apex: Point3,
        axis: Vector3,
        slope: f64,
    },
    /// A sphere of `radius` about `centre`. The surface's own normal points away from the
    /// centre, which is the outward side of the material a ball bounds.
    Sphere { centre: Point3, radius: f64 },
    /// A generator curve carried along `direction`: an unbounded swept surface (ADR 0036).
    Extrusion {
        generator: Box<crate::curve::CurveDef>,
        direction: Vector3,
    },
    /// The tube of `minor_radius` swept round the `major_radius` circle about `axis`: a torus
    /// (ADR 0039). The parameters are `(u, v)` in `[0, τ) × [0, τ)`, `u` round the axis and `v`
    /// round the tube, so `v = 0` is the outermost equator.
    Torus {
        centre: Point3,
        axis: Vector3,
        major_radius: f64,
        minor_radius: f64,
    },
    /// A generator curve turned about `axis` through `axis_origin`: a surface of revolution
    /// (ADR 0039). `u` is the turning angle and `v` is the generator's own parameter.
    Revolution {
        axis_origin: Point3,
        axis_dir: Vector3,
        generator: Box<crate::curve::CurveDef>,
    },
    /// A rational B-spline surface. Boxed because it is the only variant that carries a
    /// heap and the analytic cases are copied in hot loops.
    Nurbs(Box<NurbsSurface>),
    /// A surface offset along the unit normal of `base` by `distance`.
    Offset {
        base: Box<SurfaceDef>,
        distance: f64,
    },
}

impl SurfaceDef {
    pub fn plane(origin: Point3, normal: Vector3) -> Self {
        SurfaceDef::Plane {
            origin,
            normal: normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
        }
    }

    pub fn cone(apex: Point3, axis: Vector3, slope: f64) -> Self {
        SurfaceDef::Cone {
            apex,
            axis: axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
            slope,
        }
    }

    pub fn nurbs(surface: NurbsSurface) -> Self {
        SurfaceDef::Nurbs(Box::new(surface))
    }

    pub fn sphere(centre: Point3, radius: f64) -> Self {
        SurfaceDef::Sphere { centre, radius }
    }

    pub fn cylinder(origin: Point3, axis: Vector3, radius: f64) -> Self {
        SurfaceDef::Cylinder {
            origin,
            axis: axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
            radius,
        }
    }

    pub fn torus(centre: Point3, axis: Vector3, major_radius: f64, minor_radius: f64) -> Self {
        SurfaceDef::Torus {
            centre,
            axis: axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
            major_radius,
            minor_radius,
        }
    }

    pub fn revolution(
        axis_origin: Point3,
        axis_dir: Vector3,
        generator: crate::curve::CurveDef,
    ) -> Self {
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir: axis_dir.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
            generator: Box::new(generator),
        }
    }

    pub fn offset(base: SurfaceDef, distance: f64) -> Self {
        SurfaceDef::Offset {
            base: Box::new(base),
            distance,
        }
    }
}
