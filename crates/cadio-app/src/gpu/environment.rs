//! The fixed studio is baked once, in memory. Every mip represents a wider
//! specular lobe, ending in the broad lighting used for diffuse bounce.
use super::{cross, dot, normalize};
use wgpu::util::DeviceExt as _;

const SIZE: u32 = 256;
const LEVELS: u32 = 5;
/// Peak linear radiance encoded into the filterable UNORM studio cubemap via `sqrt(c / HDR_PEAK)`.
const HDR_PEAK: f32 = 8.0;

fn studio() -> Vec<u8> {
    let mut pixels = Vec::new();
    for face in 0..6 {
        for level in 0..LEVELS {
            let width = SIZE >> level;
            let coord = |i: u32| (2 * i + 1) as f32 / width as f32 - 1.;
            let roughness = level as f32 / (LEVELS - 1) as f32;
            let rough2 = roughness * roughness;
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
                    // High-contrast rectangular studio softbox strips for low-roughness mips
                    // (crisp highlight ribbons on chrome, brass, copper, acrylic, and bevels).
                    let rect_strip = |center: [f32; 3],
                                      u_axis: [f32; 3],
                                      half_u: f32,
                                      half_v: f32,
                                      base_soft: f32|
                     -> f32 {
                        let c = normalize(center);
                        let v_ax = normalize(cross(c, normalize(u_axis)));
                        let u_ax = normalize(cross(v_ax, c));
                        let fwd = dot(ray, c);
                        let du = (dot(ray, u_ax).abs() - half_u).max(0.0);
                        let dv = (dot(ray, v_ax).abs() - half_v).max(0.0);
                        let back = (-fwd).max(0.0);
                        let dist2 = du * du + dv * dv + back * back * 2.0;
                        let spread = base_soft + 0.30 * rough2;
                        let energy = (base_soft / spread).powf(0.60);
                        energy * (-dist2 / spread).exp()
                    };
                    let overhead =
                        rect_strip([0.08, 0.96, 0.25], [1.0, 0.0, -0.30], 0.56, 0.14, 0.008);
                    let key_strip =
                        rect_strip([0.56, 0.76, 0.33], [-0.45, 0.25, 0.85], 0.44, 0.16, 0.012);
                    let rim_strip =
                        rect_strip([-0.60, 0.56, -0.57], [0.65, 0.20, -0.73], 0.48, 0.13, 0.010);
                    let fill_strip =
                        rect_strip([-0.62, -0.24, 0.75], [0.20, 0.95, 0.25], 0.38, 0.32, 0.085);
                    let up = ray[1];
                    let horizon = (-up * up * 5.0).exp();
                    let crisp_dome = 0.20 + 0.12 * up + 0.08 * horizon;
                    let crisp_rgb = [
                        crisp_dome
                            + 3.10 * overhead
                            + 3.80 * key_strip
                            + 2.00 * rim_strip
                            + 0.70 * fill_strip,
                        crisp_dome
                            + 3.06 * overhead
                            + 3.60 * key_strip
                            + 2.30 * rim_strip
                            + 0.78 * fill_strip,
                        crisp_dome
                            + 3.00 * overhead
                            + 3.30 * key_strip
                            + 2.85 * rim_strip
                            + 0.90 * fill_strip,
                    ];

                    // Broad GGX-convolved spherical Gaussian studio dome for mid-to-high roughness
                    // mips so satin Aluminum, Slate, and matte Clay shade with silky continuity.
                    let rough4 = rough2 * rough2;
                    let panel = |axis: [f32; 3], variance: f32| {
                        let spread = variance + 0.50 * rough4;
                        variance / spread * ((dot(ray, normalize(axis)) - 1.) / spread).exp()
                    };
                    let g_key = panel([0.56, 0.76, 0.33], 0.14);
                    let g_rim = panel([-0.48, 0.58, -0.66], 0.10);
                    let g_fill = panel([-0.62, -0.28, 0.73], 0.18);
                    let g_amb = 0.48 + 0.17 * ray[1] * (1. - roughness * 0.4);
                    let broad_rgb = [
                        g_amb + 1.85 * g_key + 1.20 * g_rim + 0.76 * g_fill,
                        g_amb + 1.80 * g_key + 1.27 * g_rim + 0.84 * g_fill,
                        g_amb + 1.73 * g_key + 1.39 * g_rim + 0.96 * g_fill,
                    ];

                    let t = ((roughness - 0.10) / 0.28).clamp(0.0, 1.0);
                    let smooth_w = t * t * (3.0 - 2.0 * t);
                    let rgb = [
                        crisp_rgb[0] * (1.0 - smooth_w) + broad_rgb[0] * smooth_w,
                        crisp_rgb[1] * (1.0 - smooth_w) + broad_rgb[1] * smooth_w,
                        crisp_rgb[2] * (1.0 - smooth_w) + broad_rgb[2] * smooth_w,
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
            fragment(
                10,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            fragment(
                11,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
        ],
    })
}

pub(super) struct StudioResources {
    cube: wgpu::TextureView,
    sampler: wgpu::Sampler,
    shadow_sampler: wgpu::Sampler,
}

impl StudioResources {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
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
        Self {
            cube,
            sampler,
            shadow_sampler,
        }
    }
}

pub(super) fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniforms: &wgpu::Buffer,
    pbr: &super::pbr::PbrLibrary,
    shadow_depth: &wgpu::TextureView,
    studio: &StudioResources,
) -> wgpu::BindGroup {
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
                resource: wgpu::BindingResource::TextureView(&studio.cube),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&studio.sampler),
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
                resource: pbr.globals_buffer().as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::TextureView(shadow_depth),
            },
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::Sampler(&studio.shadow_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 10,
                resource: pbr.materials_buffer().as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 11,
                resource: pbr.entity_slots_buffer().as_entire_binding(),
            },
        ],
    })
}
