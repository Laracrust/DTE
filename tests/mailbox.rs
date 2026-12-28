//! The mailbox drivers, the fetch command and what is mailed.

mod common;
#[path = "common/documents.rs"]
mod documents;
#[path = "common/interchange.rs"]
mod interchange;

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use laracrust_dte::jobs::SendInterchangeEnvelope;
use laracrust_dte::mailbox::{self, XmlExtractor};
use laracrust_dte::models::{SiiDteEnvelope, SiiInterchangeLog};
use laracrust_dte::{
    CompanyData, DteConfig, ExchangeDirectory, InboundEmailData, InterchangeEnvelopeMail,
    MailboxDriver, MimeMessage, MimeMessageParser, MimePart, Rut, RutEmailResolver,
};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::client;
use laravel::mail;
use laravel::model::{self, create};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use serde_json::json;

const XML: &str = "<?xml version=\"1.0\"?><A/>";

struct Parts(MimeMessage);

impl MimeMessageParser for Parts {
    fn parse(&self, _raw: &[u8]) -> laravel::Result<MimeMessage> {
        Ok(self.0.clone())
    }
}

fn part(content_type: &str, filename: Option<&str>, content: &[u8]) -> MimePart {
    MimePart {
        content_type: content_type.to_owned(),
        filename: filename.map(str::to_owned),
        content: Some(content.to_vec()),
    }
}

#[test]
fn xml_is_found_by_type_then_name_then_body() -> laravel::Result<()> {
    let read = |parts, text: Option<&str>| {
        let message = MimeMessage {
            parts,
            text_content: text.map(str::to_owned),
        };

        XmlExtractor::extract_from_raw(&Parts(message), b"")
    };
    let named = part(
        "application/octet-stream",
        Some("../../A.XML"),
        b"<?xml n?>",
    );
    let typed = part(
        "text/xml",
        None,
        b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\xf1",
    );

    assert!(read(vec![named.clone(), typed], None)?.ends_with('\u{f1}'));
    assert_eq!(read(vec![named], None)?, "<?xml n?>");
    assert_eq!(read(vec![], Some("hello <?xml t?>"))?, "<?xml t?>");
    assert_eq!(read(vec![part("text/plain", None, b"<?xml?>")], None)?, "");

    let encoded = STANDARD.encode(XML);
    assert_eq!(XmlExtractor::extract_from_string(&encoded), XML);
    assert_eq!(XmlExtractor::extract_from_string("a <?xml x"), "<?xml x");
    assert_eq!(XmlExtractor::extract_from_string("none"), "none");

    Ok(())
}

fn google() -> Application {
    common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.mailbox.default = "google".to_owned();
            dte.mailbox.drivers.google.client_secret = Some("s3cret".to_owned());
            dte.mailbox.drivers.microsoft.mailbox = Some("dte@acme.cl".to_owned());
        })
        .create()
}

#[laravel::test(app = google)]
async fn gmail_reads_attachments_and_marks_them(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "*oauth2.googleapis.com*",
            json!({"access_token": "t", "expires_in": 3600}),
        )
        .with("*/modify", json!({}))
        .with(
            "*/attachments/att",
            json!({"data": URL_SAFE_NO_PAD.encode(XML)}),
        )
        .with(
            "*/messages/abc*",
            json!({"payload": {
                "headers": [{"name": "Message-Id", "value": "<m@v.cl>"},
                            {"name": "From", "value": "V <dte@v.cl>"}],
                "parts": [{"mimeType": "multipart/mixed", "parts": [
                    {"mimeType": "application/xml", "body": {"attachmentId": "att"}}]}]
            }}),
        )
        .with("*/messages*", json!({"messages": [{"id": "abc"}]}));
    let driver = laravel::resolve::<dyn MailboxDriver>().await?;

    let emails = driver.unread().await?;
    driver.mark_as_read(&emails[0]).await?;

    assert_eq!(emails[0].message_id, "<m@v.cl>");
    assert_eq!(emails[0].sender, "V <dte@v.cl>");
    assert_eq!(emails[0].xml_attachment, XML);
    http.assert_sent(|r| {
        r.url().ends_with("/messages/abc/modify") && r.has_header("authorization", "Bearer t")
    });

    Ok(())
}

#[laravel::test(app = google)]
async fn a_refused_token_names_no_secret(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 401);

    for name in ["google", "microsoft"] {
        let error = mailbox::driver(name)?.unread().await.unwrap_err();

        assert!(!format!("{error:?}").contains("s3cret"), "{name}");
    }
    assert!(mailbox::driver("nope").is_err());

    Ok(())
}

#[laravel::test(app = google)]
async fn graph_reads_file_attachments_of_the_mailbox(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "*login.microsoftonline.com*",
            json!({"access_token": "t", "expires_in": 3600}),
        )
        .with("*/messages/g1", json!({}))
        .with(
            "*/messages*",
            json!({"value": [{
                "id": "g1",
                "internetMessageId": "<m@v.cl>",
                "subject": "S",
                "from": {"emailAddress": {"address": "dte@v.cl"}},
                "attachments": [{"@odata.type": "#microsoft.graph.fileAttachment",
                    "contentType": "text/xml", "contentBytes": STANDARD.encode(XML)}]
            }]}),
        );
    let driver = mailbox::driver("microsoft")?;

    let emails = driver.unread().await?;
    driver.mark_as_read(&emails[0]).await?;

    assert_eq!(emails[0].xml_attachment, XML);
    http.assert_sent(|r| r.url().contains("/users/dte@acme.cl/messages/g1"));

    Ok(())
}

struct Inbox {
    emails: Vec<InboundEmailData>,
}

#[async_trait]
impl MailboxDriver for Inbox {
    async fn unread(&self) -> laravel::Result<Vec<InboundEmailData>> {
        Ok(self.emails.clone())
    }

    async fn mark_as_read(&self, email: &InboundEmailData) -> laravel::Result<()> {
        READ.lock().unwrap().push(email.message_id.clone());

        Ok(())
    }
}

static READ: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Emails of these senders, all with an unusable XML except the one of `done`, whose message was
/// already processed. An unusable message can never succeed, so it is marked read too.
struct InboxProvider;

impl ServiceProvider for InboxProvider {
    fn register(&self, app: &mut Registrar) {
        app.singleton_as(async |_app| {
            let emails = [
                ("done", "dte@vendor.cl"),
                ("bad", "Dte <dte@vendor.cl>"),
                ("role", "Ventas <ventas@vendor.cl>"),
                ("free", "a@gmail.com"),
            ]
            .map(|(id, sender)| InboundEmailData::new(id, sender, "s", "junk"))
            .to_vec();

            Ok(Arc::new(Inbox { emails }) as Arc<dyn MailboxDriver>)
        });
    }
}

fn inbox() -> Application {
    common::configure()
        .with_providers(|providers| {
            providers.add(InboxProvider);
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = inbox)]
async fn only_processed_or_refused_senders_are_marked_read(
    app: Application,
) -> laravel::Result<()> {
    create!(SiiInterchangeLog {
        // The Message-ID and the SHA-1 of "junk".
        message_id: Some("done#c911297212d955d650502555d84de2c922b6e4f9".to_owned()),
        direction: "in",
        kind: "email",
        sender: "x",
        recipient: "y",
    })
    .await?;

    app.command("dte:fetch-mailbox")
        .await
        .assert_successful()
        .assert_error_output_contains("Processed: 1. Failed: 1.");
    assert_eq!(*READ.lock().unwrap(), ["done", "bad", "role", "free"]);

    READ.lock().unwrap().clear();
    app.command("dte:fetch-mailbox --sender=ventas")
        .await
        .assert_successful();
    // Asked for, the role address is processed and, its XML being junk, marked read.
    assert_eq!(*READ.lock().unwrap(), ["role", "free"]);

    Ok(())
}

struct Directory;

#[async_trait]
impl ExchangeDirectory for Directory {
    async fn exchange_email(&self, rut: &Rut) -> laravel::Result<Option<String>> {
        Ok((rut.num != 1).then(|| format!("dte@{}.cl", rut.num)))
    }
}

struct DirectoryProvider;

impl ServiceProvider for DirectoryProvider {
    fn register(&self, app: &mut Registrar) {
        app.singleton_as(async |_app| Ok(Arc::new(Directory) as Arc<dyn ExchangeDirectory>));
    }
}

/// The application of the goldens with a directory of addresses.
fn addressed() -> Application {
    common::configure()
        .with_config(|config, _| {
            let dte = config.section_mut::<DteConfig>();
            dte.certificate.password = Some("password".to_owned());
            dte.company = Some(CompanyData::new(documents::golden_issuer()));
        })
        .with_providers(|providers| {
            providers.add(DirectoryProvider);
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = addressed)]
async fn each_receiver_gets_its_envelope(app: Application) -> laravel::Result<()> {
    documents::prepare(&app).await?;
    let envelope = SiiDteEnvelope::factory().create().await?;
    let case = documents::case_names()
        .into_iter()
        .find(|name| documents::read_json(name, "input.json")["builder"] == "invoice")
        .expect("an invoice case");
    let mut dte = documents::compile(&documents::read_json(&case, "input.json")).await?;
    model::update!(dte {
        sii_dte_envelope_id: Some(envelope.id)
    })
    .await?;
    let mut envelope = envelope;
    model::update!(envelope {
        issuer: dte.issuer.clone(),
        kind: "dte".to_owned(),
    })
    .await?;
    let mails = mail::fake();
    let email = format!("dte@{}.cl", dte.receiver.num);

    app.job(SendInterchangeEnvelope {
        envelope_id: envelope.id,
    })
    .await
    .assert_succeeded();

    mails.assert_sent_to::<InterchangeEnvelopeMail>(email.as_str());
    let sent = mails.sent::<InterchangeEnvelopeMail>();
    assert!(sent[0].mailable().xml.contains("<SetDTE"));
    assert!(sent[0].mailable().subject.starts_with("Env\u{ed}o DTE - "));
    assert_eq!(RutEmailResolver.resolve(&dte.receiver).await?, Some(email));

    Ok(())
}

#[cfg(any(feature = "imap", feature = "ses"))]
#[test]
fn the_mime_parser_keeps_the_bytes_of_the_attachment() -> laravel::Result<()> {
    let xml = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><A>\xf1</A>";
    let mut raw = b"Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\n\
        Content-Type: text/xml\r\nContent-Disposition: attachment; filename=a.xml\r\n\
        Content-Transfer-Encoding: base64\r\n\r\n"
        .to_vec();
    raw.extend_from_slice(STANDARD.encode(xml).as_bytes());
    raw.extend_from_slice(b"\r\n--b--\r\n");

    let found = XmlExtractor::extract_from_raw(&mailbox::MailParser, &raw)?;

    assert!(found.ends_with("<A>\u{f1}</A>"));
    assert!(XmlExtractor::extract_from_raw(&mailbox::MailParser, b"\x00\xff garbage").is_err());

    Ok(())
}

#[cfg(feature = "ses")]
#[laravel::test(app = common::create)]
async fn ses_moves_a_processed_message(_app: Application) -> laravel::Result<()> {
    use laravel::storage;

    let disk = storage::fake("local")?;
    let raw = format!(
        "Message-ID: <m@v.cl>\r\nFrom: dte@v.cl\r\nSubject: S\r\n\
         Content-Type: application/xml\r\n\r\n{XML}"
    );
    disk.put("emails/unread/key-1", raw).await?;
    let driver = mailbox::SesDriver::on(storage::disk("local")?);

    let emails = driver.unread().await?;
    driver.mark_as_read(&emails[0]).await?;

    assert_eq!(emails[0].message_id, "m@v.cl");
    assert_eq!(emails[0].xml_attachment, XML);
    disk.assert_missing("emails/unread/key-1").await;
    disk.assert_exists("emails/read/key-1").await;

    Ok(())
}

#[cfg(feature = "ses")]
fn one_at_a_time() -> Application {
    common::configure()
        .with_config(|config, _| {
            config.section_mut::<DteConfig>().mailbox.batch_size = 1;
        })
        .create()
}

#[cfg(feature = "ses")]
#[laravel::test(app = one_at_a_time)]
async fn ses_hands_over_an_unreadable_object_so_it_can_be_moved(
    _app: Application,
) -> laravel::Result<()> {
    use laravel::storage;

    let disk = storage::fake("local")?;
    disk.put("emails/unread/key-0", "").await?;
    let driver = mailbox::SesDriver::on(storage::disk("local")?);

    let emails = driver.unread().await?;
    driver.mark_as_read(&emails[0]).await?;

    assert_eq!(emails[0].xml_attachment, "");
    disk.assert_missing("emails/unread/key-0").await;

    Ok(())
}
