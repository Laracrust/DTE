//! Upload and status of the electronic purchase and sales books (IECV).

use laracrust_rut::Rut;

use super::upload::post_file;
use super::{SoapGateway, environment};
use crate::data::IecvTrackStatus;
use crate::error::DteError;
use crate::models::SiiIecv;
use crate::xml::XmlDocument;

/// Uploads books and asks how they went.
pub struct IecvGateway;

impl IecvGateway {
    /// Uploads a signed book as ISO-8859-1 bytes and returns the track id.
    ///
    /// Books are not sent again after a failure; a rejected token is replaced once. In `local`
    /// and `testing` nothing is sent and the id is `fake-iecv-track-id-{unix time}`.
    ///
    /// # Errors
    ///
    /// Returns what [`UploadGateway::upload`](super::UploadGateway::upload) returns.
    pub async fn upload(
        &self,
        issuer: &Rut,
        sender: &Rut,
        signed_xml: &str,
    ) -> laravel::Result<String> {
        let Some(base) = environment().soap_base_url() else {
            return Ok(format!(
                "fake-iecv-track-id-{}",
                laravel::now().timestamp().as_second()
            ));
        };

        post_file(base, issuer, sender, signed_xml, "iecv.xml", &[]).await
    }

    /// Asks SII for the status of an uploaded book.
    ///
    /// In `local` and `testing` the book is reported accepted without contacting SII.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::SiiRequest`] for a book without track id, an empty answer or one
    /// without `EstadoEnvio`, and what [`SoapGateway::envelope_status`] returns.
    pub async fn status(&self, book: &SiiIecv) -> laravel::Result<IecvTrackStatus> {
        if environment().soap_base_url().is_none() {
            return Ok(IecvTrackStatus {
                book_state: Some("CTR".to_owned()),
                track_id: Some(1),
                raw: "<fake-iecv-status/>".to_owned(),
                ..IecvTrackStatus::new("EPR")
            });
        }

        let track_id = book
            .track_id
            .as_deref()
            .ok_or_else(|| DteError::SiiRequest("The book has no track id to query.".to_owned()))?;
        let xml = SoapGateway.envelope_status(&book.issuer, track_id).await?;

        Ok(parse_status(xml)?)
    }
}

/// Reads the answer of a book status query, finding elements by local name.
///
/// # Errors
///
/// Returns [`DteError::SiiRequest`] for an empty answer or one without `EstadoEnvio`, and
/// [`DteError::InvalidXml`] for one that is not XML.
fn parse_status(xml: String) -> Result<IecvTrackStatus, DteError> {
    if xml.trim().is_empty() {
        return Err(DteError::SiiRequest(
            "SII returned an empty response for the book status query.".to_owned(),
        ));
    }

    let document = XmlDocument::parse(xml.trim())?;
    let texts = |name: &str| -> Vec<String> {
        document
            .find_by_name(name)
            .into_iter()
            .map(|node| document.text(node).trim().to_owned())
            .filter(|text| !text.is_empty())
            .collect()
    };
    let first = |name: &str| texts(name).into_iter().next();

    let send_state = first("EstadoEnvio").ok_or_else(|| {
        DteError::SiiRequest(
            "The SII book status response did not contain an EstadoEnvio element.".to_owned(),
        )
    })?;

    Ok(IecvTrackStatus {
        send_state,
        book_state: first("EstadoLibro"),
        errors: texts("DetErrEnvio"),
        track_id: first("TrackId").and_then(|id| id.parse().ok()),
        raw: xml,
    })
}
