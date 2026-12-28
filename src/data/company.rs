use laracrust_rut::Rut;

use super::IssuerData;

/// The issuer of a single-business application and who sends its envelopes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyData {
    /// The company.
    pub issuer: IssuerData,
    /// RUT of the person who signs and sends.
    pub sender_rut: Rut,
}

impl CompanyData {
    /// Creates a company that sends with its own RUT.
    #[must_use]
    pub fn new(issuer: IssuerData) -> Self {
        let sender_rut = issuer.rut.clone();

        Self { issuer, sender_rut }
    }

    /// Sets who sends the envelopes.
    #[must_use]
    pub fn sender_rut(mut self, rut: Rut) -> Self {
        self.sender_rut = rut;
        self
    }
}
