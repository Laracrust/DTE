//! Draws a PDF417 barcode as a PNG image.

use super::Pdf417Barcode;
use crate::error::DteError;

/// Image settings of a PDF417 barcode, by default the ones of the printed SII stamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pdf417Renderer {
    /// Pixels per module width, from 1 to 20.
    pub scale: u32,
    /// Row height in module widths, from 1 to 10.
    pub ratio: u32,
    /// White border in pixels, from 0 to 50.
    pub padding: u32,
    /// Red, green and blue of the bars.
    pub color: [u8; 3],
    /// Red, green and blue behind the bars.
    pub background: [u8; 3],
}

impl Default for Pdf417Renderer {
    /// Returns black bars on white, scale 3, ratio 3 and a 20 pixel border.
    fn default() -> Self {
        Self {
            scale: 3,
            ratio: 3,
            padding: 20,
            color: [0; 3],
            background: [255; 3],
        }
    }
}

impl Pdf417Renderer {
    /// Returns the barcode as the bytes of a two-color PNG.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidBarcodeOption`] when a setting is out of range, or when the PNG
    /// cannot be written.
    pub fn render(&self, barcode: &Pdf417Barcode) -> Result<Vec<u8>, DteError> {
        self.validate()?;

        let modules: Vec<Vec<bool>> = barcode
            .row_patterns()
            .iter()
            .map(|row| to_modules(row))
            .collect();
        // Every row has the same count of modules, and an encoded barcode has at least three.
        let width = modules[0].len() as u32 * self.scale + 2 * self.padding;
        let height = modules.len() as u32 * self.scale * self.ratio + 2 * self.padding;

        // One palette index per pixel: 0 is the background, 1 is a bar.
        let border = vec![0; (width * self.padding) as usize];
        let mut pixels = border.clone();

        for row in &modules {
            let mut line = vec![0; self.padding as usize];

            for &module in row {
                line.resize(line.len() + self.scale as usize, u8::from(module));
            }

            line.resize(width as usize, 0);
            pixels.extend(line.repeat((self.scale * self.ratio) as usize));
        }

        pixels.extend(border);

        self.to_png(width, height, &pixels)
    }

    /// Checks every setting is in the range the PHP renderer accepts.
    fn validate(&self) -> Result<(), DteError> {
        let errors: Vec<String> = [
            ("scale", self.scale, 1, 20),
            ("ratio", self.ratio, 1, 10),
            ("padding", self.padding, 0, 50),
        ]
        .into_iter()
        .filter(|&(_, value, minimum, maximum)| !(minimum..=maximum).contains(&value))
        .map(|(option, value, minimum, maximum)| {
            format!(
                "Invalid option \"{option}\": \"{value}\". Expected an integer between {minimum} and {maximum}."
            )
        })
        .collect();

        if errors.is_empty() {
            return Ok(());
        }

        Err(DteError::InvalidBarcodeOption(errors.join("\n")))
    }

    /// Writes palette indexes, one byte per pixel, as an indexed PNG.
    fn to_png(self, width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, DteError> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);

        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_palette([self.background, self.color].concat());

        encoder
            .write_header()
            .and_then(|mut writer| {
                writer.write_image_data(pixels)?;
                writer.finish()
            })
            .map_err(|error| DteError::InvalidBarcodeOption(error.to_string()))?;

        Ok(bytes)
    }
}

/// Spreads the patterns of a row into modules, most significant bit first; `true` is a bar.
fn to_modules(patterns: &[u32]) -> Vec<bool> {
    patterns
        .iter()
        .flat_map(|&pattern| {
            (0..u32::BITS - pattern.leading_zeros())
                .rev()
                .map(move |bit| pattern >> bit & 1 == 1)
        })
        .collect()
}
