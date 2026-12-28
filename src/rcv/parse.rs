//! The `;` separated export of the SII portal.

use std::io::{BufRead, Read};

use laracrust_rut::Rut;
use laravel::time::civil::Date;

use crate::data::RcvRecord;
use crate::encoding::from_latin1;
use crate::enums::{DteType, RcvType};
use crate::error::DteError;

/// Longest record accepted, so a file without line breaks can't fill the memory.
const MAX_RECORD_BYTES: u64 = 64 * 1024;

/// Iterates the documents of an export, one line at a time. Rows of an unknown type and summary
/// lines are skipped.
pub struct RcvReader<R> {
    source: R,
    kind: RcvType,
    company: Rut,
    headers: Vec<String>,
}

impl<R: BufRead> RcvReader<R> {
    /// Reads the header line.
    ///
    /// # Errors
    ///
    /// Returns the failure of reading.
    pub fn new(source: R, kind: RcvType, company: Rut) -> Result<Self, DteError> {
        let mut reader = Self {
            source,
            kind,
            company,
            headers: Vec::new(),
        };

        if let Some(header) = reader.fields()? {
            reader.headers = header
                .iter()
                .map(|name| name.trim_start_matches('\u{feff}').trim().to_owned())
                .collect();
        }

        Ok(reader)
    }

    /// The fields of the next record; a quoted field may hold `;` and line breaks.
    fn fields(&mut self) -> Result<Option<Vec<String>>, DteError> {
        let mut record = String::new();

        loop {
            let mut line = Vec::new();
            let read = (&mut self.source)
                .take(MAX_RECORD_BYTES)
                .read_until(b'\n', &mut line)
                .map_err(|error| DteError::Rcv(format!("The RCV can't be read: {error}")))?;

            if read == 0 {
                if record.is_empty() {
                    return Ok(None);
                }
                break;
            }

            match String::from_utf8(line) {
                Ok(text) => record.push_str(&text),
                Err(error) => record.push_str(&from_latin1(error.as_bytes())),
            }

            if record.len() as u64 >= MAX_RECORD_BYTES {
                return Err(DteError::Rcv("A RCV record is too long.".to_owned()));
            }
            if record.matches('"').count().is_multiple_of(2) {
                break;
            }
        }

        Ok(Some(split(record.trim_end_matches(['\r', '\n']))))
    }

    /// Reads a row by header name.
    fn record(&self, fields: &[String]) -> Option<Result<RcvRecord, DteError>> {
        let get = |name: &str| {
            let index = self.headers.iter().position(|header| header == name)?;
            fields.get(index).map(|value| value.trim())
        };
        let kind = DteType::from_code(get("Tipo Doc")?.parse().ok()?)?;
        let rut = |name: &str| {
            Rut::parse(get(name).unwrap_or_default())
                .map_err(|_| DteError::Rcv(format!("The RCV has an unreadable {name}.")))
        };
        let (issuer, receiver) = match self.kind {
            RcvType::Purchases => match rut("RUT Proveedor") {
                Ok(issuer) => (Ok(issuer), Ok(self.company.clone())),
                Err(error) => (Err(error), Ok(self.company.clone())),
            },
            RcvType::Sales => (Ok(self.company.clone()), rut("Rut cliente")),
        };
        let amount = get("Monto Total")
            .or_else(|| get("Monto total"))
            .unwrap_or("0")
            .replace(',', ".");

        Some(issuer.and_then(|issuer| {
            Ok(RcvRecord {
                issuer,
                receiver: receiver?,
                document_type: kind,
                folio: get("Folio").and_then(|text| text.parse().ok()).unwrap_or(0),
                // `as` saturates, and a number that can't be read counts as zero, as in PHP.
                amount_total: amount
                    .parse::<f64>()
                    .map_or(0, |total| total.round() as i64),
                characterization: get("Tipo Compra")
                    .or_else(|| get("Tipo Venta"))
                    .unwrap_or("Del Giro")
                    .to_owned(),
                issued_on: get("Fecha Docto").and_then(date),
                received_on: get("Fecha Recepcion").and_then(date),
                acknowledged_at: get("Fecha Acuse").and_then(date),
            })
        }))
    }
}

impl<R: BufRead> Iterator for RcvReader<R> {
    type Item = Result<RcvRecord, DteError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let fields = match self.fields() {
                Ok(fields) => fields?,
                Err(error) => return Some(Err(error)),
            };

            if fields.len() < 5 {
                continue;
            }
            if let Some(record) = self.record(&fields) {
                return Some(record);
            }
        }
    }
}

/// Splits on `;` outside quotes; `""` inside quotes is a quote.
fn split(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut quoted = false;
    let mut characters = line.chars().peekable();

    while let Some(character) = characters.next() {
        let Some(field) = fields.last_mut() else {
            break;
        };

        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                field.push('"');
                characters.next();
            }
            '"' => quoted = !quoted,
            ';' if !quoted => fields.push(String::new()),
            _ => field.push(character),
        }
    }

    fields
}

/// Reads `DD-MM-YYYY`; the portal also writes acknowledgment letters in date columns.
fn date(text: &str) -> Option<Date> {
    let [day, month, year] = <[&str; 3]>::try_from(text.split('-').collect::<Vec<_>>()).ok()?;

    if (day.len(), month.len(), year.len()) != (2, 2, 4) {
        return None;
    }

    Date::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?).ok()
}
