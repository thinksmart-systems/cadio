//! Opt-in diagnostics for a single private benchmark window. A GPU fence never
//! implies that the compositor displayed that texture.
mod marker;

use super::{GpuFrame, Snapshot};
use crate::gpu::pathtrace::StudioPathTracer;
use serde_json::{Value, json};
use std::{
    io::Write,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

static INPUT: AtomicU64 = AtomicU64::new(0);
static ACCEPTED: AtomicU64 = AtomicU64::new(0);
static FRAME: AtomicU64 = AtomicU64::new(0);

pub(in crate::shell_nsh) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("CADIO_GLINT_TRACE").as_deref() == Ok("1"))
}

pub(super) fn event(kind: &str, fields: impl FnOnce() -> Value) {
    if enabled() {
        #[cfg(target_os = "macos")]
        let ns = nsh_gpu::host_ns();
        #[cfg(not(target_os = "macos"))]
        let ns = {
            use crate::time::Instant;
            static START: OnceLock<Instant> = OnceLock::new();
            START.get_or_init(Instant::now).elapsed().as_nanos()
        };
        let mut row = fields();
        row["ns"] = json!(ns);
        row["event"] = json!(kind);
        // Serialize before writing so shutdown cannot cut through formatting a row.
        let line = format!("CADIO_GLINT {row}\n");
        let _ = std::io::stderr().lock().write_all(line.as_bytes());
    }
}

pub(in crate::shell_nsh) fn input(command: &str) -> Option<u64> {
    if !enabled()
        || !matches!(
            command,
            "view.orbit" | "doc.set_parameter" | "view.section" | "doc.set_hidden"
        )
    {
        return None;
    }
    let seq = INPUT.fetch_add(1, Relaxed) + 1;
    event("input", || json!({"seq":seq, "command":command}));
    Some(seq)
}

pub(in crate::shell_nsh) fn applied(seq: u64, ok: bool, revision: u64) {
    if ok {
        ACCEPTED.store(seq, Relaxed);
    }
    event("result", || json!({"seq":seq,"ok":ok,"revision":revision}));
}

pub(super) fn input_sequence() -> u64 {
    ACCEPTED.load(Relaxed)
}

pub(super) fn pose(s: &Snapshot) -> Value {
    let c = &s.view.camera;
    let p = c.target();
    json!({
        "seq":s.trace_input, "tab":s.view.tab, "pose":s.epoch, "scene":s.rt_scene_rev,
        "materials":s.rt_material_rev, "paint":s.paint_revision, "plane":s.view.plane,
        "camera":{"target":[p.x,p.y,p.z],"distance":c.distance(),"yaw":c.yaw(),
                  "pitch":c.pitch(),"z_up":c.z_up(),"projection":format!("{:?}",c.projection())}
    })
}

pub(super) fn stats(tracer: &StudioPathTracer) -> Value {
    let builds = tracer.hw_instancing_stats().map(|stats| {
        json!({"blas":stats.blas_build_count,"tlas":stats.tlas_update_count,
               "instances":stats.instance_count,"unique_bytes":stats.unique_buffer_bytes, "resident":stats.resident})
    });
    json!({"backend":tracer.backend_name(),"acceleration":builds,
        "raw_spp":tracer.sample_count(),"surface_frames":tracer.svgf_history_frames(),
        "filtered_frames":tracer.filtered_history_frames(),"di_enabled":tracer.restir_di_enabled()})
}

pub(super) fn encoded(frame: &mut GpuFrame<'_>, source: impl FnOnce() -> Value) -> u64 {
    if !enabled() {
        return 0;
    }
    let id = FRAME.fetch_add(1, Relaxed) + 1;
    marker::draw(frame, id);
    event("encode", || {
        let adapter = frame.device().adapter_info();
        json!({"frame":id,"host_ns":frame.time().as_nanos(),"adapter":adapter.name,
               "api":format!("{:?}",adapter.backend),"driver":adapter.driver_info,"drawable":[frame.width(),frame.height()],"scale":frame.scale(),
               "host_readback":frame.readback(),"debug":cfg!(debug_assertions),"source":source()})
    });
    #[cfg(target_os = "macos")]
    frame.on_presented(Box::new(move |window, drawable_id, display_ns| {
        event("native_present", || {
            json!({
                "frame":id, "window":window, "drawable_id":drawable_id, "display_ns":display_ns
            })
        });
    }));
    frame.on_gpu_done(move || event("gpu_done", || json!({"frame":id})));
    id
}
