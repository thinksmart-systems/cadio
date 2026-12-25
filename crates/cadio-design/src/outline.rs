//! An outline is open until it closes, and only a closed one is a profile.

use std::f64::consts::PI;
use std::fmt;
use std::marker::PhantomData;
#[cfg(feature = "std-fs")]
use std::path::Path;

use cadio_exchange::{
    DEFAULT_PROFILE_CHORD_TOLERANCE_MM, ProfileImportReport, dxf_to_profiles_with_report,
    read_dxf_str, read_svg_str, svg_to_profiles_with_report,
};
#[cfg(feature = "std-fs")]
use cadio_exchange::{read_dxf_profiles_with_report, read_svg_profiles_with_report};
use cadio_model::commands::{CreateProfileParams, ProfileArc};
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
    spec: Option<String>,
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
            spec: None,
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
            spec: None,
            state: PhantomData,
        })
    }
}

impl Profile<Closed> {
    /// A closed circular profile centered at the origin with the given `radius`.
    ///
    /// Can be passed directly to [`crate::Part::sweep`] without creating a helper sketch.
    pub fn circle(radius: impl IntoMm) -> Self {
        let r = radius.into_mm();
        Self {
            points: Vec::new(),
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: Some(r),
            inner_radius: None,
            model_profile: None,
            import_report: None,
            spec: Some(format!("BAR D{}", fmt_profile_dim(2.0 * r))),
            state: PhantomData,
        }
    }

    /// A closed hollow annular profile centered at the origin with `outer_radius` and `inner_radius`.
    ///
    /// Can be passed directly to [`crate::Part::sweep`] or [`crate::Part::sweep_with`] to build
    /// a watertight hollow curved pipe without creating a helper sketch.
    pub fn annulus(outer_radius: impl IntoMm, inner_radius: impl IntoMm) -> Self {
        let ro = outer_radius.into_mm();
        let ri = inner_radius.into_mm();
        Self {
            points: Vec::new(),
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: Some(ro),
            inner_radius: Some(ri),
            model_profile: None,
            import_report: None,
            spec: Some(format!(
                "CHS {}x{}",
                fmt_profile_dim(2.0 * ro),
                fmt_profile_dim(ro - ri)
            )),
            state: PhantomData,
        }
    }

    /// Import a closed 2D profile from an SVG 1.1 file (scaled into millimetres).
    #[cfg(feature = "std-fs")]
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
    #[cfg(feature = "std-fs")]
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
                let sampled = cadio_kernel::sample_loop_to_polygon_2d(hole_loop, chord_tol);
                approximated_hole_arcs += sampled.curved_arcs;
                max_achieved_tol = max_achieved_tol.max(sampled.achieved_chord_tolerance);
                sampled.points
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
            spec: None,
            state: PhantomData,
        }
    }

    /// Standard structural hollow round tube (pipe / CHS) centered at the origin,
    /// defined by outer diameter `od` and wall thickness `wall`.
    pub fn round_tube(od: impl IntoMm, wall: impl IntoMm) -> Self {
        let od_mm = od.into_mm();
        let wall_mm = wall.into_mm();
        assert!(
            od_mm.is_finite() && od_mm > 0.0,
            "round_tube `od` must be finite and positive, got {od_mm}"
        );
        assert!(
            wall_mm.is_finite() && wall_mm > 0.0 && 2.0 * wall_mm < od_mm,
            "round_tube `wall` must satisfy 0 < 2*wall < od, got wall={wall_mm}, od={od_mm}"
        );
        let outer_radius = od_mm * 0.5;
        let inner_radius = outer_radius - wall_mm;
        Self::annulus(outer_radius, inner_radius)
    }

    /// Standard structural hollow square tube (SHS) centered at the origin,
    /// defined by outer width `size`, wall thickness `wall`, and outer `corner_radius` (`0.0` for sharp corners).
    pub fn square_tube(size: impl IntoMm, wall: impl IntoMm, corner_radius: impl IntoMm) -> Self {
        let s = size.into_mm();
        let t = wall.into_mm();
        let r = corner_radius.into_mm();
        let mut prof = Self::rect_tube(s, s, t, r);
        prof.spec = Some(if r > 1e-9 {
            format!(
                "SHS {}x{}x{} R{}",
                fmt_profile_dim(s),
                fmt_profile_dim(s),
                fmt_profile_dim(t),
                fmt_profile_dim(r)
            )
        } else {
            format!(
                "SHS {}x{}x{}",
                fmt_profile_dim(s),
                fmt_profile_dim(s),
                fmt_profile_dim(t)
            )
        });
        prof
    }

    /// Standard structural hollow rectangular tube (RHS) centered at the origin,
    /// defined by outer `width`, outer `height`, wall thickness `wall`, and outer `corner_radius`
    /// (`0.0` for sharp corners).
    pub fn rect_tube(
        width: impl IntoMm,
        height: impl IntoMm,
        wall: impl IntoMm,
        corner_radius: impl IntoMm,
    ) -> Self {
        let w = width.into_mm();
        let h = height.into_mm();
        let t = wall.into_mm();
        let r_o = corner_radius.into_mm();
        assert!(
            w.is_finite() && w > 0.0 && h.is_finite() && h > 0.0,
            "rect_tube dimensions must be finite and positive, got {w}x{h}"
        );
        assert!(
            t.is_finite() && t > 0.0 && 2.0 * t < w && 2.0 * t < h,
            "rect_tube wall must satisfy 0 < 2*wall < min(width, height), got wall={t}, {w}x{h}"
        );
        assert!(
            r_o.is_finite() && r_o >= 0.0 && 2.0 * r_o < w && 2.0 * r_o < h,
            "rect_tube corner_radius must satisfy 0 <= 2*r < min(width, height), got r={r_o}"
        );

        let (points, arcs) = rounded_rect_ccw(w, h, r_o);
        let wi = w - 2.0 * t;
        let hi = h - 2.0 * t;
        let r_i = (r_o - t).max(0.0);
        let hole = rounded_rect_cw_polyline(wi, hi, r_i);

        Self {
            points,
            arcs,
            holes: vec![hole],
            circle_radius: None,
            inner_radius: None,
            model_profile: None,
            import_report: None,
            spec: Some(if r_o > 1e-9 {
                format!(
                    "RHS {}x{}x{} R{}",
                    fmt_profile_dim(w),
                    fmt_profile_dim(h),
                    fmt_profile_dim(t),
                    fmt_profile_dim(r_o)
                )
            } else {
                format!(
                    "RHS {}x{}x{}",
                    fmt_profile_dim(w),
                    fmt_profile_dim(h),
                    fmt_profile_dim(t)
                )
            }),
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

    /// Standard structural L-section (angle iron) with bounding box centered at the origin,
    /// defined by horizontal `leg_a`, vertical `leg_b`, and uniform `thickness`.
    pub fn angle_iron(leg_a: impl IntoMm, leg_b: impl IntoMm, thickness: impl IntoMm) -> Self {
        let a = leg_a.into_mm();
        let b = leg_b.into_mm();
        let t = thickness.into_mm();
        assert!(
            a.is_finite() && a > 0.0 && b.is_finite() && b > 0.0,
            "angle_iron leg dimensions must be finite and positive, got {a}x{b}"
        );
        assert!(
            t.is_finite() && t > 0.0 && t < a && t < b,
            "angle_iron thickness must satisfy 0 < thickness < min(leg_a, leg_b), got t={t}"
        );
        let x0 = -0.5 * a;
        let x1 = 0.5 * a;
        let y0 = -0.5 * b;
        let y1 = 0.5 * b;
        Self {
            points: vec![
                [x0, y0],
                [x1, y0],
                [x1, y0 + t],
                [x0 + t, y0 + t],
                [x0 + t, y1],
                [x0, y1],
            ],
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: None,
            inner_radius: None,
            model_profile: None,
            import_report: None,
            spec: Some(format!(
                "L {}x{}x{}",
                fmt_profile_dim(a),
                fmt_profile_dim(b),
                fmt_profile_dim(t)
            )),
            state: PhantomData,
        }
    }

    /// Standard structural C-channel centered at the origin, defined by overall `height`,
    /// `flange_width`, `web_thickness`, and `flange_thickness`.
    pub fn c_channel(
        height: impl IntoMm,
        flange_width: impl IntoMm,
        web_thickness: impl IntoMm,
        flange_thickness: impl IntoMm,
    ) -> Self {
        let h = height.into_mm();
        let w = flange_width.into_mm();
        let tw = web_thickness.into_mm();
        let tf = flange_thickness.into_mm();
        assert!(
            h.is_finite() && h > 0.0 && w.is_finite() && w > 0.0,
            "c_channel height and flange_width must be finite and positive, got {h}x{w}"
        );
        assert!(
            tw.is_finite() && tw > 0.0 && tw < w,
            "c_channel web_thickness must satisfy 0 < tw < flange_width, got tw={tw}, w={w}"
        );
        assert!(
            tf.is_finite() && tf > 0.0 && 2.0 * tf < h,
            "c_channel flange_thickness must satisfy 0 < 2*tf < height, got tf={tf}, h={h}"
        );
        let x0 = -0.5 * w;
        let x1 = 0.5 * w;
        let y0 = -0.5 * h;
        let y1 = 0.5 * h;
        Self {
            points: vec![
                [x0, y0],
                [x1, y0],
                [x1, y0 + tf],
                [x0 + tw, y0 + tf],
                [x0 + tw, y1 - tf],
                [x1, y1 - tf],
                [x1, y1],
                [x0, y1],
            ],
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: None,
            inner_radius: None,
            model_profile: None,
            import_report: None,
            spec: Some(format!(
                "C {}x{}x{}x{}",
                fmt_profile_dim(h),
                fmt_profile_dim(w),
                fmt_profile_dim(tw),
                fmt_profile_dim(tf)
            )),
            state: PhantomData,
        }
    }

    /// Standard structural I-beam (wide-flange / H-beam) centered at the origin, defined by
    /// overall `height`, `flange_width`, `web_thickness`, and `flange_thickness`.
    pub fn i_beam(
        height: impl IntoMm,
        flange_width: impl IntoMm,
        web_thickness: impl IntoMm,
        flange_thickness: impl IntoMm,
    ) -> Self {
        let h = height.into_mm();
        let w = flange_width.into_mm();
        let tw = web_thickness.into_mm();
        let tf = flange_thickness.into_mm();
        assert!(
            h.is_finite() && h > 0.0 && w.is_finite() && w > 0.0,
            "i_beam height and flange_width must be finite and positive, got {h}x{w}"
        );
        assert!(
            tw.is_finite() && tw > 0.0 && tw < w,
            "i_beam web_thickness must satisfy 0 < tw < flange_width, got tw={tw}, w={w}"
        );
        assert!(
            tf.is_finite() && tf > 0.0 && 2.0 * tf < h,
            "i_beam flange_thickness must satisfy 0 < 2*tf < height, got tf={tf}, h={h}"
        );
        let x0 = -0.5 * w;
        let x1 = 0.5 * w;
        let xw0 = -0.5 * tw;
        let xw1 = 0.5 * tw;
        let y0 = -0.5 * h;
        let y1 = 0.5 * h;
        Self {
            points: vec![
                [x0, y0],
                [x1, y0],
                [x1, y0 + tf],
                [xw1, y0 + tf],
                [xw1, y1 - tf],
                [x1, y1 - tf],
                [x1, y1],
                [x0, y1],
                [x0, y1 - tf],
                [xw0, y1 - tf],
                [xw0, y0 + tf],
                [x0, y0 + tf],
            ],
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: None,
            inner_radius: None,
            model_profile: None,
            import_report: None,
            spec: Some(format!(
                "I {}x{}x{}x{}",
                fmt_profile_dim(h),
                fmt_profile_dim(w),
                fmt_profile_dim(tw),
                fmt_profile_dim(tf)
            )),
            state: PhantomData,
        }
    }

    /// Attach or override the canonical structural profile specification string (e.g. `"SHS 40x40x3"`).
    pub fn with_spec(mut self, spec: impl Into<String>) -> Self {
        self.spec = Some(spec.into());
        self
    }

    /// Canonical structural profile specification string for cut lists.
    ///
    /// Named/standard profiles return their specification (e.g. `"SHS 40x40x3 R3"`). Unnamed custom
    /// profiles return a deterministic canonical geometry fingerprint so distinct custom cross
    /// sections never collapse into one cut-list group.
    pub fn profile_spec(&self) -> String {
        if let Some(spec) = &self.spec {
            return spec.clone();
        }
        custom_profile_spec(
            self.circle_radius,
            self.inner_radius,
            &self.points,
            &self.arcs,
            &self.holes,
        )
    }

    /// Maximum radial distance from the profile origin `(0, 0)` to any outer point/circle.
    pub fn bounding_radius(&self) -> f64 {
        if let Some(ro) = self.circle_radius {
            return ro;
        }
        self.points
            .iter()
            .map(|p| (p[0] * p[0] + p[1] * p[1]).sqrt())
            .fold(0.0_f64, f64::max)
    }

    /// Radius when this profile was created with [`Profile::circle`].
    pub fn circle_radius(&self) -> Option<f64> {
        if self.inner_radius.is_none() {
            self.circle_radius
        } else {
            None
        }
    }

    /// `(outer_radius, inner_radius)` when this profile was created with [`Profile::annulus`] or
    /// [`Profile::round_tube`].
    pub fn annulus_radii(&self) -> Option<(f64, f64)> {
        self.circle_radius.zip(self.inner_radius)
    }

    /// The corners of the outer loop, in order.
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
                let hole_pts =
                    cadio_kernel::sample_cw_circle_2d(inner, DEFAULT_PROFILE_CHORD_TOLERANCE_MM);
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

    /// Circular arc segments on the outer loop.
    pub fn arcs(&self) -> &[ProfileArc] {
        &self.arcs
    }

    /// Inner hole loops (clockwise), if any.
    pub fn holes(&self) -> &[Vec<[f64; 2]>] {
        &self.holes
    }

    /// Exact cross-sectional area of this closed profile in square millimetres.
    pub fn area(&self) -> f64 {
        if let Some((ro, ri)) = self.annulus_radii() {
            return PI * (ro * ro - ri * ri);
        }
        if let Some(r) = self.circle_radius() {
            return PI * r * r;
        }
        let outer = loop_signed_area(&self.points, &self.arcs).abs();
        let holes: f64 = self
            .holes
            .iter()
            .map(|h| loop_signed_area(h, &[]).abs())
            .sum();
        (outer - holes).max(0.0)
    }

    /// Lower this closed profile to a [`CreateProfileParams`] record for extrusion or sweeping.
    pub fn to_create_profile_params(&self, below: f64, above: f64) -> CreateProfileParams {
        CreateProfileParams {
            points: self.points.clone(),
            arcs: self.arcs.clone(),
            dimensions: Vec::new(),
            projections: Vec::new(),
            holes: self.holes.clone(),
            width: 0.0,
            height: 0.0,
            below,
            above,
            plane: Some("xy".to_owned()),
            at: 0.0,
            name: None,
        }
    }

    /// Sweep the closed loop into a plate.
    ///
    /// `extrude` lives on the closed state alone, so an outline that does not close has no
    /// extrusion to call: the refusal is a missing method rather than a runtime message.
    pub fn extrude(self, thickness: Length<Millimetre>) -> Plate {
        Plate::new(self, thickness.value())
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

/// Build a CCW centered rectangle of size `w x h`, optionally with exact quarter-circle arcs
/// of radius `r` at each corner.
fn rounded_rect_ccw(w: f64, h: f64, r: f64) -> (Vec<[f64; 2]>, Vec<ProfileArc>) {
    let hx = 0.5 * w;
    let hy = 0.5 * h;
    if r <= 1e-9 {
        return (vec![[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]], Vec::new());
    }
    let k = std::f64::consts::FRAC_1_SQRT_2 * r;
    let cx = hx - r;
    let cy = hy - r;
    let points = vec![
        [-cx, -hy], // 0 -> 1 bottom edge
        [cx, -hy],  // 1 -> 2 bottom-right arc
        [hx, -cy],  // 2 -> 3 right edge
        [hx, cy],   // 3 -> 4 top-right arc
        [cx, hy],   // 4 -> 5 top edge
        [-cx, hy],  // 5 -> 6 top-left arc
        [-hx, cy],  // 6 -> 7 left edge
        [-hx, -cy], // 7 -> 0 bottom-left arc
    ];
    let arcs = vec![
        ProfileArc {
            after: 1,
            through: [cx + k, -cy - k],
        },
        ProfileArc {
            after: 3,
            through: [cx + k, cy + k],
        },
        ProfileArc {
            after: 5,
            through: [-cx - k, cy + k],
        },
        ProfileArc {
            after: 7,
            through: [-cx - k, -cy - k],
        },
    ];
    (points, arcs)
}

/// Build a CW centered inner hole rectangle of size `w x h`, with smooth polyline corner fillets
/// when `r > 0` (matching `CreateProfileParams.holes` polygonal loop representation).
fn rounded_rect_cw_polyline(w: f64, h: f64, r: f64) -> Vec<[f64; 2]> {
    let hx = 0.5 * w;
    let hy = 0.5 * h;
    if r <= 1e-9 {
        return vec![[-hx, -hy], [-hx, hy], [hx, hy], [hx, -hy]];
    }
    let segs_per_corner = 8usize;
    let cx = hx - r;
    let cy = hy - r;
    // Traverse clockwise: bottom-left -> top-left -> top-right -> bottom-right.
    let corners = [
        ([-cx, -cy], -0.5 * PI, -PI),
        ([-cx, cy], PI, 0.5 * PI),
        ([cx, cy], 0.5 * PI, 0.0),
        ([cx, -cy], 0.0, -0.5 * PI),
    ];
    let mut pts = Vec::with_capacity(4 * (segs_per_corner + 1));
    for ([ox, oy], a0, a1) in corners {
        for i in 0..=segs_per_corner {
            let t = i as f64 / segs_per_corner as f64;
            let a = a0 + (a1 - a0) * t;
            pts.push([ox + r * a.cos(), oy + r * a.sin()]);
        }
    }
    pts
}

/// Exact signed area of a closed 2D loop with optional circular arc segments.
fn loop_signed_area(points: &[[f64; 2]], arcs: &[ProfileArc]) -> f64 {
    let n = points.len();
    if n < 3 {
        return 0.0;
    }
    let mut area = 0.0;
    for i in 0..n {
        let p0 = points[i];
        let p1 = points[(i + 1) % n];
        // Shoelace contribution for chord p0 -> p1.
        area += 0.5 * (p0[0] * p1[1] - p1[0] * p0[1]);
        if let Some(arc) = arcs.iter().find(|a| a.after == i) {
            area += circular_segment_signed_area(p0, arc.through, p1);
        }
    }
    area
}

/// Signed area of the circular segment between chord `p0 -> p1` and the arc through `pm`.
fn circular_segment_signed_area(p0: [f64; 2], pm: [f64; 2], p1: [f64; 2]) -> f64 {
    let ax = p0[0];
    let ay = p0[1];
    let bx = pm[0];
    let by = pm[1];
    let cx = p1[0];
    let cy = p1[1];
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-12 {
        return 0.0;
    }
    let a2 = ax * ax + ay * ay;
    let b2 = bx * bx + by * by;
    let c2 = cx * cx + cy * cy;
    let ox = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d;
    let oy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d;
    let r = ((ax - ox).hypot(ay - oy)).max(0.0);
    let ang0 = (ay - oy).atan2(ax - ox);
    let angm = (by - oy).atan2(bx - ox);
    let ang1 = (cy - oy).atan2(cx - ox);
    // Compute signed sweep angle from ang0 to ang1 passing through angm.
    let ccw_m = (angm - ang0).rem_euclid(2.0 * PI);
    let ccw_1 = (ang1 - ang0).rem_euclid(2.0 * PI);
    let sweep = if ccw_m < ccw_1 {
        ccw_1
    } else {
        ccw_1 - 2.0 * PI
    };
    0.5 * r * r * (sweep - sweep.sin())
}

fn fmt_profile_dim(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 1e-9 {
        format!("{}", rounded.round() as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// Canonical `CUSTOM(...)` designation for an unnamed cross-section from its geometry.
pub fn custom_profile_spec(
    circle_radius: Option<f64>,
    inner_radius: Option<f64>,
    points: &[[f64; 2]],
    arcs: &[ProfileArc],
    holes: &[Vec<[f64; 2]>],
) -> String {
    let hash = custom_profile_fingerprint(circle_radius, inner_radius, points, arcs, holes);
    format!(
        "CUSTOM(pts={},arcs={},holes={},sig={hash:016x})",
        points.len(),
        arcs.len(),
        holes.len()
    )
}

/// Deterministic 64-bit FNV-1a geometry fingerprint over micrometre-quantized profile coordinates.
fn custom_profile_fingerprint(
    circle_radius: Option<f64>,
    inner_radius: Option<f64>,
    points: &[[f64; 2]],
    arcs: &[ProfileArc],
    holes: &[Vec<[f64; 2]>],
) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;

    let mut hash = FNV_OFFSET;
    let mut feed_bytes = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    };
    let quantize = |v: f64| -> i64 {
        let q = (v * 1000.0).round();
        if q == 0.0 { 0 } else { q as i64 }
    };

    if let Some(r) = circle_radius {
        feed_bytes(&[1]);
        feed_bytes(&quantize(r).to_le_bytes());
    } else {
        feed_bytes(&[0]);
    }
    if let Some(ri) = inner_radius {
        feed_bytes(&[1]);
        feed_bytes(&quantize(ri).to_le_bytes());
    } else {
        feed_bytes(&[0]);
    }

    feed_bytes(&(points.len() as u64).to_le_bytes());
    for pt in points {
        feed_bytes(&quantize(pt[0]).to_le_bytes());
        feed_bytes(&quantize(pt[1]).to_le_bytes());
    }

    feed_bytes(&(arcs.len() as u64).to_le_bytes());
    for arc in arcs {
        feed_bytes(&(arc.after as u64).to_le_bytes());
        feed_bytes(&quantize(arc.through[0]).to_le_bytes());
        feed_bytes(&quantize(arc.through[1]).to_le_bytes());
    }

    feed_bytes(&(holes.len() as u64).to_le_bytes());
    for hole in holes {
        feed_bytes(&(hole.len() as u64).to_le_bytes());
        for pt in hole {
            feed_bytes(&quantize(pt[0]).to_le_bytes());
            feed_bytes(&quantize(pt[1]).to_le_bytes());
        }
    }

    hash
}
