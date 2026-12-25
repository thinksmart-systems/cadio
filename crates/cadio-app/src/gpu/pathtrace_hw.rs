//! Hardware ray-query acceleration structures and trace pipeline for Studio RT.
//!
//! Builds a lazy BLAS (one triangle geometry, 3 vertices per scene triangle matching
//! `BvhScene::triangles[i]` one-to-one) and a single-instance TLAS with an identity transform.
//! The hardware WGSL shader is only compiled when the device reports
//! `Features::EXPERIMENTAL_RAY_QUERY`, so non-RT devices never see `enable wgpu_ray_query;`.

use super::bvh::BvhScene;
use wgpu::util::DeviceExt as _;

/// Acceleration structure handle bundle kept alive for the lifetime of the uploaded scene.
pub struct HardwareScene {
    _blas: wgpu::Blas,
    tlas: wgpu::Tlas,
    _vertices: wgpu::Buffer,
}

impl HardwareScene {
    /// Bindable top-level acceleration structure for the uploaded scene.
    pub fn tlas(&self) -> &wgpu::Tlas {
        &self.tlas
    }
}

/// Hardware trace compute pipeline and its acceleration-structure bind group layout.
pub struct HwTrace {
    pub bgl: wgpu::BindGroupLayout,
    pub pipeline: wgpu::ComputePipeline,
}

impl HwTrace {
    /// Compile the hardware trace pipeline. Returns `None` and logs if validation fails, so the
    /// caller can silently stay on the software Compute BVH path.
    pub fn new(device: &wgpu::Device) -> Option<Self> {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio studio pathtrace hw shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pathtrace_hw.wgsl").into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio rt trace hw bgl"),
            entries: &[
                uniform_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    count: None,
                },
                storage_ro_entry(2),
                storage_ro_entry(3),
                unfilterable_tex_entry(4),
                storage_tex_entry(5, wgpu::TextureFormat::Rgba32Float),
                storage_tex_entry(6, wgpu::TextureFormat::Rgba32Float),
                unfilterable_tex_entry(7),
                storage_tex_entry(8, wgpu::TextureFormat::Rgba32Float),
                unfilterable_tex_entry(9),
                unfilterable_tex_entry(15),
                unfilterable_tex_entry(16),
                unfilterable_tex_entry(17),
                storage_ro_entry(18),
                storage_tex_entry(19, wgpu::TextureFormat::Rgba32Float),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadio rt trace hw layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cadio rt trace hw"),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some("trace_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            tracing::warn!(
                target: "cadio::gpu",
                %error,
                "hardware ray query pipeline validation failed, falling back to software BVH"
            );
            return None;
        }
        Some(Self { bgl, pipeline })
    }
}

/// Build the BLAS + TLAS for `cpu_bvh` and submit the acceleration-structure build. Returns
/// `None` for an empty scene or if the driver rejects the build, so callers fall back cleanly.
pub fn build_hardware_scene(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cpu_bvh: &BvhScene,
) -> Option<HardwareScene> {
    let triangle_count = cpu_bvh.triangle_count;
    if triangle_count == 0 {
        return None;
    }
    let triangles = cpu_bvh
        .triangles
        .get(..usize::try_from(triangle_count).ok()?)?;
    if triangles.is_empty() {
        return None;
    }
    let mut vertices: Vec<[f32; 3]> = Vec::with_capacity(triangles.len() * 3);
    for tri in triangles {
        let v0 = tri.v0;
        vertices.push(v0);
        vertices.push([v0[0] + tri.e1[0], v0[1] + tri.e1[1], v0[2] + tri.e1[2]]);
        vertices.push([v0[0] + tri.e2[0], v0[1] + tri.e2[1], v0[2] + tri.e2[2]]);
    }
    let vertex_count = u32::try_from(vertices.len()).ok()?;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("cadio rt hw blas vertices"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::BLAS_INPUT,
    });
    let size_desc = wgpu::BlasTriangleGeometrySizeDescriptor {
        vertex_format: wgpu::VertexFormat::Float32x3,
        vertex_count,
        index_format: None,
        index_count: None,
        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
    };
    let blas = device.create_blas(
        &wgpu::CreateBlasDescriptor {
            label: Some("cadio rt hw blas"),
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        },
        wgpu::BlasGeometrySizeDescriptors::Triangles {
            descriptors: vec![size_desc.clone()],
        },
    );
    let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("cadio rt hw tlas"),
        max_instances: 1,
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    });
    if let Some(slot) = tlas.get_mut_single(0) {
        *slot = Some(wgpu::TlasInstance::new(
            &blas,
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            0,
            0xff,
        ));
    }
    let geometry = wgpu::BlasTriangleGeometry {
        size: &size_desc,
        vertex_buffer: &vertex_buffer,
        first_vertex: 0,
        vertex_stride: 12,
        index_buffer: None,
        first_index: None,
        transform_buffer: None,
        transform_buffer_offset: None,
    };
    let entry = wgpu::BlasBuildEntry {
        blas: &blas,
        geometry: wgpu::BlasGeometries::TriangleGeometries(vec![geometry]),
    };
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("cadio rt hw acceleration build"),
    });
    encoder.build_acceleration_structures(std::iter::once(&entry), std::iter::once(&tlas));
    queue.submit(Some(encoder.finish()));
    if let Some(error) = pollster::block_on(scope.pop()) {
        tracing::warn!(
            target: "cadio::gpu",
            %error,
            "hardware acceleration-structure build failed, falling back to software BVH"
        );
        return None;
    }
    Some(HardwareScene {
        _blas: blas,
        tlas,
        _vertices: vertex_buffer,
    })
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn storage_ro_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn unfilterable_tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn storage_tex_entry(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}
