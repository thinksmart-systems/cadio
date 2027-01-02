//! Built-in pure-Rust + WGSL Intel Open Image Denoise UNetSmall denoiser for Studio RT.
//!
//! Embeds Intel OIDN's Apache-2.0 `rt_hdr_alb_nrm_small.tza` weights (no external crates or
//! binaries), parses the TZA v2 tensor archive, converts IEEE-754 binary16 weights to `f32`,
//! packs all 16 `UNetSmall` convolution layers into one GPU storage buffer in OHWI order, and
//! runs the full tiled HDR color + albedo + normal denoiser on WGSL compute pipelines.

use std::sync::OnceLock;
use wgpu::util::DeviceExt as _;

const OIDN_TZA_BYTES: &[u8] = include_bytes!("../../assets/oidn/rt_hdr_alb_nrm_small.tza");
pub const TILE_SIZE: u32 = 512;
/// Halo width covering the full UNetSmall receptive field (~80 px across 4 pooling levels)
/// while remaining 16-aligned for pooling/upsampling.
pub const TILE_OVERLAP: u32 = 80;
pub const TILE_STEP: u32 = TILE_SIZE - 2 * TILE_OVERLAP;
pub const INPUT_CHANNELS: u32 = 9;

const INPUT_SCALE: f32 = 1.0;
const OUTPUT_SCALE: f32 = 1.0;

pub const PU_Y_MAX: f32 = 65504.0;
const PU_A: f32 = 1.412_837_6e3;
const PU_B: f32 = 1.645_931_7;
const PU_C: f32 = 0.431_384_98;
const PU_D: f32 = -2.941_396e-3;
const PU_E: f32 = 0.192_653_25;
const PU_F: f32 = 6.260_261e-3;
const PU_G: f32 = 0.998_620_15;
const PU_Y0: f32 = 1.579_457_6e-6;
const PU_Y1: f32 = 3.220_876_3e-2;
const PU_X0: f32 = 2.231_517e-3;
const PU_X1: f32 = 0.370_974_75;

/// OIDN HDR `PU` transfer-function forward curve (raw, before `normScale`).
pub fn pu_forward_raw(y: f32) -> f32 {
    if y <= PU_Y0 {
        PU_A * y
    } else if y <= PU_Y1 {
        PU_B * y.powf(PU_C) + PU_D
    } else {
        PU_E * (y + PU_F).ln() + PU_G
    }
}

/// OIDN HDR `PU` transfer-function inverse curve (raw, before `rcpNormScale` scaling).
pub fn pu_inverse_raw(x: f32) -> f32 {
    if x <= PU_X0 {
        x / PU_A
    } else if x <= PU_X1 {
        ((x - PU_D) / PU_B).max(0.0).powf(1.0 / PU_C)
    } else {
        ((x - PU_G) / PU_E).exp() - PU_F
    }
}

/// `xMax = PU::forward(yMax)`; normalized encoded values multiply by `1 / xMax`.
pub fn pu_rcp_norm_scale() -> f32 {
    pu_forward_raw(PU_Y_MAX)
}

/// Inverse of [`pu_rcp_norm_scale`].
pub fn pu_norm_scale() -> f32 {
    1.0 / pu_rcp_norm_scale()
}

/// Exact IEEE-754 binary16 -> `f32` conversion (normal, subnormal, zero, inf, NaN).
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1f);
    let mant = u32::from(bits & 0x03ff);
    let result = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut m = mant;
            let mut e = -14i32;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03ff;
            sign | (((e + 127) as u32) << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | 0x7f80_0000 | (mant << 13)
    } else {
        sign | ((exp + 112) << 23) | (mant << 13)
    };
    f32::from_bits(result)
}

/// One parsed tensor from a TZA v2 archive, decoded to `f32`.
#[derive(Clone, Debug)]
pub struct TzaTensor {
    pub name: String,
    pub dims: Vec<u32>,
    pub layout: String,
    pub dtype: u8,
    pub values: Vec<f32>,
}

/// Parsed contents of a TZA v2 tensor archive.
#[derive(Clone, Debug)]
pub struct TzaArchive {
    pub major: u8,
    pub minor: u8,
    pub tensors: Vec<TzaTensor>,
}

fn read_bytes<'a>(bytes: &'a [u8], cursor: &mut usize, len: usize) -> Result<&'a [u8], String> {
    let end = cursor
        .checked_add(len)
        .ok_or_else(|| "TZA cursor overflow".to_owned())?;
    let slice = bytes
        .get(*cursor..end)
        .ok_or_else(|| "truncated TZA archive".to_owned())?;
    *cursor = end;
    Ok(slice)
}

fn read_u8(bytes: &[u8], cursor: &mut usize) -> Result<u8, String> {
    Ok(read_bytes(bytes, cursor, 1)?[0])
}

fn read_u16(bytes: &[u8], cursor: &mut usize) -> Result<u16, String> {
    let b = read_bytes(bytes, cursor, 2)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, String> {
    let b = read_bytes(bytes, cursor, 4)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_u64(bytes: &[u8], cursor: &mut usize) -> Result<u64, String> {
    let b = read_bytes(bytes, cursor, 8)?;
    Ok(u64::from_le_bytes([
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
    ]))
}

/// Parse a TZA v2 tensor archive and decode every tensor to finite-checkable `f32` data.
pub fn parse_tza(bytes: &[u8]) -> Result<TzaArchive, String> {
    if bytes.len() < 12 {
        return Err("TZA archive too small".to_owned());
    }
    let mut header = 0usize;
    let magic = read_u16(bytes, &mut header)?;
    if magic != 0x41d7 {
        return Err(format!("invalid TZA magic 0x{magic:04x}"));
    }
    let major = read_u8(bytes, &mut header)?;
    let minor = read_u8(bytes, &mut header)?;
    if major != 2 {
        return Err(format!("unsupported TZA major version {major}"));
    }
    let table_offset_u64 = read_u64(bytes, &mut header)?;
    let table_offset = usize::try_from(table_offset_u64)
        .map_err(|_| "TZA table offset does not fit usize".to_owned())?;
    let mut cursor = table_offset;
    let count = read_u32(bytes, &mut cursor)? as usize;
    if count > 4096 {
        return Err(format!("implausible TZA tensor count {count}"));
    }
    let mut tensors = Vec::with_capacity(count);
    for _ in 0..count {
        let name_len = usize::from(read_u16(bytes, &mut cursor)?);
        let name_bytes = read_bytes(bytes, &mut cursor, name_len)?;
        let name = std::str::from_utf8(name_bytes)
            .map_err(|_| "TZA tensor name is not UTF-8".to_owned())?
            .to_owned();
        let ndims = usize::from(read_u8(bytes, &mut cursor)?);
        if ndims == 0 || ndims > 8 {
            return Err(format!("invalid TZA ndims {ndims} for `{name}`"));
        }
        let mut dims = Vec::with_capacity(ndims);
        let mut elements: usize = 1;
        for _ in 0..ndims {
            let dim = read_u32(bytes, &mut cursor)?;
            elements = elements
                .checked_mul(dim as usize)
                .ok_or_else(|| format!("TZA shape overflow for `{name}`"))?;
            dims.push(dim);
        }
        let layout_bytes = read_bytes(bytes, &mut cursor, ndims)?;
        let layout = std::str::from_utf8(layout_bytes)
            .map_err(|_| format!("TZA layout for `{name}` is not UTF-8"))?
            .to_owned();
        let dtype = read_u8(bytes, &mut cursor)?;
        let data_offset_u64 = read_u64(bytes, &mut cursor)?;
        let data_offset = usize::try_from(data_offset_u64)
            .map_err(|_| format!("TZA data offset for `{name}` does not fit usize"))?;
        let elem_bytes = match dtype {
            b'h' => 2usize,
            b'f' => 4usize,
            _ => {
                return Err(format!(
                    "unsupported TZA dtype `{}` for `{name}`",
                    char::from(dtype)
                ));
            }
        };
        let byte_len = elements
            .checked_mul(elem_bytes)
            .ok_or_else(|| format!("TZA data size overflow for `{name}`"))?;
        let end = data_offset
            .checked_add(byte_len)
            .ok_or_else(|| format!("TZA data range overflow for `{name}`"))?;
        let data = bytes
            .get(data_offset..end)
            .ok_or_else(|| format!("truncated TZA tensor data for `{name}`"))?;
        let values = if dtype == b'h' {
            data.as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| f16_to_f32(u16::from_le_bytes(*chunk)))
                .collect()
        } else {
            data.as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| f32::from_le_bytes(*chunk))
                .collect()
        };
        tensors.push(TzaTensor {
            name,
            dims,
            layout,
            dtype,
            values,
        });
    }
    Ok(TzaArchive {
        major,
        minor,
        tensors,
    })
}

/// Parse the embedded OIDN UNetSmall weight archive.
pub fn embedded_tza_archive() -> Result<TzaArchive, String> {
    parse_tza(OIDN_TZA_BYTES)
}

/// Per-layer offsets and channel dimensions into [`PackedUnetWeights::data`].
#[derive(Clone, Copy, Debug)]
pub struct UnetLayer {
    pub weight_offset: u32,
    pub bias_offset: u32,
    pub in_c: u32,
    pub out_c: u32,
}

/// All 16 UNetSmall conv layers packed contiguously in OHWI weight order + biases.
pub struct PackedUnetWeights {
    pub data: Vec<f32>,
    pub layers: [UnetLayer; 16],
}

/// Exact UNetSmall layer order, names, input channels and output channels.
const LAYER_SPECS: [(&str, u32, u32); 16] = [
    ("enc_conv0", 9, 32),
    ("enc_conv1", 32, 32),
    ("enc_conv2", 32, 32),
    ("enc_conv3", 32, 32),
    ("enc_conv4", 32, 32),
    ("enc_conv5a", 32, 32),
    ("enc_conv5b", 32, 32),
    ("dec_conv4a", 64, 64),
    ("dec_conv4b", 64, 64),
    ("dec_conv3a", 96, 64),
    ("dec_conv3b", 64, 64),
    ("dec_conv2a", 96, 64),
    ("dec_conv2b", 64, 32),
    ("dec_conv1a", 41, 32),
    ("dec_conv1b", 32, 32),
    ("dec_conv0", 32, 3),
];

fn find_tensor<'a>(archive: &'a TzaArchive, name: &str) -> Result<&'a TzaTensor, String> {
    archive
        .tensors
        .iter()
        .find(|tensor| tensor.name == name)
        .ok_or_else(|| format!("missing TZA tensor `{name}`"))
}

/// Pack the OIDN weights into contiguous OHWI f32 `(weight, bias)` data with layer metadata.
pub fn pack_unet_weights(archive: &TzaArchive) -> Result<PackedUnetWeights, String> {
    let mut data: Vec<f32> = Vec::new();
    let mut layers = [UnetLayer {
        weight_offset: 0,
        bias_offset: 0,
        in_c: 0,
        out_c: 0,
    }; 16];
    for (index, &(name, in_c, out_c)) in LAYER_SPECS.iter().enumerate() {
        let weight_name = format!("{name}.weight");
        let bias_name = format!("{name}.bias");
        let weight = find_tensor(archive, &weight_name)?;
        let bias = find_tensor(archive, &bias_name)?;
        let expected_weight_dims = [out_c, in_c, 3, 3];
        let expected_bias_dims = [out_c];
        if weight.dims.as_slice() != expected_weight_dims.as_slice() {
            return Err(format!(
                "`{weight_name}` has dims {:?}, expected {expected_weight_dims:?}",
                weight.dims
            ));
        }
        if weight.layout != "oihw" {
            return Err(format!(
                "`{weight_name}` has layout `{}`, expected `oihw`",
                weight.layout
            ));
        }
        if bias.dims.as_slice() != expected_bias_dims.as_slice() || bias.layout != "x" {
            return Err(format!(
                "`{bias_name}` has unexpected dims/layout {:?} `{}`",
                bias.dims, bias.layout
            ));
        }
        let expected_weight_elems = (out_c as usize) * (in_c as usize) * 9;
        let expected_bias_elems = out_c as usize;
        if weight.values.len() != expected_weight_elems || bias.values.len() != expected_bias_elems
        {
            return Err(format!("`{name}` tensor element count mismatch"));
        }
        if weight
            .values
            .iter()
            .chain(bias.values.iter())
            .any(|v| !v.is_finite())
        {
            return Err(format!("`{name}` contains non-finite weight values"));
        }

        let weight_offset = u32::try_from(data.len())
            .map_err(|_| "packed UNet weights exceed u32 element range".to_owned())?;
        // `oihw` -> `ohwi`: (((oc * 3 + ky) * 3 + kx) * in_c + ic).
        let in_c_usize = in_c as usize;
        let out_c_usize = out_c as usize;
        for oc in 0..out_c_usize {
            for ky in 0..3usize {
                for kx in 0..3usize {
                    for ic in 0..in_c_usize {
                        let src = ((oc * in_c_usize + ic) * 3 + ky) * 3 + kx;
                        data.push(weight.values[src]);
                    }
                }
            }
        }
        let bias_offset = u32::try_from(data.len())
            .map_err(|_| "packed UNet weights exceed u32 element range".to_owned())?;
        data.extend_from_slice(&bias.values);
        layers[index] = UnetLayer {
            weight_offset,
            bias_offset,
            in_c,
            out_c,
        };
    }
    Ok(PackedUnetWeights { data, layers })
}

static PACKED_WEIGHTS: OnceLock<Result<PackedUnetWeights, String>> = OnceLock::new();

/// Parse and pack the embedded OIDN weights once per process.
pub fn packed_unet_weights() -> Result<&'static PackedUnetWeights, String> {
    let cached = PACKED_WEIGHTS.get_or_init(|| {
        let archive = embedded_tza_archive()?;
        pack_unet_weights(&archive)
    });
    match cached {
        Ok(weights) => Ok(weights),
        Err(error) => Err(error.clone()),
    }
}

pub const NUM_CONV_LAYERS: usize = 16;
const SCRATCH_COUNT: usize = 8;
const BUF_INPUT: usize = 0;
const BUF_A: usize = 1;
const BUF_BIG: usize = 2;
const BUF_P1: usize = 3;
const BUF_P2: usize = 4;
const BUF_P3: usize = 5;
const BUF_P4: usize = 6;
const BUF_OUT: usize = 7;

const CONV_SRC: [usize; NUM_CONV_LAYERS] = [
    BUF_INPUT, BUF_A, BUF_P1, BUF_P2, BUF_P3, BUF_P4, BUF_BIG, BUF_BIG, BUF_A, BUF_A, BUF_BIG,
    BUF_BIG, BUF_A, BUF_BIG, BUF_A, BUF_BIG,
];
const CONV_DST: [usize; NUM_CONV_LAYERS] = [
    BUF_A, BUF_BIG, BUF_BIG, BUF_BIG, BUF_BIG, BUF_BIG, BUF_P4, BUF_A, BUF_BIG, BUF_BIG, BUF_A,
    BUF_A, BUF_P1, BUF_A, BUF_BIG, BUF_OUT,
];
const CONV_DIVISOR: [u32; NUM_CONV_LAYERS] = [1, 1, 2, 4, 8, 16, 16, 8, 8, 4, 4, 2, 2, 1, 1, 1];

const POOL_SRC: [usize; 4] = [BUF_BIG, BUF_BIG, BUF_BIG, BUF_BIG];
const POOL_DST: [usize; 4] = [BUF_P1, BUF_P2, BUF_P3, BUF_P4];

const UP_LOW: [usize; 4] = [BUF_P4, BUF_BIG, BUF_A, BUF_P1];
const UP_SKIP: [usize; 4] = [BUF_P3, BUF_P2, BUF_P1, BUF_INPUT];
const UP_DST: [usize; 4] = [BUF_BIG, BUF_A, BUF_BIG, BUF_BIG];
const UP_OUT_DIV: [u32; 4] = [8, 4, 2, 1];
const UP_LOW_DIV: [u32; 4] = [16, 8, 4, 2];
const UP_C_LOW: [u32; 4] = [32, 64, 64, 32];
const UP_C_SKIP: [u32; 4] = [32, 32, 32, INPUT_CHANNELS];

const SCRATCH_BYTES: [u64; SCRATCH_COUNT] = [
    (TILE_SIZE as u64) * (TILE_SIZE as u64) * 9 * 4,
    (TILE_SIZE as u64) * (TILE_SIZE as u64) * 32 * 4,
    (TILE_SIZE as u64) * (TILE_SIZE as u64) * 41 * 4,
    (TILE_SIZE as u64) * (TILE_SIZE as u64 / 2) * 32 * 4,
    (TILE_SIZE as u64) * (TILE_SIZE as u64 / 4) * 32 * 4,
    (TILE_SIZE as u64) * (TILE_SIZE as u64 / 8) * 32 * 4,
    (TILE_SIZE as u64) * (TILE_SIZE as u64 / 16) * 32 * 4,
    (TILE_SIZE as u64) * (TILE_SIZE as u64) * 3 * 4,
];

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct UnetInputParams {
    tile_w: u32,
    tile_h: u32,
    img_w: u32,
    img_h: u32,
    tile_x: u32,
    tile_y: u32,
    input_scale: f32,
    norm_scale: f32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct UnetConvParams {
    tile_w: u32,
    tile_h: u32,
    in_c: u32,
    out_c: u32,
    weight_off: u32,
    bias_off: u32,
    _pad0: u32,
    _pad1: u32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct UnetPoolParams {
    in_w: u32,
    in_h: u32,
    out_w: u32,
    out_h: u32,
    channels: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct UnetUpsampleParams {
    low_w: u32,
    low_h: u32,
    out_w: u32,
    out_h: u32,
    c_low: u32,
    c_skip: u32,
    _pad0: u32,
    _pad1: u32,
}

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct UnetOutputParams {
    tile_w: u32,
    tile_h: u32,
    tile_x: u32,
    tile_y: u32,
    write_lx0: u32,
    write_lx1: u32,
    write_ly0: u32,
    write_ly1: u32,
    img_w: u32,
    img_h: u32,
    output_scale: f32,
    rcp_norm_scale: f32,
}

#[derive(Clone, Copy, Debug)]
struct AxisTile {
    origin: u32,
    tile_dim: u32,
    write_start: u32,
    write_end: u32,
}

#[derive(Clone, Copy, Debug)]
struct Tile {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    write_lx0: u32,
    write_lx1: u32,
    write_ly0: u32,
    write_ly1: u32,
}

fn axis_tiles(length: u32) -> Vec<AxisTile> {
    let length = length.max(1);
    if length <= TILE_SIZE {
        let tile_dim = length.div_ceil(16) * 16;
        return vec![AxisTile {
            origin: 0,
            tile_dim,
            write_start: 0,
            write_end: length,
        }];
    }
    let count = (length - TILE_OVERLAP).div_ceil(TILE_STEP).max(1);
    let mut tiles = Vec::with_capacity(count as usize);
    for i in 0..count {
        let origin = i * TILE_STEP;
        let write_start = if i == 0 { 0 } else { TILE_OVERLAP };
        let write_end = (TILE_SIZE - TILE_OVERLAP).min(length.saturating_sub(origin));
        tiles.push(AxisTile {
            origin,
            tile_dim: TILE_SIZE,
            write_start,
            write_end,
        });
    }
    tiles
}

fn tile_grid(width: u32, height: u32) -> Vec<Tile> {
    let xs = axis_tiles(width);
    let ys = axis_tiles(height);
    let mut tiles = Vec::with_capacity(xs.len() * ys.len());
    for ty in ys {
        for tx in &xs {
            tiles.push(Tile {
                x: tx.origin,
                y: ty.origin,
                w: tx.tile_dim,
                h: ty.tile_dim,
                write_lx0: tx.write_start,
                write_lx1: tx.write_end,
                write_ly0: ty.write_start,
                write_ly1: ty.write_end,
            });
        }
    }
    tiles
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

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

fn storage_texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: wgpu::TextureFormat::Rgba32Float,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

fn make_uniform_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn make_storage_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

fn make_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    bgl: &wgpu::BindGroupLayout,
    label: &str,
    entry_point: &str,
) -> wgpu::ComputePipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(bgl)],
        immediate_size: 0,
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        module: shader,
        entry_point: Some(entry_point),
        compilation_options: Default::default(),
        cache: None,
    })
}

/// Lazy-initialized GPU state for the tiled WGSL UNetSmall denoiser.
pub struct GpuUnetDenoiser {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layers: [UnetLayer; NUM_CONV_LAYERS],
    input_bgl: wgpu::BindGroupLayout,
    output_bgl: wgpu::BindGroupLayout,
    input_pipeline: wgpu::ComputePipeline,
    conv_pipeline: wgpu::ComputePipeline,
    pool_pipeline: wgpu::ComputePipeline,
    upsample_pipeline: wgpu::ComputePipeline,
    output_pipeline: wgpu::ComputePipeline,
    input_params: wgpu::Buffer,
    conv_params: [wgpu::Buffer; NUM_CONV_LAYERS],
    pool_params: [wgpu::Buffer; 4],
    upsample_params: [wgpu::Buffer; 4],
    output_params: wgpu::Buffer,
    conv_bgs: [wgpu::BindGroup; NUM_CONV_LAYERS],
    pool_bgs: [wgpu::BindGroup; 4],
    upsample_bgs: [wgpu::BindGroup; 4],
    _weights: wgpu::Buffer,
    _scratch: [wgpu::Buffer; SCRATCH_COUNT],
}

impl GpuUnetDenoiser {
    /// Build pipelines, weight buffer, and ~24 MiB scratch buffers on `device`.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Option<Self> {
        let packed = packed_unet_weights().ok()?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadio unet denoise shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("pathtrace_unet.wgsl").into()),
        });

        let input_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio unet input bgl"),
            entries: &[
                uniform_entry(0),
                texture_entry(1),
                texture_entry(2),
                texture_entry(3),
                storage_entry(4, false),
            ],
        });
        let conv_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio unet conv bgl"),
            entries: &[
                uniform_entry(10),
                storage_entry(11, true),
                storage_entry(12, true),
                storage_entry(13, false),
            ],
        });
        let pool_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio unet pool bgl"),
            entries: &[
                uniform_entry(20),
                storage_entry(21, true),
                storage_entry(22, false),
            ],
        });
        let upsample_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio unet upsample bgl"),
            entries: &[
                uniform_entry(30),
                storage_entry(31, true),
                storage_entry(32, true),
                storage_entry(33, false),
            ],
        });
        let output_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadio unet output bgl"),
            entries: &[
                uniform_entry(40),
                storage_entry(41, true),
                texture_entry(42),
                texture_entry(43),
                storage_texture_entry(44),
            ],
        });

        let input_pipeline = make_pipeline(
            &device,
            &shader,
            &input_bgl,
            "cadio unet input",
            "unet_input",
        );
        let conv_pipeline = make_pipeline(
            &device,
            &shader,
            &conv_bgl,
            "cadio unet conv",
            "unet_conv3x3",
        );
        let pool_pipeline = make_pipeline(
            &device,
            &shader,
            &pool_bgl,
            "cadio unet pool",
            "unet_pool2x2",
        );
        let upsample_pipeline = make_pipeline(
            &device,
            &shader,
            &upsample_bgl,
            "cadio unet upsample",
            "unet_upsample_concat",
        );
        let output_pipeline = make_pipeline(
            &device,
            &shader,
            &output_bgl,
            "cadio unet output",
            "unet_output",
        );

        let weights = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cadio unet weights"),
            contents: bytemuck::cast_slice(&packed.data),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let scratch: [wgpu::Buffer; SCRATCH_COUNT] = std::array::from_fn(|index| {
            make_storage_buffer(
                &device,
                &format!("cadio unet scratch {index}"),
                SCRATCH_BYTES[index],
            )
        });

        let input_params = make_uniform_buffer(
            &device,
            "cadio unet input params",
            std::mem::size_of::<UnetInputParams>() as u64,
        );
        let conv_params: [wgpu::Buffer; NUM_CONV_LAYERS] = std::array::from_fn(|_| {
            make_uniform_buffer(
                &device,
                "cadio unet conv params",
                std::mem::size_of::<UnetConvParams>() as u64,
            )
        });
        let pool_params: [wgpu::Buffer; 4] = std::array::from_fn(|_| {
            make_uniform_buffer(
                &device,
                "cadio unet pool params",
                std::mem::size_of::<UnetPoolParams>() as u64,
            )
        });
        let upsample_params: [wgpu::Buffer; 4] = std::array::from_fn(|_| {
            make_uniform_buffer(
                &device,
                "cadio unet upsample params",
                std::mem::size_of::<UnetUpsampleParams>() as u64,
            )
        });
        let output_params = make_uniform_buffer(
            &device,
            "cadio unet output params",
            std::mem::size_of::<UnetOutputParams>() as u64,
        );

        let conv_bgs: [wgpu::BindGroup; NUM_CONV_LAYERS] = std::array::from_fn(|index| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadio unet conv bg"),
                layout: &conv_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 10,
                        resource: conv_params[index].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 11,
                        resource: weights.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 12,
                        resource: scratch[CONV_SRC[index]].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 13,
                        resource: scratch[CONV_DST[index]].as_entire_binding(),
                    },
                ],
            })
        });
        let pool_bgs: [wgpu::BindGroup; 4] = std::array::from_fn(|index| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadio unet pool bg"),
                layout: &pool_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 20,
                        resource: pool_params[index].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 21,
                        resource: scratch[POOL_SRC[index]].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 22,
                        resource: scratch[POOL_DST[index]].as_entire_binding(),
                    },
                ],
            })
        });
        let upsample_bgs: [wgpu::BindGroup; 4] = std::array::from_fn(|index| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadio unet upsample bg"),
                layout: &upsample_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 30,
                        resource: upsample_params[index].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 31,
                        resource: scratch[UP_LOW[index]].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 32,
                        resource: scratch[UP_SKIP[index]].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 33,
                        resource: scratch[UP_DST[index]].as_entire_binding(),
                    },
                ],
            })
        });

        Some(Self {
            device,
            queue,
            layers: packed.layers,
            input_bgl,
            output_bgl,
            input_pipeline,
            conv_pipeline,
            pool_pipeline,
            upsample_pipeline,
            output_pipeline,
            input_params,
            conv_params,
            pool_params,
            upsample_params,
            output_params,
            conv_bgs,
            pool_bgs,
            upsample_bgs,
            _weights: weights,
            _scratch: scratch,
        })
    }

    fn write_buffer<T: bytemuck::Pod>(&self, buffer: &wgpu::Buffer, value: &T) {
        self.queue
            .write_buffer(buffer, 0, bytemuck::bytes_of(value));
    }

    fn dispatch(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        label: &str,
        pipeline: &wgpu::ComputePipeline,
        bind_group: &wgpu::BindGroup,
        dims: [u32; 3],
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(label),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.dispatch_workgroups(dims[0].max(1), dims[1].max(1), dims[2].max(1));
    }

    fn encode_conv(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        layer: usize,
        tile_w: u32,
        tile_h: u32,
    ) {
        let meta = self.layers[layer];
        let div = CONV_DIVISOR[layer];
        let w = tile_w / div;
        let h = tile_h / div;
        let params = UnetConvParams {
            tile_w: w,
            tile_h: h,
            in_c: meta.in_c,
            out_c: meta.out_c,
            weight_off: meta.weight_offset,
            bias_off: meta.bias_offset,
            _pad0: 0,
            _pad1: 0,
        };
        self.write_buffer(&self.conv_params[layer], &params);
        self.dispatch(
            encoder,
            "cadio unet conv pass",
            &self.conv_pipeline,
            &self.conv_bgs[layer],
            [w.div_ceil(8), h.div_ceil(8), meta.out_c.div_ceil(8)],
        );
    }

    fn encode_pool(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pool: usize,
        tile_w: u32,
        tile_h: u32,
    ) {
        let in_div = 1u32 << pool;
        let out_div = in_div * 2;
        let in_w = tile_w / in_div;
        let in_h = tile_h / in_div;
        let out_w = tile_w / out_div;
        let out_h = tile_h / out_div;
        let params = UnetPoolParams {
            in_w,
            in_h,
            out_w,
            out_h,
            channels: 32,
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
        };
        self.write_buffer(&self.pool_params[pool], &params);
        self.dispatch(
            encoder,
            "cadio unet pool pass",
            &self.pool_pipeline,
            &self.pool_bgs[pool],
            [out_w.div_ceil(8), out_h.div_ceil(8), 32],
        );
    }

    fn encode_upsample(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        up: usize,
        tile_w: u32,
        tile_h: u32,
    ) {
        let out_w = tile_w / UP_OUT_DIV[up];
        let out_h = tile_h / UP_OUT_DIV[up];
        let low_w = tile_w / UP_LOW_DIV[up];
        let low_h = tile_h / UP_LOW_DIV[up];
        let c_low = UP_C_LOW[up];
        let c_skip = UP_C_SKIP[up];
        let params = UnetUpsampleParams {
            low_w,
            low_h,
            out_w,
            out_h,
            c_low,
            c_skip,
            _pad0: 0,
            _pad1: 0,
        };
        self.write_buffer(&self.upsample_params[up], &params);
        self.dispatch(
            encoder,
            "cadio unet upsample pass",
            &self.upsample_pipeline,
            &self.upsample_bgs[up],
            [out_w.div_ceil(8), out_h.div_ceil(8), c_low + c_skip],
        );
    }

    /// Denoise a blocking offline capture, returning false on a GPU wait failure.
    /// Limit outstanding work so the final readback need not drain an entire
    /// high-resolution neural pass. Never wait on unrelated later submissions.
    pub fn encode_denoise(
        &self,
        width: u32,
        height: u32,
        accum_view: &wgpu::TextureView,
        albedo_view: &wgpu::TextureView,
        guide_view: &wgpu::TextureView,
        denoise_out_view: &wgpu::TextureView,
    ) -> bool {
        let width = width.max(1);
        let height = height.max(1);
        let input_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio unet input bg"),
            layout: &self.input_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.input_params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(accum_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(guide_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self._scratch[BUF_INPUT].as_entire_binding(),
                },
            ],
        });
        let output_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadio unet output bg"),
            layout: &self.output_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 40,
                    resource: self.output_params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 41,
                    resource: self._scratch[BUF_OUT].as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 42,
                    resource: wgpu::BindingResource::TextureView(accum_view),
                },
                wgpu::BindGroupEntry {
                    binding: 43,
                    resource: wgpu::BindingResource::TextureView(guide_view),
                },
                wgpu::BindGroupEntry {
                    binding: 44,
                    resource: wgpu::BindingResource::TextureView(denoise_out_view),
                },
            ],
        });

        let norm_scale = pu_norm_scale();
        let rcp_norm_scale = pu_rcp_norm_scale();
        const WINDOW: usize = 4;
        let mut submitted = std::collections::VecDeque::with_capacity(WINDOW);
        for tile in tile_grid(width, height) {
            if submitted.len() == WINDOW {
                let wait = wgpu::PollType::Wait {
                    submission_index: submitted.pop_front(),
                    timeout: Some(std::time::Duration::from_secs(
                        if super::is_software_adapter() { 60 } else { 10 },
                    )),
                };
                if self.device.poll(wait).is_err() {
                    return false;
                }
            }
            let input_params = UnetInputParams {
                tile_w: tile.w,
                tile_h: tile.h,
                img_w: width,
                img_h: height,
                tile_x: tile.x,
                tile_y: tile.y,
                input_scale: INPUT_SCALE,
                norm_scale,
            };
            self.write_buffer(&self.input_params, &input_params);
            let output_params = UnetOutputParams {
                tile_w: tile.w,
                tile_h: tile.h,
                tile_x: tile.x,
                tile_y: tile.y,
                write_lx0: tile.write_lx0,
                write_lx1: tile.write_lx1,
                write_ly0: tile.write_ly0,
                write_ly1: tile.write_ly1,
                img_w: width,
                img_h: height,
                output_scale: OUTPUT_SCALE,
                rcp_norm_scale,
            };
            self.write_buffer(&self.output_params, &output_params);

            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cadio unet tile encoder"),
                });
            self.dispatch(
                &mut encoder,
                "cadio unet input pass",
                &self.input_pipeline,
                &input_bg,
                [tile.w.div_ceil(8), tile.h.div_ceil(8), 1],
            );

            self.encode_conv(&mut encoder, 0, tile.w, tile.h);
            self.encode_conv(&mut encoder, 1, tile.w, tile.h);
            self.encode_pool(&mut encoder, 0, tile.w, tile.h);
            self.encode_conv(&mut encoder, 2, tile.w, tile.h);
            self.encode_pool(&mut encoder, 1, tile.w, tile.h);
            self.encode_conv(&mut encoder, 3, tile.w, tile.h);
            self.encode_pool(&mut encoder, 2, tile.w, tile.h);
            self.encode_conv(&mut encoder, 4, tile.w, tile.h);
            self.encode_pool(&mut encoder, 3, tile.w, tile.h);
            self.encode_conv(&mut encoder, 5, tile.w, tile.h);
            self.encode_conv(&mut encoder, 6, tile.w, tile.h);
            self.encode_upsample(&mut encoder, 0, tile.w, tile.h);
            self.encode_conv(&mut encoder, 7, tile.w, tile.h);
            self.encode_conv(&mut encoder, 8, tile.w, tile.h);
            self.encode_upsample(&mut encoder, 1, tile.w, tile.h);
            self.encode_conv(&mut encoder, 9, tile.w, tile.h);
            self.encode_conv(&mut encoder, 10, tile.w, tile.h);
            self.encode_upsample(&mut encoder, 2, tile.w, tile.h);
            self.encode_conv(&mut encoder, 11, tile.w, tile.h);
            self.encode_conv(&mut encoder, 12, tile.w, tile.h);
            self.encode_upsample(&mut encoder, 3, tile.w, tile.h);
            self.encode_conv(&mut encoder, 13, tile.w, tile.h);
            self.encode_conv(&mut encoder, 14, tile.w, tile.h);
            self.encode_conv(&mut encoder, 15, tile.w, tile.h);
            self.dispatch(
                &mut encoder,
                "cadio unet output pass",
                &self.output_pipeline,
                &output_bg,
                [tile.w.div_ceil(8), tile.h.div_ceil(8), 1],
            );
            submitted.push_back(self.queue.submit(Some(encoder.finish())));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tza_archive_loads_all_32_oidn_tensors_with_expected_shapes() {
        let archive = embedded_tza_archive().expect("embedded TZA parses");
        assert_eq!(archive.major, 2);
        assert_eq!(archive.tensors.len(), 32);
        let all_finite = archive
            .tensors
            .iter()
            .all(|tensor| tensor.values.iter().all(|v| v.is_finite()));
        assert!(all_finite, "all embedded OIDN weights must be finite f32");
        let find = |name: &str| {
            archive
                .tensors
                .iter()
                .find(|tensor| tensor.name == name)
                .expect("expected tensor")
        };
        assert_eq!(find("enc_conv0.weight").dims, vec![32, 9, 3, 3]);
        assert_eq!(find("enc_conv0.weight").layout, "oihw");
        assert_eq!(find("dec_conv1a.weight").dims, vec![32, 41, 3, 3]);
        assert_eq!(find("dec_conv0.weight").dims, vec![3, 32, 3, 3]);
        assert_eq!(find("dec_conv0.bias").dims, vec![3]);
        assert_eq!(find("dec_conv0.bias").layout, "x");
    }

    #[test]
    fn f16_to_f32_handles_normal_subnormal_zero_and_specials() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert_eq!(f16_to_f32(0x0000).to_bits(), 0);
        assert_eq!(f16_to_f32(0x8000).to_bits(), 0x8000_0000);
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xbc00), -1.0);
        assert_eq!(f16_to_f32(0x3555), 0.333_251_95);
        assert_eq!(f16_to_f32(0x0001), 2.0f32.powi(-24));
        assert_eq!(f16_to_f32(0x03ff), 2.0f32.powi(-14) * (1023.0 / 1024.0));
        assert!(f16_to_f32(0x7c00).is_infinite() && f16_to_f32(0x7c00) > 0.0);
        assert!(f16_to_f32(0xfc00).is_infinite() && f16_to_f32(0xfc00) < 0.0);
        assert!(f16_to_f32(0x7e00).is_nan());
        assert!(f16_to_f32(0x7c01).is_nan());
    }

    #[test]
    fn pu_transfer_round_trip_is_exact_enough_across_hdr_range() {
        let x_max = pu_rcp_norm_scale();
        assert!(x_max > 3.0 && x_max < 3.2);
        let values = [
            0.0f32, 1.0e-7, 1.0e-6, PU_Y0, 1.0e-4, PU_Y1, 0.05, 0.1, 0.5, 1.0, 2.0, 6.0, 20.0,
            100.0, 1000.0, 65504.0,
        ];
        for y in values {
            let encoded = pu_forward_raw(y) * pu_norm_scale();
            assert!(encoded.is_finite(), "encoded {y} must be finite");
            assert!((0.0..=1.0001).contains(&encoded), "encoded {y} = {encoded}");
            let decoded = pu_inverse_raw(encoded * pu_rcp_norm_scale());
            let tolerance = (y * 2.0e-3).max(1.0e-7);
            assert!(
                (decoded - y).abs() <= tolerance,
                "PU round trip {y} -> {encoded} -> {decoded}"
            );
        }
    }

    #[test]
    fn packed_weights_have_ohwi_layout_and_expected_offsets() {
        let packed = packed_unet_weights().expect("embedded OIDN weights pack");
        assert_eq!(packed.layers.len(), 16);
        assert_eq!((packed.layers[0].in_c, packed.layers[0].out_c), (9, 32));
        assert_eq!((packed.layers[13].in_c, packed.layers[13].out_c), (41, 32));
        assert_eq!((packed.layers[15].in_c, packed.layers[15].out_c), (32, 3));
        let total: u64 = LAYER_SPECS
            .iter()
            .map(|&(_, ic, oc)| u64::from(oc) * u64::from(ic) * 9 + u64::from(oc))
            .sum();
        assert_eq!(packed.data.len() as u64, total);
        assert!(packed.data.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn tile_grid_covers_image_without_overlap_or_holes() {
        for (width, height) in [
            (1, 1),
            (96, 72),
            (256, 192),
            (512, 512),
            (513, 513),
            (600, 900),
            (1920, 1200),
        ] {
            let tiles = tile_grid(width, height);
            assert!(!tiles.is_empty());
            for tile in &tiles {
                assert!(tile.w % 16 == 0 && tile.h % 16 == 0);
                assert!(tile.w <= TILE_SIZE && tile.h <= TILE_SIZE);
                assert!(tile.x % 16 == 0 && tile.y % 16 == 0);
                if tile.x > 0 {
                    assert!(tile.write_lx0 >= TILE_OVERLAP);
                }
                if tile.x + tile.w < width {
                    assert!(tile.w - tile.write_lx1 >= TILE_OVERLAP);
                }
                if tile.y > 0 {
                    assert!(tile.write_ly0 >= TILE_OVERLAP);
                }
                if tile.y + tile.h < height {
                    assert!(tile.h - tile.write_ly1 >= TILE_OVERLAP);
                }
            }
            let mut coverage = vec![0u8; (width as usize) * (height as usize)];
            for tile in tiles {
                for ly in tile.write_ly0..tile.write_ly1 {
                    for lx in tile.write_lx0..tile.write_lx1 {
                        let px = tile.x + lx;
                        let py = tile.y + ly;
                        assert!(px < width && py < height, "write out of bounds");
                        let idx = py as usize * width as usize + px as usize;
                        coverage[idx] += 1;
                    }
                }
            }
            assert!(
                coverage.iter().all(|&count| count == 1),
                "tile write regions must partition {width}x{height}"
            );
        }
    }
}
