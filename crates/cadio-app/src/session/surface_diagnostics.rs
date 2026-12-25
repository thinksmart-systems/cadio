//! Transient display-only viewport surface quality diagnostic state:
//! - Real-time Zebra reflection-stripe configuration (`view.zebra`)
//! - Exact `SurfaceEval`-backed Curvature Comb configuration & revision-keyed cache (`view.curvature_comb`)
//!
//! Mirrors `stress_overlay.rs`: strictly display-only (`ViewState`), never mutates `Document`,
//! `revision`, or undo history, and automatically invalidates/rebuilds comb buffers when the
//! document revision changes.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::Arc;

use cadio_kernel::curvature_comb::{CurvatureCombOptions, CurvatureMetric, sample_body_comb};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::CommandError;

/// Minimum allowed Zebra reflection stripe count.
pub const ZEBRA_MIN_STRIPES: u32 = 1;
/// Maximum allowed Zebra reflection stripe count.
pub const ZEBRA_MAX_STRIPES: u32 = 128;
/// Default Zebra reflection stripe count.
pub const ZEBRA_DEFAULT_STRIPES: u32 = 16;

/// Minimum allowed curvature comb samples per curve/iso-line.
pub const COMB_MIN_SAMPLES: usize = 2;
/// Maximum allowed curvature comb samples per curve/iso-line.
pub const COMB_MAX_SAMPLES: usize = 256;
/// Default curvature comb samples per curve/iso-line.
pub const COMB_DEFAULT_SAMPLES: usize = 24;
/// Minimum allowed isoparametric curves per direction on a face.
pub const COMB_MIN_ISO_CURVES: usize = 1;
/// Maximum allowed isoparametric curves per direction on a face.
pub const COMB_MAX_ISO_CURVES: usize = 32;
/// Default isoparametric curves per direction on a face.
pub const COMB_DEFAULT_ISO_CURVES: usize = 4;
/// Default curvature comb quill scale.
pub const COMB_DEFAULT_SCALE: f64 = 10.0;

/// Reference reflection frame for real-time Zebra stripe shading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ZebraAxis {
    /// Stripes locked to the active camera view frame.
    #[default]
    View,
    /// Stripes locked to world X axis.
    X,
    /// Stripes locked to world Y axis.
    Y,
    /// Stripes locked to world Z axis.
    Z,
}

impl ZebraAxis {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "view" | "camera" => Some(Self::View),
            "x" | "world_x" => Some(Self::X),
            "y" | "world_y" => Some(Self::Y),
            "z" | "world_z" => Some(Self::Z),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::View => Self::X,
            Self::X => Self::Y,
            Self::Y => Self::Z,
            Self::Z => Self::View,
        }
    }
}

/// Display-only real-time Zebra reflection-stripe configuration stored on [`super::ViewState`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZebraConfig {
    pub enabled: bool,
    pub stripe_count: u32,
    pub orientation_deg: f32,
    pub axis: ZebraAxis,
}

impl Default for ZebraConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            stripe_count: ZEBRA_DEFAULT_STRIPES,
            orientation_deg: 0.0,
            axis: ZebraAxis::View,
        }
    }
}

impl ZebraConfig {
    /// Validate stripe count and orientation angle before applying to viewport state.
    pub fn validate(&self) -> Result<(), String> {
        if self.stripe_count < ZEBRA_MIN_STRIPES || self.stripe_count > ZEBRA_MAX_STRIPES {
            return Err(format!(
                "zebra `stripe_count` must be within {ZEBRA_MIN_STRIPES}..={ZEBRA_MAX_STRIPES}, got {}",
                self.stripe_count
            ));
        }
        if !self.orientation_deg.is_finite() {
            return Err(format!(
                "zebra `orientation_deg` must be finite, got {}",
                self.orientation_deg
            ));
        }
        Ok(())
    }
}

/// Curvature quantity visualized by the 3D Curvature Comb overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CurvatureCombMetric {
    Gaussian,
    #[default]
    Mean,
    PrincipalMax,
    PrincipalMin,
    Edge,
}

impl CurvatureCombMetric {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gaussian => "gaussian",
            Self::Mean => "mean",
            Self::PrincipalMax => "principal_max",
            Self::PrincipalMin => "principal_min",
            Self::Edge => "edge",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gaussian => "Gaussian (K)",
            Self::Mean => "Mean (H)",
            Self::PrincipalMax => "Principal k1",
            Self::PrincipalMin => "Principal k2",
            Self::Edge => "Edges (κ)",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "gaussian" => Some(Self::Gaussian),
            "mean" => Some(Self::Mean),
            "principal_max" | "principal-max" | "k1" => Some(Self::PrincipalMax),
            "principal_min" | "principal-min" | "k2" => Some(Self::PrincipalMin),
            "edge" | "edges" => Some(Self::Edge),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Mean => Self::Gaussian,
            Self::Gaussian => Self::PrincipalMax,
            Self::PrincipalMax => Self::PrincipalMin,
            Self::PrincipalMin => Self::Edge,
            Self::Edge => Self::Mean,
        }
    }

    pub fn is_edge(self) -> bool {
        matches!(self, Self::Edge)
    }

    pub fn to_kernel_metric(self) -> CurvatureMetric {
        match self {
            Self::Gaussian => CurvatureMetric::Gaussian,
            Self::Mean | Self::Edge => CurvatureMetric::Mean,
            Self::PrincipalMax => CurvatureMetric::PrincipalMax,
            Self::PrincipalMin => CurvatureMetric::PrincipalMin,
        }
    }
}

/// Display-only Curvature Comb configuration stored on [`super::ViewState`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurvatureCombConfig {
    pub enabled: bool,
    pub metric: CurvatureCombMetric,
    pub scale: f64,
    pub samples: usize,
    pub iso_curves: usize,
    /// Optional list of feature/body IDs to restrict evaluation; empty evaluates all visible bodies.
    #[serde(default)]
    pub entities: Vec<String>,
}

impl Default for CurvatureCombConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            metric: CurvatureCombMetric::Mean,
            scale: COMB_DEFAULT_SCALE,
            samples: COMB_DEFAULT_SAMPLES,
            iso_curves: COMB_DEFAULT_ISO_CURVES,
            entities: Vec::new(),
        }
    }
}

impl CurvatureCombConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !self.scale.is_finite() || !(self.scale as f32).is_finite() || self.scale <= 0.0 {
            return Err(format!(
                "curvature comb `scale` must be positive and finite, got {}",
                self.scale
            ));
        }
        if self.samples < COMB_MIN_SAMPLES || self.samples > COMB_MAX_SAMPLES {
            return Err(format!(
                "curvature comb `samples` must be within {COMB_MIN_SAMPLES}..={COMB_MAX_SAMPLES}, got {}",
                self.samples
            ));
        }
        if self.iso_curves < COMB_MIN_ISO_CURVES || self.iso_curves > COMB_MAX_ISO_CURVES {
            return Err(format!(
                "curvature comb `iso_curves` must be within {COMB_MIN_ISO_CURVES}..={COMB_MAX_ISO_CURVES}, got {}",
                self.iso_curves
            ));
        }
        Ok(())
    }
}

/// One GPU-ready world-space curvature comb quill sample (`base -> tip`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurvatureCombSamplePoint {
    pub base: [f32; 3],
    pub tip: [f32; 3],
    pub curvature: f64,
}

impl CurvatureCombSamplePoint {
    /// Euclidean length of this quill in world units.
    pub fn length(&self) -> f32 {
        let dx = self.tip[0] - self.base[0];
        let dy = self.tip[1] - self.base[1];
        let dz = self.tip[2] - self.base[2];
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
}

/// One contiguous strand of curvature comb samples on a single placed body face or edge.
#[derive(Clone, Debug, PartialEq)]
pub struct CurvatureCombStrandOverlay {
    pub body_id: String,
    pub entity_id: u64,
    pub is_edge: bool,
    pub samples: Vec<CurvatureCombSamplePoint>,
}

/// Cached display-only 3D Curvature Comb overlay keyed by `(generation, document_revision)`.
#[derive(Clone, Debug, PartialEq)]
pub struct CurvatureCombOverlay {
    pub generation: u64,
    pub document_revision: u64,
    pub metric: CurvatureCombMetric,
    pub scale: f64,
    pub samples: usize,
    pub iso_curves: usize,
    pub strands: Vec<CurvatureCombStrandOverlay>,
    pub quill_count: usize,
    pub non_zero_quill_count: usize,
    pub skipped_singularities: usize,
    pub min_curvature: f64,
    pub max_curvature: f64,
}

/// Compact display-only container stored inside [`super::ViewState`].
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SurfaceDiagnosticsState {
    pub(super) zebra: ZebraConfig,
    pub(super) comb_config: CurvatureCombConfig,
    pub(super) comb_overlay: RefCell<Option<Arc<CurvatureCombOverlay>>>,
    pub(super) next_comb_generation: Cell<u64>,
}

impl Default for SurfaceDiagnosticsState {
    fn default() -> Self {
        Self {
            zebra: ZebraConfig::default(),
            comb_config: CurvatureCombConfig::default(),
            comb_overlay: RefCell::new(None),
            next_comb_generation: Cell::new(1),
        }
    }
}

impl SurfaceDiagnosticsState {
    pub(super) fn reset(&mut self) {
        self.zebra = ZebraConfig::default();
        self.comb_config = CurvatureCombConfig::default();
        *self.comb_overlay.borrow_mut() = None;
        self.bump_comb_generation();
    }

    pub(super) fn bump_comb_generation(&self) -> u64 {
        let current = self.next_comb_generation.get();
        let next = current.wrapping_add(1).max(1);
        self.next_comb_generation.set(next);
        current
    }
}

impl super::ViewState {
    /// Current display-only Zebra reflection-stripe configuration.
    pub fn zebra(&self) -> ZebraConfig {
        self.surface_diagnostics.zebra
    }

    /// Update display-only Zebra reflection-stripe configuration without mutating document state.
    pub fn set_zebra(&mut self, config: ZebraConfig) -> Result<(), String> {
        config.validate()?;
        self.surface_diagnostics.zebra = config;
        Ok(())
    }

    /// Current display-only Curvature Comb configuration.
    pub fn curvature_comb_config(&self) -> &CurvatureCombConfig {
        &self.surface_diagnostics.comb_config
    }

    /// Cached Curvature Comb overlay if enabled and still matching `document_revision`.
    pub fn active_curvature_comb(
        &self,
        document_revision: u64,
    ) -> Option<Arc<CurvatureCombOverlay>> {
        if !self.surface_diagnostics.comb_config.enabled {
            return None;
        }
        self.surface_diagnostics
            .comb_overlay
            .borrow()
            .as_ref()
            .filter(|o| o.document_revision == document_revision)
            .cloned()
    }

    /// Update display-only Curvature Comb configuration and cached overlay atomically.
    pub fn set_curvature_comb(
        &mut self,
        config: CurvatureCombConfig,
        overlay: Option<Arc<CurvatureCombOverlay>>,
    ) {
        self.surface_diagnostics.comb_config = config;
        *self.surface_diagnostics.comb_overlay.borrow_mut() = overlay;
    }
}

impl super::Session {
    /// Evaluate exact `SurfaceEval` / `evaluate_curve_d2` curvature comb overlays for `config`
    /// in world coordinates without mutating document revision or undo state.
    pub fn evaluate_curvature_comb_for(
        &self,
        config: &CurvatureCombConfig,
        strict_entities: bool,
    ) -> Result<CurvatureCombOverlay, CommandError> {
        config.validate().map_err(CommandError::Refused)?;

        let placed = self.visible_placements().map_err(CommandError::Refused)?;

        let filter: Option<BTreeSet<&str>> = if config.entities.is_empty() {
            None
        } else {
            let mut set = BTreeSet::new();
            for raw in &config.entities {
                let id = raw.trim();
                if id.is_empty() {
                    if strict_entities {
                        return Err(CommandError::Refused(
                            "curvature comb `entities` must not contain empty entity IDs"
                                .to_owned(),
                        ));
                    }
                    continue;
                }
                if strict_entities && !placed.iter().any(|pb| pb.feature.id == id) {
                    return Err(CommandError::Refused(format!(
                        "curvature comb entity `{id}` is not an active visible body"
                    )));
                }
                set.insert(id);
            }
            Some(set)
        };

        let kernel_opts = CurvatureCombOptions {
            metric: config.metric.to_kernel_metric(),
            samples: config.samples,
            iso_curves: config.iso_curves,
            scale: config.scale,
            include_faces: !config.metric.is_edge(),
            include_edges: config.metric.is_edge(),
        };

        let mut strands = Vec::new();
        let mut quill_count = 0usize;
        let mut non_zero_quill_count = 0usize;
        let mut skipped_singularities = 0usize;
        let mut min_curvature = f64::INFINITY;
        let mut max_curvature = f64::NEG_INFINITY;

        for pb in &placed {
            if let Some(ref allowed) = filter
                && !allowed.contains(pb.feature.id.as_str())
            {
                continue;
            }
            let world_body = pb.placement.apply_body(pb.body);
            let comb = sample_body_comb(world_body.as_ref(), &kernel_opts, None)
                .map_err(|err| CommandError::Refused(err.to_string()))?;
            skipped_singularities += comb.skipped_singularities;
            for strand in comb.strands {
                let mut samples = Vec::with_capacity(strand.samples.len());
                for sample in strand.samples {
                    if sample.curvature < min_curvature {
                        min_curvature = sample.curvature;
                    }
                    if sample.curvature > max_curvature {
                        max_curvature = sample.curvature;
                    }
                    let pt = CurvatureCombSamplePoint {
                        base: [
                            sample.point.x as f32,
                            sample.point.y as f32,
                            sample.point.z as f32,
                        ],
                        tip: [
                            sample.quill_end.x as f32,
                            sample.quill_end.y as f32,
                            sample.quill_end.z as f32,
                        ],
                        curvature: sample.curvature,
                    };
                    quill_count += 1;
                    if pt.length() > 1e-6 {
                        non_zero_quill_count += 1;
                    }
                    samples.push(pt);
                }
                if !samples.is_empty() {
                    strands.push(CurvatureCombStrandOverlay {
                        body_id: pb.feature.id.clone(),
                        entity_id: strand.entity_id.value(),
                        is_edge: strand.kind == cadio_kernel::CombStrandKind::Edge,
                        samples,
                    });
                }
            }
        }

        if !min_curvature.is_finite() || !max_curvature.is_finite() {
            min_curvature = 0.0;
            max_curvature = 0.0;
        }

        let generation = self.view.surface_diagnostics.bump_comb_generation();
        Ok(CurvatureCombOverlay {
            generation,
            document_revision: self.revision(),
            metric: config.metric,
            scale: config.scale,
            samples: config.samples,
            iso_curves: config.iso_curves,
            strands,
            quill_count,
            non_zero_quill_count,
            skipped_singularities,
            min_curvature,
            max_curvature,
        })
    }

    /// Return the current revision-synchronized Curvature Comb overlay if enabled.
    ///
    /// Automatically invalidates and re-evaluates exact `SurfaceEval` comb strands whenever the
    /// document revision advances, without mutating `revision` or undo history.
    pub fn resolve_curvature_comb(&self) -> Option<Arc<CurvatureCombOverlay>> {
        if !self.view.surface_diagnostics.comb_config.enabled {
            return None;
        }
        let rev = self.revision();
        if let Some(cached) = self.view.active_curvature_comb(rev) {
            return Some(cached);
        }
        let fresh = self
            .evaluate_curvature_comb_for(&self.view.surface_diagnostics.comb_config, false)
            .ok()?;
        let arc = Arc::new(fresh);
        *self.view.surface_diagnostics.comb_overlay.borrow_mut() = Some(arc.clone());
        Some(arc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Registry, Session, UiSnapshot, builtin};
    use serde_json::json;

    #[test]
    fn display_only_commands_preserve_revision_undo_and_refuse_invalid_params() {
        let registry = Registry::new(builtin());
        let ui = UiSnapshot::default();
        let mut session = Session::new();
        let cyl_id = registry
            .call(
                "doc.create_cylinder",
                json!({ "radius": 10.0, "height": 20.0 }),
                &mut session,
                &ui,
            )
            .expect("create cylinder")
            .result["id"]
            .as_str()
            .expect("cylinder id")
            .to_owned();

        let rev0 = session.revision();
        let undo0 = session.undo_depth();

        // Zebra toggle & tuning leave document revision and undo stack untouched.
        registry
            .call(
                "view.zebra",
                json!({ "enabled": true, "stripe_count": 20, "orientation_deg": 30.0, "axis": "y" }),
                &mut session,
                &ui,
            )
            .expect("enable zebra");
        assert_eq!(session.revision(), rev0);
        assert_eq!(session.undo_depth(), undo0);
        let prev_zebra = session.view().zebra();
        assert!(prev_zebra.enabled);
        assert_eq!(prev_zebra.stripe_count, 20);
        assert_eq!(prev_zebra.axis, ZebraAxis::Y);

        // Out-of-range zebra inputs refuse explicitly without mutating settings or revision.
        for bad in [
            json!({ "stripe_count": 0 }),
            json!({ "stripe_count": 256 }),
            json!({ "orientation_deg": 1.0e40 }),
            json!({ "axis": "diagonal" }),
        ] {
            let err = registry
                .call("view.zebra", bad, &mut session, &ui)
                .expect_err("invalid zebra params must refuse");
            assert!(matches!(err, CommandError::Refused(_)), "unexpected {err}");
            assert_eq!(session.view().zebra(), prev_zebra);
            assert_eq!(session.revision(), rev0);
        }

        // Curvature comb enables with zero revision/undo change and invalidates on edit.
        registry
            .call(
                "view.curvature_comb",
                json!({ "enabled": true, "metric": "mean", "scale": 10.0, "samples": 24 }),
                &mut session,
                &ui,
            )
            .expect("enable comb");
        assert_eq!(session.revision(), rev0);
        assert_eq!(session.undo_depth(), undo0);
        let prev_comb = session.view().curvature_comb_config().clone();
        let ov0 = session.resolve_curvature_comb().expect("comb overlay");
        assert_eq!(ov0.document_revision, rev0);
        assert!(ov0.non_zero_quill_count > 0);

        // Out-of-range curvature comb inputs refuse without mutating prior state.
        for bad in [
            json!({ "scale": 0.0 }),
            json!({ "scale": -2.0 }),
            json!({ "samples": 1 }),
            json!({ "metric": "torsion" }),
            json!({ "entity": "does-not-exist" }),
        ] {
            let err = registry
                .call("view.curvature_comb", bad, &mut session, &ui)
                .expect_err("invalid comb params must refuse");
            assert!(matches!(err, CommandError::Refused(_)), "unexpected {err}");
            assert_eq!(session.view().curvature_comb_config(), &prev_comb);
            assert_eq!(session.revision(), rev0);
        }

        // Geometry edit invalidates cached overlay and auto-refreshes on resolve.
        registry
            .call(
                "doc.set_params",
                json!({ "id": cyl_id, "params": { "radius": 5.0 } }),
                &mut session,
                &ui,
            )
            .expect("edit radius");
        let rev1 = session.revision();
        assert!(rev1 > rev0);
        assert!(session.view().active_curvature_comb(rev1).is_none());
        let ov1 = session.resolve_curvature_comb().expect("refreshed comb");
        assert_eq!(ov1.document_revision, rev1);
        assert!(ov1.generation > ov0.generation);
        assert_eq!(session.revision(), rev1);
    }
}
