//! Interchange emails.
//!
//! The XML is attached as the ISO-8859-1 bytes its declaration names.

use laravel::mail::{Attachment, Mailable, Message};

use crate::encoding::to_latin1;

/// An XML file as an attachment.
fn xml_attachment(xml: &str, name: &str) -> Attachment {
    Attachment::from_bytes(to_latin1(xml), name).content_type("application/xml")
}

/// The envelope with the documents of one receiver, sent to its interchange address.
#[derive(Debug, Clone)]
pub struct InterchangeEnvelopeMail {
    /// Signed `EnvioDTE`.
    pub xml: String,
    /// Subject line.
    pub subject: String,
}

impl Mailable for InterchangeEnvelopeMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject(self.subject.clone())
            .html("<p>Adjunto se encuentra el sobre de intercambio de DTE.</p>")
            .attach(xml_attachment(&self.xml, "envio.xml")))
    }
}

/// The signed commercial receipt, sent back to whoever sent the document.
#[derive(Debug, Clone)]
pub struct RespuestaDteMail {
    /// Signed `EnvioRecibos`.
    pub receipt_xml: String,
}

impl Mailable for RespuestaDteMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject("Acuse de Recibo DTE")
            .html("<p>Adjunto se encuentra el Acuse de Recibo Comercial para el DTE emitido.</p>")
            .attach(xml_attachment(&self.receipt_xml, "acuse_recibo.xml")))
    }
}
