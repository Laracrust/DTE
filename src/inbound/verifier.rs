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
            .received_status(issuer, receiver, kind, folio, issued_on, amount_total)
            .await?;

        verdict(&answer)
    }
}

/// Reads whether SII confirms the document, from the states of
/// [`QueryEstDte`](https://www.sii.cl/servicios_online/docs/estado_dte.pdf).
///
/// # Errors
///
/// Returns [`DteError::SiiRequest`] for an unreadable answer or one without a verdict: that is
/// SII's failure, never a defect of the received message.
fn verdict(answer: &str) -> laravel::Result<bool> {
    let document = XmlDocument::parse(answer.trim())
        .map_err(|error| DteError::SiiRequest(error.to_string()))?;
    let state = document
        .find_by_name("ESTADO")
        .first()
        .map(|&node| document.text(node).trim().to_owned())
        .unwrap_or_default();

    match state.as_str() {
        // The data matches, even if a later note modifies or annuls the document.
        "DOK" | "TMD" | "TMC" | "MMD" | "MMC" | "AND" | "ANC" => Ok(true),
        // Other data, not received, not authorized or annulled.
        "DNK" | "FAU" | "FNA" | "FAN" | "EMP" => Ok(false),
        _ => {
            Err(DteError::SiiRequest(format!("SII gave no verification state (`{state}`).")).into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer as SII's manual shows it, which has both `sii.cl` and `ssi.cl`.
    fn answer(host: &str, state: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <SII:RESPUESTA xmlns:SII=\"http://www.{host}/XMLSchema\"><SII:RESP_HDR>\
             <ESTADO>{state}</ESTADO><GLOSA_ESTADO>Glosa</GLOSA_ESTADO><ERR_CODE>0</ERR_CODE>\
             </SII:RESP_HDR></SII:RESPUESTA>"
        )
    }

    #[test]
    fn only_the_documented_states_are_a_verdict() {
        for host in ["sii.cl", "ssi.cl"] {
            for state in ["DOK", "TMD", "TMC", "MMD", "MMC", "AND", "ANC"] {
                assert_eq!(verdict(&answer(host, state)).ok(), Some(true), "{state}");
            }

            for state in ["DNK", "FAU", "FNA", "FAN", "EMP"] {
                assert_eq!(verdict(&answer(host, state)).ok(), Some(false), "{state}");
            }

            for state in ["-1", "", "XYZ", "0", "002"] {
                assert!(verdict(&answer(host, state)).is_err(), "{state}");
            }
        }

        assert!(verdict("Transaccion Rechazada").is_err());
        assert!(verdict("<html><title>Transaccion Rechazada</title></html>").is_err());
    }
}
