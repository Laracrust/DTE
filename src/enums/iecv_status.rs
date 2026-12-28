//! Lifecycle of a purchase or sales book.

string_enum! {
    /// Where a book is on its way to SII.
    #[derive(Default)]
    IecvStatus {
        /// Stored as `pending`.
        #[default]
        Pending = "pending",
        /// Stored as `building`.
        Building = "building",
        /// Stored as `signing`.
        Signing = "signing",
        /// Stored as `sending`.
        Sending = "sending",
        /// Stored as `uploaded`.
        Uploaded = "uploaded",
        /// Stored as `accepted`.
        Accepted = "accepted",
        /// Stored as `rejected`.
        Rejected = "rejected",
        /// Stored as `failed`.
        Failed = "failed",
    }
}

impl IecvStatus {
    /// Returns whether no further change can happen.
    #[must_use]
    pub const fn is_terminal_state(self) -> bool {
        matches!(self, Self::Accepted | Self::Rejected | Self::Failed)
    }

    /// The negation of [`is_terminal_state`](Self::is_terminal_state).
    #[must_use]
    pub const fn is_not_terminal_state(self) -> bool {
        !self.is_terminal_state()
    }

    /// Returns whether SII can be asked about it.
    #[must_use]
    pub const fn is_pollable(self) -> bool {
        matches!(self, Self::Uploaded)
    }

    /// The negation of [`is_pollable`](Self::is_pollable).
    #[must_use]
    pub const fn is_not_pollable(self) -> bool {
        !self.is_pollable()
    }

    /// Returns whether it can still be uploaded: once it is being sent there is nothing left to send.
    #[must_use]
    pub const fn is_sendable(self) -> bool {
        !matches!(
            self,
            Self::Sending | Self::Uploaded | Self::Accepted | Self::Rejected | Self::Failed
        )
    }

    /// The negation of [`is_sendable`](Self::is_sendable).
    #[must_use]
    pub const fn is_not_sendable(self) -> bool {
        !self.is_sendable()
    }

    /// Returns whether SII never gave a verdict, so the book may be rebuilt and uploaded again.
    #[must_use]
    pub const fn is_retryable(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Building | Self::Signing | Self::Sending | Self::Failed
        )
    }

    /// The negation of [`is_retryable`](Self::is_retryable).
    #[must_use]
    pub const fn is_not_retryable(self) -> bool {
        !self.is_retryable()
    }

    /// Returns the Spanish name of the state.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pendiente",
            Self::Building => "Generando",
            Self::Signing => "Firmando",
            Self::Sending => "Enviando al SII",
            Self::Uploaded => "Recibido por el SII",
            Self::Accepted => "Aceptado",
            Self::Rejected => "Rechazado",
            Self::Failed => "Fallido",
        }
    }

    /// Returns what the state means, in Spanish.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Pending => "El libro est\u{e1} esperando ser generado desde sus documentos.",
            Self::Building => {
                "El XML del libro se est\u{e1} generando desde los documentos del per\u{ed}odo"
            }
            Self::Signing => "El XML del libro est\u{e1} siendo firmado digitalmente",
            Self::Sending => {
                "El libro firmado se est\u{e1} enviando al SII y a\u{fa}n no tiene Track ID"
            }
            Self::Uploaded => "El SII recibi\u{f3} el libro y retorn\u{f3} su Track ID",
            Self::Accepted => "El SII acept\u{f3} el libro completo",
            Self::Rejected => "El SII rechaz\u{f3} el libro",
            Self::Failed => "El env\u{ed}o del libro fall\u{f3} y el SII nunca lo recibi\u{f3}",
        }
    }

    /// Returns why a retry is or is not possible, in Spanish.
    #[must_use]
    pub const fn retry_reason(self) -> &'static str {
        match self {
            Self::Pending => "El libro est\u{e1} pendiente. Genere y env\u{ed}elo al SII.",
            Self::Building => {
                "El libro se est\u{e1} generando. Espere a que termine o reintente despu\u{e9}s."
            }
            Self::Signing => {
                "El libro se est\u{e1} firmando. Espere a que termine o reintente despu\u{e9}s."
            }
            Self::Sending => {
                "El libro se est\u{e1} enviando al SII. Espere a que termine o reintente despu\u{e9}s."
            }
            Self::Uploaded => {
                "El libro fue recibido por el SII pero la respuesta est\u{e1} pendiente."
            }
            Self::Failed => {
                "El env\u{ed}o del libro fall\u{f3}. El per\u{ed}odo puede declararse en un libro nuevo."
            }
            Self::Rejected => {
                "El libro fue rechazado por el SII. Revise los errores reportados antes de reenviar."
            }
            Self::Accepted => "El libro fue aceptado por el SII. El per\u{ed}odo ya fue declarado.",
        }
    }
}
