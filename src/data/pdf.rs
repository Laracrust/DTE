/// Where the PDF of a document was stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfData {
    /// Filesystem disk.
    pub disk: String,
    /// Path on the disk.
    pub path: String,
}
