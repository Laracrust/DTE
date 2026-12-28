//! Microsoft 365 through the Graph API.

use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laravel::http::client;
use serde_json::{Value, json};

use super::{MAX_XML_BYTES, Seen, XmlExtractor, accepted, decode_xml, unavailable};
use crate::config::DteConfig;
use crate::contracts::MailboxDriver;
use crate::data::InboundEmailData;

const GRAPH_URL: &str = "https://graph.microsoft.com/v1.0";

/// Reads unread messages of `dte.mailbox.drivers.microsoft.mailbox` with client credentials.
#[derive(Default)]
pub struct MicrosoftDriver {
    token: Mutex<Option<(String, i64)>>,
    seen: Seen,
}

#[async_trait]
impl MailboxDriver for MicrosoftDriver {
    async fn unread(&self) -> laravel::Result<Vec<InboundEmailData>> {
        let token = self.token().await?;
        let batch = laravel::config().section::<DteConfig>().mailbox.batch_size;
        let answer: Value = accepted(
            "Graph listing",
            client::get(messages_url())
                .token(&token)
                .query([
                    ("$filter", "isRead eq false".to_owned()),
                    ("$top", batch.to_string()),
                    ("$expand", "attachments".to_owned()),
                ])
                .await,
        )?
        .json()?;
        let mut emails = Vec::new();

        for message in answer["value"].as_array().into_iter().flatten() {
            let id = message["id"].as_str().unwrap_or_default();
            let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
            let message_id = match message["internetMessageId"].as_str() {
                Some(found) => found.to_owned(),
                None => id.to_owned(),
            };

            self.seen.insert(&message_id, id);
            emails.push(InboundEmailData::new(
                message_id,
                text(&message["from"]["emailAddress"]["address"]),
                text(&message["subject"]),
                attached_xml(message),
            ));
        }

        Ok(emails)
    }

    async fn mark_as_read(&self, email: &InboundEmailData) -> laravel::Result<()> {
        let token = self.token().await?;
        let found: Vec<String> = match self.seen.get(&email.message_id) {
            Some(id) => vec![id],
            None => {
                // OData escapes a quote by doubling it.
                let filter = format!(
                    "internetMessageId eq '{}'",
                    email.message_id.replace('\'', "''")
                );
                let answer: Value = accepted(
                    "Graph search",
                    client::get(messages_url())
                        .token(&token)
                        .query([("$filter", filter), ("$top", "1".to_owned())])
                        .await,
                )?
                .json()?;

                answer["value"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|message| message["id"].as_str().map(str::to_owned))
                    .collect()
            }
        };

        for id in found {
            // Graph ids are Base64 and may hold `/`, `+` and `=`.
            let id = id
                .replace('%', "%25")
                .replace('/', "%2F")
                .replace('+', "%2B");

            accepted(
                "Graph update",
                client::patch(format!("{}/{id}", messages_url()))
                    .token(&token)
                    .json(json!({ "isRead": true }))
                    .await,
            )?;
        }

        Ok(())
    }
}

impl MicrosoftDriver {
    /// Returns an application token, renewed a minute before it expires.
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
        let microsoft = &config.section::<DteConfig>().mailbox.drivers.microsoft;
        let url = format!(
            "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
            microsoft.tenant_id.as_deref().unwrap_or_default()
        );
        let answer: Value = accepted(
            "Microsoft token request",
            client::post(url)
                .form([
                    ("client_id", microsoft.client_id.clone().unwrap_or_default()),
                    (
                        "client_secret",
                        microsoft.client_secret.clone().unwrap_or_default(),
                    ),
                    ("scope", "https://graph.microsoft.com/.default".to_owned()),
                    ("grant_type", "client_credentials".to_owned()),
                ])
                .await,
        )?
        .json()?;
        let token = answer["access_token"]
            .as_str()
            .ok_or_else(|| unavailable("Microsoft gave no access token."))?
            .to_owned();
        let expires_at = now + answer["expires_in"].as_i64().unwrap_or(0);

        *self.token.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((token.clone(), expires_at));

        Ok(token)
    }
}

/// The messages of the configured mailbox, else of the signed-in user.
fn messages_url() -> String {
    let config = laravel::config();
    let microsoft = &config.section::<DteConfig>().mailbox.drivers.microsoft;

    match &microsoft.mailbox {
        Some(address) => format!("{GRAPH_URL}/users/{address}/messages"),
        None => format!("{GRAPH_URL}/me/messages"),
    }
}

/// The first attached file whose type is XML.
fn attached_xml(message: &Value) -> String {
    message["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|attachment| {
            attachment["@odata.type"] == "#microsoft.graph.fileAttachment"
                && attachment["contentType"]
                    .as_str()
                    .is_some_and(|kind| kind.contains("xml"))
        })
        .filter_map(|attachment| attachment["contentBytes"].as_str())
        .find(|data| data.len() / 4 * 3 <= MAX_XML_BYTES)
        .and_then(|data| STANDARD.decode(data).ok())
        .map(|bytes| XmlExtractor::extract_from_string(&decode_xml(&bytes)))
        .unwrap_or_default()
}
