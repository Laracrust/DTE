//! Laravel Rust service provider wiring the package into an application.

use std::any::Any;
use std::sync::Arc;

use async_trait::async_trait;
use laracrust_rut::Rut;
use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::event::Event;
use laravel::foundation::ServiceProvider;

use crate::certificate::DiskCertificateResolver;
use crate::commands::check_cafs::CheckCafs;
use crate::commands::compile::CompileCommand;
use crate::commands::fetch_mailbox::FetchMailbox;
use crate::commands::make_fake_caf::MakeFakeCaf;
use crate::commands::make_fake_cert::MakeFakeCertificate;
use crate::commands::pack_manual::PackManual;
use crate::commands::pack_ready::PackReady;
use crate::commands::poll_iecv::PollIecvStatusCommand;
use crate::commands::poll_track_status::PollTrackStatus;
use crate::commands::process_envelope::ProcessEnvelopeCommand;
use crate::commands::purge::PurgeCommand;
use crate::commands::reject_phantom_invoices::RejectPhantomInvoices;
use crate::commands::send_iecv::SendIecvCommand;
use crate::config::DteConfig;
use crate::contracts::{
    CertificateResolver, DocumentStore, ExchangeDirectory, IssuerResolver, MailboxDriver,
    SenderResolver, TenantResolver, TokenProvider,
};
use crate::data::IssuerData;
use crate::events::InboundDteAcknowledged;
use crate::gateways::TokenAuthenticator;
use crate::lifecycle::DatabaseStore;
use crate::mailbox::ConfiguredMailbox;
use crate::xml::XsdValidator;

laravel::db::migrations!(fn migrations = "database/migrations");

/// Adds the [`DteConfig`] section, the translations and the default resolvers.
///
/// ```no_run
/// use laracrust_dte::DteServiceProvider;
/// use laravel::Application;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(DteServiceProvider);
/// });
/// ```
pub struct DteServiceProvider;

impl ServiceProvider for DteServiceProvider {
    /// Reads [`DteConfig`] from the environment.
    fn config(&self, config: &mut Config, env: &Env) {
        config.set(DteConfig::from_env(env));
    }

    /// Adds the translations, migrations, commands, the default resolvers and the [`XsdValidator`].
    fn register(&self, app: &mut Registrar) {
        app.translations(laravel::embed!("resources/lang"));
        app.migrations().add(migrations());
        app.commands().add::<CheckCafs>();
        app.commands().add::<CompileCommand>();
        app.commands().add::<PurgeCommand>();
        app.commands().add::<MakeFakeCaf>();
        app.commands().add::<MakeFakeCertificate>();
        app.commands().add::<PackManual>();
        app.commands().add::<PackReady>();
        app.commands().add::<PollTrackStatus>();
        app.commands().add::<ProcessEnvelopeCommand>();
        app.commands().add::<SendIecvCommand>();
        app.commands().add::<PollIecvStatusCommand>();
        app.commands().add::<FetchMailbox>();
        app.commands().add::<RejectPhantomInvoices>();

        app.events()
            .listen(async |event: Event<InboundDteAcknowledged>| {
                crate::claims::email_receipt(&event).await
            });
        app.singleton_as(async |_app| {
            Ok(Arc::new(ConfiguredMailbox::default()) as Arc<dyn MailboxDriver>)
        });
        app.singleton_as(async |_app| Ok(Arc::new(NoDirectory) as Arc<dyn ExchangeDirectory>));
        #[cfg(any(feature = "imap", feature = "ses"))]
        app.singleton_as(async |_app| {
            Ok(Arc::new(crate::mailbox::MailParser)
                as Arc<dyn crate::contracts::MimeMessageParser>)
        });

        app.singleton_as(async |_app| Ok(Arc::new(CompanyResolver) as Arc<dyn IssuerResolver>));
        app.singleton_as(async |_app| Ok(Arc::new(CompanyResolver) as Arc<dyn SenderResolver>));
        app.singleton_as(async |_app| Ok(Arc::new(NoTenant) as Arc<dyn TenantResolver>));
        app.singleton_as(async |_app| {
            Ok(Arc::new(DiskCertificateResolver) as Arc<dyn CertificateResolver>)
        });
        app.singleton_as(async |_app| Ok(Arc::new(TokenAuthenticator) as Arc<dyn TokenProvider>));
        app.singleton_as(async |_app| Ok(Arc::new(DatabaseStore) as Arc<dyn DocumentStore>));
        app.views()
            .namespace("dte", laravel::embed!("resources/views"));
        app.singleton_as(async |_app| Ok(crate::pdf::default_renderer()));
        app.singleton(async |_app| {
            let config = laravel::config();
            let path = &config.section::<DteConfig>().validation.xsd_path;

            Ok(XsdValidator::new(config.app.base_path.join(path)))
        });
    }
}

/// Answers with the configured company, whatever RUT is asked for.
struct CompanyResolver;

#[async_trait]
impl IssuerResolver for CompanyResolver {
    async fn issuer(&self, _rut: Option<Rut>) -> laravel::Result<Option<IssuerData>> {
        let config = laravel::config();
        let company = config.section::<DteConfig>().company.as_ref();

        Ok(company.map(|company| company.issuer.clone()))
    }
}

#[async_trait]
impl SenderResolver for CompanyResolver {
    async fn sender(&self, _issuer: Rut) -> laravel::Result<Option<Rut>> {
        let config = laravel::config();
        let company = config.section::<DteConfig>().company.as_ref();

        Ok(company.map(|company| company.sender_rut.clone()))
    }
}

/// The default: SII publishes no service that gives exchange addresses.
struct NoDirectory;

#[async_trait]
impl ExchangeDirectory for NoDirectory {
    async fn exchange_email(&self, _rut: &Rut) -> laravel::Result<Option<String>> {
        Ok(None)
    }
}

/// The default of single-business applications: no tenant filter.
struct NoTenant;

#[async_trait]
impl TenantResolver for NoTenant {
    async fn tenant(&self, _rut: Rut) -> laravel::Result<Option<Box<dyn Any + Send + Sync>>> {
        Ok(None)
    }
}
