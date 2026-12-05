// SPDX-License-Identifier: Apache-2.0
//! `cargo xtask icons`: rasterizes `assets/logo/dataworks.svg` into the
//! app icons every platform needs, so they are always generated from the
//! one source and never edited by hand. `--check` fails if the committed
//! icons are stale.

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use resvg::{tiny_skia, usvg};

use crate::say;

/// Square PNG sizes: Linux hicolor sizes, the window icon and the
/// sources of the ICO and ICNS files.
pub(crate) const SIZES: [u32; 9] = [16, 24, 32, 48, 64, 128, 256, 512, 1024];
/// Sizes in the Windows `.ico`.
const ICO: [u32; 6] = [16, 24, 32, 48, 64, 256];
/// macOS icon types and their pixel sizes (`iconutil`'s set).
const ICNS: [(&[u8; 4], u32); 10] = [
    (b"icp4", 16),
    (b"icp5", 32),
    (b"ic11", 32),
    (b"icp6", 64),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
];
/// macOS icons sit inside Apple's grid: an 824 px body on a 1024 px canvas.
const MAC_BODY: f32 = 824.0 / 1024.0;

/// Generates (or with `check`, verifies) `assets/icons`.
pub(crate) fn icons(root: &Path, check: bool) -> Result<()> {
    let svg = fs::read(root.join("assets/logo/dataworks.svg")).context("reading the logo")?;
    let tree =
        usvg::Tree::from_data(&svg, &usvg::Options::default()).context("parsing the logo")?;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for size in SIZES {
        files.push((format!("dataworks-{size}.png"), render(&tree, size, 1.0)?));
    }
    let ico: Vec<Vec<u8>> = ICO
        .iter()
        .map(|&s| render(&tree, s, 1.0))
        .collect::<Result<_>>()?;
    files.push(("dataworks.ico".to_owned(), ico_file(&ICO, &ico)));
    let mut icns = Vec::new();
    for (kind, size) in ICNS {
        icns.push((*kind, render(&tree, size, MAC_BODY)?));
    }
    icns.push((*b"ic10", render(&tree, 1024, MAC_BODY)?));
    files.push(("dataworks.icns".to_owned(), icns_file(&icns)));

    let dir = root.join("assets/icons");
    let mut stale = Vec::new();
    for (name, bytes) in &files {
        let path = dir.join(name);
        if fs::read(&path).ok().as_ref() == Some(bytes) {
            continue;
        }
        if check {
            stale.push(name.clone());
        } else {
            fs::create_dir_all(&dir)?;
            fs::write(&path, bytes).with_context(|| format!("writing {name}"))?;
            say(&format!("wrote assets/icons/{name}"));
        }
    }
    if !stale.is_empty() {
        bail!(
            "icons are stale ({}); run `cargo xtask icons`",
            stale.join(", ")
        );
    }
    say("icons are up to date");
    Ok(())
}

/// Renders the logo as a `size`-pixel PNG, its body scaled by `body`
/// around the center.
fn render(tree: &usvg::Tree, size: u32, body: f32) -> Result<Vec<u8>> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).context("empty icon")?;
    #[expect(clippy::cast_precision_loss, reason = "icon sizes are small")]
    let pixels = size as f32;
    let scale = pixels / tree.size().width() * body;
    let inset = pixels * (1.0 - body) / 2.0;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(inset, inset);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    // tiny-skia stores premultiplied colors; PNG wants them straight.
    let mut rgba = Vec::with_capacity(pixmap.data().len());
    for p in pixmap.pixels() {
        let c = p.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgba)?;
    writer.finish()?;
    Ok(out)
}

/// A Windows icon holding PNG images (Vista and later).
fn ico_file(sizes: &[u32], images: &[Vec<u8>]) -> Vec<u8> {
    let count = u16::try_from(images.len()).unwrap_or(u16::MAX);
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (&size, png) in sizes.iter().zip(images) {
        // 256 is written as 0.
        let side = u8::try_from(size).unwrap_or(0);
        out.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&len32(png.len()).to_le_bytes());
        out.extend_from_slice(&len32(offset).to_le_bytes());
        offset += png.len();
    }
    for png in images {
        out.extend_from_slice(png);
    }
    out
}

/// A macOS icon family holding PNG images.
fn icns_file(images: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let body: usize = images.iter().map(|(_, png)| 8 + png.len()).sum();
    let mut out = Vec::with_capacity(8 + body);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&len32(8 + body).to_be_bytes());
    for (kind, png) in images {
        out.extend_from_slice(kind);
        out.extend_from_slice(&len32(8 + png.len()).to_be_bytes());
        out.extend_from_slice(png);
    }
    out
}

fn len32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ico_directory_points_at_each_image() {
        let ico = ico_file(&[16, 256], &[vec![1, 2, 3], vec![4]]);
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 2, 0], "header, two images");
        assert_eq!(ico[6], 16, "first width");
        assert_eq!(ico[22], 0, "256 is written as 0");
        assert_eq!(&ico[18..22], &38u32.to_le_bytes(), "first offset");
        assert_eq!(&ico[34..38], &41u32.to_le_bytes(), "second offset");
        assert_eq!(&ico[38..], &[1, 2, 3, 4], "the images");
    }

    #[test]
    fn icns_lengths_include_headers() {
        let icns = icns_file(&[(*b"ic07", vec![9; 4])]);
        assert_eq!(&icns[..4], b"icns", "magic");
        assert_eq!(&icns[4..8], &20u32.to_be_bytes(), "whole file");
        assert_eq!(&icns[8..12], b"ic07", "type");
        assert_eq!(&icns[12..16], &12u32.to_be_bytes(), "entry");
    }

    #[test]
    fn renders_the_logo_opaque_in_the_middle() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8" fill="#ff0000"/></svg>"##;
        let tree = usvg::Tree::from_data(svg.as_bytes(), &usvg::Options::default()).unwrap();
        let png = render(&tree, 16, 0.5).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let _info = reader.next_frame(&mut buf).unwrap();
        let at = |x: usize, y: usize| &buf[(y * 16 + x) * 4..(y * 16 + x) * 4 + 4];
        assert_eq!(at(8, 8), &[255, 0, 0, 255], "body");
        assert_eq!(at(1, 1)[3], 0, "inset corner");
    }
}
