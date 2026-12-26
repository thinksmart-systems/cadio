//! Neutral `Sketch3D`-based Piping & Wire Routing data contracts: pipe specifications,
//! multi-conductor wire harness specifications, standard fittings (`Elbow`, `Tee`, `Flange`),
//! and cut-list / clash / bend-compliance BOM reports.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Circular hollow pipe routing specification driven by a `Sketch3D` centerline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PipeSpec {
    /// Outer diameter of the pipe in millimetres (`> 0`).
    pub outer_diameter_mm: f64,
    /// Pipe wall thickness in millimetres (`> 0` and `2 * wall_thickness_mm < outer_diameter_mm`).
    pub wall_thickness_mm: f64,
    /// Minimum permissible centerline bend radius in millimetres (`> outer_diameter_mm / 2`).
    pub min_bend_radius_mm: f64,
    /// Optional auto-fillet radius at sharp 3D polyline corners (defaults to `min_bend_radius_mm`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend_radius_mm: Option<f64>,
    /// Optional nominal pipe size label/dimension in millimetres (defaults to `outer_diameter_mm`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nominal_size_mm: Option<f64>,
    /// Optional material density in `g/cm^3` for BOM mass calculation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_density_g_cm3: Option<f64>,
}

impl PipeSpec {
    /// Construct a pipe specification with outer diameter, wall thickness, and minimum bend radius.
    pub fn new(outer_diameter_mm: f64, wall_thickness_mm: f64, min_bend_radius_mm: f64) -> Self {
        Self {
            outer_diameter_mm,
            wall_thickness_mm,
            min_bend_radius_mm,
            bend_radius_mm: None,
            nominal_size_mm: None,
            material_density_g_cm3: None,
        }
    }

    /// Effective nominal pipe size in millimetres.
    pub fn effective_nominal_size_mm(&self) -> f64 {
        self.nominal_size_mm.unwrap_or(self.outer_diameter_mm)
    }

    /// Effective corner auto-fillet radius in millimetres.
    pub fn effective_bend_radius_mm(&self) -> f64 {
        self.bend_radius_mm.unwrap_or(self.min_bend_radius_mm)
    }

    /// Inner bore diameter in millimetres.
    pub fn inner_diameter_mm(&self) -> f64 {
        self.outer_diameter_mm - 2.0 * self.wall_thickness_mm
    }

    /// Validate pipe dimensions, wall thickness, and bend radius invariants upfront.
    pub fn validate(&self) -> Result<(), String> {
        if !self.outer_diameter_mm.is_finite() || self.outer_diameter_mm <= 0.0 {
            return Err(format!(
                "pipe `outer_diameter_mm` must be finite and > 0, got {}",
                self.outer_diameter_mm
            ));
        }
        if !self.wall_thickness_mm.is_finite() || self.wall_thickness_mm <= 0.0 {
            return Err(format!(
                "pipe `wall_thickness_mm` must be finite and > 0, got {}",
                self.wall_thickness_mm
            ));
        }
        if 2.0 * self.wall_thickness_mm >= self.outer_diameter_mm {
            return Err(format!(
                "pipe wall thickness invalid: 2 * wall_thickness_mm ({}) >= outer_diameter_mm ({})",
                2.0 * self.wall_thickness_mm,
                self.outer_diameter_mm
            ));
        }
        if !self.min_bend_radius_mm.is_finite() || self.min_bend_radius_mm <= 0.0 {
            return Err(format!(
                "pipe `min_bend_radius_mm` must be finite and > 0, got {}",
                self.min_bend_radius_mm
            ));
        }
        let half_od = 0.5 * self.outer_diameter_mm;
        if self.min_bend_radius_mm <= half_od + 1e-6 {
            return Err(format!(
                "pipe `min_bend_radius_mm` ({}) must exceed outer radius ({half_od}) to prevent inner-wall fold",
                self.min_bend_radius_mm
            ));
        }
        if let Some(r) = self.bend_radius_mm {
            if !r.is_finite() || r <= 0.0 {
                return Err(format!(
                    "pipe `bend_radius_mm` must be finite and > 0, got {r}"
                ));
            }
            if r < self.min_bend_radius_mm - 1e-6 {
                return Err(format!(
                    "pipe `bend_radius_mm` ({r}) violates `min_bend_radius_mm` ({})",
                    self.min_bend_radius_mm
                ));
            }
        }
        if let Some(nom) = self.nominal_size_mm
            && (!nom.is_finite() || nom <= 0.0)
        {
            return Err(format!(
                "pipe `nominal_size_mm` must be finite and > 0, got {nom}"
            ));
        }
        if let Some(rho) = self.material_density_g_cm3
            && (!rho.is_finite() || rho <= 0.0)
        {
            return Err(format!(
                "pipe `material_density_g_cm3` must be finite and > 0, got {rho}"
            ));
        }
        Ok(())
    }
}

/// One insulated conductor wire inside a multi-conductor [`HarnessSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WireSpec {
    /// Unique wire identifier within the harness (e.g. `"W1"`, `"CAN_H"`).
    pub id: String,
    /// Insulated wire outer diameter in millimetres (`> 0`).
    pub outer_diameter_mm: f64,
    /// Optional conductor gauge label (e.g. `"18 AWG"`, `"1.5 mm2"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conductor_gauge: Option<String>,
    /// Optional insulation colour designation (e.g. `"red"`, `"black"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Optional extra cut-list strip/termination allowance in millimetres (`>= 0`, default `0.0`).
    #[serde(default)]
    pub strip_allowance_mm: f64,
}

impl WireSpec {
    /// Construct a wire specification with an ID and outer diameter in millimetres.
    pub fn new(id: impl Into<String>, outer_diameter_mm: f64) -> Self {
        Self {
            id: id.into(),
            outer_diameter_mm,
            conductor_gauge: None,
            color: None,
            strip_allowance_mm: 0.0,
        }
    }

    /// Set the cut-list strip/termination allowance in millimetres (`>= 0`).
    pub fn with_strip_allowance(mut self, strip_allowance_mm: f64) -> Self {
        self.strip_allowance_mm = strip_allowance_mm;
        self
    }

    /// Set the conductor gauge designation (e.g. `"18 AWG"`).
    pub fn with_gauge(mut self, conductor_gauge: impl Into<String>) -> Self {
        self.conductor_gauge = Some(conductor_gauge.into());
        self
    }

    /// Set the wire insulation color designation (e.g. `"red"`).
    pub fn with_color(mut self, color: impl Into<String>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Validate wire ID, diameter, and strip allowance.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("wire `id` must not be empty".to_owned());
        }
        if !self.outer_diameter_mm.is_finite() || self.outer_diameter_mm <= 0.0 {
            return Err(format!(
                "wire `{}` `outer_diameter_mm` must be finite and > 0, got {}",
                self.id, self.outer_diameter_mm
            ));
        }
        if !self.strip_allowance_mm.is_finite() || self.strip_allowance_mm < 0.0 {
            return Err(format!(
                "wire `{}` `strip_allowance_mm` must be finite and >= 0, got {}",
                self.id, self.strip_allowance_mm
            ));
        }
        Ok(())
    }
}

/// Multi-conductor wire harness routing specification driven by a `Sketch3D` centerline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HarnessSpec {
    /// Constituent insulated wires packed inside the harness bundle (must be non-empty).
    pub wires: Vec<WireSpec>,
    /// Outer protective sleeve/jacket wall thickness in millimetres (`>= 0`, default `0.0`).
    #[serde(default)]
    pub jacket_thickness_mm: f64,
    /// Minimum permissible centerline bend radius in millimetres (`> 0`).
    pub min_bend_radius_mm: f64,
    /// Optional auto-fillet radius at sharp 3D polyline corners (defaults to `min_bend_radius_mm`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend_radius_mm: Option<f64>,
    /// Optional effective bundle density in `g/cm^3` for BOM mass estimation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_density_g_cm3: Option<f64>,
}

impl HarnessSpec {
    /// Construct a wire harness specification with constituent wires, jacket thickness, and bend limit.
    pub fn new(wires: Vec<WireSpec>, jacket_thickness_mm: f64, min_bend_radius_mm: f64) -> Self {
        Self {
            wires,
            jacket_thickness_mm,
            min_bend_radius_mm,
            bend_radius_mm: None,
            material_density_g_cm3: None,
        }
    }

    /// Effective corner auto-fillet radius in millimetres.
    pub fn effective_bend_radius_mm(&self) -> f64 {
        self.bend_radius_mm.unwrap_or(self.min_bend_radius_mm)
    }

    /// Validate wire list uniqueness/bounds, jacket thickness, and bend radius.
    pub fn validate(&self) -> Result<(), String> {
        if self.wires.is_empty() {
            return Err("wire harness requires at least one wire in `wires`".to_owned());
        }
        let mut seen = BTreeSet::new();
        for w in &self.wires {
            w.validate()?;
            if !seen.insert(w.id.trim().to_owned()) {
                return Err(format!("duplicate wire id `{}` in harness", w.id));
            }
        }
        if !self.jacket_thickness_mm.is_finite() || self.jacket_thickness_mm < 0.0 {
            return Err(format!(
                "harness `jacket_thickness_mm` must be finite and >= 0, got {}",
                self.jacket_thickness_mm
            ));
        }
        if !self.min_bend_radius_mm.is_finite() || self.min_bend_radius_mm <= 0.0 {
            return Err(format!(
                "harness `min_bend_radius_mm` must be finite and > 0, got {}",
                self.min_bend_radius_mm
            ));
        }
        if let Some(r) = self.bend_radius_mm {
            if !r.is_finite() || r <= 0.0 {
                return Err(format!(
                    "harness `bend_radius_mm` must be finite and > 0, got {r}"
                ));
            }
            if r < self.min_bend_radius_mm - 1e-6 {
                return Err(format!(
                    "harness `bend_radius_mm` ({r}) violates `min_bend_radius_mm` ({})",
                    self.min_bend_radius_mm
                ));
            }
        }
        if let Some(rho) = self.material_density_g_cm3
            && (!rho.is_finite() || rho <= 0.0)
        {
            return Err(format!(
                "harness `material_density_g_cm3` must be finite and > 0, got {rho}"
            ));
        }
        Ok(())
    }
}

/// Parametric standard pipe fitting specification aligned to a 3D junction frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FittingSpec {
    /// Curved hollow pipe elbow with circular cross-section and bend angle in `(0, 180)`.
    Elbow {
        nominal_size_mm: f64,
        bend_radius_mm: f64,
        angle_deg: f64,
        /// Optional wall thickness (defaults to `0.15 * nominal_size_mm`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wall_thickness_mm: Option<f64>,
    },
    /// Equal or reducing 90° hollow pipe Tee joining a main run and perpendicular branch.
    Tee {
        main_size_mm: f64,
        branch_size_mm: f64,
        run_length_mm: f64,
        branch_length_mm: f64,
        /// Optional wall thickness (defaults to `0.15 * min(main_size_mm, branch_size_mm)`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wall_thickness_mm: Option<f64>,
    },
    /// Bolted circular pipe flange with central bore and equally spaced bolt holes.
    Flange {
        nominal_size_mm: f64,
        outer_diameter_mm: f64,
        thickness_mm: f64,
        bolt_count: usize,
        bolt_circle_diameter_mm: f64,
        bolt_hole_diameter_mm: f64,
    },
}

impl FittingSpec {
    /// Canonical fitting kind name (`"elbow"`, `"tee"`, `"flange"`).
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Elbow { .. } => "elbow",
            Self::Tee { .. } => "tee",
            Self::Flange { .. } => "flange",
        }
    }

    /// Primary nominal size in millimetres for BOM grouping.
    pub fn nominal_size_mm(&self) -> f64 {
        match *self {
            Self::Elbow {
                nominal_size_mm, ..
            }
            | Self::Flange {
                nominal_size_mm, ..
            } => nominal_size_mm,
            Self::Tee { main_size_mm, .. } => main_size_mm,
        }
    }

    /// Optional branch nominal size in millimetres (set for `Tee`).
    pub fn branch_size_mm(&self) -> Option<f64> {
        match *self {
            Self::Tee { branch_size_mm, .. } => Some(branch_size_mm),
            Self::Elbow { .. } | Self::Flange { .. } => None,
        }
    }

    /// Validate fitting dimensions upfront before B-Rep solid construction.
    pub fn validate(&self) -> Result<(), String> {
        match *self {
            Self::Elbow {
                nominal_size_mm,
                bend_radius_mm,
                angle_deg,
                wall_thickness_mm,
            } => {
                if !nominal_size_mm.is_finite() || nominal_size_mm <= 0.0 {
                    return Err(format!(
                        "elbow `nominal_size_mm` must be finite and > 0, got {nominal_size_mm}"
                    ));
                }
                let wall = wall_thickness_mm.unwrap_or(0.15 * nominal_size_mm);
                if !wall.is_finite() || wall <= 0.0 || 2.0 * wall >= nominal_size_mm {
                    return Err(format!(
                        "elbow `wall_thickness_mm` ({wall}) must be in (0, nominal_size_mm / 2)"
                    ));
                }
                if !bend_radius_mm.is_finite() || bend_radius_mm <= 0.5 * nominal_size_mm + 1e-6 {
                    return Err(format!(
                        "elbow `bend_radius_mm` ({bend_radius_mm}) must exceed nominal_size_mm / 2 ({})",
                        0.5 * nominal_size_mm
                    ));
                }
                if !angle_deg.is_finite() || angle_deg <= 0.0 || angle_deg >= 180.0 {
                    return Err(format!(
                        "elbow `angle_deg` ({angle_deg}) must be finite and strictly in (0, 180)"
                    ));
                }
                Ok(())
            }
            Self::Tee {
                main_size_mm,
                branch_size_mm,
                run_length_mm,
                branch_length_mm,
                wall_thickness_mm,
            } => {
                if !main_size_mm.is_finite() || main_size_mm <= 0.0 {
                    return Err(format!(
                        "tee `main_size_mm` must be finite and > 0, got {main_size_mm}"
                    ));
                }
                if !branch_size_mm.is_finite() || branch_size_mm <= 0.0 {
                    return Err(format!(
                        "tee `branch_size_mm` must be finite and > 0, got {branch_size_mm}"
                    ));
                }
                if branch_size_mm > main_size_mm + 1e-9 {
                    return Err(format!(
                        "tee `branch_size_mm` ({branch_size_mm}) cannot exceed `main_size_mm` ({main_size_mm})"
                    ));
                }
                let min_d = main_size_mm.min(branch_size_mm);
                let wall = wall_thickness_mm.unwrap_or(0.15 * min_d);
                if !wall.is_finite() || wall <= 0.0 || 2.0 * wall >= min_d {
                    return Err(format!(
                        "tee `wall_thickness_mm` ({wall}) must be in (0, min_diameter / 2)"
                    ));
                }
                if !run_length_mm.is_finite() || run_length_mm <= branch_size_mm {
                    return Err(format!(
                        "tee `run_length_mm` ({run_length_mm}) must exceed `branch_size_mm` ({branch_size_mm})"
                    ));
                }
                if !branch_length_mm.is_finite() || branch_length_mm <= 0.5 * main_size_mm {
                    return Err(format!(
                        "tee `branch_length_mm` ({branch_length_mm}) must exceed main_size_mm / 2 ({})",
                        0.5 * main_size_mm
                    ));
                }
                Ok(())
            }
            Self::Flange {
                nominal_size_mm,
                outer_diameter_mm,
                thickness_mm,
                bolt_count,
                bolt_circle_diameter_mm,
                bolt_hole_diameter_mm,
            } => {
                if !nominal_size_mm.is_finite() || nominal_size_mm <= 0.0 {
                    return Err(format!(
                        "flange `nominal_size_mm` must be finite and > 0, got {nominal_size_mm}"
                    ));
                }
                if !outer_diameter_mm.is_finite() || outer_diameter_mm <= nominal_size_mm {
                    return Err(format!(
                        "flange `outer_diameter_mm` ({outer_diameter_mm}) must exceed `nominal_size_mm` ({nominal_size_mm})"
                    ));
                }
                if !thickness_mm.is_finite() || thickness_mm <= 0.0 {
                    return Err(format!(
                        "flange `thickness_mm` must be finite and > 0, got {thickness_mm}"
                    ));
                }
                if bolt_count > 0 {
                    if !bolt_hole_diameter_mm.is_finite() || bolt_hole_diameter_mm <= 0.0 {
                        return Err(format!(
                            "flange `bolt_hole_diameter_mm` must be finite and > 0, got {bolt_hole_diameter_mm}"
                        ));
                    }
                    if !bolt_circle_diameter_mm.is_finite()
                        || bolt_circle_diameter_mm <= nominal_size_mm + bolt_hole_diameter_mm
                    {
                        return Err(format!(
                            "flange `bolt_circle_diameter_mm` ({bolt_circle_diameter_mm}) clears neither bore nor bolt hole"
                        ));
                    }
                    if bolt_circle_diameter_mm + bolt_hole_diameter_mm >= outer_diameter_mm {
                        return Err(format!(
                            "flange bolt holes exceed `outer_diameter_mm` ({outer_diameter_mm})"
                        ));
                    }
                    if bolt_count >= 2 {
                        let pitch = bolt_circle_diameter_mm
                            * (std::f64::consts::PI / bolt_count as f64).sin();
                        if pitch <= bolt_hole_diameter_mm + 1e-6 {
                            return Err(format!(
                                "flange {bolt_count} bolt holes of diameter {bolt_hole_diameter_mm} overlap on BCD {bolt_circle_diameter_mm}"
                            ));
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

/// Pipe-spool cut-list row inside [`RoutingBomReport`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PipeSpoolBomRow {
    pub route_id: String,
    pub sketch_3d_id: String,
    pub nominal_size_mm: f64,
    pub outer_diameter_mm: f64,
    pub wall_thickness_mm: f64,
    pub straight_length_mm: f64,
    pub bend_length_mm: f64,
    pub spline_length_mm: f64,
    pub total_length_mm: f64,
    pub bend_count: usize,
    pub min_measured_bend_radius_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
}

/// Aggregated standard fitting BOM row grouped by `(kind, nominal_size_mm, branch_size_mm)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FittingBomRow {
    pub kind: String,
    pub nominal_size_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_size_mm: Option<f64>,
    pub count: usize,
    pub feature_ids: Vec<String>,
}

/// Per-conductor wire cut-list entry inside [`HarnessBomRow`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WireCutListRow {
    pub wire_id: String,
    pub outer_diameter_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conductor_gauge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub centerline_length_mm: f64,
    pub strip_allowance_mm: f64,
    pub cut_length_mm: f64,
}

/// Wire-harness cut-list and bundle-sizing row inside [`RoutingBomReport`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HarnessBomRow {
    pub harness_id: String,
    pub sketch_3d_id: String,
    pub centerline_length_mm: f64,
    pub bundle_outer_diameter_mm: f64,
    pub jacket_thickness_mm: f64,
    pub wire_count: usize,
    pub wires: Vec<WireCutListRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
}

/// Pairwise interference finding reported by routing verification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutingClashEntry {
    pub a: String,
    pub b: String,
    pub overlap_volume_mm3: f64,
}

/// Minimum bend-radius compliance violation reported by routing verification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BendViolationEntry {
    pub route_id: String,
    pub segment_id: usize,
    pub measured_radius_mm: f64,
    pub min_bend_radius_mm: f64,
}

/// Complete read-only pipe-spool BOM, wire cut list, fitting rollup, and clash/bend report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutingBomReport {
    pub pipes: Vec<PipeSpoolBomRow>,
    pub fittings: Vec<FittingBomRow>,
    pub harnesses: Vec<HarnessBomRow>,
    pub total_pipe_length_mm: f64,
    pub total_wire_cut_length_mm: f64,
    pub total_fitting_count: usize,
    pub clashes: Vec<RoutingClashEntry>,
    pub bend_violations: Vec<BendViolationEntry>,
    pub passed: bool,
}
