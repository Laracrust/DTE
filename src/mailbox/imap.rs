//! Any mailbox over IMAP with TLS.

use std::fmt::Debug;
use std::sync::Arc;

use async_imap::{Client, Session};
use async_trait::async_trait;
use laravel::stream::TryStreamExt;
use mail_parser::MessageParser;
use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use super::{MailParser, Seen, XmlExtractor, unavailable};
use crate::config::DteConfig;
use crate::contracts::MailboxDriver;
use crate::data::InboundEmailData;
use crate::error::DteError;

/// Largest message downloaded: the XML limit plus room for Base64 and other parts.
const MAX_MESSAGE_BYTES: u32 = 20 * 1024 * 1024;

/// Reads unseen messages of the INBOX. `encryption` is `ssl` or `tls` (STARTTLS); a plain text
/// connection is refused.
#[derive(Default)]
pub struct ImapDriver {
    seen: Seen,
}

#[async_trait]
impl MailboxDriver for ImapDriver {
    async fn unread(&self) -> laravel::Result<Vec<InboundEmailData>> {
        let mut session = connect().await?;
        let batch = laravel::config().section::<DteConfig>().mailbox.batch_size;
        let emails = fetch_unseen(&mut session, batch, &self.seen).await;

        // The messages are already here; a failed goodbye changes nothing.
        let _ = session.logout().await;

        emails
    }

    async fn mark_as_read(&self, email: &InboundEmailData) -> laravel::Result<()> {
        let mut session = connect().await?;
        let marked = mark_seen(&mut session, &email.message_id, &self.seen).await;
        let _ = session.logout().await;

        marked
    }
}

/// Drops the server text, which may quote the command and with it the password.
fn failed(step: &str) -> DteError {
    unavailable(&format!("IMAP {step} failed."))
}

/// Opens an authenticated session on the INBOX.
async fn connect() -> laravel::Result<Session<TlsStream<TcpStream>>> {
    let config = laravel::config();
    let imap = &config.section::<DteConfig>().mailbox.drivers.imap;
    let host = imap
        .host
        .clone()
        .ok_or_else(|| unavailable("No IMAP host is configured."))?;
    let tcp = TcpStream::connect((host.as_str(), imap.port))
        .await
        .map_err(|_| failed("connection"))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|builder| builder.with_platform_verifier())
        .map_err(|_| failed("TLS setup"))?
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(tls));
    let name = ServerName::try_from(host).map_err(|_| failed("host name"))?;
    let wrap = async |tcp| {
        connector
            .connect(name.clone(), tcp)
            .await
            .map_err(|_| failed("TLS handshake"))
    };
    let client = match imap.encryption.as_str() {
        "ssl" => {
            let mut client = Client::new(wrap(tcp).await?);
            client
                .read_response()
                .await
                .map_err(|_| failed("greeting"))?;
            client
        }
        "tls" => {
            let mut plain = Client::new(tcp);
            plain
                .read_response()
                .await
                .map_err(|_| failed("greeting"))?;
            plain
                .run_command_and_check_ok("STARTTLS", None)
                .await
                .map_err(|_| failed("STARTTLS"))?;
            Client::new(wrap(plain.into_inner()).await?)
        }
        _ => return Err(unavailable("IMAP encryption must be `ssl` or `tls`.").into()),
    };
    let mut session = client
        .login(
            imap.username.as_deref().unwrap_or_default(),
            imap.password.as_deref().unwrap_or_default(),
        )
        .await
        .map_err(|_| failed("login"))?;

    session
        .select("INBOX")
        .await
        .map_err(|_| failed("select"))?;

    Ok(session)
}

/// Downloads unseen messages with `BODY.PEEK`, which leaves them unseen.
async fn fetch_unseen<S>(
    session: &mut Session<S>,
    batch: u32,
    seen: &Seen,
) -> laravel::Result<Vec<InboundEmailData>>
where
    S: AsyncRead + AsyncWrite + Unpin + Debug + Send,
{
    let mut uids: Vec<u32> = session
        .uid_search("UNSEEN")
        .await
        .map_err(|_| failed("search"))?
        .into_iter()
        .collect();
    uids.sort_unstable();
    uids.truncate(batch as usize);

    let mut emails = Vec::new();

    for uid in uids {
        let fetched: Vec<_> = session
            .uid_fetch(
                uid.to_string(),
                format!("(UID BODY.PEEK[]<0.{MAX_MESSAGE_BYTES}>)"),
            )
            .await
            .map_err(|_| failed("fetch"))?
            .try_collect()
            .await
            .map_err(|_| failed("fetch"))?;
        let Some(raw) = fetched.iter().find_map(|fetch| fetch.body()) else {
            continue;
        };
        let Some(message) = MessageParser::default().parse(raw) else {
            // Handed over empty, so that it is marked read instead of filling every batch.
            tracing::error!(uid, "An IMAP message could not be parsed.");
            let message_id = format!("imap-uid-{uid}");
            seen.insert(&message_id, &uid.to_string());
            emails.push(InboundEmailData::new(message_id, "", "", ""));
            continue;
        };
        let message_id = message
            .message_id()
            .map_or_else(|| format!("imap-uid-{uid}"), str::to_owned);
        let sender = message
            .from()
            .and_then(|from| from.first())
            .and_then(|address| address.address())
            .unwrap_or("unknown@unknown.cl")
            .to_owned();

        seen.insert(&message_id, &uid.to_string());
        emails.push(InboundEmailData::new(
            message_id,
            sender,
            message.subject().unwrap_or_default(),
            XmlExtractor::extract_from_raw(&MailParser, raw).unwrap_or_default(),
        ));
    }

    Ok(emails)
}

/// Flags the message `\Seen`, found by the uid it was fetched with or by its `Message-ID`.
async fn mark_seen<S>(
    session: &mut Session<S>,
    message_id: &str,
    seen: &Seen,
) -> laravel::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Debug + Send,
{
    let uids = match seen.get(message_id) {
        Some(uid) => vec![uid],
        None => session
            .uid_search(header_query(message_id)?)
            .await
            .map_err(|_| failed("search"))?
            .into_iter()
            .map(|uid| uid.to_string())
            .collect(),
    };

    for uid in uids {
        session
            .uid_store(uid, "+FLAGS (\\Seen)")
            .await
            .map_err(|_| failed("store"))?
            .try_collect::<Vec<_>>()
            .await
            .map_err(|_| failed("store"))?;
    }

    Ok(())
}

/// Quotes a `Message-ID` for `SEARCH`; the sender wrote it, so anything that could end the
/// quoted string is refused.
fn header_query(message_id: &str) -> Result<String, DteError> {
    let safe = !message_id.is_empty()
        && message_id
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'"' && byte != b'\\');

    if !safe {
        return Err(unavailable("The Message-ID cannot be searched for."));
    }

    Ok(format!("HEADER Message-ID \"{message_id}\""))
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

    use super::*;

    /// Answers each command of a session with the replies given for its verb.
    async fn serve(stream: DuplexStream, message: &'static str) -> Vec<String> {
        let mut stream = BufReader::new(stream);
        let mut commands = Vec::new();
        let mut line = String::new();
        stream.write_all(b"* OK ready\r\n").await.expect("greeting");

        while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
            let (tag, command) = line.trim_end().split_once(' ').expect("a command");
            let data = if command.starts_with("UID SEARCH") {
                "* SEARCH 7\r\n".to_owned()
            } else if command.starts_with("UID FETCH") {
                let length = message.len();
                format!("* 1 FETCH (UID 7 BODY[]<0> {{{length}}}\r\n{message})\r\n")
            } else {
                String::new()
            };
            let reply = format!("{data}{tag} OK done\r\n");
            commands.push(command.to_owned());
            stream.write_all(reply.as_bytes()).await.expect("a reply");
            line.clear();
        }

        commands
    }

    #[tokio::test]
    async fn unseen_messages_are_peeked_and_marked_by_uid() {
        let message = "Message-ID: <a@b.cl>\r\nFrom: Vendor <dte@vendor.cl>\r\nSubject: DTE\r\n\
                       Content-Type: application/xml\r\n\r\n<?xml version=\"1.0\"?><A/>";
        let (near, far) = tokio::io::duplex(4096);
        let server = tokio::spawn(serve(far, message));
        let mut client = Client::new(near);
        client.read_response().await.expect("greeting");
        let mut session = client.login("u", "p").await.expect("login");
        let seen = Seen::default();

        let emails = fetch_unseen(&mut session, 10, &seen).await.expect("fetch");
        mark_seen(&mut session, "a@b.cl", &seen)
            .await
            .expect("mark");
        drop(session);
        let commands = server.await.expect("server");

        assert_eq!(emails[0].sender, "dte@vendor.cl");
        assert_eq!(emails[0].message_id, "a@b.cl");
        assert!(emails[0].xml_attachment.ends_with("<A/>"));
        assert!(commands.iter().any(|c| c.contains("BODY.PEEK[]")));
        assert!(commands.iter().any(|c| c == "UID STORE 7 +FLAGS (\\Seen)"));
    }

    #[tokio::test]
    async fn an_unparseable_message_is_handed_over_to_be_marked() {
        let (near, far) = tokio::io::duplex(4096);
        let server = tokio::spawn(serve(far, ""));
        let mut client = Client::new(near);
        client.read_response().await.expect("greeting");
        let mut session = client.login("u", "p").await.expect("login");

        let emails = fetch_unseen(&mut session, 1, &Seen::default())
            .await
            .expect("fetch");
        drop(session);
        server.await.expect("server");

        assert_eq!(emails.len(), 1);
        assert!(emails[0].xml_attachment.is_empty());
    }

    #[test]
    fn a_message_id_cannot_inject_commands() {
        assert!(header_query("a\"\r\nX DELETE INBOX").is_err());
        assert!(header_query("<a@b.cl>").is_ok());
    }
}
