use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct PdfInfo {
    pub pages: usize,
    pub aspect: f64,
}

#[derive(Clone, Debug)]
pub struct TextWord {
    pub text: String,
    pub line: usize,
    pub x_min: f64,
    pub y_min: f64,
    pub x_max: f64,
    pub y_max: f64,
}

#[derive(Clone, Debug, Default)]
pub struct TextLayout {
    pub pages: Vec<Vec<TextWord>>,
    pub page_sizes: Vec<(f64, f64)>,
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

pub fn extract_text_layout(path: &Path) -> TextLayout {
    let Ok(output) = Command::new("pdftotext")
        .args(["-bbox-layout"])
        .arg(path)
        .arg("-")
        .output()
    else {
        return TextLayout::default();
    };
    if !output.status.success() {
        return TextLayout::default();
    }
    parse_text_layout_xml(&String::from_utf8_lossy(&output.stdout))
}

fn parse_text_layout_xml(text: &str) -> TextLayout {
    let mut layout = TextLayout::default();
    let mut page_index = None;
    let mut line_index = 0usize;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with("<page ") {
            let width = parse_xml_number(line, "width").unwrap_or(612.0);
            let height = parse_xml_number(line, "height").unwrap_or(792.0);
            layout.page_sizes.push((width, height));
            layout.pages.push(Vec::new());
            page_index = Some(layout.pages.len() - 1);
            line_index = 0;
            continue;
        }
        if line.starts_with("</page") {
            page_index = None;
            continue;
        }
        let Some(index) = page_index else {
            continue;
        };
        if line.starts_with("<line ") {
            line_index += 1;
            continue;
        }
        if !line.starts_with("<word ") {
            continue;
        }
        let Some(x_min) = parse_xml_number(line, "xMin") else {
            continue;
        };
        let Some(y_min) = parse_xml_number(line, "yMin") else {
            continue;
        };
        let Some(x_max) = parse_xml_number(line, "xMax") else {
            continue;
        };
        let Some(y_max) = parse_xml_number(line, "yMax") else {
            continue;
        };
        let Some(text_start) = line.find('>') else {
            continue;
        };
        let Some(text_end) = line.rfind("</word>") else {
            continue;
        };
        let word = decode_xml_text(&line[text_start + 1..text_end]);
        if word.is_empty() {
            continue;
        }
        layout.pages[index].push(TextWord {
            text: word,
            line: line_index,
            x_min,
            y_min,
            x_max,
            y_max,
        });
    }
    layout
}

fn parse_xml_number(line: &str, name: &str) -> Option<f64> {
    let needle = format!("{name}=\"");
    let start = line.find(&needle)? + needle.len();
    let end = line[start..].find('"')?;
    line[start..start + end].parse().ok()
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

    #[test]
    fn parses_word_layout() {
        let text = "<page width=\"612\" height=\"792\">\n<line xMin=\"1\" yMin=\"2\" xMax=\"3\" yMax=\"4\">\n<word xMin=\"10\" yMin=\"20\" xMax=\"30\" yMax=\"40\">Hello</word>\n<word xMin=\"35\" yMin=\"20\" xMax=\"65\" yMax=\"40\">PDF</word>\n</line>\n</page>\n";
        let layout = parse_text_layout_xml(text);
        assert_eq!(layout.pages.len(), 1);
        assert_eq!(layout.pages[0].len(), 2);
        assert_eq!(layout.pages[0][0].text, "Hello");
        assert_eq!(layout.pages[0][1].line, 1);
        assert_eq!(layout.page_sizes[0], (612.0, 792.0));
    }
}
