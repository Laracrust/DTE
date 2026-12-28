use laracrust_rut::Rut;
use laravel::time::civil::Date;

use crate::enums::DteType;
use crate::error::DteError;
use crate::gateways::SoapGateway;
use crate::xml::XmlDocument;

/// Asks SII whether it knows a received document with this very date and total.
pub struct DteAuthenticityVerifier;

impl DteAuthenticityVerifier {
    /// Returns whether SII confirms the document.
    ///
    /// # Errors
    ///
    /// Returns the failures of the query, including an answer without a verdict: an SII outage
    /// never marks a document as forged.
    pub async fn verify(
        &self,
        issuer: &Rut,
        receiver: &Rut,
        kind: DteType,
        folio: u32,
        issued_on: Date,
        amount_total: i64,
    ) -> laravel::Result<bool> {
        let answer = SoapGateway
            .advanced_status(issuer, receiver, kind, folio, issued_on, amount_total)
            .await?;
        // An unreadable answer is SII's failure, never a defect of the received message.
        let document = XmlDocument::parse(answer.trim())
            .map_err(|error| DteError::SiiRequest(error.to_string()))?;
        let state = document
            .find_by_name("CODIGO_ESTADO")
            .first()
            .map(|&node| document.text(node).trim().to_owned())
            .ok_or_else(|| DteError::SiiRequest("SII gave no verification state.".to_owned()))?;

        Ok(matches!(state.as_str(), "0" | "3"))
    }
}
