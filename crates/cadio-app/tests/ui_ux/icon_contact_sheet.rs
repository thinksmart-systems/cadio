//! Rasterize the SVG catalog at both toolbar sizes in both native themes.
use cadio_app::{
    icons::{CadioIcon, IconStyle, resolve_semantic_svg},
    theme,
};
use image::{Rgba, RgbaImage};
use std::{collections::BTreeSet, path::PathBuf};
fn rgba_u8(c: nsh_core::Rgba) -> [u8; 4] {
    [
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn composite_over_tile(
    sheet: &mut RgbaImage,
    dst_x: u32,
    dst_y: u32,
    tile_bg: [u8; 4],
    src_w: u32,
    src_h: u32,
    rgba_bytes: &[u8],
) -> (usize, u8) {
    let mut non_empty = 0usize;
    let mut max_contrast = 0u8;
    for py in 0..src_h {
        for px in 0..src_w {
            let idx = ((py * src_w + px) * 4) as usize;
            let r = rgba_bytes[idx];
            let g = rgba_bytes[idx + 1];
            let b = rgba_bytes[idx + 2];
            let a = rgba_bytes[idx + 3];
            if a >= 128 {
                non_empty += 1;
            }
            let alpha = a as f32 / 255.0;
            // resvg produces premultiplied RGBA.
            let blend = |fg: u8, bg: u8| -> u8 {
                let fg_f = (fg as f32).min(a as f32);
                (fg_f + (bg as f32) * (1.0 - alpha))
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            let out_r = blend(r, tile_bg[0]);
            let out_g = blend(g, tile_bg[1]);
            let out_b = blend(b, tile_bg[2]);
            let delta = out_r
                .abs_diff(tile_bg[0])
                .max(out_g.abs_diff(tile_bg[1]))
                .max(out_b.abs_diff(tile_bg[2]));
            if delta > max_contrast {
                max_contrast = delta;
            }
            sheet.put_pixel(dst_x + px, dst_y + py, Rgba([out_r, out_g, out_b, 255]));
        }
    }
    (non_empty, max_contrast)
}

#[test]
fn dark_and_light_icon_contact_sheet_png() {
    let dark_tokens = theme::tokens(true);
    let light_tokens = theme::tokens(false);

    let cols = 12u32;
    let rows = (CadioIcon::ALL.len() as u32).div_ceil(cols);
    // Cell layout: Dark tile (48px @2x + gap + 32px @2x) | Light tile (48px @2x + gap + 32px @2x)
    let pad = 8u32;
    let half_w = pad + 48 + 8 + 32 + pad; // 104 px per theme half
    let cell_w = half_w * 2 + 2; // 210 px per icon cell
    let cell_h = pad + 48 + pad; // 64 px per row
    let sheet_w = cols * cell_w + pad * 2;
    let sheet_h = rows * cell_h + pad * 2;

    let sheet_bg = rgba_u8(dark_tokens.viewport);
    let mut sheet = RgbaImage::from_pixel(sheet_w, sheet_h, Rgba(sheet_bg));
    let dark_card = rgba_u8(dark_tokens.card);
    let light_card = rgba_u8(light_tokens.card);

    for (idx, &icon) in CadioIcon::ALL.iter().enumerate() {
        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;
        let cell_x = pad + col * cell_w;
        let cell_y = pad + row * cell_h;

        // Paint Dark and Light tile backgrounds
        for y in cell_y..(cell_y + cell_h - 2) {
            for x in cell_x..(cell_x + half_w) {
                sheet.put_pixel(x, y, Rgba(dark_card));
            }
            for x in (cell_x + half_w)..(cell_x + half_w * 2) {
                sheet.put_pixel(x, y, Rgba(light_card));
            }
        }

        for (dark, tokens, tile_bg, base_x) in [
            (true, &dark_tokens, dark_card, cell_x),
            (false, &light_tokens, light_card, cell_x + half_w),
        ] {
            for (size_px, offset_x, offset_y) in
                [(24.0_f32, pad, pad), (16.0_f32, pad + 48 + 8, pad + 8)]
            {
                let target_px = (size_px * 2.0) as u32;
                let raw = match icon.semantic_svg() {
                    Some(template) => resolve_semantic_svg(template, tokens, false),
                    None => {
                        let [r, g, b, _] = rgba_u8(tokens.ink);
                        icon.svg()
                            .replace("currentColor", &format!("#{r:02x}{g:02x}{b:02x}"))
                    }
                };
                let tree = resvg::usvg::Tree::from_str(&raw, &Default::default())
                    .expect("parse the production SVG");
                let mut pixmap = resvg::tiny_skia::Pixmap::new(target_px, target_px).unwrap();
                let transform = resvg::tiny_skia::Transform::from_scale(
                    target_px as f32 / tree.size().width(),
                    target_px as f32 / tree.size().height(),
                );
                resvg::render(&tree, transform, &mut pixmap.as_mut());
                let bytes = pixmap.data();
                let (non_empty, max_contrast) = composite_over_tile(
                    &mut sheet,
                    base_x + offset_x,
                    cell_y + offset_y,
                    tile_bg,
                    target_px,
                    target_px,
                    bytes,
                );
                assert!(
                    non_empty >= 12,
                    "{icon:?} dark={dark} size={size_px} rendered too sparse ({non_empty} px)"
                );
                assert!(
                    max_contrast >= 40,
                    "{icon:?} dark={dark} size={size_px} contrast against card too low ({max_contrast})"
                );

                if icon.style() == IconStyle::Semantic {
                    let mut distinct_rgb = BTreeSet::new();
                    for &[r, g, b, a] in bytes.as_chunks::<4>().0 {
                        if a >= 200 {
                            distinct_rgb.insert((r, g, b));
                        }
                    }
                    assert!(
                        distinct_rgb.len() > 1,
                        "{icon:?} semantic icon must have >1 visible RGB tone at dark={dark} size={size_px}"
                    );
                }
            }
        }
    }

    let out_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&out_dir).expect("create contact sheet dir");
    let out_path = out_dir.join("wave26_icon_contact_sheet.png");
    sheet
        .save(&out_path)
        .unwrap_or_else(|err| panic!("save contact sheet to {}: {err}", out_path.display()));
    assert!(out_path.exists());

    let decoded = image::open(&out_path).expect("contact sheet PNG must decode cleanly");
    assert_eq!(decoded.width(), sheet_w);
    assert_eq!(decoded.height(), sheet_h);
    println!("CONTACT_SHEET_PATH={}", out_path.display());
}
