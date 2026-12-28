//! The `ValidCaf` and `ValidCertificate` rules.

mod common;

use laracrust_dte::Rut;
use laracrust_dte::commands::make_fake_cert::fake_certificate;
use laracrust_dte::validation::{ValidCaf, ValidCertificate};
use laravel::http::UploadedFile;
use laravel::http::client::Attachment;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::validation::{Valid, Validate};

const STUB: &str = include_str!("fixtures/static/autorizacion33.xml");

#[derive(Validate)]
struct AnyIssuer {
    #[validate(required, ValidCaf::new())]
    caf: String,
}

#[derive(Validate)]
struct GivenIssuer {
    #[validate(required, ValidCaf::new().issuer("rut"))]
    caf: String,
    rut: String,
}

#[derive(Validate)]
struct FixedIssuer {
    #[validate(required, ValidCaf::new().issuer("99999999-9"))]
    caf: String,
}

#[laravel::input]
#[validate(anyone)]
struct Upload {
    #[validate(required, ValidCertificate::new())]
    certificate: Option<UploadedFile>,
    password: Option<String>,
}

#[laravel::input]
#[validate(anyone)]
struct CafUpload {
    #[validate(required, ValidCaf::new())]
    caf: Option<UploadedFile>,
}

async fn certificate(Valid(_upload): Valid<Upload>) -> &'static str {
    "ok"
}

async fn caf(Valid(_upload): Valid<CafUpload>) -> &'static str {
    "ok"
}

fn app() -> Application {
    common::configure()
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.post("/certificate", certificate);
                route.post("/caf", caf);
            });
        })
        .create()
}

#[laravel::test(app = common::create)]
async fn a_caf_text_is_accepted_only_when_it_parses(_app: Application) {
    let valid = AnyIssuer {
        caf: STUB.to_owned(),
    };
    let invalid = AnyIssuer {
        caf: "not xml at all".to_owned(),
    };

    assert!(valid.validate().await.is_ok());
    assert!(invalid.validate().await.is_err());
}

#[laravel::test(app = common::create)]
async fn a_caf_of_another_issuer_is_refused(_app: Application) {
    let given = |rut: &str| GivenIssuer {
        caf: STUB.to_owned(),
        rut: rut.to_owned(),
    };

    assert!(given("11.111.111-1").validate().await.is_ok());
    assert!(given("99999999-9").validate().await.is_err());
    assert!(given("not-a-rut").validate().await.is_err());
    assert!(
        FixedIssuer {
            caf: STUB.to_owned()
        }
        .validate()
        .await
        .is_err()
    );
}

#[laravel::test(app = app)]
async fn an_uploaded_caf_is_read(app: Application) {
    app.post("/caf")
        .attach("caf", Attachment::from_data(STUB, "caf.xml"))
        .await
        .assert_ok();
    app.post("/caf")
        .attach("caf", Attachment::from_data("<a/>", "caf.xml"))
        .await
        .assert_invalid(&["caf"]);
}

#[laravel::test(app = app)]
async fn a_certificate_needs_its_password_and_to_be_current(app: Application) {
    let pkcs12 = fake_certificate(&Rut::from_num(11_111_111), "Test", "", "secret").unwrap();
    let upload = |password: &'static str| {
        app.post("/certificate")
            .attach(
                "certificate",
                Attachment::from_data(pkcs12.clone(), "certificate.pfx"),
            )
            .form([("password", password)])
    };

    upload("secret").await.assert_ok();
    upload("wrong").await.assert_invalid(&["certificate"]);
    upload("").await.assert_invalid(&["certificate"]);

    app.travel(4.years());
    upload("secret").await.assert_invalid(&["certificate"]);
}

#[test]
fn an_empty_password_or_other_bytes_are_never_accepted() {
    assert!(!ValidCertificate::accepts(b"binary", ""));
    assert!(!ValidCertificate::accepts(b"invalid binary", "password"));
    assert!(ValidCaf::accepts(STUB.as_bytes(), None));
    assert!(!ValidCaf::accepts(STUB.as_bytes(), Some("76123456-0")));
}
