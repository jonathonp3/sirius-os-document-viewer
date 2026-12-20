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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineEntry {
    pub title: String,
    pub page: usize,
    pub depth: usize,
}

pub fn extract_outline(path: &Path) -> Vec<OutlineEntry> {
    let Ok(output) = Command::new("pdftohtml")
        .args(["-xml", "-stdout", "-i"])
        .arg(path)
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    parse_outline_xml(&String::from_utf8_lossy(&output.stdout))
}

fn parse_outline_xml(text: &str) -> Vec<OutlineEntry> {
    let mut entries = Vec::new();
    let mut depth = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("<outline") {
            depth += 1;
            continue;
        }
        if line.starts_with("</outline") {
            depth = depth.saturating_sub(1);
            continue;
        }
        if depth == 0 || !line.starts_with("<item ") {
            continue;
        }
        let Some(page_start) = line.find("page=\"") else {
            continue;
        };
        let page_rest = &line[page_start + 6..];
        let Some(page_end) = page_rest.find('"') else {
            continue;
        };
        let Ok(page) = page_rest[..page_end].parse::<usize>() else {
            continue;
        };
        let Some(title_start) = line.find('>') else {
            continue;
        };
        let Some(title_end) = line.rfind("</item>") else {
            continue;
        };
        let title = decode_xml_text(&line[title_start + 1..title_end]);
        if !title.is_empty() {
            entries.push(OutlineEntry {
                title,
                page: page.saturating_sub(1),
                depth: depth - 1,
            });
        }
    }
    entries
}

fn decode_xml_text(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .trim()
        .to_string()
}

pub fn render_thumbnail(path: &Path, page: usize, directory: &Path) -> Result<PathBuf, String> {
    let prefix = directory.join(format!("thumb-{page}"));
    let output = Command::new("pdftoppm")
        .args([
            "-q",
            "-f",
            &page.to_string(),
            "-l",
            &page.to_string(),
            "-scale-to-x",
            "180",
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
        return Err(format!("Could not render thumbnail {page}"));
    }
    let image = prefix.with_extension("png");
    if image.exists() {
        Ok(image)
    } else {
        Err(format!("Could not find thumbnail {page}"))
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
    #[test]
    fn parses_outline_with_nesting() {
        let text = "<?xml version=\"1.0\"?>\n<outline>\n<item page=\"2\">Chapter &amp; One</item>\n<outline>\n<item page=\"3\">Section</item>\n</outline>\n</outline>\n";
        let entries = parse_outline_xml(text);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].title, "Chapter & One");
        assert_eq!(entries[0].page, 1);
        assert_eq!(entries[0].depth, 0);
        assert_eq!(entries[1].depth, 1);
    }
}
