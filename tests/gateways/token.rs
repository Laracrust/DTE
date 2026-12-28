//! The token cache and the default provider.

use std::sync::Arc;

use laracrust_dte::contracts::TokenProvider;
use laracrust_dte::data::Token;
use laracrust_dte::gateways::TokenAuthenticator;
use laravel::Application;
use laravel::cache;
use laravel::http::client;
use laravel::task;
use laravel::time::ToSpan;

use crate::support::*;

#[laravel::test(app = production)]
async fn the_bound_provider_authenticates_once_and_caches(app: Application) -> laravel::Result<()> {
    let http = authenticating();
    let tokens: Arc<dyn TokenProvider> = app.resolve::<dyn TokenProvider>().await.into();

    let first = tokens.token(&issuer(), None).await?;
    let second = tokens.token(&issuer(), None).await?;

    assert_eq!(first, second);
    assert_eq!(first.value, TOKEN);
    let life = first.expires_at - laravel::now().timestamp().as_second();
    assert!((3599..=3600).contains(&life));
    let stored: Option<Token> = cache::get("dte|soap_token|business:761234560").await?;
    assert_eq!(stored, Some(first));
    http.assert_sent_count(2);

    Ok(())
}

#[laravel::test(app = production)]
async fn workers_that_miss_together_authenticate_once(_app: Application) -> laravel::Result<()> {
    let http = authenticating();
    let rut = issuer();

    let (first, second) = task::try_join!(
        TokenAuthenticator.token(&rut, None),
        TokenAuthenticator.token(&rut, None),
    )?;

    assert_eq!(first, second);
    http.assert_sent_count(2);

    Ok(())
}

#[laravel::test(app = prefixed)]
async fn the_key_takes_the_configured_prefix(_app: Application) -> laravel::Result<()> {
    let _http = authenticating();

    TokenAuthenticator.token(&issuer(), None).await?;

    let stored: Option<Token> = cache::get("erp|soap_token|business:761234560").await?;
    assert!(stored.is_some());

    Ok(())
}

#[laravel::test(app = production)]
async fn a_refresh_replaces_the_cached_token(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*CrSeed.jws", seed("00")).with(
        "*GetTokenFromSeed.jws",
        client::sequence()
            .push(token("00", "old"))
            .push(token("00", "new")),
    );

    assert_eq!(
        TokenAuthenticator.token(&issuer(), None).await?.value,
        "old"
    );
    assert_eq!(
        TokenAuthenticator.refresh(&issuer(), None).await?.value,
        "new"
    );
    assert_eq!(
        TokenAuthenticator.token(&issuer(), None).await?.value,
        "new"
    );

    Ok(())
}

#[laravel::test(app = production)]
async fn an_expired_or_nearly_expired_token_is_replaced(app: Application) -> laravel::Result<()> {
    let http = authenticating()
        .with("*semilla", "<R><SEMILLA>1</SEMILLA></R>")
        .with("*boleta.electronica.token", "<R><TOKEN>rest</TOKEN></R>");
    let rut = issuer();

    assert_eq!(
        TokenAuthenticator.rest_token(&rut, None).await?.value,
        "rest"
    );
    TokenAuthenticator.rest_token(&rut, None).await?;
    TokenAuthenticator.token(&rut, None).await?;
    http.assert_sent_count(4);

    // 250 seconds left: REST renews ahead of time, SOAP keeps its token.
    app.travel(3350.seconds());
    TokenAuthenticator.rest_token(&rut, None).await?;
    TokenAuthenticator.token(&rut, None).await?;
    http.assert_sent_count(6);

    app.travel(300.seconds());
    TokenAuthenticator.token(&rut, None).await?;
    http.assert_sent_count(8);

    Ok(())
}

#[laravel::test(app = long_ttl)]
async fn a_ttl_above_an_hour_fails_before_sii_is_contacted(
    _app: Application,
) -> laravel::Result<()> {
    let http = authenticating();

    let soap = TokenAuthenticator.token(&issuer(), None).await.unwrap_err();
    let rest = TokenAuthenticator
        .rest_token(&issuer(), None)
        .await
        .unwrap_err();

    assert_eq!(
        soap.to_string(),
        "SOAP token TTL must not exceed 3600 seconds (SII token lifetime). Got: 7200"
    );
    assert!(rest.to_string().starts_with("REST token TTL"));
    http.assert_nothing_sent();

    Ok(())
}
