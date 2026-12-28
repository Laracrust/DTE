//! Package configuration, the Rust counterpart of the PHP `config/dte.php` file.

use std::collections::BTreeMap;
use std::fmt;

use laravel::config::{Env, Section};

use crate::data::CompanyData;
use crate::enums::DteEnvironment;
use crate::error::DteError;

/// Password of the fake certificate made for development.
const FAKE_CERTIFICATE_PASSWORD: &str = "secret";

/// SII addresses, the user agent and the token cookie.
pub mod endpoints {
    /// SOAP services, certification.
    pub const SOAP_CERTIFICATION: &str = "https://maullin.sii.cl";
    /// SOAP services, production.
    pub const SOAP_PRODUCTION: &str = "https://palena.sii.cl";
    /// REST authentication and queries, certification.
    pub const REST_CERTIFICATION: &str = "https://apicert.sii.cl/recursos/v1";
    /// REST authentication and queries, production.
    pub const REST_PRODUCTION: &str = "https://api.sii.cl/recursos/v1";
    /// REST uploads, certification.
    pub const REST_UPLOAD_CERTIFICATION: &str = "https://pangal.sii.cl/recursos/v1";
    /// REST uploads, production.
    pub const REST_UPLOAD_PRODUCTION: &str = "https://rahue.sii.cl/recursos/v1";
    /// Claim registry, certification.
    pub const RECLAMO_CERTIFICATION: &str =
        "https://ws2.sii.cl/WSREGISTRORECLAMODTECERT/registroreclamodteservice";
    /// Claim registry, production.
    pub const RECLAMO_PRODUCTION: &str =
        "https://ws1.sii.cl/WSREGISTRORECLAMODTE/registroreclamodteservice";
    /// User agent of every request; SII expects the `PROG 1.0` token.
    pub const USER_AGENT: &str = "Laracrust-Dte/0.1 (Rust; PROG 1.0)";
    /// Header that carries [`USER_AGENT`].
    pub const USER_AGENT_HEADER: &str = "User-Agent";
    /// Cookie that carries the SII token.
    pub const TOKEN_COOKIE: &str = "TOKEN";
}

/// Settings of the package.
///
/// [`DteServiceProvider`](crate::DteServiceProvider) reads it from the environment variables named
/// on each field. Applications override any value in `with_config`:
///
/// ```no_run
/// use laracrust_dte::DteConfig;
/// use laravel::Application;
///
/// Application::configure().with_config(|config, _| {
///     config.section_mut::<DteConfig>().taxes.iva_rate = 19;
/// });
/// ```
#[derive(Debug, Clone, Default)]
pub struct DteConfig {
    /// Overrides the application environment: `local`, `testing`, `certification` or
    /// `production`. From `DTE_ENV`.
    pub environment: Option<String>,
    /// National taxes.
    pub taxes: TaxesConfig,
    /// XSD schema validation.
    pub validation: ValidationConfig,
    /// The digital certificate of a single-business application.
    pub certificate: CertificateConfig,
    /// How documents are grouped into envelopes.
    pub envelopes: EnvelopesConfig,
    /// Extra delay before the first status poll.
    pub polling: PollingConfig,
    /// Where tokens and other values are cached.
    pub cache: CacheConfig,
    /// SOAP gateway.
    pub soap: SoapConfig,
    /// Queues of the package jobs.
    pub queue: QueueConfig,
    /// Folio authorization files.
    pub caf: CafConfig,
    /// PDF generation.
    pub pdf: PdfConfig,
    /// The exclusive interchange email.
    pub dim: DimConfig,
    /// Drivers that read the interchange mailbox.
    pub mailbox: MailboxConfig,
    /// The company of a single-business application: the default issuer and sender.
    pub company: Option<CompanyData>,
}

impl DteConfig {
    /// Reads every section from the environment, starting from the PHP defaults.
    #[must_use]
    pub fn from_env(env: &Env) -> Self {
        Self {
            environment: env.get("DTE_ENV"),
            taxes: TaxesConfig::from_env(env),
            validation: ValidationConfig::from_env(env),
            certificate: CertificateConfig::from_env(env),
            envelopes: EnvelopesConfig {
                max: EnvelopeLimits::from_env(env),
                ..EnvelopesConfig::default()
            },
            polling: PollingConfig::from_env(env),
            cache: CacheConfig::from_env(env),
            soap: SoapConfig::from_env(env),
            queue: QueueConfig::from_env(env),
            caf: CafConfig::from_env(env),
            pdf: PdfConfig::from_env(env),
            // A section's `from_env` leaves its nested sections at their defaults.
            dim: DimConfig {
                addresses: DimAddressesConfig::from_env(env),
                ..DimConfig::from_env(env)
            },
            mailbox: MailboxConfig {
                drivers: MailboxDriversConfig::from_env(env),
                ..MailboxConfig::from_env(env)
            },
            company: None,
        }
    }

    /// Returns the current IVA rate as a whole percentage.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidIvaRate`] when the configured rate is outside 1 to 100.
    pub fn iva_rate(&self) -> Result<u32, DteError> {
        let rate = self.taxes.iva_rate;

        if !(1..=100).contains(&rate) {
            return Err(DteError::InvalidIvaRate { rate });
        }

        Ok(rate)
    }

    /// Returns the IVA rate as a fraction, such as `0.19`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::InvalidIvaRate`] when the configured rate is outside 1 to 100.
    pub fn iva_decimal(&self) -> Result<f64, DteError> {
        Ok(f64::from(self.iva_rate()?) / 100.0)
    }

    /// Returns the password that opens the certificate.
    ///
    /// Outside production a missing password means the fake certificate's one.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::MissingCertificatePassword`] in production when none is configured.
    pub fn certificate_password(&self, environment: DteEnvironment) -> Result<&str, DteError> {
        match &self.certificate.password {
            Some(password) => Ok(password),
            None if environment.allows_fake_assets() => Ok(FAKE_CERTIFICATE_PASSWORD),
            None => Err(DteError::MissingCertificatePassword),
        }
    }
}

/// National tax settings.
#[derive(Debug, Clone, Section)]
pub struct TaxesConfig {
    /// IVA rate as a whole percentage, from `DTE_IVA_RATE`.
    #[env("DTE_IVA_RATE", default = 19)]
    pub iva_rate: u32,
}

/// XSD schema validation before a document is signed and sent.
#[derive(Debug, Clone, Section)]
pub struct ValidationConfig {
    /// Whether documents are validated, from `DTE_XSD_VALIDATION`.
    #[env("DTE_XSD_VALIDATION", default = false)]
    pub xsd_enabled: bool,
    /// Directory of the application's own schemas, which replace the bundled ones.
    #[section(default = "resources/xsd".to_owned())]
    pub xsd_path: String,
}

/// Where the digital certificate of a single-business application lives.
#[derive(Clone, Section)]
pub struct CertificateConfig {
    /// Filesystem disk of the PKCS#12 file.
    #[section(default = "local".to_owned())]
    pub disk: String,
    /// Path of the PKCS#12 file on the disk.
    #[section(default = "dte/certificate.p12".to_owned())]
    pub path: String,
    /// Password of the file. Read it with [`DteConfig::certificate_password`].
    pub password: Option<String>,
}

impl fmt::Debug for CertificateConfig {
    /// Writes the location and hides the password.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CertificateConfig")
            .field("disk", &self.disk)
            .field("path", &self.path)
            .field("password", &redacted(&self.password))
            .finish()
    }
}

/// How documents are grouped by sender and type into envelopes.
#[derive(Debug, Clone, Section)]
pub struct EnvelopesConfig {
    /// Most documents per envelope.
    pub max: EnvelopeLimits,
    /// Seconds to wait before dispatching the next envelope, to avoid throttling by SII.
    #[section(default = 60)]
    pub backoff_seconds: u64,
    /// Minutes after which pending documents are sent even if the envelope is not full.
    #[section(default = 30)]
    pub max_holding_minutes: u64,
    /// Times a document may be repacked before it is rejected for good.
    #[section(default = 3)]
    pub max_retries: u32,
    /// Longest job delay in seconds; some queue drivers allow no more than 15 minutes.
    #[section(default = 60 * 15)]
    pub max_backoff: u64,
}

/// Most documents an envelope holds, per kind of envelope.
#[derive(Debug, Clone, Section)]
pub struct EnvelopeLimits {
    /// Documents per `EnvioDTE`, from `DTE_MAX_DOCUMENTS_DOCUMENTS`.
    #[env("DTE_MAX_DOCUMENTS_DOCUMENTS", default = 20)]
    pub documents: u32,
    /// Receipts per `EnvioBOLETA`, from `DTE_MAX_DOCUMENTS_RECEIPTS`.
    #[env("DTE_MAX_DOCUMENTS_RECEIPTS", default = 50)]
    pub receipts: u32,
}

/// Seconds added to the minimum wait SII requires before the first status poll.
#[derive(Debug, Clone, Section)]
pub struct PollingConfig {
    /// For envelopes under 30 KB, from `DTE_POLL_DELAY_SMALL`.
    #[env("DTE_POLL_DELAY_SMALL", default = 0)]
    pub delay_under_30kb: u64,
    /// For envelopes of 30 KB or more, from `DTE_POLL_DELAY_LARGE`.
    #[env("DTE_POLL_DELAY_LARGE", default = 0)]
    pub delay_over_30kb: u64,
}

/// Cache of tokens and other values.
#[derive(Debug, Clone, Section)]
pub struct CacheConfig {
    /// Cache store; `None` uses the application's default.
    pub store: Option<String>,
    /// Key prefix, from `DTE_CACHE_PREFIX`.
    #[env("DTE_CACHE_PREFIX", default = "dte")]
    pub prefix: String,
}

/// SOAP gateway settings.
#[derive(Debug, Clone, Section)]
pub struct SoapConfig {
    /// Seconds a token is cached, from `DTE_SOAP_TOKEN_TTL`. SII drops it after 3600.
    #[env("DTE_SOAP_TOKEN_TTL", default = 60 * 60)]
    pub token_ttl: u64,
}

/// Queues of the package jobs.
#[derive(Debug, Clone)]
pub struct QueueConfig {
    /// Jobs that compile documents.
    pub dte: QueueTarget,
    /// Jobs that build and upload envelopes.
    pub envelope: QueueTarget,
    /// Jobs that check the status of an upload.
    pub track: QueueTarget,
}

impl QueueConfig {
    /// Reads the connections and queue names from the `DTE_QUEUE_*` variables.
    #[must_use]
    pub fn from_env(env: &Env) -> Self {
        let target = |connection: &str, name: &str| QueueTarget {
            connection: env.get(connection),
            name: env.get(name),
        };
        let mut dte = target("DTE_QUEUE_DTE_CONNECTION", "DTE_QUEUE_DTE");

        dte.name.get_or_insert_with(|| "default".to_owned());

        Self {
            dte,
            envelope: target("DTE_QUEUE_ENVELOPE_CONNECTION", "DTE_QUEUE_ENVELOPE"),
            track: target("DTE_QUEUE_TRACK_CONNECTION", "DTE_QUEUE_TRACK"),
        }
    }
}

impl Default for QueueConfig {
    /// Sends document jobs to the `default` queue and leaves the others to the application.
    fn default() -> Self {
        Self::from_env(&Env::from_iter(Vec::<(&str, &str)>::new()))
    }
}

/// Where a kind of job is pushed; `None` uses the application's default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueueTarget {
    /// Queue connection.
    pub connection: Option<String>,
    /// Queue name.
    pub name: Option<String>,
}

/// Folio authorization settings.
#[derive(Debug, Clone, Section)]
pub struct CafConfig {
    /// Ratio of remaining folios that fires the depletion event, from
    /// `DTE_CAF_DEPLETION_THRESHOLD`.
    #[env("DTE_CAF_DEPLETION_THRESHOLD", default = 10)]
    pub depletion_threshold: u32,
}

/// PDF generation settings.
#[derive(Debug, Clone, Section)]
pub struct PdfConfig {
    /// Renderer name, from `DTE_PDF_DRIVER`.
    #[env("DTE_PDF_DRIVER", default = "dompdf")]
    pub driver: String,
    /// Disk of the stored PDFs; `None` uses the application's default.
    pub disk: Option<String>,
    /// Directory of the stored PDFs.
    #[section(default = "dte/pdf".to_owned())]
    pub prefix: String,
    /// View per document type code, with `default` for the rest.
    #[section(default = default_views())]
    pub views: BTreeMap<String, String>,
}

/// Returns the views PHP ships: the same document view for invoices and receipts.
fn default_views() -> BTreeMap<String, String> {
    ["default", "39", "41"]
        .into_iter()
        .map(|key| (key.to_owned(), "dte::pdf.document".to_owned()))
        .collect()
}

/// The exclusive interchange email registered at SII.
#[derive(Debug, Clone, Section)]
pub struct DimConfig {
    /// Mailer that sends interchange emails, from `DTE_DIM_MAILER`.
    #[env("DTE_DIM_MAILER")]
    pub mailer: Option<String>,
    /// Caching of the addresses SII publishes.
    pub addresses: DimAddressesConfig,
    /// Whether accepting an inbound invoice emails its receipt, from
    /// `DTE_EXCHANGE_AUTO_EMAIL_RECEIPTS`.
    #[env("DTE_EXCHANGE_AUTO_EMAIL_RECEIPTS", default = true)]
    pub auto_email_receipts: bool,
    /// Whether accepted envelopes are mailed to their receivers, from
    /// `DTE_AUTO_SEND_INTERCHANGE`.
    #[env("DTE_AUTO_SEND_INTERCHANGE", default = true)]
    pub auto_send_interchange: bool,
    /// Comma-separated address prefixes whose emails are ignored.
    #[section(default = "admin,ayuda,consulta,contacto,cotiz,gerencia,hola,info,soporte,test,ventas".to_owned())]
    pub disallowed_prefixes: String,
    /// Comma-separated personal email domains whose emails are ignored.
    #[section(default = "gmail.com,outlook.com,hotmail.com,yahoo.com,icloud.com,live.com".to_owned())]
    pub disallowed_domains: String,
}

/// Caching of interchange addresses.
#[derive(Debug, Clone, Section)]
pub struct DimAddressesConfig {
    /// Whether they are cached, from `DTE_EXCHANGE_CACHE_DIM`.
    #[env("DTE_EXCHANGE_CACHE_DIM", default = true)]
    pub cache: bool,
    /// Days they stay cached.
    #[section(default = 30)]
    pub days: u32,
}

/// Drivers that read the interchange mailbox.
#[derive(Debug, Clone, Section)]
pub struct MailboxConfig {
    /// Driver in use, from `DTE_MAILBOX_DRIVER`.
    #[env("DTE_MAILBOX_DRIVER", default = "imap")]
    pub default: String,
    /// Unread emails fetched per page, from `DTE_EXCHANGE_BATCH_SIZE`.
    #[env("DTE_EXCHANGE_BATCH_SIZE", default = 50)]
    pub batch_size: u32,
    /// Settings of each driver.
    pub drivers: MailboxDriversConfig,
}

/// Settings of each mailbox driver.
#[derive(Debug, Clone, Default)]
pub struct MailboxDriversConfig {
    /// IMAP server.
    pub imap: ImapConfig,
    /// Amazon SES.
    pub aws_ses: AwsSesConfig,
    /// Microsoft 365.
    pub microsoft: MicrosoftConfig,
    /// Google Workspace.
    pub google: GoogleConfig,
}

impl MailboxDriversConfig {
    /// Reads every driver from its environment variables.
    #[must_use]
    pub fn from_env(env: &Env) -> Self {
        Self {
            imap: ImapConfig::from_env(env),
            aws_ses: AwsSesConfig::from_env(env),
            microsoft: MicrosoftConfig::from_env(env),
            google: GoogleConfig::from_env(env),
        }
    }
}

/// IMAP mailbox.
#[derive(Clone, Section)]
pub struct ImapConfig {
    /// Server, from `DTE_IMAP_HOST`.
    #[env("DTE_IMAP_HOST")]
    pub host: Option<String>,
    /// Port, from `DTE_IMAP_PORT`.
    #[env("DTE_IMAP_PORT", default = 993)]
    pub port: u16,
    /// Encryption, from `DTE_IMAP_ENCRYPTION`.
    #[env("DTE_IMAP_ENCRYPTION", default = "ssl")]
    pub encryption: String,
    /// User, from `DTE_IMAP_USERNAME`.
    #[env("DTE_IMAP_USERNAME")]
    pub username: Option<String>,
    /// Password, from `DTE_IMAP_PASSWORD`.
    #[env("DTE_IMAP_PASSWORD")]
    pub password: Option<String>,
}

/// Amazon SES mailbox.
#[derive(Clone, Section)]
pub struct AwsSesConfig {
    /// Access key, from `AWS_ACCESS_KEY_ID`.
    #[env("AWS_ACCESS_KEY_ID")]
    pub key: Option<String>,
    /// Secret key, from `AWS_SECRET_ACCESS_KEY`.
    #[env("AWS_SECRET_ACCESS_KEY")]
    pub secret: Option<String>,
    /// Region, from `AWS_DEFAULT_REGION`.
    #[env("AWS_DEFAULT_REGION", default = "us-east-1")]
    pub region: String,
    /// Bucket SES stores the mail in.
    pub bucket: String,
    /// Where unread mail lands.
    #[section(default = "emails/unread/".to_owned())]
    pub prefix: String,
    /// Where processed mail is moved.
    #[section(default = "emails/read/".to_owned())]
    pub read_prefix: String,
}

/// Microsoft 365 mailbox.
#[derive(Clone, Section)]
pub struct MicrosoftConfig {
    /// Application id, from `MICROSOFT_GRAPH_CLIENT_ID`.
    #[env("MICROSOFT_GRAPH_CLIENT_ID")]
    pub client_id: Option<String>,
    /// Application secret, from `MICROSOFT_GRAPH_CLIENT_SECRET`.
    #[env("MICROSOFT_GRAPH_CLIENT_SECRET")]
    pub client_secret: Option<String>,
    /// Tenant, from `MICROSOFT_GRAPH_TENANT_ID`.
    #[env("MICROSOFT_GRAPH_TENANT_ID")]
    pub tenant_id: Option<String>,
    /// Address of the interchange mailbox; an application-only token cannot read `me`.
    pub mailbox: Option<String>,
}

/// Google Workspace mailbox.
#[derive(Clone, Section)]
pub struct GoogleConfig {
    /// OAuth client id, from `GOOGLE_CLIENT_ID`.
    #[env("GOOGLE_CLIENT_ID")]
    pub client_id: Option<String>,
    /// OAuth client secret, from `GOOGLE_CLIENT_SECRET`.
    #[env("GOOGLE_CLIENT_SECRET")]
    pub client_secret: Option<String>,
    /// OAuth refresh token, from `GOOGLE_REFRESH_TOKEN`.
    #[env("GOOGLE_REFRESH_TOKEN")]
    pub refresh_token: Option<String>,
}

/// Stands for a secret in `Debug` output: only whether it is set.
fn redacted(secret: &Option<String>) -> Option<&'static str> {
    secret.as_ref().map(|_| "[redacted]")
}

/// Writes `Debug` for a section whose secret fields must not reach logs.
macro_rules! debug_redacted {
    ($name:ident { $($shown:ident),* } hides { $($secret:ident),* }) => {
        impl fmt::Debug for $name {
            /// Writes the fields and hides the secrets.
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter
                    .debug_struct(stringify!($name))
                    $(.field(stringify!($shown), &self.$shown))*
                    $(.field(stringify!($secret), &redacted(&self.$secret)))*
                    .finish()
            }
        }
    };
}

debug_redacted!(ImapConfig { host, port, encryption, username } hides { password });
debug_redacted!(AwsSesConfig { region, bucket, prefix, read_prefix } hides { key, secret });
debug_redacted!(MicrosoftConfig { client_id, tenant_id, mailbox } hides { client_secret });
debug_redacted!(GoogleConfig { client_id } hides { client_secret, refresh_token });
