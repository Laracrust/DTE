//! What happens to a document: it is stored, compiled and sent.
//!
//! The steps never nest their transactions: storing, folio allocation and the envelope claim each
//! commit on their own.

mod compile;
mod store;

use laravel::db;
use laravel::model::update;

pub use compile::compile;
pub(crate) use store::DatabaseStore;

use crate::config::DteConfig;
use crate::contracts::{DocumentStore, NewDocument};
use crate::enums::DteStatus;
use crate::envelopes;
use crate::error::DteError;
use crate::events::{DteCreated, DteCreating};
use crate::jobs::CompileDte;
use crate::models::{SiiDte, SiiDteEnvelope, SiiDtePayload};
use crate::xml::XmlDocument;

/// Stores a validated document through the bound [`DocumentStore`].
pub(crate) async fn persist(document: NewDocument) -> laravel::Result<SiiDte> {
    DteCreating {
        document: document.clone(),
    }
    .dispatch()
    .await?;

    let dte = laravel::resolve::<dyn DocumentStore>()
        .await?
        .persist(document)
        .await?;

    DteCreated { dte: dte.clone() }.dispatch().await?;

    Ok(dte)
}

/// Moves a draft to pending; a compiled document is left as it is.
async fn promote(mut dte: SiiDte) -> laravel::Result<SiiDte> {
    if dte.status == DteStatus::Draft {
        dte.transition_to(DteStatus::Pending).await?;
    }

    Ok(dte)
}

/// Compiles the document now, unless it already is.
pub(crate) async fn compile_now(dte: SiiDte) -> laravel::Result<SiiDte> {
    let dte = promote(dte).await?;

    if dte.status.is_compiled() {
        return Ok(dte);
    }

    let dte = fresh(dte.id).await?;

    Box::pin(compile(dte)).await
}

/// Queues the compilation on the configured queue, unless the document is compiled.
pub(crate) async fn compile_queued(dte: SiiDte) -> laravel::Result<SiiDte> {
    let dte = promote(dte).await?;

    if dte.status.is_compiled() {
        return Ok(dte);
    }

    let config = laravel::config();
    let target = &config.section::<DteConfig>().queue.dte;
    let mut job = CompileDte { dte_id: dte.id }.dispatch();

    if let Some(connection) = &target.connection {
        job = job.on_connection(connection);
    }
    if let Some(name) = &target.name {
        job = job.on_queue(name);
    }

    job.await?;

    Ok(dte)
}

/// The stored row, read from the write connection.
async fn fresh(id: i64) -> laravel::Result<SiiDte> {
    SiiDte::query()
        .use_write_connection()
        .find_or_fail(id)
        .await
}

impl SiiDte {
    /// Puts the document in an envelope of its own and queues its upload, compiling it first when
    /// needed.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::AlreadyInEnvelope`], [`DteError::TerminalDocument`],
    /// [`DteError::DraftNotSendable`] or [`DteError::NotCompiled`], and the errors of compiling
    /// and of the envelope, which leaves the document as it was.
    pub async fn send(&self) -> laravel::Result<SiiDteEnvelope> {
        Box::pin(send(self.id, false)).await
    }

    /// Like [`send`](Self::send), uploading the envelope now.
    ///
    /// # Errors
    ///
    /// Those of [`send`](Self::send).
    pub async fn send_sync(&self) -> laravel::Result<SiiDteEnvelope> {
        Box::pin(send(self.id, true)).await
    }

    /// The signed XML, as text whose declaration says ISO-8859-1.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::MissingXml`] before the document is compiled.
    pub async fn xml_payload(&self) -> laravel::Result<String> {
        SiiDtePayload::query()
            .use_write_connection()
            .filter(SiiDtePayload::sii_dte_id.eq(self.id))
            .first()
            .await?
            .and_then(|payload| payload.xml)
            .ok_or(DteError::MissingXml.into())
    }

    /// The signed XML parsed; the PHP `toDomDocument` and `toSimpleXml`.
    ///
    /// # Errors
    ///
    /// Those of [`xml_payload`](Self::xml_payload), and [`DteError::InvalidXml`] when the stored
    /// text is malformed.
    pub async fn xml_document(&self) -> laravel::Result<XmlDocument> {
        Ok(XmlDocument::parse(&self.xml_payload().await?)?)
    }
}

/// Refuses a document that cannot go into a new envelope.
fn ensure_free(dte: &SiiDte) -> Result<(), DteError> {
    match dte.sii_dte_envelope_id {
        Some(envelope) => Err(DteError::AlreadyInEnvelope {
            dte: dte.id,
            envelope,
        }),
        None => Ok(()),
    }
}

/// The send flow of [`SiiDte::send`].
async fn send(id: i64, sync: bool) -> laravel::Result<SiiDteEnvelope> {
    let dte = fresh(id).await?;

    ensure_free(&dte)?;

    if dte.status.is_terminal_state() {
        return Err(DteError::TerminalDocument {
            dte: id,
            status: dte.status.value(),
            hint: if dte.status == DteStatus::Rejected {
                " Clone it with replicate_for_retry() first."
            } else {
                ""
            },
        }
        .into());
    }

    if dte.status == DteStatus::Draft {
        return Err(DteError::DraftNotSendable(id).into());
    }

    if !dte.status.is_compiled() {
        Box::pin(compile_now(dte)).await?;

        if !fresh(id).await?.status.is_compiled() {
            return Err(DteError::NotCompiled(id).into());
        }
    }

    let envelope = Box::pin(db::transaction(async |_| {
        // The row lock makes concurrent sends take turns.
        let mut locked = SiiDte::query().lock_for_update().find_or_fail(id).await?;

        ensure_free(&locked)?;

        if !locked.status.is_compiled() {
            return Err(DteError::NotCompiled(id).into());
        }

        let envelope = envelopes::create_exclusive(&locked).await?;

        update!(locked {
            sii_dte_envelope_id: Some(envelope.id),
            status: DteStatus::Packed,
        })
        .await?;

        Ok(envelope)
    }))
    .await
    .inspect_err(|error| {
        tracing::error!(
            flow = "dte-send",
            dte_id = id,
            %error,
            "Exclusive envelope creation failed, rolling back to the pre-send state."
        );
    })?;

    Box::pin(envelopes::process(envelope, sync)).await
}
