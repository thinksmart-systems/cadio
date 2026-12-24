//! An outline is open until it closes, and only a closed one is a profile.

use std::fmt;
use std::marker::PhantomData;
use std::path::Path;

use cadio_exchange::{
    DEFAULT_PROFILE_CHORD_TOLERANCE_MM, ProfileImportReport, dxf_to_profiles_with_report,
    read_dxf_profiles_with_report, read_dxf_str, read_svg_profiles_with_report, read_svg_str,
    svg_to_profiles_with_report,
};
use cadio_model::commands::ProfileArc;
use cadio_model::{Segment, Unit as ModelUnit};

use crate::body::Plate;
use crate::sketch::{ExtrudedSketch, IntoMm, Plane, Sketch};
use crate::unit::{Length, Millimetre};

/// The state of an outline being drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Open;
/// The state of an outline that closes on itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed;

/// An outline that does not close, so it cannot be extruded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenProfile;

/// Why an SVG or DXF 2D profile could not be imported into a closed [`Profile`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileImportError(pub String);

impl fmt::Display for ProfileImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProfileImportError {}

/// Points in a plane, in the document's unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile<S = Closed> {
    points: Vec<[f64; 2]>,
    arcs: Vec<ProfileArc>,
    holes: Vec<Vec<[f64; 2]>>,
    circle_radius: Option<f64>,
    inner_radius: Option<f64>,
    model_profile: Option<cadio_model::Profile>,
    import_report: Option<ProfileImportReport>,
    state: PhantomData<S>,
}

impl Profile<Open> {
    /// An outline from its points, taken in order.
    pub fn from_points(points: impl IntoIterator<Item = [f64; 2]>) -> Self {
        Self {
            points: points.into_iter().collect(),
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: None,
            inner_radius: None,
            model_profile: None,
            import_report: None,
            state: PhantomData,
        }
    }

    /// The points written so far.
    pub fn points(&self) -> &[[f64; 2]] {
        &self.points
    }

    /// Close the loop, which is what makes it a profile.
    ///
    /// A loop needs three corners and no repeated corner: the closing segment is implied, so
    /// a repeated last point would make a zero-length segment. Whether the loop crosses
    /// itself is the kernel's check, because that is geometry.
    pub fn close(self) -> Result<Profile<Closed>, OpenProfile> {
        if self.points.len() < 3 {
            return Err(OpenProfile);
        }
        for pair in self.points.windows(2) {
            if pair[0] == pair[1] {
                return Err(OpenProfile);
            }
        }
        if self.points.first() == self.points.last() {
            return Err(OpenProfile);
        }
        Ok(Profile {
            points: self.points,
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: None,
            inner_radius: None,
            model_profile: None,
            import_report: None,
            state: PhantomData,
        })
    }
}

impl Profile<Closed> {
    /// A closed circular profile centered at the origin with the given `radius`.
    ///
    /// Can be passed directly to [`crate::Part::sweep`] without creating a helper sketch.
    pub fn circle(radius: impl IntoMm) -> Self {
        Self {
            points: Vec::new(),
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: Some(radius.into_mm()),
            inner_radius: None,
            model_profile: None,
            import_report: None,
            state: PhantomData,
        }
    }

    /// A closed hollow annular profile centered at the origin with `outer_radius` and `inner_radius`.
    ///
    /// Can be passed directly to [`crate::Part::sweep`] or [`crate::Part::sweep_with`] to build
    /// a watertight hollow curved pipe without creating a helper sketch.
    pub fn annulus(outer_radius: impl IntoMm, inner_radius: impl IntoMm) -> Self {
        Self {
            points: Vec::new(),
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: Some(outer_radius.into_mm()),
            inner_radius: Some(inner_radius.into_mm()),
            model_profile: None,
            import_report: None,
            state: PhantomData,
        }
    }

    /// Import a closed 2D profile from an SVG 1.1 file (scaled into millimetres).
    pub fn from_svg(path: impl AsRef<Path>) -> Result<Self, ProfileImportError> {
        let (profiles, report) =
            read_svg_profiles_with_report(path.as_ref(), ModelUnit::Millimetre)
                .map_err(|err| ProfileImportError(err.to_string()))?;
        let single = take_single_profile(profiles, "SVG")?;
        Ok(Self::from_model_profile(single, report))
    }

    /// Import a closed 2D profile from an SVG 1.1 XML string (scaled into millimetres).
    pub fn from_svg_str(svg: &str) -> Result<Self, ProfileImportError> {
        let drawing = read_svg_str(svg).map_err(|err| ProfileImportError(err.to_string()))?;
        let (profiles, report) = svg_to_profiles_with_report(&drawing, ModelUnit::Millimetre)
            .map_err(|err| ProfileImportError(err.to_string()))?;
        let single = take_single_profile(profiles, "SVG")?;
        Ok(Self::from_model_profile(single, report))
    }

    /// Import a closed 2D profile from an ASCII DXF file (scaled into millimetres).
    pub fn from_dxf(path: impl AsRef<Path>) -> Result<Self, ProfileImportError> {
        let (profiles, report) =
            read_dxf_profiles_with_report(path.as_ref(), ModelUnit::Millimetre)
                .map_err(|err| ProfileImportError(err.to_string()))?;
        let single = take_single_profile(profiles, "DXF")?;
        Ok(Self::from_model_profile(single, report))
    }

    /// Import a closed 2D profile from an ASCII DXF string (scaled into millimetres).
    pub fn from_dxf_str(dxf: &str) -> Result<Self, ProfileImportError> {
        let drawing = read_dxf_str(dxf).map_err(|err| ProfileImportError(err.to_string()))?;
        let (profiles, report) = dxf_to_profiles_with_report(&drawing, ModelUnit::Millimetre)
            .map_err(|err| ProfileImportError(err.to_string()))?;
        let single = take_single_profile(profiles, "DXF")?;
        Ok(Self::from_model_profile(single, report))
    }

    fn from_model_profile(profile: cadio_model::Profile, mut report: ProfileImportReport) -> Self {
        let mut normalized_outer = Vec::new();
        for &seg in profile.segments() {
            split_semicircle_for_arc_through(seg, &mut normalized_outer);
        }

        let mut points = Vec::with_capacity(normalized_outer.len());
        let mut arcs = Vec::new();
        for (idx, &seg) in normalized_outer.iter().enumerate() {
            let start = seg.start();
            points.push([start.x, start.y]);
            if let Segment::Arc {
                centre,
                radius,
                from,
                ..
            } = seg
            {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let a_mid = a0 + 0.5 * seg.sweep();
                arcs.push(ProfileArc {
                    after: idx,
                    through: [
                        centre.x + radius * a_mid.cos(),
                        centre.y + radius * a_mid.sin(),
                    ],
                });
            }
        }

        let chord_tol = DEFAULT_PROFILE_CHORD_TOLERANCE_MM;
        let mut approximated_hole_arcs = 0usize;
        let mut max_achieved_tol = 0.0f64;
        let holes = profile
            .holes()
            .iter()
            .map(|hole_loop| {
                let (pts, curved_arcs, achieved_tol) = sample_loop_to_polygon(hole_loop, chord_tol);
                approximated_hole_arcs += curved_arcs;
                max_achieved_tol = max_achieved_tol.max(achieved_tol);
                pts
            })
            .collect();
        if approximated_hole_arcs > 0 {
            let effective_tol = max_achieved_tol.max(chord_tol);
            report.approximated = true;
            report.chord_tolerance = Some(
                report
                    .chord_tolerance
                    .map_or(effective_tol, |prev| prev.max(effective_tol)),
            );
            report.approximated_entities += approximated_hole_arcs;
        }

        Self {
            points,
            arcs,
            holes,
            circle_radius: None,
            inner_radius: None,
            model_profile: Some(profile),
            import_report: Some(report),
            state: PhantomData,
        }
    }

    /// Provenance and approximation report when this profile was imported from SVG or DXF.
    pub fn import_report(&self) -> Option<&ProfileImportReport> {
        self.import_report.as_ref()
    }

    /// Exact `cadio_model::Profile` when this profile was imported from SVG or DXF.
    pub fn model_profile(&self) -> Option<&cadio_model::Profile> {
        self.model_profile.as_ref()
    }

    /// Circular arcs on the outer loop, if any.
    pub fn arcs(&self) -> &[ProfileArc] {
        &self.arcs
    }

    /// Nested hole loops, if any.
    pub fn holes(&self) -> &[Vec<[f64; 2]>] {
        &self.holes
    }

    /// Radius when this profile was created with [`Profile::circle`].
    pub fn circle_radius(&self) -> Option<f64> {
        if self.inner_radius.is_none() {
            self.circle_radius
        } else {
            None
        }
    }

    /// `(outer_radius, inner_radius)` when this profile was created with [`Profile::annulus`].
    pub fn annulus_radii(&self) -> Option<(f64, f64)> {
        self.circle_radius.zip(self.inner_radius)
    }

    /// The corners of the loop, in order.
    pub fn points(&self) -> &[[f64; 2]] {
        &self.points
    }

    /// Convert this closed profile into a [`Sketch`] on `plane` ready for extrusion.
    pub fn to_sketch(&self, plane: Plane) -> Sketch {
        if let Some(r) = self.circle_radius {
            let d = r * std::f64::consts::FRAC_1_SQRT_2;
            let mut sk = Sketch::on(plane)
                .closed_loop([[r, 0.0], [0.0, r], [-r, 0.0], [0.0, -r]])
                .arc(0, [d, d])
                .arc(1, [-d, d])
                .arc(2, [-d, -d])
                .arc(3, [d, -d]);
            if let Some(inner) = self.inner_radius {
                let hole_pts = sample_cw_circle_polygon(inner, DEFAULT_PROFILE_CHORD_TOLERANCE_MM);
                sk = sk.hole(hole_pts);
            }
            return sk;
        }
        let mut sk = Sketch::on(plane).points(self.points.clone());
        for arc in &self.arcs {
            sk = sk.arc(arc.after, arc.through);
        }
        for hole in &self.holes {
            sk = sk.hole(hole.clone());
        }
        sk
    }

    /// Extrude this closed profile on `plane` by `below` against the normal and `above` along it.
    pub fn extrude_on(
        self,
        plane: Plane,
        below: impl IntoMm,
        above: impl IntoMm,
    ) -> ExtrudedSketch {
        self.to_sketch(plane).extrude(below, above)
    }

    /// Extrude this closed profile symmetrically on `Plane::XY`.
    pub fn extrude_symmetric(self, thickness: impl IntoMm) -> ExtrudedSketch {
        self.to_sketch(Plane::XY).extrude_symmetric(thickness)
    }

    /// Sweep the closed loop into a plate.
    ///
    /// `extrude` lives on the closed state alone, so an outline that does not close has no
    /// extrusion to call: the refusal is a missing method rather than a runtime message.
    pub fn extrude(self, thickness: Length<Millimetre>) -> Plate {
        Plate::new(self.points, thickness.value())
    }
}

fn split_semicircle_for_arc_through(seg: Segment, out: &mut Vec<Segment>) {
    match seg {
        Segment::Line { .. } => out.push(seg),
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            let sweep = seg.sweep();
            if sweep.abs() >= std::f64::consts::PI - 1e-6 {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let a_mid = a0 + 0.5 * sweep;
                let mid = cadio_model::Point2::new(
                    centre.x + radius * a_mid.cos(),
                    centre.y + radius * a_mid.sin(),
                );
                out.push(Segment::Arc {
                    centre,
                    radius,
                    from,
                    to: mid,
                    turn,
                });
                out.push(Segment::Arc {
                    centre,
                    radius,
                    from: mid,
                    to,
                    turn,
                });
            } else {
                out.push(seg);
            }
        }
    }
}

fn take_single_profile(
    profiles: Vec<cadio_model::Profile>,
    format: &str,
) -> Result<cadio_model::Profile, ProfileImportError> {
    let count = profiles.len();
    let mut iter = profiles.into_iter();
    match (iter.next(), iter.next()) {
        (None, _) => Err(ProfileImportError(format!(
            "{format} contains no closed 2D profile"
        ))),
        (Some(single), None) => Ok(single),
        (Some(_), Some(_)) => Err(ProfileImportError(format!(
            "{format} contains {count} disjoint outer profiles; expected exactly 1"
        ))),
    }
}

const MAX_ARC_CHORD_STEPS: usize = 4096;

fn arc_chord_steps(radius: f64, abs_sweep: f64, chord_tol: f64) -> (usize, f64) {
    if !radius.is_finite() || radius <= 0.0 || !chord_tol.is_finite() || chord_tol <= 0.0 {
        return (4, chord_tol.max(0.0));
    }
    let ratio = (chord_tol / radius).min(1.0);
    let max_angle = 2.0 * (1.0 - ratio).clamp(-1.0, 1.0).acos();
    let steps = if max_angle <= 1e-12 {
        MAX_ARC_CHORD_STEPS
    } else {
        ((abs_sweep / max_angle).ceil() as usize).clamp(4, MAX_ARC_CHORD_STEPS)
    };
    let half_step = abs_sweep / (2.0 * steps as f64);
    let achieved_sagitta = radius * (1.0 - half_step.cos());
    (steps, achieved_sagitta)
}

fn sample_cw_circle_polygon(radius: f64, chord_tol: f64) -> Vec<[f64; 2]> {
    let (steps, _) = arc_chord_steps(radius, std::f64::consts::TAU, chord_tol);
    let steps = steps.max(16);
    (0..steps)
        .map(|i| {
            let a = -std::f64::consts::TAU * ((i as f64 + 0.5) / steps as f64);
            [radius * a.cos(), radius * a.sin()]
        })
        .collect()
}

fn sample_loop_to_polygon(loop_: &[Segment], chord_tol: f64) -> (Vec<[f64; 2]>, usize, f64) {
    let mut pts = Vec::new();
    let mut curved_arcs = 0usize;
    let mut max_achieved_tol = 0.0f64;
    for &seg in loop_ {
        match seg {
            Segment::Line { from, .. } => pts.push([from.x, from.y]),
            Segment::Arc {
                centre,
                radius,
                from,
                ..
            } => {
                curved_arcs += 1;
                let sweep = seg.sweep();
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let (steps, achieved_sagitta) = arc_chord_steps(radius, sweep.abs(), chord_tol);
                max_achieved_tol = max_achieved_tol.max(achieved_sagitta);
                for i in 0..steps {
                    let a = a0 + sweep * (i as f64 / steps as f64);
                    pts.push([centre.x + radius * a.cos(), centre.y + radius * a.sin()]);
                }
            }
        }
    }
    (pts, curved_arcs, max_achieved_tol)
}
