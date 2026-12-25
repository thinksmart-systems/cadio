//! Transient viewport stress-heatmap overlay state derived from `observe.stress_estimate`.
//!
//! Display-only view state (like `clash_highlight`): never mutates document revision, undo stack,
//! or persisted document program, and automatically invalidates if the document revision moves on.

use cadio_kernel::FeaResult;

/// One world-space exterior surface vertex carrying nodal von Mises stress for heatmap shading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StressHeatmapVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub von_mises_mpa: f64,
}

/// Cached display-only FEA stress heatmap overlay for a single evaluated solid body.
#[derive(Clone, Debug, PartialEq)]
pub struct StressHeatmapOverlay {
    pub generation: u64,
    pub body_id: String,
    pub document_revision: u64,
    pub early_warning_only: bool,
    pub disclaimer: String,
    pub peak_von_mises_mpa: f64,
    pub max_displacement_mm: f64,
    pub safety_factor: f64,
    pub vertices: Vec<StressHeatmapVertex>,
    pub triangles: Vec<[usize; 3]>,
}

impl StressHeatmapOverlay {
    /// Convert a kernel [`FeaResult`] (in mm) into a display-only overlay in document world units.
    pub fn from_fea_result(
        generation: u64,
        body_id: String,
        document_revision: u64,
        mm_per_unit: f64,
        result: &FeaResult,
    ) -> Self {
        let inv_scale = if mm_per_unit.is_finite() && mm_per_unit > 0.0 {
            1.0 / mm_per_unit
        } else {
            1.0
        };
        let vertices = result
            .surface_vertices
            .iter()
            .map(|sv| StressHeatmapVertex {
                position: [
                    (sv.position.x * inv_scale) as f32,
                    (sv.position.y * inv_scale) as f32,
                    (sv.position.z * inv_scale) as f32,
                ],
                normal: [sv.normal.x as f32, sv.normal.y as f32, sv.normal.z as f32],
                von_mises_mpa: sv.von_mises_mpa,
            })
            .collect();
        Self {
            generation,
            body_id,
            document_revision,
            early_warning_only: result.early_warning_only,
            disclaimer: result.disclaimer.clone(),
            peak_von_mises_mpa: result.peak_von_mises_mpa,
            max_displacement_mm: result.max_displacement_mm,
            safety_factor: result.safety_factor,
            vertices,
            triangles: result.surface_triangles.clone(),
        }
    }
}

impl super::ViewState {
    /// Active FEA stress heatmap overlay if it still matches `document_revision`.
    pub fn active_stress_heatmap(
        &self,
        document_revision: u64,
    ) -> Option<&std::sync::Arc<StressHeatmapOverlay>> {
        self.stress_heatmap
            .as_ref()
            .filter(|o| o.document_revision == document_revision)
    }

    pub fn next_stress_heatmap_generation(&self) -> u64 {
        self.next_stress_heatmap_generation
    }

    /// Set or clear the display-only FEA stress heatmap overlay without mutating document state.
    pub fn set_stress_heatmap(&mut self, overlay: Option<std::sync::Arc<StressHeatmapOverlay>>) {
        self.stress_heatmap = overlay;
        self.next_stress_heatmap_generation =
            self.next_stress_heatmap_generation.wrapping_add(1).max(1);
    }
}
