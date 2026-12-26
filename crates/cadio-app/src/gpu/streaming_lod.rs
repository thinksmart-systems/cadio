//! GPU streaming LOD draw dispatch bridging [`crate::session::streaming_cache::StreamedFrame`]
//! to [`crate::gpu::instanced::InstancedMesh`].
//!
//! Keeps GPU upload strictly confined to frustum-visible occurrences and their LRU-resident
//! `(DefinitionId, LodTier)` meshes without growing `gpu/render.rs`.

use std::collections::BTreeMap;

use cadio_viewer::{CameraState, LodTier};

use crate::session::streaming_cache::StreamedFrame;

use super::Renderer;
use super::instanced::InstancedMesh;

/// Summary metrics for one frustum-culled, out-of-core streamed GPU LOD frame.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamingLodDrawReport {
    pub total_occurrences: usize,
    pub visible_occurrences: usize,
    pub culled_occurrences: usize,
    pub draw_batches: usize,
    pub lod_counts: BTreeMap<LodTier, usize>,
    pub resident_bytes: usize,
    pub peak_resident_bytes: usize,
    pub eager_expansion_bytes: usize,
    pub peak_resident_ratio: f64,
    pub gpu_shared_face_vertex_bytes: Option<usize>,
    pub gpu_instance_buffer_bytes: Option<usize>,
}

/// Summarize draw batch counts, LOD distribution, and memory ratios for a [`StreamedFrame`]
/// without requiring a live GPU adapter.
pub fn summarize_streamed_frame(frame: &StreamedFrame) -> StreamingLodDrawReport {
    let visible_occurrences = frame.visible_occurrences.len();
    let culled_occurrences = frame.total_occurrences.saturating_sub(visible_occurrences);
    let draw_batches = frame.scene.batches().len();
    let lod_counts = frame.scene.lod_histogram();

    StreamingLodDrawReport {
        total_occurrences: frame.total_occurrences,
        visible_occurrences,
        culled_occurrences,
        draw_batches,
        lod_counts,
        resident_bytes: frame.cache_stats.resident_bytes,
        peak_resident_bytes: frame.cache_stats.peak_resident_bytes,
        eager_expansion_bytes: frame.eager_expansion_bytes,
        peak_resident_ratio: frame.peak_resident_ratio,
        gpu_shared_face_vertex_bytes: None,
        gpu_instance_buffer_bytes: None,
    }
}

/// Upload a frustum-culled, LRU-streamed [`StreamedFrame`] to the GPU instanced renderer and
/// return both the [`InstancedMesh`] and [`StreamingLodDrawReport`].
pub fn upload_streamed_frame(
    renderer: &Renderer,
    frame: &StreamedFrame,
    camera: &CameraState,
) -> (InstancedMesh, StreamingLodDrawReport) {
    let gpu_mesh = renderer.upload_instanced(&frame.scene, camera);
    let mem = gpu_mesh.memory_report();
    let mut report = summarize_streamed_frame(frame);
    report.gpu_shared_face_vertex_bytes = Some(mem.shared_face_vertex_bytes);
    report.gpu_instance_buffer_bytes = Some(mem.instance_buffer_bytes);
    (gpu_mesh, report)
}
