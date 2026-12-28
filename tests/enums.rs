//! Values, predicates, groups and labels of the enums, as the PHP tests assert them.

use laracrust_dte::config::endpoints;
use laracrust_dte::{
    AecStatus, DteEnvironment, DteStatus, DteType, EnvelopeStatus, IecvProperty, IecvStatus,
    IecvType, InboundDteStatus, ModifierTarget, RcvType, ReclamoAction, ReferenceType,
    SiiAuthState, SiiRut, SiiTaxes, TokenType,
};
use serde::Serialize;

/// Asserts the serialized text of every variant, in declaration order.
fn assert_values<E: laravel::Enum + Serialize>(expected: &[&str]) {
    let values: Vec<String> = E::VARIANTS
        .iter()
        .map(|variant| serde_json::to_string(variant).expect("enums serialize"))
        .collect();
    let expected: Vec<String> = expected
        .iter()
        .map(|value| format!("\"{value}\""))
        .collect();

    assert_eq!(values, expected);
}

/// Asserts a predicate and its negation against the variants that satisfy it.
fn assert_predicate(
    predicate: impl Fn(DteStatus) -> bool,
    negation: Option<fn(DteStatus) -> bool>,
    satisfying: &[DteStatus],
) {
    for status in <DteStatus as laravel::Enum>::VARIANTS {
        assert_eq!(predicate(*status), satisfying.contains(status), "{status}");

        if let Some(negation) = negation {
            assert_eq!(negation(*status), !satisfying.contains(status), "{status}");
        }
    }
}

#[test]
fn every_text_enum_keeps_its_php_values() {
    assert_values::<DteStatus>(&[
        "draft",
        "pending",
        "building",
        "requires_caf",
        "signing",
        "outbox",
        "packed",
        "sent",
        "accepted",
        "rejected",
        "annulled",
    ]);
    assert_values::<EnvelopeStatus>(&[
        "pending",
        "assembling",
        "signing",
        "signed",
        "sending",
        "uploaded",
        "accepted",
        "rejected",
        "failed",
    ]);
    assert_values::<IecvStatus>(&[
        "pending", "building", "signing", "sending", "uploaded", "accepted", "rejected", "failed",
    ]);
    assert_values::<AecStatus>(&["pending", "signing", "uploaded", "accepted", "rejected"]);
    assert_values::<InboundDteStatus>(&[
        "received",
        "phantom_pending",
        "forged",
        "technical_rejected",
        "technical_accepted",
        "technical_discrepancy",
        "commercial_pending",
        "commercial_accepted",
        "commercial_rejected",
        "goods_receipt",
    ]);
    assert_values::<DteEnvironment>(&["local", "testing", "certification", "production"]);
    assert_values::<IecvType>(&["VENTA", "COMPRA"]);
    assert_values::<RcvType>(&["compras", "ventas"]);
    assert_values::<TokenType>(&["soap", "rest"]);
    assert_values::<ReclamoAction>(&["ACD", "RCD", "ERM", "RFP", "RMA"]);
    assert_values::<IecvProperty>(&["FctProp"]);
    assert_values::<SiiRut>(&[
        "76.123.456-0",
        "60.803.000-K",
        "66.666.666-6",
        "55.555.555-5",
        "44.444.444-4",
    ]);
    assert_values::<SiiAuthState>(&[
        "00", "-1", "-2", "12", "-3", "01", "02", "04", "05", "06", "11",
    ]);
    assert_values::<ReferenceType>(&[
        "801", "802", "803", "804", "805", "806", "807", "808", "809", "810", "811", "812", "813",
        "814", "815", "SET", "HES",
    ]);
}

#[test]
fn enums_default_like_php() {
    assert_eq!(DteStatus::default(), DteStatus::Draft);
    assert_eq!(EnvelopeStatus::default(), EnvelopeStatus::Pending);
    assert_eq!(IecvStatus::default(), IecvStatus::Pending);
    assert_eq!(AecStatus::default(), AecStatus::Pending);
    assert_eq!(InboundDteStatus::default(), InboundDteStatus::Received);
    assert_eq!(DteEnvironment::default(), DteEnvironment::Local);
    assert_eq!(DteType::default(), DteType::Invoice);
    assert_eq!(ModifierTarget::default(), ModifierTarget::Default);
    assert_eq!(SiiRut::default(), SiiRut::Dummy);
}

#[test]
fn document_status_predicates() {
    use DteStatus::*;

    assert_predicate(
        DteStatus::is_terminal_state,
        Some(DteStatus::is_not_terminal_state),
        &[Accepted, Rejected, Annulled],
    );
    assert_predicate(
        DteStatus::is_retryable_with_same_folio,
        Some(DteStatus::is_not_retryable_with_same_folio),
        &[
            Draft,
            Pending,
            Building,
            RequiresCaf,
            Signing,
            Outbox,
            Packed,
            Sent,
        ],
    );
    assert_predicate(
        DteStatus::is_manually_packable,
        Some(DteStatus::is_not_manually_packable),
        &[Draft, Pending, Outbox],
    );
    assert_predicate(
        DteStatus::is_xml_payload_present,
        Some(DteStatus::is_not_xml_payload_present),
        &[Outbox, Packed, Sent, Accepted, Rejected, Annulled],
    );
    assert_predicate(
        DteStatus::is_compiled,
        Some(DteStatus::is_not_compiled),
        DteStatus::compiled_values(),
    );
    assert_predicate(
        DteStatus::is_retryable,
        Some(DteStatus::is_not_retryable),
        &[Outbox, Packed],
    );
    assert_predicate(
        DteStatus::is_awaiting_envelope,
        Some(DteStatus::is_not_awaiting_envelope),
        DteStatus::awaiting_envelope_values(),
    );
    assert_predicate(
        DteStatus::is_compilable,
        Some(DteStatus::is_not_compilable),
        DteStatus::compilable_values(),
    );
    assert_predicate(
        DteStatus::is_compilable_for_pack,
        Some(DteStatus::is_not_compilable_for_pack),
        DteStatus::compilable_for_pack_values(),
    );
    assert_predicate(
        DteStatus::is_annulment_conflicting,
        Some(DteStatus::is_not_annulment_conflicting),
        DteStatus::annulment_conflicting_values(),
    );

    assert_eq!(DteStatus::compiled_values(), [Outbox, Packed]);
    assert_eq!(DteStatus::awaiting_envelope_values(), [Outbox]);
    assert_eq!(DteStatus::compilable_values(), [Pending, Building]);
    assert_eq!(DteStatus::compilable_for_pack_values(), [Pending]);
    assert_eq!(
        DteStatus::annulment_conflicting_values(),
        [Pending, Accepted]
    );
    assert_eq!(
        DteStatus::non_terminal_values(),
        [
            Draft,
            Pending,
            Building,
            RequiresCaf,
            Signing,
            Outbox,
            Packed,
            Sent
        ]
    );
}

#[test]
fn envelope_status_predicates() {
    use EnvelopeStatus::*;

    for status in <EnvelopeStatus as laravel::Enum>::VARIANTS {
        let terminal = matches!(status, Accepted | Rejected | Failed);
        let sendable = matches!(status, Pending | Assembling | Signing | Signed);
        let compiled = !matches!(status, Pending | Assembling | Signing);
        let same_folio = !matches!(status, Uploaded | Accepted | Rejected);

        assert_eq!(status.is_terminal_state(), terminal);
        assert_eq!(status.is_not_terminal_state(), !terminal);
        assert_eq!(status.is_sendable(), sendable);
        assert_eq!(status.is_not_sendable(), !sendable);
        assert_eq!(status.is_compiled_xml(), compiled);
        assert_eq!(status.is_not_compiled_xml(), !compiled);
        assert_eq!(status.is_retryable_with_same_folio(), same_folio);
        assert_eq!(status.is_not_retryable_with_same_folio(), !same_folio);
    }
}

#[test]
fn book_and_cession_and_inbound_predicates() {
    for status in <IecvStatus as laravel::Enum>::VARIANTS {
        use IecvStatus::*;

        let terminal = matches!(status, Accepted | Rejected | Failed);
        let sendable = matches!(status, Pending | Building | Signing);
        let retryable = matches!(status, Pending | Building | Signing | Sending | Failed);

        assert_eq!(status.is_terminal_state(), terminal);
        assert_eq!(status.is_not_terminal_state(), !terminal);
        assert_eq!(status.is_pollable(), *status == Uploaded);
        assert_eq!(status.is_not_pollable(), *status != Uploaded);
        assert_eq!(status.is_sendable(), sendable);
        assert_eq!(status.is_not_sendable(), !sendable);
        assert_eq!(status.is_retryable(), retryable);
        assert_eq!(status.is_not_retryable(), !retryable);
    }

    for status in <AecStatus as laravel::Enum>::VARIANTS {
        let terminal = matches!(status, AecStatus::Accepted | AecStatus::Rejected);
        assert_eq!(status.is_terminal_state(), terminal);
    }

    for status in <InboundDteStatus as laravel::Enum>::VARIANTS {
        use InboundDteStatus::*;

        let terminal = matches!(
            status,
            Forged | TechnicalRejected | CommercialAccepted | CommercialRejected
        );
        assert_eq!(status.is_terminal_state(), terminal);
    }
}

#[test]
fn labels_descriptions_and_reasons_are_the_php_texts() {
    assert_eq!(DteStatus::Sent.label(), "Enviado (sobre en SII)");
    assert_eq!(
        DteStatus::Draft.description(),
        "El documento es un borrador y a\u{fa}n puede ser modificado o eliminado."
    );
    assert_eq!(
        DteStatus::Draft.retry_reason(),
        "El DTE es un borrador. Constr\u{fa}yalo para compilarlo y enviarlo."
    );
    assert_eq!(EnvelopeStatus::Sending.label(), "Enviando al SII");
    assert_eq!(
        EnvelopeStatus::Accepted.retry_reason(),
        "El sobre fue aceptado por el SII. No puede reutilizarse."
    );
    assert_eq!(IecvStatus::Building.label(), "Generando");
    assert_eq!(
        IecvStatus::Failed.description(),
        "El env\u{ed}o del libro fall\u{f3} y el SII nunca lo recibi\u{f3}"
    );
    assert_eq!(DteType::CreditNote.label(), "Nota de Cr\u{e9}dito");
    assert_eq!(ReferenceType::Dus.label(), "Documento \u{da}nico de Salida");
    assert_eq!(
        SiiAuthState::Ok.gloss(),
        "Error desconocido.",
        "only client errors are explained"
    );
    assert_eq!(SiiAuthState::client_errors().len(), 6);
}

#[test]
fn document_types_keep_codes_and_predicates() {
    let codes = [30, 32, 33, 34, 39, 41, 43, 46, 52, 56, 61];

    for (document_type, code) in <DteType as laravel::Enum>::VARIANTS.iter().zip(codes) {
        use DteType::*;

        let amendable = matches!(document_type, Invoice | InvoiceExempt | InvoiceLiquidation);
        let physical = matches!(document_type, InvoicePhysical | InvoicePhysicalExempt);

        assert_eq!(document_type.code(), code);
        assert_eq!(DteType::from_code(code), Some(*document_type));
        assert_eq!(serde_json::to_value(document_type).unwrap(), code);
        assert_eq!(document_type.is_amendable(), amendable);
        assert_eq!(document_type.is_not_amendable(), !amendable);
        assert_eq!(document_type.is_claimable(), amendable);
        assert_eq!(document_type.is_not_claimable(), !amendable);
        assert_eq!(
            document_type.is_receipt(),
            matches!(document_type, Receipt | ExemptReceipt)
        );
        assert_eq!(
            document_type.schema_xsd(),
            (!physical).then_some("DTE_v10.xsd")
        );
        assert_eq!(
            document_type.has_builder(),
            !matches!(document_type, InvoiceExempt | ExemptReceipt) && !physical
        );
    }

    assert_eq!(
        DteType::AEC_TRANSFERABLE.map(DteType::code),
        [33, 34, 43, 46]
    );
    assert_eq!(
        serde_json::from_str::<DteType>("\"33\"").unwrap(),
        DteType::Invoice
    );
    assert!(serde_json::from_str::<DteType>("99").is_err());
}

#[test]
fn taxes_know_which_are_retentions() {
    let retained = (14..=19).chain(30..=34).chain(36..=43);
    let retained: Vec<u32> = retained.collect();

    for tax in <SiiTaxes as laravel::Enum>::VARIANTS {
        assert_eq!(tax.is_retained(), retained.contains(&tax.code()), "{tax:?}");
    }

    assert_eq!(<SiiTaxes as laravel::Enum>::VARIANTS.len(), 29);
    assert!(SiiTaxes::is_retention(15));
    assert!(!SiiTaxes::is_retention(271));
    assert!(!SiiTaxes::is_retention(9999));
}

#[test]
fn environments_pair_with_sii_addresses() {
    for quiet in [DteEnvironment::Local, DteEnvironment::Testing] {
        assert_eq!(quiet.soap_base_url(), None);
        assert_eq!(quiet.rest_base_url(), None);
        assert_eq!(quiet.rest_upload_base_url(), None);
        assert_eq!(quiet.reclamo_base_url(), None);
        assert!(quiet.allows_fake_assets());
    }

    let certification = DteEnvironment::Certification;
    let production = DteEnvironment::Production;

    assert_eq!(
        certification.soap_base_url(),
        Some(endpoints::SOAP_CERTIFICATION)
    );
    assert_eq!(
        certification.rest_base_url(),
        Some(endpoints::REST_CERTIFICATION)
    );
    assert_eq!(production.soap_base_url(), Some(endpoints::SOAP_PRODUCTION));
    assert_eq!(production.rest_base_url(), Some(endpoints::REST_PRODUCTION));
    assert_eq!(
        production.rest_upload_base_url(),
        Some(endpoints::REST_UPLOAD_PRODUCTION)
    );
    assert!(production.is_production() && !production.allows_fake_assets());
    assert!(DteEnvironment::Local.is_local() && DteEnvironment::Testing.is_testing());
    assert!(DteEnvironment::Local.is_allowed_on_certification());
    assert!(DteEnvironment::Testing.is_not_allowed_on_certification());
    assert!(production.is_not_allowed_on_certification());
}

#[test]
fn well_known_ruts_are_the_php_ones() {
    for rut in <SiiRut as laravel::Enum>::VARIANTS {
        assert_eq!(rut.to_rut().format_strict(), rut.value());
    }

    assert_eq!(SiiRut::Sii.format_raw(), "60803000K");
    assert_eq!(SiiRut::Consumer.format_basic(), "66666666-6");
}
