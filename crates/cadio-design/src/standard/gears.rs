//! Exact involute spur and helical gear builders with optional DIN 6885 hub keyway.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadio_kernel::gear::{GearGeometry, GearSpec, KeywaySpec, build_gear};
use cadio_model::{Body, Tolerance};
use serde_json::json;

use super::{StandardPartError, apply_placement, attach_metadata, validate_part_name};
use crate::part::{LoftSection, Part};
use crate::placement::Placement;
use crate::sketch::{Plane, Sketch};

/// Fluent builder for an involute spur or helical gear centered on `+Z` (`z in [0, face_width_mm]`).
#[derive(Clone, Debug, PartialEq)]
pub struct GearBuilder {
    name: String,
    spec: GearSpec,
    placement: Placement,
}

impl GearBuilder {
    /// Start a builder for a 20° involute spur gear (`helix_angle_deg = 0.0`).
    pub fn spur(name: impl Into<String>, module_mm: f64, teeth: usize, face_width_mm: f64) -> Self {
        Self {
            name: name.into(),
            spec: GearSpec::spur(module_mm, teeth, face_width_mm),
            placement: Placement::origin(),
        }
    }

    /// Start a builder for a 20° involute helical gear with helix angle `helix_angle_deg`.
    pub fn helical(
        name: impl Into<String>,
        module_mm: f64,
        teeth: usize,
        face_width_mm: f64,
        helix_angle_deg: f64,
    ) -> Self {
        Self {
            name: name.into(),
            spec: GearSpec::helical(module_mm, teeth, face_width_mm, helix_angle_deg),
            placement: Placement::origin(),
        }
    }

    /// Set the transverse pressure angle in degrees (`0.0 < alpha < 45.0`).
    pub fn pressure_angle_deg(mut self, deg: f64) -> Self {
        self.spec.pressure_angle_deg = deg;
        self
    }

    /// Set the helix angle in degrees (`|beta| < 60.0`).
    pub fn helix_angle_deg(mut self, deg: f64) -> Self {
        self.spec.helix_angle_deg = deg;
        self
    }

    /// Set the dimensionless profile shift coefficient `x`.
    pub fn profile_shift(mut self, x: f64) -> Self {
        self.spec.profile_shift = x;
        self
    }

    /// Set the circular backlash `j` at the pitch circle in millimetres.
    pub fn backlash_mm(mut self, backlash_mm: f64) -> Self {
        self.spec.backlash_mm = backlash_mm;
        self
    }

    /// Set the root fillet radius `r_f` in millimetres.
    pub fn root_fillet_mm(mut self, root_fillet_mm: f64) -> Self {
        self.spec.root_fillet_mm = root_fillet_mm;
        self
    }

    /// Set an optional central bore diameter in millimetres.
    pub fn bore_diameter_mm(mut self, bore_diameter_mm: f64) -> Self {
        self.spec.bore_diameter_mm = Some(bore_diameter_mm);
        self
    }

    /// Add an explicit DIN 6885 rectangular hub keyway (`width_mm × depth_mm`).
    pub fn keyway(mut self, width_mm: f64, depth_mm: f64) -> Self {
        self.spec.keyway = Some(KeywaySpec::new(width_mm, depth_mm));
        self
    }

    /// Auto-select the standard DIN 6885-1 hub keyway matching the configured bore diameter.
    pub fn din_6885_keyway(mut self) -> Self {
        if let Some(d) = self.spec.bore_diameter_mm
            && let Some(kw) = KeywaySpec::din_6885_for_bore(d)
        {
            self.spec.keyway = Some(kw);
        }
        self
    }

    /// Apply a rigid placement transform to the generated part.
    pub fn placed(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Borrow the underlying [`GearSpec`].
    pub fn spec(&self) -> &GearSpec {
        &self.spec
    }

    /// Validate all parameters upfront and return the exact derived [`GearGeometry`].
    pub fn geometry(&self) -> Result<GearGeometry, StandardPartError> {
        let component = if self.spec.helix_angle_deg == 0.0 {
            "spur_gear"
        } else {
            "helical_gear"
        };
        validate_part_name(component, &self.name)?;
        validate_gear_spec(component, &self.name, &self.spec)
    }

    /// Build the exact kernel B-Rep [`Body`] directly via [`cadio_kernel::gear::build_gear`],
    /// applying the configured [`Placement`].
    pub fn build_body(&self, tolerance: Tolerance) -> Result<Body, StandardPartError> {
        let component = if self.spec.helix_angle_deg == 0.0 {
            "spur_gear"
        } else {
            "helical_gear"
        };
        self.geometry()?;
        let body = build_gear(&self.spec, tolerance).map_err(|err| {
            StandardPartError::new(component, &self.name, "geometry", err.to_string())
        })?;
        Ok(self.placement.apply(&body))
    }

    /// Validate parameters and lower this gear into a deterministic [`Part`].
    pub fn build(self) -> Result<Part, StandardPartError> {
        let component = if self.spec.helix_angle_deg == 0.0 {
            "spur_gear"
        } else {
            "helical_gear"
        };
        let geom = self.geometry()?;
        let face_w = geom.face_width_mm;

        let mut part = if geom.total_helix_twist_rad.abs() <= 1e-12 {
            // Spur gear: single exact `doc.create_profile` extrusion with circular-arc involute
            // flanks, exact circular tip/root/fillet arcs, and optional bore/keyway hole.
            let (outer_pts, outer_arcs, bore_hole) = geom.to_outline_2d(4).map_err(|err| {
                StandardPartError::new(component, &self.name, "geometry", err.to_string())
            })?;
            let mut sketch = Sketch::on(Plane::XY)
                .at(0.5 * face_w)
                .closed_loop(outer_pts);
            for (after, through) in outer_arcs {
                sketch = sketch.arc(after, through);
            }
            if let Some(hole) = bore_hole {
                sketch = sketch.hole(hole);
            }
            Part::new(&self.name).sketch("gear", sketch.extrude(0.5 * face_w, 0.5 * face_w))
        } else {
            // Helical gear: compact 4-arc-per-tooth twisted `doc.loft` along `+Z` preserving exact
            // pitch diameter, pitch-circle tooth thickness, addendum/dedendum radii, and helical
            // twist, followed by minimal-face exact-arc bore/keyway subtraction.
            let (outer_pts, outer_arcs) = geom.to_helical_loft_outline_2d();
            let n_sections =
                ((geom.total_helix_twist_rad.abs() / 0.20).ceil() as usize + 1).clamp(2, 9);
            let mut sections = Vec::with_capacity(n_sections);
            for s in 0..n_sections {
                let frac = s as f64 / (n_sections - 1) as f64;
                let angle = geom.total_helix_twist_rad * frac;
                let (sa, ca) = angle.sin_cos();
                let rot = |[x, y]: [f64; 2]| [x * ca - y * sa, x * sa + y * ca];
                let pts: Vec<[f64; 2]> = outer_pts.iter().copied().map(rot).collect();
                let mut sec = LoftSection::points(pts).at(face_w * frac);
                for &(after, through) in &outer_arcs {
                    sec = sec.arc(after, rot(through));
                }
                sections.push(sec);
            }

            let mut p = Part::new(&self.name).loft("gear_outer", sections);
            if let Some((cutter_pts, cutter_arcs)) = geom.bore_cutter_outline_2d() {
                let cutter_half = 0.5 * face_w + 1.0;
                let mut cutter_sketch = Sketch::on(Plane::XY)
                    .at(0.5 * face_w)
                    .closed_loop(cutter_pts);
                for (after, through) in cutter_arcs {
                    cutter_sketch = cutter_sketch.arc(after, through);
                }
                p = p
                    .sketch(
                        "bore_cutter",
                        cutter_sketch.extrude(cutter_half, cutter_half),
                    )
                    .subtract("gear", "gear_outer", "bore_cutter");
            } else {
                p = p.place_feature("gear", "gear_outer", Placement::origin());
            }
            p
        };

        let mut meta = BTreeMap::new();
        meta.insert("module_mm".to_owned(), json!(geom.module_mm));
        meta.insert("teeth".to_owned(), json!(geom.teeth));
        meta.insert(
            "pressure_angle_deg".to_owned(),
            json!(geom.pressure_angle_rad.to_degrees()),
        );
        meta.insert(
            "helix_angle_deg".to_owned(),
            json!(geom.helix_angle_rad.to_degrees()),
        );
        meta.insert("face_width_mm".to_owned(), json!(geom.face_width_mm));
        meta.insert("profile_shift".to_owned(), json!(geom.profile_shift));
        meta.insert("backlash_mm".to_owned(), json!(geom.backlash_mm));
        meta.insert(
            "pitch_diameter_mm".to_owned(),
            json!(geom.pitch_diameter_mm()),
        );
        meta.insert(
            "base_diameter_mm".to_owned(),
            json!(geom.base_diameter_mm()),
        );
        meta.insert(
            "pitch_tooth_thickness_mm".to_owned(),
            json!(geom.pitch_tooth_thickness_mm),
        );
        if let Some(bore) = geom.bore_diameter_mm {
            meta.insert("bore_diameter_mm".to_owned(), json!(bore));
        }
        if let Some(kw) = geom.keyway {
            meta.insert("keyway_width_mm".to_owned(), json!(kw.width_mm));
            meta.insert("keyway_depth_mm".to_owned(), json!(kw.depth_mm));
        }
        attach_metadata(
            &mut part,
            "gear_spec",
            "cadio.standard.gear",
            format!(
                "{} m={} z={}",
                if geom.total_helix_twist_rad == 0.0 {
                    "Spur Gear"
                } else {
                    "Helical Gear"
                },
                geom.module_mm,
                geom.teeth
            ),
            meta,
        );

        Ok(apply_placement(part, "gear", self.placement))
    }
}

/// Start a fluent [`GearBuilder`] for a standard 20° involute spur gear.
pub fn spur_gear(name: &str, module_mm: f64, teeth: usize, face_width_mm: f64) -> GearBuilder {
    GearBuilder::spur(name, module_mm, teeth, face_width_mm)
}

/// Start a fluent [`GearBuilder`] for a standard 20° involute helical gear.
pub fn helical_gear(
    name: &str,
    module_mm: f64,
    teeth: usize,
    face_width_mm: f64,
    helix_angle_deg: f64,
) -> GearBuilder {
    GearBuilder::helical(name, module_mm, teeth, face_width_mm, helix_angle_deg)
}

fn validate_gear_spec(
    component: &str,
    name: &str,
    spec: &GearSpec,
) -> Result<GearGeometry, StandardPartError> {
    if !spec.module_mm.is_finite() || spec.module_mm <= 0.0 {
        return Err(StandardPartError::new(
            component,
            name,
            "module_mm",
            format!("must be finite and > 0.0, got {}", spec.module_mm),
        ));
    }
    if spec.teeth < 5 {
        return Err(StandardPartError::new(
            component,
            name,
            "teeth",
            format!("must be >= 5, got {}", spec.teeth),
        ));
    }
    if !spec.face_width_mm.is_finite() || spec.face_width_mm <= 0.0 {
        return Err(StandardPartError::new(
            component,
            name,
            "face_width_mm",
            format!("must be finite and > 0.0, got {}", spec.face_width_mm),
        ));
    }
    if !spec.pressure_angle_deg.is_finite()
        || spec.pressure_angle_deg <= 0.0
        || spec.pressure_angle_deg >= 45.0
    {
        return Err(StandardPartError::new(
            component,
            name,
            "pressure_angle_deg",
            format!(
                "must lie strictly in (0°, 45°), got {}",
                spec.pressure_angle_deg
            ),
        ));
    }
    if !spec.helix_angle_deg.is_finite() || spec.helix_angle_deg.abs() >= 60.0 {
        return Err(StandardPartError::new(
            component,
            name,
            "helix_angle_deg",
            format!(
                "|helix_angle_deg| must be < 60°, got {}",
                spec.helix_angle_deg
            ),
        ));
    }
    if !spec.backlash_mm.is_finite()
        || spec.backlash_mm < 0.0
        || spec.backlash_mm >= 0.5 * PI * spec.module_mm
    {
        return Err(StandardPartError::new(
            component,
            name,
            "backlash_mm",
            format!("invalid circular backlash {}", spec.backlash_mm),
        ));
    }
    if !spec.root_fillet_mm.is_finite() || spec.root_fillet_mm < 0.0 {
        return Err(StandardPartError::new(
            component,
            name,
            "root_fillet_mm",
            format!("must be finite and >= 0.0, got {}", spec.root_fillet_mm),
        ));
    }
    if let Some(d_bore) = spec.bore_diameter_mm {
        if !d_bore.is_finite() || d_bore <= 0.0 {
            return Err(StandardPartError::new(
                component,
                name,
                "bore_diameter_mm",
                format!("must be finite and > 0.0, got {d_bore}"),
            ));
        }
        let r_d = 0.5 * spec.module_mm * (spec.teeth as f64)
            - spec.module_mm * (1.25 - spec.profile_shift);
        if 0.5 * d_bore >= r_d - 1e-4 {
            return Err(StandardPartError::new(
                component,
                name,
                "bore_diameter_mm",
                format!(
                    "bore diameter ({d_bore} mm) cuts into or exceeds root diameter ({:.3} mm)",
                    2.0 * r_d
                ),
            ));
        }
        if let Some(kw) = spec.keyway {
            if !kw.width_mm.is_finite()
                || kw.width_mm <= 0.0
                || !kw.depth_mm.is_finite()
                || kw.depth_mm <= 0.0
                || kw.width_mm >= d_bore * 0.98
            {
                return Err(StandardPartError::new(
                    component,
                    name,
                    "keyway",
                    format!(
                        "invalid keyway ({} × {} mm) for bore {d_bore} mm",
                        kw.width_mm, kw.depth_mm
                    ),
                ));
            }
            let r_kw = (0.5 * kw.width_mm).hypot(0.5 * d_bore + kw.depth_mm);
            if r_kw >= r_d - 1e-4 {
                return Err(StandardPartError::new(
                    component,
                    name,
                    "keyway",
                    format!(
                        "bore + keyway corner radius ({r_kw:.3} mm) cuts through root radius ({r_d:.3} mm)"
                    ),
                ));
            }
        }
    } else if spec.keyway.is_some() {
        return Err(StandardPartError::new(
            component,
            name,
            "keyway",
            "keyway requires a positive bore_diameter_mm",
        ));
    }

    spec.geometry().map_err(|err| {
        let param = if err.to_string().contains("undercut") || err.to_string().contains("pointed") {
            "profile_shift"
        } else if err.to_string().contains("fillet") {
            "root_fillet_mm"
        } else if err.to_string().contains("bore") || err.to_string().contains("keyway") {
            "bore_diameter_mm"
        } else {
            "geometry"
        };
        StandardPartError::new(component, name, param, err.to_string())
    })
}
