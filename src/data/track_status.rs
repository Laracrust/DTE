use serde_json::Value;

/// Status SII reports for an uploaded envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackStatus {
    /// SII state code, such as `EPR`.
    pub status: String,
    /// The whole response.
    pub raw: Value,
    /// Seconds to wait before asking again.
    pub retry_after: u64,
}

impl TrackStatus {
    /// Reads a response, taking `estado` as the state (`UNKNOWN` without one) and waiting 10
    /// seconds before the next check.
    #[must_use]
    pub fn from_response(data: Value) -> Self {
        Self {
            status: data["estado"].as_str().unwrap_or("UNKNOWN").to_owned(),
            raw: data,
            retry_after: 10,
        }
    }

    /// Sets the seconds to wait before asking again.
    #[must_use]
    pub fn retry_after(mut self, seconds: u64) -> Self {
        self.retry_after = seconds;
        self
    }

    /// Returns whether SII finished processing the envelope, with repairs (`RPR`) or without.
    #[must_use]
    pub fn is_processed(&self) -> bool {
        self.status == "EPR" || self.is_accepted_with_repairs()
    }

    /// Returns whether SII accepted it with repairs, a code only the boleta API writes.
    #[must_use]
    pub fn is_accepted_with_repairs(&self) -> bool {
        self.status == "RPR"
    }

    /// Returns whether SII is still working on it.
    #[must_use]
    pub fn is_processing(&self) -> bool {
        // `REC` is "Envio recibido" in SII's boleta API, unlike the SOAP `REC` of envelopes.
        matches!(self.status.as_str(), "REC" | "CRT" | "FOK" | "PRD" | "SOK")
    }

    /// Returns whether SII refused it.
    #[must_use]
    pub fn is_rejected(&self) -> bool {
        matches!(
            self.status.as_str(),
            "RCH" | "RCO" | "VOF" | "RFR" | "RPT" | "RSC" | "RCT"
        )
    }
}
