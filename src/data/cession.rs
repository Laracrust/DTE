use laracrust_rut::Rut;
use laravel::time::civil::Date;

/// The factoring company a document is ceded to, and the terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CessionData {
    /// RUT of the assignee.
    pub assignee_rut: Rut,
    /// Name of the assignee.
    pub assignee_name: String,
    /// Address of the assignee.
    pub assignee_address: String,
    /// Email of the assignee.
    pub assignee_email: String,
    /// Ceded amount in pesos.
    pub amount: i64,
    /// Last due date of the ceded credit.
    pub last_due_date: Date,
    /// Other terms of the cession.
    pub terms: Option<String>,
}

impl CessionData {
    /// Creates a cession without extra terms.
    #[must_use]
    pub fn new(
        assignee_rut: Rut,
        assignee_name: impl Into<String>,
        assignee_address: impl Into<String>,
        assignee_email: impl Into<String>,
        amount: i64,
        last_due_date: Date,
    ) -> Self {
        Self {
            assignee_rut,
            assignee_name: assignee_name.into(),
            assignee_address: assignee_address.into(),
            assignee_email: assignee_email.into(),
            amount,
            last_due_date,
            terms: None,
        }
    }

    /// Sets the other terms.
    #[must_use]
    pub fn terms(mut self, terms: impl Into<String>) -> Self {
        self.terms = Some(terms.into());
        self
    }
}
