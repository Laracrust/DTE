/// Status SII reports for an uploaded book.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IecvTrackStatus {
    /// State of the upload.
    pub send_state: String,
    /// State of the book.
    pub book_state: Option<String>,
    /// Errors of the book.
    pub errors: Vec<String>,
    /// Track id of the upload.
    pub track_id: Option<u64>,
    /// The raw response.
    pub raw: String,
}

impl IecvTrackStatus {
    /// Upload states that mean SII accepted the file.
    pub const ACCEPTED_SEND_STATES: [&'static str; 1] = ["EPR"];
    /// Upload states that mean SII is still working.
    pub const PROCESSING_SEND_STATES: [&'static str; 3] = ["PRD", "SOK", "CRT"];
    /// Upload states that mean SII refused the file.
    pub const REJECTED_SEND_STATES: [&'static str; 5] = ["RSC", "RCT", "RCH", "RCO", "REC"];

    /// Creates a status from the upload state alone.
    #[must_use]
    pub fn new(send_state: impl Into<String>) -> Self {
        Self {
            send_state: send_state.into(),
            ..Self::default()
        }
    }

    /// Returns whether the file was accepted.
    #[must_use]
    pub fn is_accepted(&self) -> bool {
        Self::ACCEPTED_SEND_STATES.contains(&self.send_state.as_str())
    }

    /// Returns whether SII is still working on it.
    #[must_use]
    pub fn is_processing(&self) -> bool {
        Self::PROCESSING_SEND_STATES.contains(&self.send_state.as_str())
    }

    /// Returns whether the file was refused.
    #[must_use]
    pub fn is_rejected(&self) -> bool {
        Self::REJECTED_SEND_STATES.contains(&self.send_state.as_str())
    }

    /// Returns whether the book has errors, which an accepted file may still carry.
    #[must_use]
    pub fn has_book_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    /// Returns whether the upload state is none of the known ones.
    #[must_use]
    pub fn is_unknown(&self) -> bool {
        !self.is_accepted() && !self.is_processing() && !self.is_rejected()
    }
}
