use std::path::{Path, PathBuf};

use ebook_rs::Book;

pub const SUPPORTED_EXTENSIONS: &[&str] = &["pdf", "epub", "docx", "odt", "pptx", "rtf"];

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            SUPPORTED_EXTENSIONS
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        })
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

pub fn convert_to_pdf(source: &Path, cache_directory: &Path) -> Result<PathBuf, String> {
    let book =
        Book::from_file(source).map_err(|error| format!("Could not read document: {error}"))?;
    let bytes = book
        .export_format_bytes("pdf")
        .map_err(|error| format!("Could not convert document to PDF: {error}"))?;
    std::fs::create_dir_all(cache_directory)
        .map_err(|error| format!("Could not prepare document cache: {error}"))?;
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "document".to_string());
    let output = cache_directory.join(format!("{stem}.pdf"));
    std::fs::write(&output, bytes)
        .map_err(|error| format!("Could not write converted PDF: {error}"))?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_supported_document_extensions() {
        assert!(is_pdf(Path::new("book.PDF")));
        assert!(is_supported(Path::new("book.epub")));
        assert!(is_supported(Path::new("book.docx")));
        assert!(is_supported(Path::new("book.odt")));
        assert!(is_supported(Path::new("book.pptx")));
        assert!(is_supported(Path::new("book.rtf")));
        assert!(!is_supported(Path::new("archive.zip")));
    }
}
