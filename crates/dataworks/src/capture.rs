// SPDX-License-Identifier: Apache-2.0
//! Saving window screenshots as PNG (docs, CI visual checks).

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

/// Encodes tightly packed RGBA8 pixels as a PNG file.
pub(crate) fn save_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let expected = u64::from(width) * u64::from(height) * 4;
    if rgba.len() as u64 != expected {
        return Err(format!(
            "expected {expected} bytes of RGBA, got {}",
            rgba.len()
        ));
    }
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(rgba).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_valid_png() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("nested/shot.png");
        save_png(&p, 2, 1, &[255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[1..4], b"PNG", "png signature");
    }

    #[test]
    fn rejects_bad_buffers_and_paths() {
        let d = tempfile::tempdir().unwrap();
        assert!(
            save_png(&d.path().join("x.png"), 2, 2, &[0; 3])
                .unwrap_err()
                .contains("expected"),
            "size"
        );
        let blocker = d.path().join("file");
        std::fs::write(&blocker, "").unwrap();
        assert!(
            save_png(&blocker.join("x.png"), 1, 1, &[0; 4]).is_err(),
            "parent is a file"
        );
    }
}
