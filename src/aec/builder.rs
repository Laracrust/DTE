//! Records a cession of an invoice.

use laracrust_rut::Rut;
use laravel::db::Json;
use laravel::model::create;
use laravel::time::civil::Date;
use serde_json::json;

use super::transferable;
use crate::enums::AecStatus;
use crate::error::DteError;
use crate::events::{AecCessionCreated, AecCessionCreating};
use crate::models::{SiiAecCession, SiiDte};

/// Gathers a cession and stores it as a pending [`SiiAecCession`].
///
/// ```no_run
/// # use laracrust_dte::{Rut, models::SiiDte};
/// # async fn example(dte: SiiDte) -> laravel::Result<()> {
/// let cession = dte
///     .cede()
///     .to(Rut::from_num(33_333_333), "Factoring SpA")
///     .address("Main 1", "cesiones@factoring.cl")
///     .authorized_by(Rut::from_num(11_111_111), "Jane Doe", "jane@example.cl")
///     .build()
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct AecCessionBuilder {
    dte: SiiDte,
    assignee: Option<(Rut, String)>,
    address: Option<(String, String)>,
    signer: Option<(Rut, String, String)>,
    amount: Option<i64>,
    due_date: Option<Date>,
    terms: Option<String>,
}

impl AecCessionBuilder {
    /// Starts a cession of `dte`.
    #[must_use]
    pub fn new(dte: SiiDte) -> Self {
        Self {
            dte,
            assignee: None,
            address: None,
            signer: None,
            amount: None,
            due_date: None,
            terms: None,
        }
    }

    /// Sets the factoring company that receives the credit.
    #[must_use]
    pub fn to(mut self, rut: Rut, name: impl Into<String>) -> Self {
        self.assignee = Some((rut, name.into()));
        self
    }

    /// Sets the address and email of the assignee.
    #[must_use]
    pub fn address(mut self, address: impl Into<String>, email: impl Into<String>) -> Self {
        self.address = Some((address.into(), email.into()));
        self
    }

    /// Sets who authorizes the cession, and the email of the assignor.
    #[must_use]
    pub fn authorized_by(
        mut self,
        rut: Rut,
        name: impl Into<String>,
        email: impl Into<String>,
    ) -> Self {
        self.signer = Some((rut, name.into(), email.into()));
        self
    }

    /// Sets the ceded pesos; the total of the document by default.
    #[must_use]
    pub fn amount(mut self, amount: i64) -> Self {
        self.amount = Some(amount);
        self
    }

    /// Sets the last due date; today in Santiago by default.
    #[must_use]
    pub fn due_date(mut self, date: Date) -> Self {
        self.due_date = Some(date);
        self
    }

    /// Sets other terms of the cession.
    #[must_use]
    pub fn terms(mut self, terms: impl Into<String>) -> Self {
        self.terms = Some(terms.into());
        self
    }

    /// The document being ceded.
    #[must_use]
    pub fn dte(&self) -> &SiiDte {
        &self.dte
    }

    /// Stores the cession with the next number of the document, dispatching
    /// [`AecCessionCreating`] and [`AecCessionCreated`].
    ///
    /// Two concurrent cessions cannot take the same number: the unique index fails the second.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidInput`] for a missing assignee or signer, a type that can't be
    /// ceded, or an amount below zero or above the total; fails when the row can't be written.
    pub async fn build(self) -> laravel::Result<SiiAecCession> {
        let invalid = |message: &str| DteError::InvalidInput(message.to_owned());
        let (Some((assignee, assignee_name)), Some((assignee_address, assignee_email))) =
            (self.assignee, self.address)
        else {
            return Err(invalid("The assignee details (to, address) must be set.").into());
        };
        let Some((signer, signer_name, cedent_email)) = self.signer else {
            return Err(
                invalid("The authorized signer details (authorizedBy) must be set.").into(),
            );
        };

        transferable(&self.dte)?;

        let amount = self.amount.unwrap_or(self.dte.amount_total);

        if amount > self.dte.amount_total {
            return Err(invalid("The cession amount cannot exceed the DTE total amount.").into());
        }
        if amount < 0 {
            return Err(invalid("The cession amount cannot be negative.").into());
        }

        let last_due_on = match self.due_date {
            Some(date) => date,
            None => crate::caf::today()?,
        };

        AecCessionCreating {
            dte: self.dte.clone(),
        }
        .dispatch()
        .await?;

        let previous = SiiAecCession::query()
            .use_write_connection()
            .filter(SiiAecCession::sii_dte_id.eq(self.dte.id))
            .order_by(SiiAecCession::cession_number.desc())
            .first()
            .await?;
        let data = json!({
            "assignee_name": assignee_name,
            "assignee_address": assignee_address,
            "assignee_email": assignee_email,
            "authorized_signer_rut": signer.format_raw(),
            "authorized_signer_name": signer_name,
            "cedent_email": cedent_email,
        });
        let cession = create!(SiiAecCession {
            sii_dte_id: self.dte.id,
            cession_number: previous.map_or(0, |cession| cession.cession_number) + 1,
            assignee: assignee,
            amount_total: amount,
            last_due_on: last_due_on,
            terms: self.terms,
            data: Some(Json(data)),
            status: AecStatus::Pending,
        })
        .await
        .inspect_err(|error| {
            tracing::warn!(flow = "aec-cession", dte_id = self.dte.id, %error, "AEC cession persistence failed.");
        })?;

        AecCessionCreated {
            cession: cession.clone(),
        }
        .dispatch()
        .await?;

        Ok(cession)
    }
}
