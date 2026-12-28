//! Console commands.

pub mod check_cafs;
pub mod compile;
pub mod fetch_mailbox;
pub mod make_fake_caf;
pub mod make_fake_cert;
pub mod pack_manual;
pub mod pack_ready;
pub mod poll_iecv;
pub mod poll_track_status;
pub mod process_envelope;
pub mod purge;
pub mod reject_phantom_invoices;
pub mod send_iecv;

use laracrust_rut::Rut;

use crate::config::DteConfig;
use crate::contracts::IssuerResolver;
use crate::data::IssuerData;
use crate::enums::{DteEnvironment, SiiRut};

/// The issuer the application's resolver gives for `rut`, if any.
async fn resolved_issuer(rut: Option<Rut>) -> laravel::Result<Option<IssuerData>> {
    laravel::resolve::<dyn IssuerResolver>()
        .await?
        .issuer(rut)
        .await
}

/// Reads the `--rut` option, else the issuer's RUT, else the dummy company.
async fn default_rut(option: Option<&str>) -> laravel::Result<Rut> {
    if let Some(text) = option {
        return Ok(Rut::parse(text)?);
    }

    let issuer = resolved_issuer(None).await?;

    Ok(issuer.map_or_else(|| SiiRut::Dummy.to_rut(), |issuer| issuer.rut))
}

/// Returns whether fake certificates and CAFs may be made: never in production.
fn allows_fake_assets() -> bool {
    let config = laravel::config();
    let dte = config.section::<DteConfig>();

    // Both, so that `DTE_ENV` can't open the fake makers on a production application.
    config.app.env.as_str() != "production"
        && DteEnvironment::resolve(dte.environment.as_deref(), &config.app.env).allows_fake_assets()
}
