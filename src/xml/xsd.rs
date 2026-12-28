//! Validation against the SII schemas.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::document::XmlDocument;
use crate::encoding::from_latin1;
use crate::error::DteError;

/// The schemas SII publishes, embedded as published (ISO-8859-1).
const SCHEMAS: [(&str, &[u8]); 7] = [
    (
        "DTE_v10.xsd",
        include_bytes!("../../resources/xsd/DTE_v10.xsd"),
    ),
    (
        "EnvioBOLETA_v11.xsd",
        include_bytes!("../../resources/xsd/EnvioBOLETA_v11.xsd"),
    ),
    (
        "EnvioDTE_v10.xsd",
        include_bytes!("../../resources/xsd/EnvioDTE_v10.xsd"),
    ),
    (
        "LibroCV_v10.xsd",
        include_bytes!("../../resources/xsd/LibroCV_v10.xsd"),
    ),
    (
        "RespSIILibros_v10.xsd",
        include_bytes!("../../resources/xsd/RespSIILibros_v10.xsd"),
    ),
    (
        "SiiTypes_v10.xsd",
        include_bytes!("../../resources/xsd/SiiTypes_v10.xsd"),
    ),
    (
        "xmldsignature_v10.xsd",
        include_bytes!("../../resources/xsd/xmldsignature_v10.xsd"),
    ),
];

/// Validates documents, compiling each schema once.
///
/// A file of the same name in the application's schema directory replaces the bundled one.
#[derive(Default)]
pub struct XsdValidator {
    overrides: Option<PathBuf>,
    compiled: Mutex<HashMap<String, Arc<uppsala::XsdValidator>>>,
}

impl XsdValidator {
    /// Creates a validator that prefers the schemas in `directory`.
    #[must_use]
    pub fn new(directory: impl Into<Option<PathBuf>>) -> Self {
        Self {
            overrides: directory.into(),
            compiled: Mutex::default(),
        }
    }

    /// Validates `document` against the schema file `schema`, such as `EnvioDTE_v10.xsd`.
    ///
    /// # Errors
    ///
    /// Returns [`DteError::SchemaViolation`] with every message, or [`DteError::MissingSchema`]
    /// when the schema does not exist or cannot be compiled.
    pub fn validate(&self, document: &XmlDocument, schema: &str) -> Result<(), DteError> {
        let errors = self.compiled(schema)?.validate(&document.tree);

        if errors.is_empty() {
            return Ok(());
        }

        let messages: Vec<String> = errors.into_iter().map(|error| error.message).collect();

        Err(DteError::SchemaViolation(messages.join("; ")))
    }

    /// Returns the compiled schema, compiling it on first use.
    fn compiled(&self, schema: &str) -> Result<Arc<uppsala::XsdValidator>, DteError> {
        let mut compiled = self.compiled.lock().unwrap_or_else(PoisonError::into_inner);

        if let Some(validator) = compiled.get(schema) {
            return Ok(Arc::clone(validator));
        }

        let validator = Arc::new(self.compile(schema)?);
        compiled.insert(schema.to_owned(), Arc::clone(&validator));

        Ok(validator)
    }

    /// Writes UTF-8 copies of the schemas to a private directory, compiles one, and removes them.
    fn compile(&self, schema: &str) -> Result<uppsala::XsdValidator, DteError> {
        let missing = |reason: String| DteError::MissingSchema(format!("{schema}: {reason}"));

        // Schema names never carry a path.
        if Path::new(schema).file_name().and_then(|name| name.to_str()) != Some(schema) {
            return Err(missing("not a file name".to_owned()));
        }

        let directory = create_private_directory().map_err(|error| missing(error.to_string()))?;
        let result = self.compile_in(&directory, schema).map_err(missing);
        // Leftovers in the temporary directory are harmless.
        let _ = fs::remove_dir_all(&directory);

        result
    }

    /// Writes every schema into `directory` and compiles `schema` from there.
    fn compile_in(&self, directory: &Path, schema: &str) -> Result<uppsala::XsdValidator, String> {
        let mut names: Vec<String> = SCHEMAS.iter().map(|(name, _)| (*name).to_owned()).collect();

        if !names.iter().any(|name| name == schema) {
            names.push(schema.to_owned());
        }

        for name in names {
            let own = self.overrides.as_ref().map(|path| path.join(&name));
            let bytes = match own.filter(|path| path.is_file()) {
                Some(path) => fs::read(path).map_err(|error| error.to_string())?,
                None => match SCHEMAS.iter().find(|(bundled, _)| *bundled == name) {
                    Some((_, bytes)) => bytes.to_vec(),
                    None => return Err("XSD schema not found".to_owned()),
                },
            };

            fs::write(directory.join(&name), to_utf8(bytes)).map_err(|error| error.to_string())?;
        }

        let text = fs::read_to_string(directory.join(schema)).map_err(|error| error.to_string())?;
        let parsed = uppsala::parse(&text).map_err(|error| error.to_string())?;

        uppsala::XsdValidator::from_schema_with_base_path(&parsed, Some(&directory.join(schema)))
            .map_err(|error| error.to_string())
    }
}

/// Re-encodes a schema that declares ISO-8859-1, the only other encoding SII uses.
fn to_utf8(bytes: Vec<u8>) -> Vec<u8> {
    let head = from_latin1(&bytes[..bytes.len().min(100)]);

    if !head.contains("ISO-8859-1") {
        return bytes;
    }

    from_latin1(&bytes)
        .replacen("ISO-8859-1", "UTF-8", 1)
        .into_bytes()
}

/// Creates a new directory under the temporary one that only this user can read.
fn create_private_directory() -> io::Result<PathBuf> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    let nanos = std::time::UNIX_EPOCH
        .elapsed()
        .map_or(0, |elapsed| elapsed.as_nanos());
    let path = std::env::temp_dir().join(format!(
        "laracrust-dte-xsd-{}-{nanos}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    // Fails when the path exists, so nobody else's directory is used.
    builder.create(&path)?;

    Ok(path)
}
