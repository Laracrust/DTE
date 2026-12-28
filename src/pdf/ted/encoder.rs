//! Turns bytes into the code words and bar patterns of a PDF417 barcode (byte compaction).

use base64::{Engine, engine::general_purpose::STANDARD};

use super::Pdf417Renderer;
use super::tables::{FACTORS, PATTERNS};
use crate::error::DteError;

/// Pattern that opens every row.
const START_PATTERN: u32 = 0x1FEA8;
/// Pattern that closes every row.
const STOP_PATTERN: u32 = 0x3FA29;
/// Code word that fills the last row.
const PADDING: u32 = 900;
/// Modulus of the PDF417 code words.
const FIELD: u32 = 929;

/// The code words and bar patterns of an encoded barcode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pdf417Barcode {
    code_words: Vec<u32>,
    row_patterns: Vec<Vec<u32>>,
    columns: usize,
    security_level: u8,
}

impl Pdf417Barcode {
    /// Returns the length, data, padding and error correction words, in reading order.
    #[must_use]
    pub fn code_words(&self) -> &[u32] {
        &self.code_words
    }

    /// Returns the bar patterns of each row; the set bits are black modules.
    #[must_use]
    pub fn row_patterns(&self) -> &[Vec<u32>] {
        &self.row_patterns
    }

    /// Returns how many rows the barcode has.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.row_patterns.len()
    }

    /// Returns how many data columns each row has.
    #[must_use]
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// Returns the error correction level, from 0 to 8.
    #[must_use]
    pub fn security_level(&self) -> u8 {
        self.security_level
    }
}

/// Encodes bytes into PDF417, by default with 9 columns and security level 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pdf417Encoder {
    columns: usize,
    security_level: u8,
}

impl Default for Pdf417Encoder {
    /// Returns the encoder the SII stamp uses.
    fn default() -> Self {
        Self {
            columns: 9,
            security_level: 5,
        }
    }
}

impl Pdf417Encoder {
    /// Sets how many data columns each row has.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidBarcodeOption`] outside 1 to 30.
    pub fn with_columns(mut self, columns: usize) -> Result<Self, DteError> {
        if !(1..=30).contains(&columns) {
            return Err(DteError::InvalidBarcodeOption(format!(
                "Column count must be between 1 and 30. Given: {columns}"
            )));
        }

        self.columns = columns;

        Ok(self)
    }

    /// Sets the error correction level: higher levels survive more damage and take more space.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidBarcodeOption`] above 8.
    pub fn with_security_level(mut self, security_level: u8) -> Result<Self, DteError> {
        if security_level > 8 {
            return Err(DteError::InvalidBarcodeOption(format!(
                "Security level must be between 0 and 8. Given: {security_level}"
            )));
        }

        self.security_level = security_level;

        Ok(self)
    }

    /// Returns how many data columns each row has.
    #[must_use]
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// Returns the error correction level.
    #[must_use]
    pub fn security_level(&self) -> u8 {
        self.security_level
    }

    /// Encodes the bytes of a TED, which SII reads as ISO-8859-1.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::BarcodeLimits`] when the data needs fewer than 3 rows, more than 90
    /// rows or more than 925 code words at these settings.
    pub fn encode(&self, data: &[u8]) -> Result<Pdf417Barcode, DteError> {
        let code_words = self.to_code_words(data);
        let rows = code_words.len().div_ceil(self.columns);

        if !(3..=90).contains(&rows) {
            return Err(DteError::BarcodeLimits(format!(
                "Barcode must have between 3 and 90 rows. Got: {rows}"
            )));
        }

        if code_words.len() > 925 {
            return Err(DteError::BarcodeLimits(format!(
                "Barcode exceeds maximum of 925 code words. Got: {}",
                code_words.len()
            )));
        }

        let row_patterns = code_words
            .chunks(self.columns)
            .enumerate()
            .map(|(row, words)| self.to_row_pattern(row, rows, words))
            .collect();

        Ok(Pdf417Barcode {
            code_words,
            row_patterns,
            columns: self.columns,
            security_level: self.security_level,
        })
    }

    /// Returns the barcode of the data as a `data:image/png;base64,` URI, ready for an `img` tag.
    ///
    /// # Errors
    ///
    /// Fails as [`Pdf417Encoder::encode`] and [`Pdf417Renderer::render`] do.
    pub fn generate(&self, data: &[u8]) -> Result<String, DteError> {
        let png = Pdf417Renderer::default().render(&self.encode(data)?)?;

        Ok(format!("data:image/png;base64,{}", STANDARD.encode(png)))
    }

    /// Returns the length word, the compacted data, the padding and the error correction words.
    fn to_code_words(self, data: &[u8]) -> Vec<u32> {
        // 924 announces a multiple of six bytes, 901 any other length.
        let latch = if data.len().is_multiple_of(6) {
            924
        } else {
            901
        };
        // The first word is the length, known once the padding is in place.
        let mut words = vec![0, latch];

        // Six bytes are one base-256 number written as five base-900 words; a shorter tail stays
        // one word per byte.
        for chunk in data.chunks(6) {
            if chunk.len() < 6 {
                words.extend(chunk.iter().copied().map(u32::from));
                continue;
            }

            let number = chunk
                .iter()
                .fold(0_u64, |number, &byte| number << 8 | u64::from(byte));

            words.extend(
                (0..5)
                    .rev()
                    .map(|power| (number / 900_u64.pow(power) % 900) as u32),
            );
        }

        // Data, padding and correction words together fill whole rows.
        let correction_count = 2 << self.security_level;
        let total = (words.len() + correction_count).next_multiple_of(self.columns);

        words.resize(total - correction_count, PADDING);
        words[0] = words.len() as u32;
        words.extend(self.correction_words(&words));

        words
    }

    /// Returns the Reed-Solomon words that let a reader repair the data words.
    fn correction_words(self, data_words: &[u32]) -> Vec<u32> {
        let factors = &FACTORS[usize::from(self.security_level)];
        let mut remainder = vec![0; factors.len()];

        // Polynomial division modulo 929, highest coefficient last in `remainder`.
        for &word in data_words {
            let feedback = (word + remainder[factors.len() - 1]) % FIELD;

            for index in (0..factors.len()).rev() {
                let previous = if index == 0 { 0 } else { remainder[index - 1] };

                remainder[index] = (previous + FIELD - feedback * factors[index] % FIELD) % FIELD;
            }
        }

        remainder
            .into_iter()
            .rev()
            .map(|word| (FIELD - word) % FIELD)
            .collect()
    }

    /// Returns the patterns of one row: start, left indicator, data, right indicator and stop.
    fn to_row_pattern(self, row: usize, rows: usize, words: &[u32]) -> Vec<u32> {
        let cluster = row % 3;
        // The indicators spread the row count, column count and level over each three rows.
        let row_count = (rows - 1) / 3;
        let level = usize::from(self.security_level) * 3 + (rows - 1) % 3;
        let column_count = self.columns - 1;
        let (left, right) = match cluster {
            0 => (row_count, column_count),
            1 => (level, row_count),
            _ => (column_count, level),
        };
        let base = 30 * (row / 3);
        let patterns = &PATTERNS[cluster];

        let mut pattern = vec![START_PATTERN, patterns[base + left]];
        pattern.extend(words.iter().map(|&word| patterns[word as usize]));
        pattern.extend([patterns[base + right], STOP_PATTERN]);

        pattern
    }
}
