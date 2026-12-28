//! Envelope assembly against the PHP goldens, and the upload of one envelope.

mod common;
#[path = "common/documents.rs"]
mod documents;

use laracrust_dte::envelopes::{ProcessOptions, assemble, assemble_for_sharing, process_envelope};
use laracrust_dte::events::{EnvelopeSending, EnvelopeSent};
use laracrust_dte::models::{SiiDte, SiiDteEnvelope, SiiDteEnvelopePayload, SiiDtePayload};
use laracrust_dte::xml::{XmlDocument, XsdValidator, verify};
use laracrust_dte::{DteConfig, DteError, DteStatus, EnvelopeStatus, Rut};
use laravel::prelude::*;
use laravel::{event, http::client, model};
use serde_json::{Value, json};

fn golden(name: &str, file: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/golden/envelopes/{name}/{file}",
        env!("CARGO_MANIFEST_DIR")
    );

    std::fs::read(path).expect("the golden exists")
}

/// Compiles the documents of a golden and puts them in a pending envelope, in order.
async fn pending(name: &str) -> laravel::Result<SiiDteEnvelope> {
    let input: Value = serde_json::from_slice(&golden(name, "input.json"))?;
    let mut envelope = SiiDteEnvelope::factory().create().await?;

    model::update!(envelope {
        issuer: Rut::parse(input["issuer_rut"].as_str().unwrap())?,
        sender: Rut::parse(input["sender_rut"].as_str().unwrap())?,
        kind: input["type"].as_str().unwrap().to_owned(),
        resolution_date: input["resolution_date"]
            .as_str()
            .unwrap()
            .parse::<laravel::time::civil::Date>()?,
        resolution_number: input["resolution_number"].as_u64().unwrap() as u32,
    })
    .await?;

    for (order, document) in input["documents"].as_array().unwrap().iter().enumerate() {
        let case = document["case"].as_str().unwrap();
        let mut dte = documents::compile(&documents::read_json(case, "input.json")).await?;

        assert_eq!(u64::from(dte.folio.unwrap()), document["folio"], "{case}");

        let metadata = json!({ "sort_order": order + 1 })
            .as_object()
            .cloned()
            .unwrap();

        model::update!(dte {
            sii_dte_envelope_id: Some(envelope.id),
            metadata: Some(laravel::db::Json(metadata)),
        })
        .await?;
    }

    Ok(envelope)
}

async fn stored_xml(envelope: &SiiDteEnvelope) -> laravel::Result<String> {
    Ok(SiiDteEnvelopePayload::query()
        .filter(SiiDteEnvelopePayload::sii_dte_envelope_id.eq(envelope.id))
        .first_or_fail()
        .await?
        .xml)
}

fn assert_valid(xml: &str, schema: &str) -> laravel::Result<XmlDocument> {
    let document = XmlDocument::parse(xml)?;

    XsdValidator::new(None).validate(&document, schema)?;
    verify(&document, Some("SetDoc")).map_err(DteError::from)?;

    Ok(document)
}

#[laravel::test(app = documents::app)]
async fn invoice_envelopes_equal_the_goldens_and_pass_the_schema(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;

    for name in ["ground_truth_set", "dte_mixed"] {
        documents::reset().await?;
        let mut envelope = pending(name).await?;

        assemble(&mut envelope).await?;

        let xml = stored_xml(&envelope).await?;
        assert_eq!(envelope.status, EnvelopeStatus::Signed, "{name}");
        let document = assert_valid(&xml, "EnvioDTE_v10.xsd")?;

        if name == "ground_truth_set" {
            assert_eq!(document.to_bytes(), golden(name, "document.xml"), "{name}");
        } else {
            // PHP drops `&` from the names in the stamp (`createElement`), which changes the
            // stamp signature and with it the digests.
            let expected = XmlDocument::parse_bytes(&golden(name, "document.xml"))?
                .to_xml()
                .replace("<RSR>Tom  \"Jerry\"", "<RSR>Tom &amp; \"Jerry\"")
                .replace("<IT1>A  B ", "<IT1>A &amp; B ");

            assert_eq!(unsigned(document.to_xml()), unsigned(expected), "{name}");
        }
    }

    Ok(())
}

/// What the boleta golden needs to be valid: PHP writes receipts as invoices.
fn as_boleta(golden: &str) -> String {
    let mut xml = golden
        .replace("</FchEmis>\n", "</FchEmis>\n<IndServicio>3</IndServicio>\n")
        .replace("RznSoc>", "RznSocEmisor>")
        .replace("GiroEmis>", "GiroEmisor>")
        .replace("<Acteco>31341</Acteco>\n", "")
        .replace("<TasaIVA>19</TasaIVA>\n", "");

    while let Some(start) = xml.find("<GiroRecep>") {
        let end = xml[start..].find('\n').unwrap() + start + 1;
        xml.replace_range(start..end, "");
    }

    xml
}

/// The digests and signature values follow from the text, so they are compared by verifying.
fn unsigned(mut xml: String) -> String {
    for name in [
        "DigestValue",
        "SignatureValue",
        "FRMT algoritmo=\"SHA1withRSA\"",
    ] {
        let tag = name.split(' ').next().unwrap();
        let (open, close) = (format!("<{name}>"), format!("</{tag}>"));
        let mut from = 0;

        while let Some(start) = xml[from..].find(&open).map(|at| from + at + open.len()) {
            let end = start + xml[start..].find(&close).unwrap();
            xml.replace_range(start..end, "");
            from = start;
        }
    }

    xml
}

#[laravel::test(app = documents::app)]
async fn receipt_envelopes_are_the_golden_in_the_boleta_schema(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let mut envelope = pending("boleta").await?;

    assemble(&mut envelope).await?;

    let xml = stored_xml(&envelope).await?;
    let expected = XmlDocument::parse_bytes(&golden("boleta", "document.xml"))?.to_xml();
    assert_eq!(unsigned(xml.clone()), unsigned(as_boleta(&expected)));

    let document = assert_valid(&xml, "EnvioBOLETA_v11.xsd")?;
    for folio in 1..=3 {
        verify(&document, Some(&format!("F{folio}T39"))).map_err(DteError::from)?;
    }
    // The stored documents keep the form PHP gives them.
    let kept = SiiDtePayload::query().first_or_fail().await?.xml.unwrap();
    assert!(kept.contains("<RznSoc>"));

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn assembly_refuses_wrong_envelopes_and_changes_nothing(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let message = |error: laravel::Error| error.to_string();

    let mut empty = SiiDteEnvelope::factory().create().await?;
    let error = assemble(&mut empty).await.unwrap_err();
    assert!(message(error).contains("at least one signed document"));

    let mut envelope = pending("ground_truth_set").await?;
    let shared = assemble_for_sharing(&envelope, &Rut::from_num(77_777_777)).await?;
    assert!(shared.contains("<RutReceptor>77777777-7</RutReceptor>"));
    assert!(stored_xml(&envelope).await.is_err());
    assert!(
        assemble_for_sharing(&envelope, &Rut::from_num(1))
            .await
            .is_err()
    );

    model::update!(envelope {
        kind: "boleta".to_owned()
    })
    .await?;
    let error = assemble(&mut envelope).await.unwrap_err();
    assert!(message(error).contains("receipt type"));
    let fresh = SiiDteEnvelope::find_or_fail(envelope.id).await?;
    assert_eq!(fresh.status, EnvelopeStatus::Pending);

    model::update!(envelope {
        status: EnvelopeStatus::Uploaded
    })
    .await?;
    let error = assemble(&mut envelope).await.unwrap_err();
    assert!(message(error).contains("Only pending"));

    Ok(())
}

fn limited() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            config.section_mut::<DteConfig>().envelopes.max.documents = 1;
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = limited)]
async fn an_envelope_over_the_limit_is_refused(_app: Application) -> laravel::Result<()> {
    let mut envelope = SiiDteEnvelope::factory().create().await?;

    for _ in 0..2 {
        let mut dte = SiiDte::factory().create().await?;
        model::update!(dte {
            issuer: envelope.issuer.clone(),
            status: DteStatus::Packed,
            sii_dte_envelope_id: Some(envelope.id),
        })
        .await?;
    }

    let error = assemble(&mut envelope).await.unwrap_err();
    assert!(error.to_string().contains("document limit"));

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn processing_uploads_once_and_marks_the_documents_sent(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let mut envelope = pending("ground_truth_set").await?;
    let mut untouched = SiiDte::query().first_or_fail().await?;

    for mut dte in SiiDte::query().get().await? {
        model::update!(dte {
            status: DteStatus::Packed
        })
        .await?;
    }

    let events = event::fake();
    let sent = process_envelope(envelope.id, ProcessOptions::default()).await?;

    assert_eq!(sent.status, EnvelopeStatus::Uploaded);
    assert_eq!(
        sent.track_id.as_deref(),
        Some(format!("fake-track-id-{}", envelope.id).as_str())
    );
    assert!(sent.uploaded_at.is_some() && sent.poll_at.is_some());
    assert_eq!(
        SiiDte::query()
            .filter(SiiDte::where_status(DteStatus::Sent))
            .count()
            .await?,
        8
    );
    events.assert_dispatched::<EnvelopeSending>();
    events.assert_dispatched::<EnvelopeSent>();

    let error = process_envelope(envelope.id, ProcessOptions::default())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("cannot be processed twice"));

    // A signed envelope is uploaded as stored, without building it again.
    model::update!(envelope {
        status: EnvelopeStatus::Signed
    })
    .await?;
    model::update!(untouched {
        status: DteStatus::Draft
    })
    .await?;
    let xml = stored_xml(&envelope).await?;
    process_envelope(envelope.id, ProcessOptions::default()).await?;
    assert_eq!(stored_xml(&envelope).await?, xml);
    assert_eq!(
        SiiDte::find_or_fail(untouched.id).await?.status,
        DteStatus::Draft
    );

    assert!(
        process_envelope(999, ProcessOptions::default())
            .await
            .is_err()
    );

    Ok(())
}

fn certification() -> Application {
    crate::common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.environment = Some("certification".to_owned());
            dte.certificate.password = Some("password".to_owned());
        })
        .refresh_database()
        .create()
}

/// A signed receipt envelope holding a fresh document and one out of retries.
async fn signed_receipts() -> laravel::Result<(SiiDteEnvelope, SiiDte, SiiDte)> {
    let mut envelope = SiiDteEnvelope::factory().create().await?;
    model::update!(envelope {
        kind: "boleta".to_owned(),
        status: EnvelopeStatus::Signed,
    })
    .await?;
    model::create!(SiiDteEnvelopePayload {
        sii_dte_envelope_id: envelope.id,
        xml: "<EnvioBOLETA/>",
    })
    .await?;
    let mut fresh = SiiDte::factory().receipt().create().await?;
    let mut tired = SiiDte::factory().receipt().create().await?;

    for (dte, retries) in [(&mut fresh, 0_u8), (&mut tired, 2)] {
        model::update!(dte {
            status: DteStatus::Packed,
            pack_retries: retries,
            sii_dte_envelope_id: Some(envelope.id),
        })
        .await?;
    }

    Ok((envelope, fresh, tired))
}

#[laravel::test(app = certification)]
async fn a_failed_upload_frees_or_drafts_the_documents(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 500);
    let (envelope, fresh, tired) = signed_receipts().await?;

    assert!(
        process_envelope(envelope.id, ProcessOptions::default())
            .await
            .is_err()
    );

    let envelope = SiiDteEnvelope::find_or_fail(envelope.id).await?;
    assert_eq!(envelope.status, EnvelopeStatus::Failed);

    let fresh = SiiDte::find_or_fail(fresh.id).await?;
    assert_eq!(fresh.status, DteStatus::Outbox);
    assert_eq!(fresh.pack_retries, 1);
    assert_eq!(fresh.sii_dte_envelope_id, None);
    assert!(fresh.folio.is_some());
    assert_eq!(fresh.failure.unwrap().0.stage, "upload");

    let tired = SiiDte::find_or_fail(tired.id).await?;
    assert_eq!(tired.status, DteStatus::Draft);
    // SII may have taken a folio that was retried, so it is not used again.
    assert_eq!(tired.folio, None);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn reclaiming_frees_what_a_crash_left_behind(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let mut stale = Vec::new();

    for status in [EnvelopeStatus::Assembling, EnvelopeStatus::Sending] {
        let mut envelope = SiiDteEnvelope::factory().create().await?;
        model::update!(envelope { status }).await?;
        stale.push(envelope.id);
    }
    let mut compiling = Vec::new();

    for status in [DteStatus::Building, DteStatus::Signing] {
        let mut dte = SiiDte::factory().create().await?;
        model::update!(dte { status }).await?;
        compiling.push(dte.id);
    }

    assert_eq!(
        laracrust_dte::envelopes::reclaim_stale().await?,
        (0, 0),
        "nothing is old yet"
    );
    app.travel(laravel::time::SignedDuration::from_mins(31));
    assert_eq!(laracrust_dte::envelopes::reclaim_stale().await?, (2, 2));

    for id in stale {
        let envelope = SiiDteEnvelope::find_or_fail(id).await?;
        assert_eq!(envelope.status, EnvelopeStatus::Pending);
    }
    for id in compiling {
        let dte = SiiDte::find_or_fail(id).await?;
        assert_eq!(dte.status, DteStatus::Draft);
        assert_eq!(dte.failure.unwrap().0.stage, "stale");
    }

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn accepted_and_sent_documents_are_shared_and_rejected_ones_left_out(
    app: Application,
) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let envelope = pending("ground_truth_set").await?;
    let receiver = Rut::from_num(77_777_777);
    let dtes = SiiDte::query()
        .filter(SiiDte::sii_dte_envelope_id.eq(envelope.id))
        .get()
        .await?;

    for (index, dte) in dtes.into_iter().enumerate() {
        let mut dte: SiiDte = dte;
        let status = match index {
            0 => DteStatus::Sent,
            1 => DteStatus::Rejected,
            _ => DteStatus::Accepted,
        };
        model::update!(dte { status }).await?;
    }

    let shared = assemble_for_sharing(&envelope, &receiver).await?;

    let total = SiiDte::query()
        .filter(SiiDte::sii_dte_envelope_id.eq(envelope.id))
        .count()
        .await?;
    assert_eq!(shared.matches("<DTE ").count() as u64, total - 1);

    Ok(())
}

#[laravel::test(app = documents::app)]
async fn a_failed_assembly_leaves_the_envelope_retryable(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let mut envelope = pending("ground_truth_set").await?;
    model::update!(envelope {
        kind: "boleta".to_owned()
    })
    .await?;

    assert!(
        process_envelope(envelope.id, ProcessOptions::default())
            .await
            .is_err()
    );
    let mut stored = SiiDteEnvelope::find_or_fail(envelope.id).await?;
    assert_eq!(stored.status, EnvelopeStatus::Pending);

    model::update!(stored {
        kind: "dte".to_owned()
    })
    .await?;
    let done = process_envelope(envelope.id, ProcessOptions::default()).await?;
    assert_eq!(done.status, EnvelopeStatus::Uploaded);

    Ok(())
}
