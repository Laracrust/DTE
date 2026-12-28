//! The PDF417 stamp against the PHP goldens.

use std::fs;
use std::path::{Path, PathBuf};

use laracrust_dte::DteError;
use laracrust_dte::encoding::from_latin1;
use laracrust_dte::pdf::ted::{Pdf417Encoder, Pdf417Renderer, extract_ted};
use serde_json::Value;

/// A directory of the golden fixtures.
fn golden(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden")
        .join(path)
}

/// A golden JSON file.
fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// Every `pdf417/<data>/<settings>` directory.
fn cases() -> Vec<PathBuf> {
    let children = |path: PathBuf| {
        fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
    };

    children(golden("pdf417")).flat_map(children).collect()
}

/// The encoder and renderer of a golden case.
fn settings(case: &Path) -> (Pdf417Encoder, Pdf417Renderer) {
    let input = json(&case.join("input.json"));
    let number = |key: &str| input[key].as_u64().unwrap();

    let encoder = Pdf417Encoder::default()
        .with_columns(number("columns") as usize)
        .unwrap()
        .with_security_level(number("security_level") as u8)
        .unwrap();
    let renderer = Pdf417Renderer {
        scale: number("scale") as u32,
        ratio: number("ratio") as u32,
        padding: number("padding") as u32,
        ..Pdf417Renderer::default()
    };

    (encoder, renderer)
}

/// Reads a PNG back as the rows of the golden bitmap, `1` being black.
fn bitmap(png: &[u8]) -> String {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::EXPAND);

    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();

    pixels
        .chunks(info.line_size)
        .map(|line| {
            let row: String = line
                .chunks(3)
                .map(|pixel| if pixel == [0, 0, 0] { '1' } else { '0' })
                .collect();

            row + "\n"
        })
        .collect()
}

#[test]
fn every_golden_has_its_code_words_patterns_and_bitmap() {
    let cases = cases();
    assert_eq!(cases.len(), 23);

    for case in cases {
        let (encoder, renderer) = settings(&case);
        let data = fs::read(case.join("data.bin")).unwrap();
        let expected = json(&case.join("codewords.json"));

        let barcode = encoder.encode(&data).unwrap();

        assert_eq!(
            serde_json::json!({
                "rows": barcode.rows(),
                "columns": barcode.columns(),
                "security_level": barcode.security_level(),
                "code_words": barcode.code_words(),
                "row_patterns": barcode.row_patterns(),
            }),
            expected,
            "{}",
            case.display()
        );

        let png = renderer.render(&barcode).unwrap();
        let rows = fs::read_to_string(case.join("bitmap.txt")).unwrap();

        assert!(bitmap(&png) == rows, "bitmap of {}", case.display());
    }
}

#[test]
fn a_signed_document_draws_the_stamp_image_of_php() {
    let read = |file| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/static");
        fs::read(path.join(file)).unwrap()
    };
    let xml = from_latin1(&read("dte-33-1-signed.xml"));
    // The sample carries a DTD, which the package refuses.
    let (_, body) = xml.split_once("]>").unwrap();
    let ted = extract_ted(body).unwrap();
    let barcode = Pdf417Encoder::default().encode(&ted).unwrap();
    let png = Pdf417Renderer::default().render(&barcode).unwrap();

    assert!(bitmap(&png) == bitmap(&read("ted.png")));
}

#[test]
fn the_extracted_ted_is_the_php_one_in_latin1() {
    // The `ted_accents_utf8` golden records a PHP bug; the package emits that text as ISO-8859-1.
    for (document, data) in [
        ("ground_truth_dte_case_1", "ted_invoice"),
        ("receipt_basic", "ted_receipt"),
        ("chars_accents", "ted_accents_latin1"),
    ] {
        let xml = fs::read(golden("documents").join(document).join("document.xml")).unwrap();
        let expected = fs::read(golden("pdf417").join(data).join("c12_s4/data.bin")).unwrap();

        assert_eq!(
            extract_ted(&from_latin1(&xml)).unwrap(),
            expected,
            "{document}"
        );
    }
}

#[test]
fn a_document_without_a_readable_ted_is_an_error() {
    let message = |xml| extract_ted(xml).unwrap_err().to_string();

    assert_eq!(message("invalid xml"), "The XML payload is invalid.");
    assert_eq!(
        message("<!DOCTYPE DTE []><DTE><Documento><TED/></Documento></DTE>"),
        "The XML payload is invalid."
    );
    assert_eq!(
        message("<DTE version=\"1.0\"><Documento ID=\"F1T33\"></Documento></DTE>"),
        "The XML payload does not contain a TED element."
    );
}

#[test]
fn settings_and_data_outside_the_limits_are_errors() {
    let encoder = Pdf417Encoder::default();
    assert_eq!((encoder.columns(), encoder.security_level()), (9, 5));

    assert_eq!(
        encoder.with_columns(31).unwrap_err().to_string(),
        "Column count must be between 1 and 30. Given: 31"
    );
    assert!(encoder.with_columns(0).is_err());
    assert_eq!(
        encoder.with_security_level(9).unwrap_err().to_string(),
        "Security level must be between 0 and 8. Given: 9"
    );

    for data in [vec![b'a'; 2000], vec![b'a'; 1200]] {
        let error = encoder.with_columns(30).unwrap().encode(&data).unwrap_err();

        assert!(matches!(error, DteError::BarcodeLimits(_)), "{error}");
    }

    let renderer = Pdf417Renderer {
        scale: 0,
        padding: 51,
        ..Pdf417Renderer::default()
    };
    let message = renderer
        .render(&encoder.encode(b"test").unwrap())
        .unwrap_err()
        .to_string();

    assert!(message.contains("\"scale\"") && message.contains("\"padding\""));
}

#[test]
fn generate_returns_a_png_data_uri() {
    let uri = Pdf417Encoder::default().generate(b"hello world").unwrap();

    assert!(uri.starts_with("data:image/png;base64,iVBOR"));
}
