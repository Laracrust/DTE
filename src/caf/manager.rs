//! Storage and allocation of CAF files.

use std::path::Path;

use laracrust_rut::Rut;
use laravel::db;
use laravel::model::create;
use laravel::time::civil::Date;

use super::{CafData, FolioRange};
use crate::enums::DteType;
use crate::error::DteError;
use crate::events::{CafDepleted, CafLoaded};
use crate::models::{CafXml, SiiCaf};

/// Most CAFs looked at in one allocation before giving up; also the attempts of its transaction.
pub const MAX_ALLOCATE_ATTEMPTS: u32 = 5;

/// What one allocation transaction found.
enum Allocation<T> {
    /// A folio was taken and the callback succeeded.
    Taken(T),
    /// No CAF can give a folio.
    None,
    /// Too many CAFs in a row had nothing left.
    TooManyEmpty,
}

/// Parses a CAF, saves it and dispatches [`CafLoaded`].
///
/// # Errors
///
/// Returns [`DteError::InvalidCaf`] when the XML is not a usable authorization; fails when the
/// row can't be written, such as for a range already stored.
pub async fn store(xml: &str) -> laravel::Result<SiiCaf> {
    let data = CafData::parse(xml)?;

    let caf = create!(SiiCaf {
        issuer: data.issuer,
        document_type: data.document_type.code() as u8,
        folio_from: data.folio_from,
        folio_to: data.folio_to,
        folio_current: data.folio_from,
        authorized_on: data.authorized_on,
        xml: CafXml(data.xml),
    })
    .await?;

    CafLoaded { caf: caf.clone() }.dispatch().await?;

    Ok(caf)
}

/// Like [`store`], reading the file at `path`, in ISO-8859-1 or UTF-8.
///
/// # Errors
///
/// Returns [`DteError::InvalidCaf`] when the file can't be read, plus those of [`store`].
pub async fn store_file(path: impl AsRef<Path>) -> laravel::Result<SiiCaf> {
    let path = path.as_ref();
    let bytes = std::fs::read(path).map_err(|_| {
        DteError::InvalidCaf(format!(
            "Unable to read the CAF file at [{}].",
            path.display()
        ))
    })?;

    store(&CafData::decode(&bytes)?).await
}

/// Takes the next folio of the issuer and type, and runs `callback` with it in the same
/// transaction.
///
/// The CAF row stays locked until the commit, so two allocations never get the same folio. When
/// the callback fails, the folio is not consumed. The whole transaction, callback included, runs
/// again after a deadlock. CAFs past `expires_on` (Santiago date) are ignored.
///
/// # Errors
///
/// Returns [`DteError::CafDepleted`] when no CAF can give a folio, after dispatching
/// [`CafDepleted`]; passes on the errors of the callback; fails when the rows can't be read or
/// written.
pub async fn allocate<T>(
    issuer: &Rut,
    document_type: DteType,
    callback: impl AsyncFn(&SiiCaf, u32) -> laravel::Result<T> + Clone,
) -> laravel::Result<T> {
    let callback = &callback;
    let result = db::transaction_with_attempts(MAX_ALLOCATE_ATTEMPTS, async move |_| {
        take_folio(issuer, document_type, callback).await
    })
    .await;

    let error = match result {
        Ok(Allocation::Taken(value)) => return Ok(value),
        Ok(Allocation::None) => {
            CafDepleted {
                issuer: issuer.clone(),
                document_type,
            }
            .dispatch()
            .await?;

            DteError::CafDepleted(format!(
                "No CAF folios available for the issuer [{issuer}] and document type [{}].",
                document_type.code()
            ))
            .into()
        }
        Ok(Allocation::TooManyEmpty) => DteError::CafDepleted(format!(
            "Unable to allocate a folio issuer [{issuer}] and document type [{}].",
            document_type.code()
        ))
        .into(),
        Err(error) => error,
    };

    tracing::error!(
        flow = "folio-allocation",
        issuer = %issuer.format_raw(),
        document_type = document_type.code(),
        %error,
        "CAF folio allocation failed, rolling back to the pre-allocation state."
    );

    Err(error)
}

/// Finds the CAF whose range covers all the folios.
///
/// # Errors
///
/// Returns [`DteError::InvalidFolios`] for no folios and [`DteError::CafNotFound`] when no single
/// CAF covers them.
pub async fn find(
    issuer: &Rut,
    document_type: DteType,
    folios: &[FolioRange],
) -> laravel::Result<SiiCaf> {
    let listed = FolioRange::expand(folios)?;
    let (Some(&lowest), Some(&highest)) = (listed.iter().min(), listed.iter().max()) else {
        return Err(DteError::InvalidFolios("No folios given to annul.".to_owned()).into());
    };

    let caf = SiiCaf::query()
        .filter(
            SiiCaf::issuer.eq(issuer)
                & SiiCaf::where_document_type(document_type)
                & SiiCaf::folio_from.le(lowest)
                & SiiCaf::folio_to.ge(highest),
        )
        .first()
        .await?;

    caf.ok_or_else(|| {
        let listed: Vec<String> = listed.iter().map(u32::to_string).collect();

        DteError::CafNotFound(format!(
            "No CAF covers the issuer [{issuer}] and document type [{}] for the folios [{}].",
            document_type.code(),
            listed.join(", ")
        ))
        .into()
    })
}

/// Finds the CAF covering the folios and annuls them with
/// [`annul_folios`](SiiCaf::annul_folios); returns that CAF.
///
/// # Errors
///
/// Those of [`find`] and [`annul_folios`](SiiCaf::annul_folios).
pub async fn annul_folios(
    issuer: &Rut,
    document_type: DteType,
    reason: &str,
    folios: &[FolioRange],
) -> laravel::Result<SiiCaf> {
    let mut caf = find(issuer, document_type, folios).await?;
    caf.annul_folios(folios, reason).await?;

    Ok(caf)
}

/// Locks CAFs from the lowest folio up until one gives a folio, then runs the callback.
///
/// A CAF found with nothing left is flagged as depleted and skipped; PHP rolls the flag back and
/// blocks on that CAF for good.
async fn take_folio<T>(
    issuer: &Rut,
    document_type: DteType,
    callback: &impl AsyncFn(&SiiCaf, u32) -> laravel::Result<T>,
) -> laravel::Result<Allocation<T>> {
    let today = today()?;

    for _ in 0..MAX_ALLOCATE_ATTEMPTS {
        let found = SiiCaf::query()
            .filter(
                SiiCaf::issuer.eq(issuer)
                    & SiiCaf::where_document_type(document_type)
                    & SiiCaf::where_not_depleted()
                    & SiiCaf::folio_current.le(SiiCaf::folio_to)
                    & (SiiCaf::expires_on.is_null() | SiiCaf::expires_on.ge(today)),
            )
            .order_by(SiiCaf::folio_from.asc())
            .lock_for_update()
            .first()
            .await?;
        let Some(mut caf) = found else {
            return Ok(Allocation::None);
        };

        let mut state = caf.folios();
        let folio = state.take_next();
        // Taking the last folio does not flag the CAF: its pointer already excludes it.
        match folio {
            Some(folio) => {
                laravel::model::update!(caf {
                    folio_current: state.current
                })
                .await?;

                return callback(&caf, folio).await.map(Allocation::Taken);
            }
            None => caf.save_folios(&state).await?,
        }
    }

    Ok(Allocation::TooManyEmpty)
}

/// Today's date in Santiago, which decides whether a CAF expired.
pub(crate) fn today() -> laravel::Result<Date> {
    Ok(laravel::now().timestamp().in_tz("America/Santiago")?.date())
}
