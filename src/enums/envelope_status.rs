//! Lifecycle of an envelope.

string_enum! {
    /// Where an envelope is on its way to SII.
    #[derive(Default)]
    EnvelopeStatus {
        /// Stored as `pending`.
        #[default]
        Pending = "pending",
        /// Stored as `assembling`.
        Assembling = "assembling",
        /// Stored as `signing`.
        Signing = "signing",
        /// Stored as `signed`.
        Signed = "signed",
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

impl EnvelopeStatus {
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

    /// Returns whether it can still be uploaded.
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

    /// Returns whether its documents may be repacked with their folios.
    #[must_use]
    pub const fn is_retryable_with_same_folio(self) -> bool {
        matches!(
            self,
            Self::Pending
                | Self::Assembling
                | Self::Signing
                | Self::Signed
                | Self::Sending
                | Self::Failed
        )
    }

    /// The negation of [`is_retryable_with_same_folio`](Self::is_retryable_with_same_folio).
    #[must_use]
    pub const fn is_not_retryable_with_same_folio(self) -> bool {
        !self.is_retryable_with_same_folio()
    }

    /// Returns whether its XML was already built and signed.
    #[must_use]
    pub const fn is_compiled_xml(self) -> bool {
        !matches!(self, Self::Pending | Self::Assembling | Self::Signing)
    }

    /// The negation of [`is_compiled_xml`](Self::is_compiled_xml).
    #[must_use]
    pub const fn is_not_compiled_xml(self) -> bool {
        !self.is_compiled_xml()
    }

    /// Returns the Spanish name of the state.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pendiente",
            Self::Assembling => "Ensamblando",
            Self::Signing => "Firmando",
            Self::Signed => "Firmado",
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
            Self::Pending => "El sobre est\u{e1} esperando documentos o su tiempo de cierre.",
            Self::Assembling => "Documentos (DTE) est\u{e1}n a\u{f1}adi\u{e9}ndose al sobre",
            Self::Signing => {
                "El sobre est\u{e1} siendo firmado digitalmente (Timbre electr\u{f3}nico)"
            }
            Self::Signed => "El sobre ha sido firmado digitalmente (Timbre electr\u{f3}nico)",
            Self::Sending => {
                "El sobre firmado se est\u{e1} enviando al SII y a\u{fa}n no tiene Track ID"
            }
            Self::Uploaded => "El SII recibi\u{f3} el enviado del sobre y retorn\u{f3} su Track ID",
            Self::Accepted => "El SII acept\u{f3} el sobre completo",
            Self::Rejected => "El SII rechaz\u{f3} el sobre en su totalidad",
            Self::Failed => {
                "El env\u{ed}o del sobre fall\u{f3} y ning\u{fa}n folio fue consumido por el SII"
            }
        }
    }

    /// Returns why a retry is or is not possible, in Spanish.
    #[must_use]
    pub const fn retry_reason(self) -> &'static str {
        match self {
            Self::Pending => {
                "El sobre est\u{e1} pendiente. Proc\u{e9}selo para armarlo y enviarlo."
            }
            Self::Assembling => {
                "El sobre se est\u{e1} armando. Espere a que termine o reintente despu\u{e9}s."
            }
            Self::Signing => {
                "El sobre se est\u{e1} firmando. Espere a que termine o reintente despu\u{e9}s."
            }
            Self::Signed => "El sobre est\u{e1} firmado y listo para ser enviado al SII.",
            Self::Sending => {
                "El sobre se est\u{e1} enviando al SII. Espere a que termine o reintente despu\u{e9}s."
            }
            Self::Uploaded => {
                "El sobre fue recibido por el SII pero la respuesta est\u{e1} pendiente."
            }
            Self::Failed => {
                "El env\u{ed}o del sobre fall\u{f3}. Sus DTE conservan el folio y pueden reempaquetarse."
            }
            Self::Rejected => {
                "El sobre fue rechazado por el SII. Sus DTE conservan el folio y pueden reempaquetarse."
            }
            Self::Accepted => "El sobre fue aceptado por el SII. No puede reutilizarse.",
        }
    }
}
