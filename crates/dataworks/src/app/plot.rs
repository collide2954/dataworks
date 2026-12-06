// SPDX-License-Identifier: Apache-2.0
//! Plots the Python agent sends: decoded once into pixels the console
//! draws, with the PNG kept so it can be saved as it came.

use std::path::PathBuf;
use std::sync::Arc;

use iced::Task;
use iced::advanced::image::{Handle, Id};

use super::{App, ConsoleEntry, Level, Message, blocking};

/// The agent draws figures at this multiple of their size; the console
/// shows them at their size, so they stay sharp on dense screens.
pub(crate) const PLOT_SCALE: f32 = 2.0;
/// The most pixels a plot may have, so a runaway figure cannot take the
/// IDE's memory.
const MAX_PIXELS: u64 = 64 * 1024 * 1024 / 4;

/// A plot in the console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plot {
    /// The decoded pixels.
    pub handle: Handle,
    /// Its size in pixels.
    pub width: u32,
    pub height: u32,
    /// The PNG as the agent sent it.
    pub png: Arc<[u8]>,
}

impl Plot {
    /// Decodes a PNG; `Err` says why it cannot be shown.
    pub(crate) fn decode(png: Vec<u8>) -> Result<Self, String> {
        let (width, height, rgba) = rgba(&png).map_err(|e| e.to_string())?;
        Ok(Self {
            handle: Handle::from_rgba(width, height, rgba),
            width,
            height,
            png: png.into(),
        })
    }

    /// The width it is shown at, in logical pixels.
    pub(crate) fn shown_width(&self) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "plot sizes are far below 2^24")]
        let w = self.width as f32;
        w / PLOT_SCALE
    }
}

/// The size and RGBA pixels of a PNG of any color type and depth.
fn rgba(png: &[u8]) -> Result<(u32, u32, Vec<u8>), png::DecodingError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let (w, h) = reader.info().size();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(png::DecodingError::LimitsExceeded);
    }
    let size = reader
        .output_buffer_size()
        .ok_or(png::DecodingError::LimitsExceeded)?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    let pixels = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, u8::MAX])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[g, a]| [g, g, g, a])
            .collect(),
        // Indexed images are expanded to RGB(A) by the transformations.
        png::ColorType::Grayscale | png::ColorType::Indexed => {
            buf.iter().flat_map(|&g| [g, g, g, u8::MAX]).collect()
        }
    };
    Ok((info.width, info.height, pixels))
}

/// Saving a plot.
#[derive(Debug, Clone)]
pub(crate) enum PlotEvent {
    /// Asks where to save the plot.
    Save(Id),
    /// Writes the PNG there, unless the dialog was cancelled.
    SaveTo(Arc<[u8]>, Option<PathBuf>),
    Saved(Result<PathBuf, String>),
}

fn find_plot(s: &super::Session, id: Id) -> Option<&Plot> {
    s.entries.iter().find_map(|e| match e {
        ConsoleEntry::Plot(p) if p.handle.id() == id => Some(p),
        _ => None,
    })
}

impl App {
    /// The plot in a console with this handle.
    pub(crate) fn plot(&self, id: Id) -> Option<&Plot> {
        self.consoles.iter().find_map(|s| find_plot(s, id))
    }

    /// The language of the console showing the plot with this handle.
    pub(crate) fn plot_lang(&self, id: Id) -> Option<super::Lang> {
        self.consoles
            .iter()
            .find(|s| find_plot(s, id).is_some())
            .map(|s| s.lang)
    }

    pub(super) fn plot_event(&mut self, event: PlotEvent) -> Task<Message> {
        match event {
            PlotEvent::Save(id) => {
                let Some(png) = self.plot(id).map(|p| Arc::clone(&p.png)) else {
                    return Task::none();
                };
                Task::perform(
                    dataworks_platform::save_file(
                        "Save Image".to_owned(),
                        self.explorer.root.clone(),
                        "plot.png".to_owned(),
                        vec![("PNG image".to_owned(), "png".to_owned())],
                    ),
                    move |path| Message::Plot(PlotEvent::SaveTo(Arc::clone(&png), path)),
                )
            }
            PlotEvent::SaveTo(png, Some(path)) => Task::perform(
                blocking(move || {
                    std::fs::write(&path, &png)
                        .map(|()| path)
                        .map_err(|e| e.to_string())
                }),
                |done| Message::Plot(PlotEvent::Saved(done)),
            ),
            PlotEvent::SaveTo(_, None) => Task::none(),
            PlotEvent::Saved(Ok(path)) => {
                self.log(Level::Info, format!("Saved the plot to {}", path.display()));
                Task::none()
            }
            PlotEvent::Saved(Err(e)) => {
                self.log(Level::Error, format!("Could not save the plot: {e}"));
                Task::none()
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A `w`×`h` PNG of `color` pixels, encoded as `color_type`.
    pub(crate) fn png_of(w: u32, h: u32, color_type: png::ColorType, pixel: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(color_type);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let data: Vec<u8> = (0..w * h).flat_map(|_| pixel.iter().copied()).collect();
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();
        out
    }

    #[test]
    fn decodes_every_color_type_to_rgba() {
        type Case<'a> = (png::ColorType, &'a [u8], [u8; 4]);
        let cases: [Case<'_>; 4] = [
            (png::ColorType::Rgba, &[1, 2, 3, 4], [1, 2, 3, 4]),
            (png::ColorType::Rgb, &[1, 2, 3], [1, 2, 3, 255]),
            (png::ColorType::GrayscaleAlpha, &[9, 7], [9, 9, 9, 7]),
            (png::ColorType::Grayscale, &[9], [9, 9, 9, 255]),
        ];
        for (color_type, pixel, want) in cases {
            let (w, h, rgba) = rgba(&png_of(3, 2, color_type, pixel)).unwrap();
            assert_eq!((w, h, rgba.len()), (3, 2, 24), "{color_type:?}");
            assert_eq!(rgba[..4], want, "{color_type:?}");
        }
    }

    #[test]
    fn keeps_the_png_and_halves_its_width() {
        let png = png_of(640, 2, png::ColorType::Rgb, &[0, 0, 0]);
        let plot = Plot::decode(png.clone()).unwrap();
        assert_eq!((plot.width, plot.height), (640, 2));
        assert_eq!(&plot.png[..], &png[..], "kept as sent");
        assert!((plot.shown_width() - 320.0).abs() < f32::EPSILON);
        assert!(Plot::decode(b"not a png".to_vec()).is_err(), "garbage");
    }
}
