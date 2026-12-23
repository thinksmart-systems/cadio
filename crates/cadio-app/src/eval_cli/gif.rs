//! Animated GIF89a encoding for `cadio eval --animate-gif`.

/// Decode a sequence of PNG frames and encode them as a looping GIF89a animation.
pub(crate) fn encode_png_frames_to_gif(
    png_frames: &[Vec<u8>],
    fps: u16,
) -> Result<Vec<u8>, String> {
    if png_frames.is_empty() {
        return Err("cannot encode animated GIF with zero frames".to_owned());
    }
    let mut width = 0u32;
    let mut height = 0u32;
    let mut rgba_frames = Vec::with_capacity(png_frames.len());
    for (idx, bytes) in png_frames.iter().enumerate() {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|err| format!("failed to decode animation frame {idx}: {err}"))?
            .to_rgba8();
        if idx == 0 {
            width = img.width();
            height = img.height();
        } else if img.width() != width || img.height() != height {
            return Err(format!(
                "animation frame {idx} size {}x{} does not match first frame {width}x{height}",
                img.width(),
                img.height()
            ));
        }
        rgba_frames.push(img.into_raw());
    }
    encode_rgba_frames_to_gif(&rgba_frames, width, height, fps)
}

/// Pure-Rust GIF89a encoder with a 256-color global palette (6x6x6 RGB cube + 40 studio greys)
/// and standard variable-width LZW compression.
fn encode_rgba_frames_to_gif(
    frames: &[Vec<u8>],
    width: u32,
    height: u32,
    fps: u16,
) -> Result<Vec<u8>, String> {
    let w = u16::try_from(width).map_err(|_| format!("GIF width {width} exceeds u16::MAX"))?;
    let h = u16::try_from(height).map_err(|_| format!("GIF height {height} exceeds u16::MAX"))?;
    if w == 0 || h == 0 || frames.is_empty() {
        return Err("GIF requires non-empty frames with non-zero dimensions".to_owned());
    }
    let palette = build_studio_palette();
    let delay_cs = ((100.0 / f64::from(fps.max(1))).round() as u16).max(2);

    let mut out =
        Vec::with_capacity(frames.len() * (width as usize * height as usize / 4).max(256));
    // GIF89a header
    out.extend_from_slice(b"GIF89a");
    // Logical Screen Descriptor: Global Color Table = 1, 8-bit color, 256 entries (size = 7)
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.push(0xF7);
    out.push(0x00);
    out.push(0x00);
    // Global Color Table (256 * 3 bytes)
    for rgb in &palette {
        out.extend_from_slice(rgb);
    }
    // NETSCAPE2.0 Application Extension for infinite looping
    out.extend_from_slice(&[
        0x21, 0xFF, 0x0B, b'N', b'E', b'T', b'S', b'C', b'A', b'P', b'E', b'2', b'.', b'0', 0x03,
        0x01, 0x00, 0x00, 0x00,
    ]);

    let pixel_count = usize::from(w) * usize::from(h);
    let mut indexed = vec![0u8; pixel_count];
    for frame in frames {
        if frame.len() != pixel_count * 4 {
            return Err("unexpected RGBA frame buffer length for GIF encoding".to_owned());
        }
        for (dst, px) in indexed.iter_mut().zip(frame.as_chunks::<4>().0) {
            *dst = quantize_studio_rgb(px[0], px[1], px[2], &palette);
        }
        // Graphic Control Extension (disposal = 1 keep, no transparency)
        out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04]);
        out.extend_from_slice(&delay_cs.to_le_bytes());
        out.extend_from_slice(&[0x00, 0x00]);
        // Image Descriptor
        out.push(0x2C);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.push(0x00);
        // LZW Minimum Code Size = 8
        out.push(8);
        lzw_encode_gif(&indexed, &mut out);
    }
    // GIF Trailer
    out.push(0x3B);
    Ok(out)
}

fn build_studio_palette() -> [[u8; 3]; 256] {
    let mut palette = [[0u8; 3]; 256];
    let mut idx = 0usize;
    for r in 0..6u8 {
        for g in 0..6u8 {
            for b in 0..6u8 {
                palette[idx] = [r * 51, g * 51, b * 51];
                idx += 1;
            }
        }
    }
    // 40 studio grayscale entries spanning [6..249] for smooth metallic/clay shading
    for step in 0..40u16 {
        let v = ((step * 243) / 39 + 6) as u8;
        palette[idx] = [v, v, v];
        idx += 1;
    }
    palette
}

#[inline]
fn quantize_studio_rgb(r: u8, g: u8, b: u8, palette: &[[u8; 3]; 256]) -> u8 {
    let ri = ((u16::from(r) * 5 + 127) / 255) as usize;
    let gi = ((u16::from(g) * 5 + 127) / 255) as usize;
    let bi = ((u16::from(b) * 5 + 127) / 255) as usize;
    let cube_idx = ri * 36 + gi * 6 + bi;
    let c = palette[cube_idx];
    let cube_err = color_dist_sq(r, g, b, c[0], c[1], c[2]);

    let luma = ((u16::from(r) * 77 + u16::from(g) * 150 + u16::from(b) * 29) >> 8) as i32;
    let gray_step = (((luma - 6) * 39 + 121) / 243).clamp(0, 39) as usize;
    let gray_idx = 216 + gray_step;
    let gr = palette[gray_idx];
    let gray_err = color_dist_sq(r, g, b, gr[0], gr[1], gr[2]);

    if gray_err < cube_err {
        gray_idx as u8
    } else {
        cube_idx as u8
    }
}

#[inline]
fn color_dist_sq(r0: u8, g0: u8, b0: u8, r1: u8, g1: u8, b1: u8) -> u32 {
    let dr = i32::from(r0) - i32::from(r1);
    let dg = i32::from(g0) - i32::from(g1);
    let db = i32::from(b0) - i32::from(b1);
    (dr * dr + dg * dg + db * db) as u32
}

struct GifBitWriter<'a> {
    out: &'a mut Vec<u8>,
    sub_block: [u8; 255],
    sub_len: usize,
    bit_buf: u32,
    bit_count: u8,
}

impl<'a> GifBitWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self {
            out,
            sub_block: [0; 255],
            sub_len: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    #[inline]
    fn write_code(&mut self, code: u16, width: u8) {
        self.bit_buf |= u32::from(code) << self.bit_count;
        self.bit_count += width;
        while self.bit_count >= 8 {
            self.push_byte((self.bit_buf & 0xFF) as u8);
            self.bit_buf >>= 8;
            self.bit_count -= 8;
        }
    }

    #[inline]
    fn push_byte(&mut self, b: u8) {
        self.sub_block[self.sub_len] = b;
        self.sub_len += 1;
        if self.sub_len == 255 {
            self.flush_sub_block();
        }
    }

    fn flush_sub_block(&mut self) {
        if self.sub_len > 0 {
            self.out.push(self.sub_len as u8);
            self.out.extend_from_slice(&self.sub_block[..self.sub_len]);
            self.sub_len = 0;
        }
    }

    fn finish(mut self) {
        if self.bit_count > 0 {
            self.push_byte((self.bit_buf & 0xFF) as u8);
        }
        self.flush_sub_block();
        self.out.push(0x00);
    }
}

fn lzw_encode_gif(pixels: &[u8], out: &mut Vec<u8>) {
    const CLEAR: u16 = 256;
    const EOI: u16 = 257;
    const FIRST_FREE: u16 = 258;
    const MAX_CODE: u16 = 4095;

    let mut writer = GifBitWriter::new(out);
    let mut first_child = vec![0u16; 4096];
    let mut next_sibling = vec![0u16; 4096];
    let mut child_sym = vec![0u8; 4096];

    let mut code_size: u8 = 9;
    let mut next_code: u16 = FIRST_FREE;
    writer.write_code(CLEAR, code_size);

    if let Some((&first, rest)) = pixels.split_first() {
        let mut prefix = u16::from(first);
        for &sym in rest {
            let mut found = 0u16;
            let mut cur = first_child[usize::from(prefix)];
            while cur != 0 {
                if child_sym[usize::from(cur)] == sym {
                    found = cur;
                    break;
                }
                cur = next_sibling[usize::from(cur)];
            }
            if found != 0 {
                prefix = found;
            } else {
                writer.write_code(prefix, code_size);
                if next_code <= MAX_CODE {
                    let code = next_code;
                    child_sym[usize::from(code)] = sym;
                    next_sibling[usize::from(code)] = first_child[usize::from(prefix)];
                    first_child[usize::from(prefix)] = code;
                    first_child[usize::from(code)] = 0;
                    next_code += 1;
                    if next_code > (1u16 << code_size) && code_size < 12 {
                        code_size += 1;
                    }
                } else {
                    writer.write_code(CLEAR, code_size);
                    first_child.fill(0);
                    code_size = 9;
                    next_code = FIRST_FREE;
                }
                prefix = u16::from(sym);
            }
        }
        writer.write_code(prefix, code_size);
    }
    writer.write_code(EOI, code_size);
    writer.finish();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_rgba_frames_produces_valid_looping_gif89a() {
        let frame_a = [40u8, 80, 200, 255].repeat(16);
        let frame_b = [200u8, 100, 40, 255].repeat(16);
        let gif = encode_rgba_frames_to_gif(&[frame_a, frame_b], 4, 4, 12).expect("gif bytes");
        assert!(gif.starts_with(b"GIF89a"));
        assert_eq!(gif.last(), Some(&0x3B));
        assert!(gif.windows(11).any(|w| w == b"NETSCAPE2.0"));
        let gce_count = gif
            .windows(4)
            .filter(|w| *w == [0x21, 0xF9, 0x04, 0x04])
            .count();
        assert_eq!(gce_count, 2);
    }
}
