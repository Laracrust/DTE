//! `RespuestaDTE`: what a receiver answers about documents we issued.

use laracrust_rut::Rut;
use laravel::model::update;

use super::{child, refused, signed, text};
use crate::error::DteError;
use crate::models::SiiDte;
use crate::xml::{NodeId, Verifier};

/// As many results as one envelope holds documents.
const MAX_RESULTS: usize = 2000;

pub(super) struct Response {
    /// Us: the issuer of the documents answered about.
    pub(super) issuer: Rut,
    respondee: Rut,
    results: Vec<(u8, u32, String)>,
}

/// Verifies the `Resultado` signature and reads the commercial results.
pub(super) fn read(verifier: &Verifier<'_>, root: NodeId) -> Result<Response, DteError> {
    let xml = verifier.document;
    let result = signed(verifier, child(xml, root, "Resultado")?)?;
    let rut = |name: &str| {
        Rut::parse(&text(xml, result, &["Caratula", name])?).map_err(|_| refused("unreadable RUT"))
    };
    let respondee = rut("RutResponde")?;

    respondee
        .validate()
        .map_err(|_| refused("invalid RutResponde"))?;

    let answered = xml.children_named(result, "ResultadoDTE");

    if answered.len() > MAX_RESULTS {
        return Err(refused("too many results"));
    }

    let results = answered
        .into_iter()
        .map(|node| {
            Ok((
                text(xml, node, &["TipoDTE"])?
                    .parse()
                    .map_err(|_| refused("unreadable type"))?,
                text(xml, node, &["Folio"])?
                    .parse()
                    .map_err(|_| refused("unreadable folio"))?,
                text(xml, node, &["EstadoDTE"])?,
            ))
        })
        .collect::<Result<_, DteError>>()?;

    Ok(Response {
        issuer: rut("RutRecibe")?,
        respondee,
        results,
    })
}

/// Stamps our documents that were sent to the one answering.
pub(super) async fn apply(response: &Response) -> laravel::Result<()> {
    for (kind, folio, state) in &response.results {
        let Some(mut dte) = SiiDte::query()
            .use_write_connection()
            .filter(
                SiiDte::issuer.eq(&response.issuer)
                    & SiiDte::receiver.eq(&response.respondee)
                    & SiiDte::document_type.eq(*kind)
                    & SiiDte::folio.eq(*folio),
            )
            .first()
            .await?
        else {
            continue;
        };
        let now = laravel::now().timestamp();
        // SII: 0 accepted, 1 accepted with discrepancies, 2 rejected.
        let accepted_at = match state.as_str() {
            "0" | "1" | "ACD" => dte.accepted_at.or(Some(now)),
            _ => dte.accepted_at,
        };
        let rejected_at = match state.as_str() {
            "2" | "RCD" => dte.rejected_at.or(Some(now)),
            _ => dte.rejected_at,
        };

        update!(dte {
            accepted_at,
            rejected_at,
            acknowledged_at: Some(now),
        })
        .await?;
    }

    Ok(())
}
