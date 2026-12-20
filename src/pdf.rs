use std::path::{Path, PathBuf};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use lopdf::{Document as LopdfDocument, Object, ObjectId};
use stet_graphics::text::{text_lines, text_runs};
use stet_pdf_reader::{LayerSet, PdfDocument, TextExtraction};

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

impl TextLayout {
    pub fn page_texts(&self) -> Vec<String> {
        self.pages
            .iter()
            .map(|words| {
                let mut text = String::new();
                let mut last_line = None;
                for word in words {
                    if let Some(line) = last_line {
                        if line == word.line {
                            text.push(' ');
                        } else {
                            text.push('\n');
                        }
                    }
                    text.push_str(&word.text);
                    last_line = Some(word.line);
                }
                text
            })
            .collect()
    }
}

pub fn extract_text_layout(path: &Path) -> TextLayout {
    let Ok(data) = std::fs::read(path) else {
        return TextLayout::default();
    };
    let Ok(mut document) = PdfDocument::from_bytes(&data) else {
        return TextLayout::default();
    };

    document.set_text_extraction(TextExtraction::Glyphs);
    let mut layout = TextLayout::default();
    for page in 0..document.page_count() {
        let size = page_size(&document, page).unwrap_or((612.0, 792.0));
        layout.page_sizes.push(size);
        let Ok(display_list) = document.render_page(page, 72.0) else {
            layout.pages.push(Vec::new());
            continue;
        };
        let runs = text_runs(&display_list, &LayerSet::new());
        let lines = text_lines(runs);
        let mut words = Vec::new();
        for (line_index, line) in lines.iter().enumerate() {
            for word in &line.words {
                let Some([x_min, y_min, x_max, y_max]) = word.bbox else {
                    continue;
                };
                words.push(TextWord {
                    text: word.text.clone(),
                    line: line_index,
                    x_min,
                    y_min,
                    x_max,
                    y_max,
                });
            }
        }
        layout.pages.push(words);
    }
    layout
}

fn page_size(document: &PdfDocument, page: usize) -> Option<(f64, f64)> {
    let boxes = document.page_boxes(page).ok()?;
    let [x0, y0, x1, y1] = boxes.crop_box.unwrap_or(boxes.media_box);
    let mut width = (x1 - x0).abs();
    let mut height = (y1 - y0).abs();
    if boxes.rotate % 180 == 90 {
        std::mem::swap(&mut width, &mut height);
    }
    (width > 0.0 && height > 0.0).then_some((width, height))
}

pub fn render_page(path: &Path, page: usize, directory: &Path) -> Result<PathBuf, String> {
    let prefix = directory.join(format!("page-{page}"));
    let image = prefix.with_extension("png");
    render_pdf_page(path, page, 1600, &image)?;
    Ok(image)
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

fn render_pdf_page(path: &Path, page: usize, width: u32, output: &Path) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|error| format!("Could not read PDF: {error}"))?;
    let pdf = Pdf::new(data).map_err(|error| format!("Could not parse PDF: {error}"))?;
    let pages = pdf.pages();
    let Some(pdf_page) = pages.get(page.saturating_sub(1)) else {
        return Err(format!("Could not find page {page}"));
    };
    let (page_width, _) = pdf_page.render_dimensions();
    let scale = width as f32 / page_width.max(1.0);
    let cache = RenderCache::new();
    let interpreter_settings = InterpreterSettings::default();
    let render_settings = RenderSettings::default();
    let pixmap_settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    let pixmap = render(
        pdf_page,
        &cache,
        &interpreter_settings,
        &render_settings,
        &pixmap_settings,
    );
    let png = pixmap
        .into_png()
        .map_err(|error| format!("Could not encode page {page}: {error}"))?;
    std::fs::write(output, png).map_err(|error| format!("Could not write page {page}: {error}"))
}

pub fn render_thumbnail(path: &Path, page: usize, directory: &Path) -> Result<PathBuf, String> {
    let prefix = directory.join(format!("thumb-{page}"));
    let image = prefix.with_extension("png");
    render_pdf_page(path, page, 180, &image)?;
    Ok(image)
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
    fn page_texts_join_words_and_lines() {
        let layout = TextLayout {
            pages: vec![vec![
                TextWord {
                    text: "Hello".to_string(),
                    line: 0,
                    x_min: 0.0,
                    y_min: 0.0,
                    x_max: 1.0,
                    y_max: 1.0,
                },
                TextWord {
                    text: "PDF".to_string(),
                    line: 0,
                    x_min: 0.0,
                    y_min: 0.0,
                    x_max: 1.0,
                    y_max: 1.0,
                },
                TextWord {
                    text: "Second".to_string(),
                    line: 1,
                    x_min: 0.0,
                    y_min: 0.0,
                    x_max: 1.0,
                    y_max: 1.0,
                },
            ]],
            page_sizes: vec![(612.0, 792.0)],
        };
        assert_eq!(layout.page_texts(), vec!["Hello PDF\nSecond"]);
    }
}
