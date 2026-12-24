//! A closed outline extrudes into a plate, and only a closed outline does.

use cadio_model::commands::{CreateProfileParams, ProfileArc};
use cadio_model::{Body, Plane, Point2, Profile as ModelProfile, Segment, Tolerance};

use crate::outline::{Closed, Profile};

/// A plate: a closed outline swept by a thickness.
///
/// The value carries the full closed [`Profile`] (including outer points, circular arcs,
/// inner holes, or circular/annular radii) and the extrusion thickness. What matters here is
/// that the state is explicit: the only way to hold a `Plate` is to extrude a closed outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    profile: Profile<Closed>,
    thickness: f64,
}

impl Plate {
    pub(crate) fn new(profile: Profile<Closed>, thickness: f64) -> Self {
        Self { profile, thickness }
    }

    /// The closed profile that was extruded.
    pub fn profile(&self) -> &Profile<Closed> {
        &self.profile
    }

    /// The outer outline's corners, in order.
    pub fn points(&self) -> &[[f64; 2]] {
        self.profile.points()
    }

    /// Circular arc segments on the outer loop.
    pub fn arcs(&self) -> &[ProfileArc] {
        self.profile.arcs()
    }

    /// Inner hole loops (clockwise), if any.
    pub fn holes(&self) -> &[Vec<[f64; 2]>] {
        self.profile.holes()
    }

    /// How far the outline was swept, in the document's unit.
    pub fn thickness(&self) -> f64 {
        self.thickness
    }

    /// Lower this extruded plate to a [`CreateProfileParams`] record centered on the XY plane.
    pub fn to_create_profile_params(&self) -> CreateProfileParams {
        let half = 0.5 * self.thickness;
        self.profile.to_create_profile_params(half, half)
    }

    /// Build the exact 3D B-Rep [`Body`] of this extruded plate via `cadio_kernel::extrude_on`,
    /// preserving all outer arcs, inner holes, and circular/annular tube cross-sections.
    pub fn body(&self) -> Result<Body, cadio_kernel::KernelError> {
        let half = 0.5 * self.thickness;
        let model_profile = if let Some((ro, ri)) = self.profile.annulus_radii() {
            let inner_pts = [
                Point2::new(ri, 0.0),
                Point2::new(0.0, -ri),
                Point2::new(-ri, 0.0),
                Point2::new(0.0, ri),
            ];
            let d = ri * std::f64::consts::FRAC_1_SQRT_2;
            let inner_mids = [
                Point2::new(d, -d),
                Point2::new(-d, -d),
                Point2::new(-d, d),
                Point2::new(d, d),
            ];
            let mut hole = Vec::with_capacity(4);
            for i in 0..4 {
                let seg = Segment::arc_through(inner_pts[i], inner_mids[i], inner_pts[(i + 1) % 4])
                    .map_err(|e| cadio_kernel::KernelError::Degenerate { what: e.words() })?;
                hole.push(seg);
            }
            ModelProfile::circle(ro).with_holes(vec![hole])
        } else if let Some(r) = self.profile.circle_radius() {
            ModelProfile::circle(r)
        } else {
            let pts = self.profile.points();
            let arcs = self.profile.arcs();
            let mut segments = Vec::with_capacity(pts.len());
            for i in 0..pts.len() {
                let from = Point2::new(pts[i][0], pts[i][1]);
                let to = Point2::new(pts[(i + 1) % pts.len()][0], pts[(i + 1) % pts.len()][1]);
                let seg = match arcs.iter().find(|a| a.after == i) {
                    Some(arc) => {
                        Segment::arc_through(from, Point2::new(arc.through[0], arc.through[1]), to)
                            .map_err(|e| cadio_kernel::KernelError::Degenerate {
                                what: e.words(),
                            })?
                    }
                    None => Segment::Line { from, to },
                };
                segments.push(seg);
            }
            let mut prof = ModelProfile::from_segments(segments);
            if !self.profile.holes().is_empty() {
                let hole_loops: Vec<Vec<Segment>> = self
                    .profile
                    .holes()
                    .iter()
                    .map(|hole| {
                        (0..hole.len())
                            .map(|i| {
                                let from = Point2::new(hole[i][0], hole[i][1]);
                                let to = Point2::new(
                                    hole[(i + 1) % hole.len()][0],
                                    hole[(i + 1) % hole.len()][1],
                                );
                                Segment::Line { from, to }
                            })
                            .collect()
                    })
                    .collect();
                prof = prof.with_holes(hole_loops);
            }
            prof
        };

        cadio_kernel::extrude_on(
            &model_profile,
            Plane::xy(),
            cadio_kernel::Limit::offset(half),
            cadio_kernel::Limit::offset(half),
            Tolerance::default(),
        )
    }
}

/// A circle, which extrudes into a cylinder rather than a plate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    radius: crate::unit::Length<crate::unit::Millimetre>,
}

impl Circle {
    pub fn of(radius: crate::unit::Length<crate::unit::Millimetre>) -> Self {
        Self { radius }
    }

    /// Sweep the circle into a cylinder: the second state a sweep can produce.
    pub fn extrude(self, height: crate::unit::Length<crate::unit::Millimetre>) -> Cylinder {
        Cylinder {
            radius: self.radius.value(),
            height: height.value(),
        }
    }
}

/// A cylinder: a circle swept by a height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder {
    radius: f64,
    height: f64,
}

impl Cylinder {
    pub fn radius(&self) -> f64 {
        self.radius
    }

    pub fn height(&self) -> f64 {
        self.height
    }
}
