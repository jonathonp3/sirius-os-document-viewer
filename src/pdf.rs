use std::path::{Path, PathBuf};
use std::process::Command;

use lopdf::{Document as LopdfDocument, Object, ObjectId};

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
    let document =
        LopdfDocument::load(path).map_err(|error| format!("Could not read PDF: {error}"))?;
    if document.is_encrypted() {
        return Err("Password-protected PDFs are not supported yet".to_string());
    }

    let pages = document.get_pages();
    if pages.is_empty() {
        return Err("The PDF has no pages".to_string());
    }

    let (width, height) = pages
        .values()
        .next()
        .and_then(|page_id| page_media_box(&document, *page_id))
        .unwrap_or((612.0, 792.0));
    let aspect = height / width;
    Ok(PdfInfo {
        pages: pages.len(),
        aspect: if aspect.is_finite() && aspect > 0.1 {
            aspect
        } else {
            792.0 / 612.0
        },
    })
}

fn inherited_object<'a>(
    document: &'a LopdfDocument,
    mut dictionary: &'a lopdf::Dictionary,
    key: &[u8],
) -> Option<&'a Object> {
    loop {
        if let Ok(object) = dictionary.get(key) {
            return Some(object);
        }
        let parent = dictionary.get(b"Parent").ok()?.as_reference().ok()?;
        dictionary = document.get_dictionary(parent).ok()?;
    }
}

fn deref_object<'a>(document: &'a LopdfDocument, mut object: &'a Object) -> &'a Object {
    for _ in 0..8 {
        let Ok(id) = object.as_reference() else {
            break;
        };
        let Ok(next) = document.get_object(id) else {
            break;
        };
        object = next;
    }
    object
}

fn page_media_box(document: &LopdfDocument, page_id: ObjectId) -> Option<(f64, f64)> {
    let dictionary = document.get_dictionary(page_id).ok()?;
    let object = inherited_object(document, dictionary, b"MediaBox")?;
    let object = deref_object(document, object);
    let array = match object {
        Object::Array(array) => array,
        _ => return None,
    };
    if array.len() < 4 {
        return None;
    }
    let x1 = array[0].as_float_f64().ok()?;
    let y1 = array[1].as_float_f64().ok()?;
    let x2 = array[2].as_float_f64().ok()?;
    let y2 = array[3].as_float_f64().ok()?;
    let width = (x2 - x1).abs();
    let height = (y2 - y1).abs();
    (width > 0.0 && height > 0.0).then_some((width, height))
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
    let Ok(document) = LopdfDocument::load(path) else {
        return Vec::new();
    };
    let Ok(toc) = document.get_toc() else {
        return Vec::new();
    };
    toc.toc
        .into_iter()
        .map(|item| OutlineEntry {
            title: item.title,
            page: item.page.saturating_sub(1),
            depth: item.level.saturating_sub(1),
        })
        .collect()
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
    use lopdf::dictionary;

    #[test]
    fn reads_page_count_and_aspect_ratio_from_lopdf() {
        let mut document = LopdfDocument::with_version("1.4");
        let pages_id = document.new_object_id();
        let first = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
        });
        let second = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
        });
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![first.into(), second.into()],
                "Count" => 2,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog);

        let path =
            std::env::temp_dir().join(format!("columba-pdf-test-{}.pdf", std::process::id()));
        document.save(&path).unwrap();

        let info = inspect(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(info.pages, 2);
        assert!((info.aspect - 792.0 / 612.0).abs() < 0.0001);
    }

    #[test]
    fn rejects_missing_pdf_input() {
        assert!(inspect(Path::new("/no/such/columba-test.pdf")).is_err());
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
