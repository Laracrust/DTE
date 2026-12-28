//! XML writing, canonicalization, signatures and schemas against the PHP goldens.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use laracrust_dte::encoding::to_latin1;
use laracrust_dte::xml::{
    SignatureFailure, XmlDocument, XmlWriter, XsdValidator, sign, sign_root, sign_timbre, verify,
};
use laracrust_dte::{DigitalCertificate, DteError};
use laravel::Application;

/// Returns a path under `tests/fixtures`.
fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(path)
}

/// Reads the bytes of a fixture.
fn read(path: &str) -> Vec<u8> {
    fs::read(fixture(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// Returns the cases of a golden group, as `golden/<group>/<case>`.
fn cases(group: &str) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(fixture(&format!("golden/{group}")))
        .unwrap()
        .map(|entry| {
            format!(
                "golden/{group}/{}",
                entry.unwrap().file_name().to_string_lossy()
            )
        })
        .collect();
    found.sort();
    assert!(!found.is_empty(), "no golden in {group}");
    found
}

fn certificate() -> DigitalCertificate {
    DigitalCertificate::from_pkcs12(&read("static/user_password_is_password.pfx"), "password")
        .expect("the fixture certificate opens")
}

/// Returns `(uri, start, end)` of every signature in the text.
fn signatures(xml: &str) -> Vec<(String, usize, usize)> {
    xml.match_indices("<Signature xmlns=")
        .map(|(start, _)| {
            let end = start + xml[start..].find("</Signature>").unwrap() + "</Signature>".len();
            let uri = xml[start..end]
                .split_once("<Reference URI=\"")
                .and_then(|(_, rest)| rest.split_once('"'))
                .unwrap()
                .0;

            (uri.trim_start_matches('#').to_owned(), start, end)
        })
        .collect()
}

/// Strips the signatures `wanted` picks, signs their targets again, and compares the bytes.
fn assert_signed_again(path: &str, wanted: impl Fn(&str) -> bool) {
    let golden = read(path);
    let stored = XmlDocument::parse_bytes(&golden).unwrap().to_xml();
    assert_eq!(to_latin1(&stored), golden, "{path}: round trip");

    let mut unsigned = stored.clone();
    let chosen: Vec<_> = signatures(&stored)
        .into_iter()
        .filter(|(uri, ..)| wanted(uri))
        .collect();
    assert!(!chosen.is_empty(), "{path}: nothing to sign");

    for (_, start, end) in chosen.iter().rev() {
        unsigned.replace_range(start..end, "");
    }

    let mut document = XmlDocument::parse(&unsigned).unwrap();
    let certificate = certificate();

    // An inner signature ends before the one that covers it, so this is the signing order.
    for (id, ..) in &chosen {
        sign(&mut document, id, &certificate).unwrap();
    }

    let signed = document.to_bytes();
    assert!(
        signed == golden,
        "{path}: differs\n{}",
        String::from_utf8_lossy(&signed)
    );
}

#[test]
fn every_signed_document_is_reproduced_byte_for_byte() {
    for case in cases("documents") {
        assert_signed_again(&format!("{case}/document.xml"), |_| true);
    }
    // The DTE signatures inside stay; only the outer ones are made again.
    for group in ["envelopes", "aec", "iecv", "receipt"] {
        for case in cases(group) {
            assert_signed_again(&format!("{case}/document.xml"), |id| {
                !(id.starts_with('F') && id[1..].starts_with(|c: char| c.is_ascii_digit()))
            });
        }
    }
}

#[test]
fn the_soap_seed_is_reproduced_byte_for_byte() {
    let golden = read("golden/seed/soap/document.xml");
    let mut document = XmlDocument::parse(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <getToken><item><Semilla>030530912198</Semilla></item></getToken>",
    )
    .unwrap();

    sign_root(&mut document, &certificate()).unwrap();

    assert_eq!(document.to_bytes(), golden);
    assert!(verify(&document, None).is_ok());
}

/// PHP signs the REST seed beside the root, which is not well formed, and then strips the line
/// breaks. The bytes match after the same stripping; the signature no longer verifies then.
#[test]
fn the_rest_seed_matches_php_after_its_line_stripping() {
    let golden = String::from_utf8(read("golden/seed/rest/document.xml")).unwrap();
    let declaration = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
    let mut document = XmlDocument::parse(&format!(
        "{declaration}<getToken ID=\"GetToken\"><item><Semilla>030530912198</Semilla></item></getToken>"
    ))
    .unwrap();

    sign(&mut document, "GetToken", &certificate()).unwrap();

    let stripped = document
        .to_xml()
        .replace(['\r', '\n'], "")
        .replace(declaration, &format!("{declaration}\n"));
    assert_eq!(stripped, golden);
}

#[test]
fn canonical_forms_equal_those_of_libxml() {
    for case in cases("c14n") {
        let input = XmlDocument::parse_bytes(&read(&format!("{case}/input.xml"))).unwrap();
        let settings: serde_json::Value =
            serde_json::from_slice(&read(&format!("{case}/input.json"))).unwrap();
        let canonical = match settings["element"].as_str() {
            Some(name) => input.canonicalize(input.find_by_name(name)[0]),
            None => input.canonicalize_document(None),
        }
        .unwrap();

        assert_eq!(
            String::from_utf8(canonical).unwrap(),
            String::from_utf8(read(&format!("{case}/output.c14n"))).unwrap(),
            "{case}"
        );
    }
}

#[test]
fn the_stamp_signature_equals_the_one_of_php() {
    for case in cases("documents") {
        let document = XmlDocument::parse_bytes(&read(&format!("{case}/document.xml"))).unwrap();
        let details = document.find_by_name("DD")[0];
        let kind = document.text(document.find_by_name("TD")[0]);
        let caf = if ["33", "39", "56", "61"].contains(&kind.as_str()) {
            format!("static/autorizacion{kind}.xml")
        } else {
            format!("caf/caf{kind}.xml")
        };
        let caf = String::from_utf8_lossy(&read(&caf)).into_owned();
        let key = caf
            .split_once("<RSASK>")
            .and_then(|(_, rest)| rest.split_once("</RSASK>"))
            .unwrap()
            .0;

        let expected = document.text(document.find_by_name("FRMT")[0]);

        assert_eq!(
            sign_timbre(&document, details, key).unwrap(),
            expected,
            "{case}"
        );
    }
}

#[test]
fn a_stamp_signs_only_a_dd_with_a_readable_key() {
    let document = XmlDocument::parse("<TED><DD/></TED>").unwrap();
    let root = document.root_element().unwrap();
    let details = document.find_by_name("DD")[0];

    assert!(sign_timbre(&document, root, "").is_err());
    assert!(matches!(
        sign_timbre(&document, details, "not a key"),
        Err(DteError::Certificate(_))
    ));
}

#[test]
fn every_signature_of_the_ground_truth_and_goldens_verifies() {
    let mut files: Vec<String> = fs::read_dir(fixture(""))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("ground_truth_") && name.ends_with(".xml"))
        .collect();
    for group in ["documents", "envelopes", "aec", "iecv", "receipt"] {
        files.extend(
            cases(group)
                .into_iter()
                .map(|c| format!("{c}/document.xml")),
        );
    }

    let mut unsigned = Vec::new();

    for file in files {
        let document = XmlDocument::parse_bytes(&read(&file)).unwrap();
        let text = document.to_xml();
        let found = signatures(&text);

        if found.is_empty() {
            unsigned.push(file);
            continue;
        }
        for (id, ..) in &found {
            // Several documents of one envelope may not share an ID.
            let covered = verify(&document, Some(id));
            assert!(covered.is_ok(), "{file} #{id}: {covered:?}");
            assert_eq!(
                document.attribute(covered.unwrap(), "ID"),
                Some(id.as_str())
            );
        }
    }

    assert_eq!(unsigned, ["ground_truth_receipt_case_1.xml"]);
}

/// Returns a signed invoice as text.
fn signed_invoice() -> String {
    XmlDocument::parse_bytes(&read("golden/documents/invoice_basic/document.xml"))
        .unwrap()
        .to_xml()
}

/// Verifies `F1T33` in the text.
fn check(xml: &str) -> Result<(), SignatureFailure> {
    verify(&XmlDocument::parse(xml).unwrap(), Some("F1T33")).map(|_| ())
}

#[test]
fn a_tampered_document_fails() {
    let xml = signed_invoice();
    assert_eq!(check(&xml), Ok(()));

    assert_eq!(
        check(&xml.replacen("<MntTotal>154688", "<MntTotal>154689", 1)),
        Err(SignatureFailure::Digest)
    );
    let value = xml.find("<SignatureValue>").unwrap() + "<SignatureValue>".len();
    let mut flipped = xml.clone();
    let replacement = if &xml[value..value + 1] == "A" {
        "B"
    } else {
        "A"
    };
    flipped.replace_range(value..value + 1, replacement);
    assert_eq!(check(&flipped), Err(SignatureFailure::Value));
}

#[test]
fn a_moved_signature_fails() {
    let xml = signed_invoice();
    let (_, start, end) = signatures(&xml).remove(0);
    let signature = xml[start..end].to_owned();
    let mut moved = xml.clone();
    moved.replace_range(start..end, "");
    let moved = moved.replace("</DTE>", &format!("<Wrapper>{signature}</Wrapper></DTE>"));

    assert_eq!(check(&moved), Err(SignatureFailure::Misplaced));
}

#[test]
fn a_duplicated_id_fails() {
    let forged = signed_invoice().replace(
        "</DTE>",
        "<Documento ID=\"F1T33\"><MntTotal>1</MntTotal></Documento></DTE>",
    );

    assert_eq!(check(&forged), Err(SignatureFailure::DuplicateId));
}

#[test]
fn a_missing_or_doubled_signature_fails() {
    let xml = signed_invoice();
    let (_, start, end) = signatures(&xml).remove(0);
    let signature = &xml[start..end];

    assert_eq!(
        check(&xml.replace(signature, "")),
        Err(SignatureFailure::Missing)
    );
    assert_eq!(
        check(&xml.replace(signature, &signature.repeat(2))),
        Err(SignatureFailure::Ambiguous)
    );
}

#[test]
fn a_tampered_document_inside_an_envelope_fails() {
    let mut document =
        XmlDocument::parse_bytes(&read("golden/envelopes/ground_truth_set/document.xml"))
            .unwrap()
            .to_xml();
    let total = document.find("<MntTotal>").unwrap() + "<MntTotal>".len();
    document.insert(total, '9');
    let document = XmlDocument::parse(&document).unwrap();
    let id = document
        .attribute(document.find_by_name("Documento")[0], "ID")
        .unwrap()
        .to_owned();

    assert_eq!(verify(&document, Some(&id)), Err(SignatureFailure::Digest));
    assert_eq!(
        verify(&document, Some("SetDoc")),
        Err(SignatureFailure::Digest)
    );
}

/// A genuine `SignedInfo` placed first must not vouch for the digest of a forged one.
#[test]
fn a_borrowed_signed_info_inside_an_envelope_fails() {
    let xml = XmlDocument::parse_bytes(&read("golden/envelopes/ground_truth_set/document.xml"))
        .unwrap()
        .to_xml();
    let (id, start, end) = signatures(&xml).remove(0);
    let genuine = &xml[start..end];
    let digest = genuine
        .split_once("<DigestValue>")
        .and_then(|(_, rest)| rest.split_once('<'))
        .unwrap()
        .0;

    let forged_content = xml.replacen("<MntTotal>", "<MntTotal>9", 1);
    let document = XmlDocument::parse(&forged_content).unwrap();
    let target = document.find_by_id(&id).unwrap();
    // The digest the altered content has when it stands alone.
    let alone =
        XmlDocument::parse(&format!("<DTE>{}</DTE>", document.node_to_xml(target))).unwrap();
    let canonical = alone.canonicalize(alone.find_by_id(&id).unwrap()).unwrap();
    let forged_digest = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        <sha1::Sha1 as sha1::Digest>::digest(canonical),
    );
    // Another document's genuine signature comes first, and lends its value to the forged one.
    let (_, start, end) = signatures(&xml).remove(1);
    let decoy = &xml[start..end];
    let value = |signature: &str| {
        let start = signature.find("<SignatureValue>").unwrap();
        let end = signature.find("</SignatureValue>").unwrap();
        signature[start..end].to_owned()
    };
    let forged = genuine
        .replace(digest, &forged_digest)
        .replace(&value(genuine), &value(decoy));
    let attack = forged_content.replacen(genuine, &format!("{decoy}{forged}"), 1);
    let attack = XmlDocument::parse(&attack).unwrap();

    assert_eq!(verify(&attack, Some(&id)), Err(SignatureFailure::Digest));
}

#[test]
fn hostile_input_is_refused() {
    let dtd = "<!DOCTYPE a [<!ENTITY b \"c\">]><a>&b;</a>";
    let deep = format!("{}{}", "<a>".repeat(200), "</a>".repeat(200));

    assert!(XmlDocument::parse(dtd).is_err());
    assert!(XmlDocument::parse(&deep).is_err());
    assert!(XmlDocument::parse("<a><b></a>").is_err());
    assert!(XmlDocument::parse_bytes(b"<?xml version=\"1.0\" encoding=\"UTF-16\"?><a/>").is_err());
    assert!(XmlDocument::parse_bytes(b"<a>\xff</a>").is_err());
}

#[test]
fn the_writer_escapes_like_libxml() {
    let mut writer = XmlWriter::new();
    writer
        .declaration()
        .start("a")
        .attribute("b", "\"<&>\t\n\r'")
        .element("c", "\"<&>\r'")
        .element("d", "")
        .raw("<e/>");
    let xml = writer.finish();

    assert_eq!(
        xml,
        "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n\
         <a b=\"&quot;&lt;&amp;&gt;&#9;&#10;&#13;'\">\
         <c>\"&lt;&amp;&gt;&#13;'</c><d/><e/></a>"
    );
    assert_eq!(
        XmlDocument::parse(&xml).unwrap().to_xml(),
        format!("{xml}\n")
    );
}

#[test]
fn characters_outside_latin1_become_references() {
    let xml =
        "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<a b=\"\u{20ac}\">\u{f1}\u{4e2d}</a>";
    let document = XmlDocument::parse(xml).unwrap();

    assert_eq!(
        document.to_bytes(),
        b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<a b=\"&#8364;\">\xf1&#20013;</a>\n"
    );
}

fn envelope() -> XmlDocument {
    XmlDocument::parse_bytes(&read("ground_truth_envelope_set.xml")).unwrap()
}

#[laravel::test(app = common::create)]
async fn the_ground_truth_envelope_passes_its_schema(_app: Application) -> laravel::Result<()> {
    let validator = laravel::resolve::<XsdValidator>().await?;

    validator.validate(&envelope(), "EnvioDTE_v10.xsd")?;
    validator.validate(&envelope(), "EnvioDTE_v10.xsd")?;

    let broken = envelope().to_xml().replacen("<Folio>", "<Folio>x", 1);
    let broken = XmlDocument::parse(&broken)?;
    assert!(matches!(
        validator.validate(&broken, "EnvioDTE_v10.xsd"),
        Err(DteError::SchemaViolation(_))
    ));
    Ok(())
}

#[test]
fn every_bundled_schema_compiles() {
    let validator = XsdValidator::default();

    for schema in [
        "DTE_v10.xsd",
        "EnvioBOLETA_v11.xsd",
        "EnvioDTE_v10.xsd",
        "LibroCV_v10.xsd",
        "RespSIILibros_v10.xsd",
        "SiiTypes_v10.xsd",
        "xmldsignature_v10.xsd",
    ] {
        let result = validator.validate(&XmlDocument::parse("<nothing/>").unwrap(), schema);
        assert!(
            !matches!(result, Err(DteError::MissingSchema(_))),
            "{schema}: {result:?}"
        );
    }

    assert!(matches!(
        validator.validate(&envelope(), "Nope.xsd"),
        Err(DteError::MissingSchema(_))
    ));
    assert!(matches!(
        validator.validate(&envelope(), "../Cargo.toml"),
        Err(DteError::MissingSchema(_))
    ));
}

#[test]
fn an_application_schema_replaces_the_bundled_one() {
    let directory = std::env::temp_dir().join(format!("dte-xsd-override-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("EnvioDTE_v10.xsd"),
        "<xs:schema xmlns:xs=\"http://www.w3.org/2001/XMLSchema\"><xs:element name=\"a\"/></xs:schema>",
    )
    .unwrap();
    let validator = XsdValidator::new(directory.clone());

    let own = validator.validate(&XmlDocument::parse("<a/>").unwrap(), "EnvioDTE_v10.xsd");
    fs::remove_dir_all(&directory).unwrap();

    assert_eq!(own, Ok(()));
}

#[test]
fn every_sii_document_stays_within_the_limits_of_external_xml() {
    let mut pending = vec![std::path::PathBuf::from("tests/fixtures")];
    let mut checked = 0;

    while let Some(path) = pending.pop() {
        if path.is_dir() {
            pending.extend(
                std::fs::read_dir(path)
                    .expect("a directory")
                    .map(|entry| entry.expect("an entry").path()),
            );
        } else if path.extension().is_some_and(|extension| extension == "xml") {
            let xml = laracrust_dte::encoding::from_latin1(&std::fs::read(&path).expect("a file"));
            let limited = laracrust_dte::xml::XmlDocument::parse_external(&xml)
                .err()
                .is_some_and(|error| error.to_string().contains("limit"));

            assert!(!limited, "{}", path.display());
            checked += 1;
        }
    }

    assert!(checked > 20, "{checked}");
}
