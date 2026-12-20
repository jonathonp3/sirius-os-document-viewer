use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct PdfInfo {
    pub pages: usize,
    pub aspect: f64,
}

pub fn inspect(path: &Path) -> Result<PdfInfo, String> {
    let output = Command::new("pdfinfo")
        .arg(path)
        .output()
        .map_err(|error| format!("Could not run pdfinfo: {error}"))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            "Could not read PDF information".to_string()
        } else {
            message
        });
    }
    parse_pdfinfo(&String::from_utf8_lossy(&output.stdout))
}

fn parse_pdfinfo(text: &str) -> Result<PdfInfo, String> {
    if text.lines().any(|line| line.trim() == "Encrypted: yes") {
        return Err("Password-protected PDFs are not supported yet".to_string());
    }
    let pages = text
        .lines()
        .find_map(|line| {
            line.strip_prefix("Pages:")
                .and_then(|value| value.trim().parse::<usize>().ok())
        })
        .ok_or_else(|| "Could not read the PDF page count".to_string())?;
    if pages == 0 {
        return Err("The PDF has no pages".to_string());
    }
    let mut width = 612.0;
    let mut height = 792.0;
    if let Some(line) = text.lines().find(|line| line.starts_with("Page size:")) {
        let values: Vec<f32> = line
            .split_whitespace()
            .skip(2)
            .filter_map(|value| value.parse::<f32>().ok())
            .collect();
        if values.len() >= 2 && values[0] > 0.0 && values[1] > 0.0 {
            width = values[0];
            height = values[1];
        }
    }
    let aspect = (height / width) as f64;
    Ok(PdfInfo {
        pages,
        aspect: if aspect.is_finite() && aspect > 0.1 {
            aspect
        } else {
            792.0 / 612.0
        },
    })
}

pub fn extract_page_texts(path: &Path) -> Vec<String> {
    let Ok(output) = Command::new("pdftotext")
        .args(["-layout"])
        .arg(path)
        .arg("-")
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.split('\u{0c}').map(ToString::to_string).collect()
}

pub fn render_page(path: &Path, page: usize, directory: &Path) -> Result<PathBuf, String> {
    let prefix = directory.join(format!("page-{page}"));
    let output = Command::new("pdftoppm")
        .args([
            "-q",
            "-f",
            &page.to_string(),
            "-l",
            &page.to_string(),
            "-scale-to-x",
            "1600",
            "-scale-to-y",
            "-1",
            "-png",
            "-singlefile",
        ])
        .arg(path)
        .arg(&prefix)
        .output()
        .map_err(|error| format!("Could not run pdftoppm: {error}"))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            format!("Could not render page {page}")
        } else {
            message
        });
    }
    let image = prefix.with_extension("png");
    if image.exists() {
        Ok(image)
    } else {
        Err(format!("Could not find rendered page {page}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_page_count_and_aspect_ratio() {
        let text = "Pages:          12\nPage size:      612 x 792 pts (letter)\n";
        let info = parse_pdfinfo(text).unwrap();
        assert_eq!(info.pages, 12);
        assert!((info.aspect - 792.0 / 612.0).abs() < 0.0001);
    }

    #[test]
    fn rejects_encrypted_pdfs() {
        let text = "Pages: 3\nEncrypted: yes\n";
        assert!(parse_pdfinfo(text).is_err());
    }
}
