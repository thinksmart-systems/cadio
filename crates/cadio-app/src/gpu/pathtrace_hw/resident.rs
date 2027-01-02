//! Packed mesh streams. Queue writes and GPU copies are disjoint and ordered before the
//! BLAS build. wgpu retains the old resources until their last submission retires.
use super::*;

pub(super) fn geometry_buffers(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    data: &InstancedSceneData,
    old: Option<&HardwareScene>,
    stats: &mut ResidentStats,
) -> [wgpu::Buffer; 3] {
    let inputs: [(&[u8], u64, wgpu::BufferUsages); 3] = [
        (
            bytemuck::cast_slice(&data.vertices),
            36,
            wgpu::BufferUsages::BLAS_INPUT,
        ),
        (
            bytemuck::cast_slice(&data.tri_geom),
            size_of::<GpuTriGeom>() as u64,
            wgpu::BufferUsages::STORAGE,
        ),
        (
            bytemuck::cast_slice(&data.tri_shade),
            size_of::<GpuTriShade>() as u64,
            wgpu::BufferUsages::STORAGE,
        ),
    ];
    let previous = old.map(|p| [&p.vertices, &p.tri_geom, &p.tri_shade]);
    let aligned = old.is_some_and(|p| {
        p.unique_triangle_count == data.unique_triangle_count
            && data
                .definitions
                .iter()
                .zip(&data.uploads)
                .all(|(d, upload)| {
                    upload.is_some()
                        || p.definitions[p.def_id_to_slot[&d.definition_id]]
                            .range
                            .tri_offset
                            == d.tri_offset
                })
    });
    let buffers: [_; 3] = std::array::from_fn(|i| {
        let (_, stride, usage) = inputs[i];
        let size = stride * u64::from(data.unique_triangle_count);
        if let Some(source) = previous
            && aligned
        {
            return source[i].clone();
        }
        stats.allocations += 1;
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadio rt resident geometry"),
            size,
            usage: usage | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    });
    if data.uploads.iter().all(Option::is_some) {
        for (buffer, (bytes, _, _)) in buffers.iter().zip(inputs) {
            queue.write_buffer(buffer, 0, bytes);
            stats.geometry_upload_bytes += bytes.len() as u64;
        }
        stats.tessellated_definitions += data.definitions.len() as u64;
        return buffers;
    }
    for (d, upload) in data.definitions.iter().zip(&data.uploads) {
        stats.tessellated_definitions += u64::from(upload.is_some());
        if d.tri_count == 0 {
            continue;
        }
        for (i, &(bytes, stride, _)) in inputs.iter().enumerate() {
            let offset = u64::from(d.tri_offset) * stride;
            let size = u64::from(d.tri_count) * stride;
            if let Some(first) = *upload {
                let start = first * stride as usize;
                queue.write_buffer(&buffers[i], offset, &bytes[start..start + size as usize]);
                stats.geometry_upload_bytes += size;
            } else if let (Some(p), Some(source)) = (old, previous)
                && !aligned
            {
                let first = p.definitions[p.def_id_to_slot[&d.definition_id]]
                    .range
                    .tri_offset;
                encoder.copy_buffer_to_buffer(
                    source[i],
                    u64::from(first) * stride,
                    &buffers[i],
                    offset,
                    size,
                );
                stats.geometry_copy_bytes += size;
            }
        }
    }
    buffers
}

/// Coalesce consecutive changed instance records. The allocation can contain unused
/// capacity, so a newly added row is always dirty even if its values happen to be zero.
pub(super) fn write_instances(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    prev: &[GpuInstance],
    next: &[GpuInstance],
    stats: &mut ResidentStats,
) {
    let mut first = 0;
    while first < next.len() {
        if prev.get(first) == Some(&next[first]) {
            first += 1;
            continue;
        }
        let mut end = first + 1;
        while end < next.len() && prev.get(end) != Some(&next[end]) {
            end += 1;
        }
        let bytes = bytemuck::cast_slice(&next[first..end]);
        queue.write_buffer(buffer, (first * size_of::<GpuInstance>()) as u64, bytes);
        stats.instance_upload_bytes += bytes.len() as u64;
        first = end;
    }
}
