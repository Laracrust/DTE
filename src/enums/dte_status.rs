//! Lifecycle of a tax document.

string_enum! {
    /// Where a document is in its lifecycle.
    #[derive(Default)]
    DteStatus {
        /// Stored as `draft`.
        #[default]
        Draft = "draft",
        /// Stored as `pending`.
        Pending = "pending",
        /// Stored as `building`.
        Building = "building",
        /// Stored as `requires_caf`.
        RequiresCaf = "requires_caf",
        /// Stored as `signing`.
        Signing = "signing",
        /// Stored as `outbox`.
        Outbox = "outbox",
        /// Stored as `packed`.
        Packed = "packed",
        /// Stored as `sent`.
        Sent = "sent",
        /// Stored as `accepted`.
        Accepted = "accepted",
        /// Stored as `rejected`.
        Rejected = "rejected",
        /// Stored as `annulled`.
        Annulled = "annulled",
    }
}

impl DteStatus {
    /// Returns whether no further change can happen.
    #[must_use]
    pub const fn is_terminal_state(self) -> bool {
        matches!(self, Self::Accepted | Self::Rejected | Self::Annulled)
    }

    /// The negation of [`is_terminal_state`](Self::is_terminal_state).
    #[must_use]
    pub const fn is_not_terminal_state(self) -> bool {
        !self.is_terminal_state()
    }

    /// Returns whether it may be packed by hand: compiled without envelope, or compiled on pack.
    #[must_use]
    pub const fn is_manually_packable(self) -> bool {
        matches!(self, Self::Draft | Self::Pending | Self::Outbox)
    }

    /// The negation of [`is_manually_packable`](Self::is_manually_packable).
    #[must_use]
    pub const fn is_not_manually_packable(self) -> bool {
        !self.is_manually_packable()
    }

    /// Returns whether the signed XML already exists.
    #[must_use]
    pub const fn is_xml_payload_present(self) -> bool {
        matches!(
            self,
            Self::Outbox
                | Self::Packed
                | Self::Sent
                | Self::Accepted
                | Self::Rejected
                | Self::Annulled
        )
    }

    /// The negation of [`is_xml_payload_present`](Self::is_xml_payload_present).
    #[must_use]
    pub const fn is_not_xml_payload_present(self) -> bool {
        !self.is_xml_payload_present()
    }

    /// Returns whether a retry may keep the folio.
    #[must_use]
    pub const fn is_retryable_with_same_folio(self) -> bool {
        matches!(
            self,
            Self::Draft
                | Self::Pending
                | Self::Building
                | Self::RequiresCaf
                | Self::Signing
                | Self::Outbox
                | Self::Packed
                | Self::Sent
        )
    }

    /// The negation of [`is_retryable_with_same_folio`](Self::is_retryable_with_same_folio).
    #[must_use]
    pub const fn is_not_retryable_with_same_folio(self) -> bool {
        !self.is_retryable_with_same_folio()
    }

    /// Returns whether it is compiled and waits for, or sits inside, an envelope.
    #[must_use]
    pub const fn is_compiled(self) -> bool {
        matches!(self, Self::Outbox | Self::Packed)
    }

    /// The negation of [`is_compiled`](Self::is_compiled).
    #[must_use]
    pub const fn is_not_compiled(self) -> bool {
        !self.is_compiled()
    }

    /// Returns whether it can be retried: only documents waiting for, inside, or released from an envelope.
    #[must_use]
    pub const fn is_retryable(self) -> bool {
        self.is_compiled()
    }

    /// The negation of [`is_retryable`](Self::is_retryable).
    #[must_use]
    pub const fn is_not_retryable(self) -> bool {
        !self.is_retryable()
    }

    /// Returns whether it waits for an envelope to pick it up.
    #[must_use]
    pub const fn is_awaiting_envelope(self) -> bool {
        matches!(self, Self::Outbox)
    }

    /// The negation of [`is_awaiting_envelope`](Self::is_awaiting_envelope).
    #[must_use]
    pub const fn is_not_awaiting_envelope(self) -> bool {
        !self.is_awaiting_envelope()
    }

    /// Returns whether the compiler may take it.
    #[must_use]
    pub const fn is_compilable(self) -> bool {
        matches!(self, Self::Pending | Self::Building)
    }

    /// The negation of [`is_compilable`](Self::is_compilable).
    #[must_use]
    pub const fn is_not_compilable(self) -> bool {
        !self.is_compilable()
    }

    /// Returns whether packing must compile it first.
    #[must_use]
    pub const fn is_compilable_for_pack(self) -> bool {
        matches!(self, Self::Pending)
    }

    /// The negation of [`is_compilable_for_pack`](Self::is_compilable_for_pack).
    #[must_use]
    pub const fn is_not_compilable_for_pack(self) -> bool {
        !self.is_compilable_for_pack()
    }

    /// Returns whether it stands in the way of annulling its folio.
    #[must_use]
    pub const fn is_annulment_conflicting(self) -> bool {
        matches!(self, Self::Pending | Self::Accepted)
    }

    /// The negation of [`is_annulment_conflicting`](Self::is_annulment_conflicting).
    #[must_use]
    pub const fn is_not_annulment_conflicting(self) -> bool {
        !self.is_annulment_conflicting()
    }

    /// The compiled states.
    #[must_use]
    pub const fn compiled_values() -> &'static [Self] {
        &[Self::Outbox, Self::Packed]
    }

    /// The states that wait for an envelope.
    #[must_use]
    pub const fn awaiting_envelope_values() -> &'static [Self] {
        &[Self::Outbox]
    }

    /// The states the compiler may take.
    #[must_use]
    pub const fn compilable_values() -> &'static [Self] {
        &[Self::Pending, Self::Building]
    }

    /// The states packing compiles first.
    #[must_use]
    pub const fn compilable_for_pack_values() -> &'static [Self] {
        &[Self::Pending]
    }

    /// The states that conflict with an annulment.
    #[must_use]
    pub const fn annulment_conflicting_values() -> &'static [Self] {
        &[Self::Pending, Self::Accepted]
    }

    /// Every state that can still change.
    #[must_use]
    pub const fn non_terminal_values() -> &'static [Self] {
        &[
            Self::Draft,
            Self::Pending,
            Self::Building,
            Self::RequiresCaf,
            Self::Signing,
            Self::Outbox,
            Self::Packed,
            Self::Sent,
        ]
    }

    /// Returns the Spanish name of the state.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pendiente",
            Self::Draft => "Borrador",
            Self::Building => "Generando XML",
            Self::RequiresCaf => "Requiere CAF",
            Self::Signing => "Firmando",
            Self::Outbox => "En bandeja",
            Self::Packed => "Empaquetado",
            Self::Sent => "Enviado (sobre en SII)",
            Self::Accepted => "Aceptado",
            Self::Rejected => "Rechazado",
            Self::Annulled => "Anulado",
        }
    }

    /// Returns what the state means, in Spanish.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Pending => "El documento se encuentra en la cola a la espera de ser procesado.",
            Self::Draft => {
                "El documento es un borrador y a\u{fa}n puede ser modificado o eliminado."
            }
            Self::Building => {
                "Los datos del documento se est\u{e1}n convirtiendo al formato XML requerido."
            }
            Self::RequiresCaf => {
                "El proceso se detuvo porque no hay folios autorizados (CAF) disponibles."
            }
            Self::Signing => "El documento XML est\u{e1} siendo firmado digitalmente.",
            Self::Outbox => {
                "El documento est\u{e1} compilado y listo, a la espera de ser recogido por un sobre."
            }
            Self::Packed => "El documento forma parte de un sobre que a\u{fa}n no ha sido enviado.",
            Self::Sent => {
                "El sobre que contiene este DTE fue recibido por el SII (Track ID asignado al sobre). Respuesta pendiente."
            }
            Self::Accepted => "El SII ha validado y aceptado el documento sin reparos.",
            Self::Rejected => {
                "El SII ha rechazado el documento debido a errores en su contenido o estructura."
            }
            Self::Annulled => "El documento ha sido anulado legalmente ante el SII.",
        }
    }

    /// Returns why a retry is or is not possible, in Spanish.
    #[must_use]
    pub const fn retry_reason(self) -> &'static str {
        match self {
            Self::Draft => "El DTE es un borrador. Constr\u{fa}yalo para compilarlo y enviarlo.",
            Self::Pending => {
                "El DTE no ha sido compilado. Comp\u{ed}lelo y env\u{ed}elo para reintentar."
            }
            Self::Building => {
                "El DTE se est\u{e1} compilando. Espere a que termine o reintente despu\u{e9}s."
            }
            Self::RequiresCaf => "El DTE requiere un folio autorizado (CAF) antes de compilar.",
            Self::Signing => {
                "El DTE se est\u{e1} firmando. Espere a que termine o reintente despu\u{e9}s."
            }
            Self::Outbox => {
                "El DTE est\u{e1} compilado y listo, a la espera de ser recogido por un sobre."
            }
            Self::Packed => "El DTE forma parte de un sobre que a\u{fa}n no ha sido enviado.",
            Self::Sent => {
                "El sobre del DTE fue enviado al SII pero la respuesta est\u{e1} pendiente."
            }
            Self::Rejected => {
                "El DTE fue rechazado por el SII. Clone con un nuevo folio para reintentar."
            }
            Self::Accepted => {
                "El DTE fue aceptado por el SII. El folio ha sido consumido y no puede reutilizarse."
            }
            Self::Annulled => "El DTE fue anulado legalmente. No se puede reintentar ni clonar.",
        }
    }
}
