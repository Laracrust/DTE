//! Gmail through its REST API.

use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use laravel::http::client;
use serde_json::{Value, json};

use super::{MAX_XML_BYTES, Seen, XmlExtractor, accepted, decode_xml, unavailable};
use crate::config::DteConfig;
use crate::contracts::MailboxDriver;
use crate::data::InboundEmailData;

const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const MESSAGES_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me/messages";

/// Deepest nesting of multipart messages searched.
const MAX_PART_DEPTH: u8 = 10;

/// Reads unread Gmail messages with the `dte.mailbox.drivers.google` refresh token.
#[derive(Default)]
pub struct GoogleDriver {
    token: Mutex<Option<(String, i64)>>,
    seen: Seen,
}

#[async_trait]
impl MailboxDriver for GoogleDriver {
    async fn unread(&self) -> laravel::Result<Vec<InboundEmailData>> {
        let token = self.token().await?;
        let batch = laravel::config().section::<DteConfig>().mailbox.batch_size;
        let list: Value = accepted(
            "Gmail listing",
            client::get(MESSAGES_URL)
                .token(&token)
                .query([
                    ("q", "is:unread".to_owned()),
                    ("maxResults", batch.to_string()),
                ])
                .await,
        )?
        .json()?;
        let mut emails = Vec::new();

        for id in ids(&list) {
            match self.fetch(&token, &id).await {
                Ok(email) => {
                    self.seen.insert(&email.message_id, &id);
                    emails.push(email);
                }
                // One unreadable message must not hide the rest.
                Err(error) => tracing::error!(%error, "Failed to fetch a Gmail message."),
            }
        }

        Ok(emails)
    }

    async fn mark_as_read(&self, email: &InboundEmailData) -> laravel::Result<()> {
        let token = self.token().await?;
        let found = match self.seen.get(&email.message_id) {
            Some(id) => vec![id],
            None => ids(&accepted(
                "Gmail search",
                client::get(MESSAGES_URL)
                    .token(&token)
                    .query([
                        ("q", format!("rfc822msgid:{}", email.message_id)),
                        ("maxResults", "1".to_owned()),
                    ])
                    .await,
            )?
            .json::<Value>()?),
        };

        for id in found {
            accepted(
                "Gmail label change",
                client::post(format!("{MESSAGES_URL}/{}/modify", segment(&id)?))
                    .token(&token)
                    .json(json!({ "removeLabelIds": ["UNREAD"] }))
                    .await,
            )?;
        }

        Ok(())
    }
}

impl GoogleDriver {
    /// Returns an access token, refreshed a minute before it expires.
    async fn token(&self) -> laravel::Result<String> {
        let now = laravel::now().timestamp().as_second();

        if let Some((token, expires_at)) = self
            .token
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            && *expires_at > now + 60
        {
            return Ok(token.clone());
        }

        let config = laravel::config();
        let google = &config.section::<DteConfig>().mailbox.drivers.google;
        let answer: Value = accepted(
            "Google token refresh",
            client::post(TOKEN_URL)
                .form([
                    ("client_id", google.client_id.clone().unwrap_or_default()),
                    (
                        "client_secret",
                        google.client_secret.clone().unwrap_or_default(),
                    ),
                    (
                        "refresh_token",
                        google.refresh_token.clone().unwrap_or_default(),
                    ),
                    ("grant_type", "refresh_token".to_owned()),
                ])
                .await,
        )?
        .json()?;
        let token = answer["access_token"]
            .as_str()
            .ok_or_else(|| unavailable("Google gave no access token."))?
            .to_owned();
        let expires_at = now + answer["expires_in"].as_i64().unwrap_or(0);

        *self.token.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((token.clone(), expires_at));

        Ok(token)
    }

    /// Reads one message and its first XML part.
    async fn fetch(&self, token: &str, id: &str) -> laravel::Result<InboundEmailData> {
        let id = segment(id)?;
        let message: Value = accepted(
            "Gmail message",
            client::get(format!("{MESSAGES_URL}/{id}"))
                .token(token)
                .query([("format", "full")])
                .await,
        )?
        .json()?;
        let header = |name: &str| {
            message["payload"]["headers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|header| {
                    header["name"]
                        .as_str()
                        .is_some_and(|found| found.eq_ignore_ascii_case(name))
                })
                .and_then(|header| header["value"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let mut xml = String::new();

        if let Some(part) = xml_part(&message["payload"], 0) {
            let body = &part["body"];
            let data = match body["data"].as_str() {
                Some(data) => data.to_owned(),
                // Attachments travel apart from the message.
                None => {
                    let attachment = segment(body["attachmentId"].as_str().unwrap_or_default())?;
                    let answer: Value = accepted(
                        "Gmail attachment",
                        client::get(format!("{MESSAGES_URL}/{id}/attachments/{attachment}"))
                            .token(token)
                            .await,
                    )?
                    .json()?;

                    answer["data"].as_str().unwrap_or_default().to_owned()
                }
            };

            if data.len() / 4 * 3 <= MAX_XML_BYTES {
                let bytes = URL_SAFE_NO_PAD
                    .decode(data.trim_end_matches('='))
                    .unwrap_or_default();
                xml = XmlExtractor::extract_from_string(&decode_xml(&bytes));
            }
        }

        let message_id = header("Message-ID");

        Ok(InboundEmailData::new(
            if message_id.is_empty() {
                id.to_owned()
            } else {
                message_id
            },
            header("From"),
            header("Subject"),
            xml,
        ))
    }
}

/// The ids of a message listing.
fn ids(list: &Value) -> Vec<String> {
    list["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|message| message["id"].as_str().map(str::to_owned))
        .collect()
}

/// Refuses an id that would change the path of a request.
fn segment(id: &str) -> laravel::Result<&str> {
    let safe = !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_=".contains(&byte));

    if !safe {
        return Err(unavailable("Gmail returned an unusable identifier.").into());
    }

    Ok(id)
}

/// The first part that is XML by type or name.
fn xml_part(part: &Value, depth: u8) -> Option<&Value> {
    let kind = part["mimeType"].as_str().unwrap_or_default();
    let name = part["filename"].as_str().unwrap_or_default();

    if matches!(kind, "text/xml" | "application/xml") || name.to_ascii_lowercase().ends_with(".xml")
    {
        return Some(part);
    }
    if depth >= MAX_PART_DEPTH {
        return None;
    }

    part["parts"]
        .as_array()?
        .iter()
        .find_map(|child| xml_part(child, depth + 1))
}
