//! GPU pass boundary timestamps. A busy readback slot skips profiling, never a render.
use super::StudioPathTracer;
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const QUERIES: u32 = 32;
const SIZE: u64 = QUERIES as u64 * 8;
type Labels = Vec<&'static str>;

#[derive(Default)]
pub(in crate::gpu) struct Timing {
    resources: Option<Resources>,
    recording: bool,
    labels: RefCell<Labels>,
}

struct Resources {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    busy: Arc<AtomicBool>,
}

// A discarded encoder drops its map callback without ever invoking it.
struct ReadSlot(Arc<AtomicBool>);

impl Drop for ReadSlot {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Resources {
    fn new(device: &wgpu::Device) -> Self {
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Glint pass timestamps"),
                size: SIZE,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Glint passes"),
                ty: wgpu::QueryType::Timestamp,
                count: QUERIES,
            }),
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            read: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            busy: Arc::default(),
        }
    }
}

impl Timing {
    pub(in crate::gpu) fn pass(
        &self,
        name: &'static str,
    ) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        if !self.recording {
            return None;
        }
        let mut labels = self.labels.borrow_mut();
        let i = labels.len() as u32 * 2;
        if i >= QUERIES {
            return None;
        }
        labels.push(name);
        Some(wgpu::ComputePassTimestampWrites {
            query_set: &self.resources.as_ref()?.queries,
            beginning_of_pass_write_index: Some(i),
            end_of_pass_write_index: Some(i + 1),
        })
    }
    pub(super) fn composition(&self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.pass("composition")
            .map(|pass| wgpu::RenderPassTimestampWrites {
                query_set: pass.query_set,
                beginning_of_pass_write_index: pass.beginning_of_pass_write_index,
                end_of_pass_write_index: pass.end_of_pass_write_index,
            })
    }
}

impl StudioPathTracer {
    /// Begin optional pass timing for one frame on a timestamp-capable device.
    pub fn start_timing(&mut self) {
        if !self
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return;
        }
        let t = &mut self.timing;
        let resources = t
            .resources
            .get_or_insert_with(|| Resources::new(&self.device));
        t.recording = !resources.busy.load(Ordering::Acquire);
        t.labels.get_mut().clear();
    }

    /// Resolve the current frame on the same encoder. The callback receives
    /// elapsed GPU nanoseconds and per-pass durations after a successful map.
    pub fn finish_timing(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        complete: impl FnOnce(u64, Vec<(&'static str, u64)>) + Send + 'static,
    ) {
        let t = &mut self.timing;
        if !std::mem::take(&mut t.recording) {
            return;
        }
        let Some(r) = &t.resources else { return };
        let labels = t.labels.take();
        let count = labels.len() as u32 * 2;
        if count == 0 {
            return;
        }
        let size = u64::from(count) * 8;
        encoder.resolve_query_set(&r.queries, 0..count, &r.resolve, 0);
        encoder.copy_buffer_to_buffer(&r.resolve, 0, &r.read, 0, size);
        let period = self.queue.get_timestamp_period();
        let read = r.read.clone();
        let slot = ReadSlot(Arc::clone(&r.busy));
        r.busy.store(true, Ordering::Release);
        encoder.map_buffer_on_submit(&r.read, wgpu::MapMode::Read, ..size, move |result| {
            let sample = if result.is_ok() {
                let sample = read
                    .slice(..size)
                    .get_mapped_range()
                    .ok()
                    .and_then(|data| decode(&data, labels, period));
                read.unmap();
                sample
            } else {
                None
            };
            drop(slot);
            if let Some((total, stages)) = sample {
                complete(total, stages);
            }
        });
    }
}

type Measurement = (u64, Vec<(&'static str, u64)>);
fn decode(data: &[u8], labels: Labels, period: f32) -> Option<Measurement> {
    let ticks: &[u64] = bytemuck::try_cast_slice(data).ok()?;
    if ticks.len() != 2 * labels.len()
        || ticks.contains(&u64::MAX)
        || !(period.is_finite() && period > 0.)
    {
        return None;
    }
    let ns = |n: u64| (n as f64 * f64::from(period)).round() as u64;
    let stages = labels
        .into_iter()
        .zip(ticks.as_chunks::<2>().0)
        .map(|(label, t)| Some((label, ns(t[1].checked_sub(t[0])?))))
        .collect::<Option<Vec<_>>>()?;
    let total = ns(ticks.last()?.checked_sub(*ticks.first()?)?);
    (total > 0 && total < 10_000_000_000).then_some((total, stages))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_pass_boundaries_including_gaps_and_rejects_invalid_ticks() {
        let data = [5_u64, 15, 40, 45];
        let (total, stages) =
            decode(bytemuck::cast_slice(&data), vec!["trace", "filter"], 2.).unwrap();
        assert_eq!((total, stages), (80, vec![("trace", 20), ("filter", 10)]));
        let failed = [5_u64, 10, u64::MAX, u64::MAX, 30, 40];
        assert!(decode(bytemuck::cast_slice(&failed), vec!["a", "b", "c"], 1.).is_none());
        for ticks in [[7_u64, 6], [0, 0], [0, u64::MAX]] {
            assert!(decode(bytemuck::cast_slice(&ticks), vec!["trace"], 1.).is_none());
        }
    }
}
