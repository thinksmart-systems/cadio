//! The fixed studio is baked once, in memory. Every mip represents a wider
//! specular lobe, ending in the broad lighting used for diffuse bounce.
use super::{dot, normalize};
use wgpu::util::DeviceExt as _;

const SIZE: u32 = 128;
const LEVELS: u32 = 4;
/// Peak linear radiance encoded into the filterable UNORM studio cubemap via `sqrt(c / HDR_PEAK)`.
const HDR_PEAK: f32 = 6.0;

fn studio() -> Vec<u8> {
    let mut pixels = Vec::new();
    for face in 0..6 {
        for level in 0..LEVELS {
            let width = SIZE >> level;
            let coord = |i: u32| (2 * i + 1) as f32 / width as f32 - 1.;
            let roughness = level as f32 / (LEVELS - 1) as f32;
            let rough4 = roughness.powi(4);
            for y in 0..width {
                for x in 0..width {
                    let (u, v) = (coord(x), coord(y));
                    let ray = normalize(match face {
                        0 => [1., -v, -u],
                        1 => [-1., -v, u],
                        2 => [u, 1., v],
                        3 => [u, -1., -v],
                        4 => [u, -v, 1.],
                        _ => [-u, -v, -1.],
                    });
                    // Spherical Gaussian softboxes with smooth microfacet lobe broadening.
                    let panel = |axis: [f32; 3], variance: f32| {
                        let spread = variance + 0.50 * rough4;
                        variance / spread * ((dot(ray, normalize(axis)) - 1.) / spread).exp()
                    };
                    let key = panel([0.56, 0.76, 0.33], 0.14);
                    let rim = panel([-0.48, 0.58, -0.66], 0.10);
                    let fill = panel([-0.62, -0.28, 0.73], 0.18);
                    let ambient = 0.48 + 0.17 * ray[1] * (1. - roughness * 0.4);
                    let rgb = [
                        ambient + 1.85 * key + 1.20 * rim + 0.76 * fill,
                        ambient + 1.80 * key + 1.27 * rim + 0.84 * fill,
                        ambient + 1.73 * key + 1.39 * rim + 0.96 * fill,
                    ];
                    // Gamma-2 HDR encoding in [0, HDR_PEAK] preserves dark studio precision
                    // while remaining universally filterable on all WebGPU/Vulkan/lavapipe targets.
                    pixels.extend(rgb.map(|channel| {
                        let encoded = (channel / HDR_PEAK).clamp(0.0, 1.0).sqrt();
                        (encoded * 255.0).round() as u8
                    }));
                    pixels.push(255);
                }
            }
        }
    }
    pixels
}

pub(super) fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let fragment = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        ty,
        visibility: wgpu::ShaderStages::FRAGMENT,
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("cadio studio"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            fragment(
                1,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::Cube,
                    multisampled: false,
                },
            ),
            fragment(
                2,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
            fragment(
                3,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
            ),
            fragment(
                4,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
            ),
            fragment(
                5,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
            ),
            fragment(
                6,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
            fragment(
                7,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            fragment(
                8,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            fragment(
                9,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            ),
        ],
    })
}

pub(super) fn bind(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    uniforms: &wgpu::Buffer,
    pbr: &super::pbr::PbrLibrary,
    shadow_depth: &wgpu::TextureView,
) -> wgpu::BindGroup {
    static MAP: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(studio);
    let cube = device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("cadio studio radiance"),
                size: wgpu::Extent3d {
                    width: SIZE,
                    height: SIZE,
                    depth_or_array_layers: 6,
                },
                mip_level_count: LEVELS,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &MAP,
        )
        .create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    });
    let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("cadio shadow sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cadio studio"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&cube),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(pbr.albedo_view()),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(pbr.normal_view()),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(pbr.mra_view()),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(pbr.sampler()),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: pbr.table_buffer().as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::TextureView(shadow_depth),
            },
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::Sampler(&shadow_sampler),
            },
        ],
    })
}
