use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use lopdf::{
    Document as LopdfDocument, IncrementalDocument, Object, ObjectId, Stream, decode_text_string,
    dictionary,
};
use pdfer_forms::{
    FieldInput, FieldValue, PageSelection, PdfReaderCompat, PdfWriterCompat, field_flags,
};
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

pub fn page_dimensions(path: &Path, page: usize) -> Option<(f64, f64)> {
    let data = std::fs::read(path).ok()?;
    let document = PdfDocument::from_bytes(&data).ok()?;
    page_size(&document, page)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkupKind {
    Highlight,
    Underline,
    Strikeout,
}

impl MarkupKind {
    fn subtype(self) -> &'static str {
        match self {
            Self::Highlight => "Highlight",
            Self::Underline => "Underline",
            Self::Strikeout => "Strikeout",
        }
    }
}

fn quad_bounds(quad: &[f64; 8]) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for point in quad.as_chunks::<2>().0 {
        min_x = min_x.min(point[0]);
        min_y = min_y.min(point[1]);
        max_x = max_x.max(point[0]);
        max_y = max_y.max(point[1]);
    }
    (min_x, min_y, max_x, max_y)
}

pub fn add_markup_annotation(
    path: &Path,
    page_index: usize,
    kind: MarkupKind,
    quads: &[[f64; 8]],
    color: [f32; 3],
    contents: &str,
) -> Result<(), String> {
    if quads.is_empty() {
        return Err("No text selection to annotate".to_string());
    }

    let mut incremental = IncrementalDocument::load(path)
        .map_err(|error| format!("Could not open PDF for annotation: {error}"))?;
    if incremental.get_prev_documents().is_encrypted() {
        return Err("Incremental annotations are not supported for encrypted PDFs".to_string());
    }
    let page_id = incremental
        .get_prev_documents()
        .get_pages()
        .get(&((page_index + 1) as u32))
        .copied()
        .ok_or_else(|| format!("Page {} does not exist", page_index + 1))?;

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for quad in quads {
        let (quad_min_x, quad_min_y, quad_max_x, quad_max_y) = quad_bounds(quad);
        min_x = min_x.min(quad_min_x);
        min_y = min_y.min(quad_min_y);
        max_x = max_x.max(quad_max_x);
        max_y = max_y.max(quad_max_y);
    }
    if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
        return Err("Invalid annotation geometry".to_string());
    }

    let mut appearance = String::from("q\n");
    if kind == MarkupKind::Highlight {
        appearance.push_str("/GS0 gs\n");
        appearance.push_str(&format!("{} {} {} rg\n", color[0], color[1], color[2]));
        for quad in quads {
            let (left, bottom, right, top) = quad_bounds(quad);
            appearance.push_str(&format!(
                "{} {} {} {} re\n",
                left,
                bottom,
                right - left,
                top - bottom
            ));
        }
        appearance.push_str("f\n");
    } else {
        appearance.push_str(&format!(
            "{} {} {} RG\n1.2 w\n",
            color[0], color[1], color[2]
        ));
        for quad in quads {
            let (left, bottom, right, top) = quad_bounds(quad);
            let y = match kind {
                MarkupKind::Underline => bottom + 1.2,
                MarkupKind::Strikeout => (top + bottom) / 2.0,
                MarkupKind::Highlight => unreachable!(),
            };
            appearance.push_str(&format!("{left} {y} m {right} {y} l S\n"));
        }
    }
    appearance.push_str("Q\n");

    let resources = if kind == MarkupKind::Highlight {
        dictionary! {
            "ExtGState" => dictionary! {
                "GS0" => dictionary! {
                    "Type" => "ExtGState",
                    "CA" => 0.35,
                    "ca" => 0.35,
                }
            }
        }
    } else {
        dictionary! {}
    };
    let appearance_id = incremental.new_document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "FormType" => 1,
            "BBox" => vec![min_x.into(), min_y.into(), max_x.into(), max_y.into()],
            "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 0.into(), 0.into()],
            "Resources" => Object::Dictionary(resources),
        },
        appearance.into_bytes(),
    ));

    let mut quad_values = Vec::with_capacity(quads.len() * 8);
    for quad in quads {
        for value in quad {
            quad_values.push((*value).into());
        }
    }
    let annotation = dictionary! {
        "Type" => "Annot",
        "Subtype" => kind.subtype(),
        "Rect" => vec![min_x.into(), min_y.into(), max_x.into(), max_y.into()],
        "QuadPoints" => quad_values,
        "C" => vec![
            color[0].into(),
            color[1].into(),
            color[2].into(),
        ],
        "CA" => if kind == MarkupKind::Highlight { 0.35 } else { 1.0 },
        "F" => 4,
        "P" => page_id,
        "T" => Object::string_literal("Columba"),
        "Contents" => Object::string_literal(contents),
        "AP" => dictionary! { "N" => appearance_id },
    };
    let annotation_id = incremental.new_document.add_object(annotation);

    save_incremental_annotation(path, page_id, incremental, annotation_id)
}

fn save_incremental_annotation(
    path: &Path,
    page_id: ObjectId,
    mut incremental: IncrementalDocument,
    annotation_id: ObjectId,
) -> Result<(), String> {
    incremental
        .opt_clone_object_to_new_document(page_id)
        .map_err(|error| format!("Could not prepare page for annotation: {error}"))?;
    let annots_id = incremental
        .new_document
        .get_dictionary(page_id)
        .ok()
        .and_then(|page| page.get(b"Annots").ok())
        .and_then(|object| object.as_reference().ok());
    if let Some(annots_id) = annots_id {
        incremental
            .opt_clone_object_to_new_document(annots_id)
            .map_err(|error| format!("Could not prepare annotations array: {error}"))?;
        let annotations = incremental
            .new_document
            .get_object_mut(annots_id)
            .and_then(Object::as_array_mut)
            .map_err(|error| format!("Invalid annotation array: {error}"))?;
        annotations.push(Object::Reference(annotation_id));
    } else {
        let page = incremental
            .new_document
            .get_dictionary_mut(page_id)
            .map_err(|error| format!("Could not prepare page: {error}"))?;
        let mut annotations = match page.get(b"Annots") {
            Ok(Object::Array(array)) => array.clone(),
            _ => Vec::new(),
        };
        annotations.push(Object::Reference(annotation_id));
        page.set("Annots", Object::Array(annotations));
    }

    let temporary = path.with_file_name(format!(
        ".{}.columba-annotation-{}.pdf",
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "document.pdf".to_string()),
        std::process::id()
    ));
    if let Err(error) = incremental.save(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not save annotation: {error}"));
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!(
            "Could not replace PDF with annotated copy: {error}"
        ));
    }
    Ok(())
}

pub fn add_ink_annotation(
    path: &Path,
    page_index: usize,
    strokes: &[Vec<[f64; 2]>],
    color: [f32; 3],
    width: f32,
) -> Result<(), String> {
    if strokes.is_empty() || strokes.iter().any(|stroke| stroke.len() < 2) {
        return Err("Draw a longer ink stroke first".to_string());
    }
    let mut incremental = IncrementalDocument::load(path)
        .map_err(|error| format!("Could not open PDF for annotation: {error}"))?;
    if incremental.get_prev_documents().is_encrypted() {
        return Err("Incremental annotations are not supported for encrypted PDFs".to_string());
    }
    let page_id = incremental
        .get_prev_documents()
        .get_pages()
        .get(&((page_index + 1) as u32))
        .copied()
        .ok_or_else(|| format!("Page {} does not exist", page_index + 1))?;

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for stroke in strokes {
        for point in stroke {
            min_x = min_x.min(point[0]);
            min_y = min_y.min(point[1]);
            max_x = max_x.max(point[0]);
            max_y = max_y.max(point[1]);
        }
    }

    let mut appearance = format!(
        "q\n{} {} {} RG\n{width} w\n1 J 1 j\n",
        color[0], color[1], color[2]
    );
    for stroke in strokes {
        let Some(first) = stroke.first() else {
            continue;
        };
        appearance.push_str(&format!("{} {} m\n", first[0], first[1]));
        for point in stroke.iter().skip(1) {
            appearance.push_str(&format!("{} {} l\n", point[0], point[1]));
        }
        appearance.push_str("S\n");
    }
    appearance.push_str("Q\n");

    let appearance_id = incremental.new_document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "FormType" => 1,
            "BBox" => vec![min_x.into(), min_y.into(), max_x.into(), max_y.into()],
            "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 0.into(), 0.into()],
            "Resources" => dictionary! {},
        },
        appearance.into_bytes(),
    ));

    let ink_list: Vec<Object> = strokes
        .iter()
        .map(|stroke| {
            Object::Array(
                stroke
                    .iter()
                    .flat_map(|point| [point[0].into(), point[1].into()])
                    .collect(),
            )
        })
        .collect();
    let annotation = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Ink",
        "Rect" => vec![min_x.into(), min_y.into(), max_x.into(), max_y.into()],
        "InkList" => ink_list,
        "C" => vec![color[0].into(), color[1].into(), color[2].into()],
        "F" => 4,
        "P" => page_id,
        "T" => Object::string_literal("Columba"),
        "Contents" => Object::string_literal("Freehand ink"),
        "AP" => dictionary! { "N" => appearance_id },
    };
    let annotation_id = incremental.new_document.add_object(annotation);
    save_incremental_annotation(path, page_id, incremental, annotation_id)
}

pub fn add_note_annotation(
    path: &Path,
    page_index: usize,
    rect: [f64; 4],
    contents: &str,
) -> Result<(), String> {
    if contents.trim().is_empty() {
        return Err("Write some note text first".to_string());
    }
    let mut incremental = IncrementalDocument::load(path)
        .map_err(|error| format!("Could not open PDF for annotation: {error}"))?;
    if incremental.get_prev_documents().is_encrypted() {
        return Err("Incremental annotations are not supported for encrypted PDFs".to_string());
    }
    let page_id = incremental
        .get_prev_documents()
        .get_pages()
        .get(&((page_index + 1) as u32))
        .copied()
        .ok_or_else(|| format!("Page {} does not exist", page_index + 1))?;

    let appearance = "q
0.98 0.85 0.45 rg
0 0 24 24 re
f
0.55 0.42 0.1 RG
1 w
0 0 24 24 re
S
5 17 m 19 17 l S
5 13 m 19 13 l S
5 9 m 15 9 l S
Q
";
    let appearance_id = incremental.new_document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "FormType" => 1,
            "BBox" => vec![0.into(), 0.into(), 24.into(), 24.into()],
            "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 0.into(), 0.into()],
            "Resources" => dictionary! {},
        },
        appearance.as_bytes().to_vec(),
    ));
    let annotation = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Text",
        "Name" => "Note",
        "Rect" => vec![
            rect[0].into(),
            rect[1].into(),
            rect[2].into(),
            rect[3].into(),
        ],
        "C" => vec![0.98.into(), 0.85.into(), 0.45.into()],
        "F" => 4,
        "P" => page_id,
        "T" => Object::string_literal("Columba"),
        "Contents" => Object::string_literal(contents),
        "AP" => dictionary! { "N" => appearance_id },
    };
    let annotation_id = incremental.new_document.add_object(annotation);
    save_incremental_annotation(path, page_id, incremental, annotation_id)
}

#[derive(Clone, Debug)]
pub struct NoteAnnotation {
    pub rect: [f64; 4],
    pub contents: String,
}

pub fn extract_notes(path: &Path) -> Vec<Vec<NoteAnnotation>> {
    let Ok(document) = LopdfDocument::load(path) else {
        return Vec::new();
    };
    let pages = document.get_pages();
    let mut result = vec![Vec::new(); pages.len()];
    for (page_number, page_id) in pages {
        let Ok(annotations) = document.get_page_annotations(page_id) else {
            continue;
        };
        for annotation in annotations {
            if !annotation
                .get(b"Subtype")
                .and_then(Object::as_name)
                .is_ok_and(|name| name == b"Text")
            {
                continue;
            }
            let Ok(contents) = annotation.get(b"Contents").and_then(decode_text_string) else {
                continue;
            };
            let Ok(rect) = annotation.get(b"Rect").and_then(Object::as_array) else {
                continue;
            };
            if rect.len() < 4 {
                continue;
            }
            let values: Vec<f64> = rect
                .iter()
                .filter_map(|value| value.as_float_f64().ok())
                .collect();
            if values.len() < 4 {
                continue;
            }
            if let Some(notes) = result.get_mut(page_number.saturating_sub(1) as usize) {
                notes.push(NoteAnnotation {
                    rect: [values[0], values[1], values[2], values[3]],
                    contents,
                });
            }
        }
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormFieldKind {
    Text,
    Checkbox,
    Radio,
    Choice,
    Signature,
    PushButton,
    Unknown,
}

#[derive(Clone, Debug)]
pub struct FormFieldInfo {
    pub name: String,
    pub kind: FormFieldKind,
    pub value: String,
    pub states: Vec<String>,
}

pub fn read_form_fields(path: &Path) -> Result<Vec<FormFieldInfo>, String> {
    let reader = PdfReaderCompat::load(path)
        .map_err(|error| format!("Could not read form fields: {error}"))?;
    let fields = reader
        .get_fields()
        .map_err(|error| format!("Could not inspect form fields: {error}"))?
        .unwrap_or_default();
    Ok(fields
        .into_iter()
        .map(|(name, field)| {
            let kind = match field.field_type.as_deref() {
                Some("Tx") => FormFieldKind::Text,
                Some("Btn") if field.flags & field_flags::PUSHBUTTON != 0 => {
                    FormFieldKind::PushButton
                }
                Some("Btn") if field.flags & field_flags::RADIO != 0 => FormFieldKind::Radio,
                Some("Btn") => FormFieldKind::Checkbox,
                Some("Ch") => FormFieldKind::Choice,
                Some("Sig") => FormFieldKind::Signature,
                _ => FormFieldKind::Unknown,
            };
            let value = match field.value {
                Some(FieldValue::Text(value)) | Some(FieldValue::Name(value)) => value,
                Some(FieldValue::List(values)) => values.join(", "),
                Some(FieldValue::Null) | None => String::new(),
            };
            FormFieldInfo {
                name,
                kind,
                value,
                states: field.states,
            }
        })
        .collect())
}

pub fn fill_form_fields(path: &Path, values: &[(String, String)]) -> Result<(), String> {
    let reader = PdfReaderCompat::load(path)
        .map_err(|error| format!("Could not read form fields: {error}"))?;
    let mut writer = PdfWriterCompat::from_reader(&reader);
    let updates: BTreeMap<String, FieldInput> = values
        .iter()
        .map(|(name, value)| (name.clone(), FieldInput::from(value.as_str())))
        .collect();
    writer
        .update_page_form_field_values(PageSelection::All, &updates, 0, Some(false), false)
        .map_err(|error| format!("Could not fill form fields: {error}"))?;
    let temporary = path.with_file_name(format!(
        ".{}.columba-form-{}.pdf",
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "document.pdf".to_string()),
        std::process::id()
    ));
    if let Err(error) = writer.save(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not save filled form: {error}"));
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not replace PDF with filled form: {error}"));
    }
    Ok(())
}

fn escape_pdf_text(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '(' => escaped.push_str("\\("),
            ')' => escaped.push_str("\\)"),
            character if character.is_ascii() => escaped.push(character),
            _ => escaped.push('?'),
        }
    }
    escaped
}

fn wrap_pdf_text(contents: &str, max_chars: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for raw_line in contents.lines() {
        let mut line = String::new();
        for word in raw_line.split_whitespace() {
            if line.is_empty() {
                line.push_str(word);
            } else if line.chars().count() + 1 + word.chars().count() <= max_chars {
                line.push(' ');
                line.push_str(word);
            } else {
                lines.push(std::mem::take(&mut line));
                line.push_str(word);
            }
        }
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

pub fn add_text_box_annotation(
    path: &Path,
    page_index: usize,
    rect: [f64; 4],
    contents: &str,
    font_size: f32,
) -> Result<(), String> {
    if contents.trim().is_empty() {
        return Err("Write some text first".to_string());
    }
    let mut incremental = IncrementalDocument::load(path)
        .map_err(|error| format!("Could not open PDF for annotation: {error}"))?;
    if incremental.get_prev_documents().is_encrypted() {
        return Err("Incremental annotations are not supported for encrypted PDFs".to_string());
    }
    let page_id = incremental
        .get_prev_documents()
        .get_pages()
        .get(&((page_index + 1) as u32))
        .copied()
        .ok_or_else(|| format!("Page {} does not exist", page_index + 1))?;

    let width = rect[2] - rect[0];
    let height = rect[3] - rect[1];
    let mut appearance = format!(
        "q\n1 1 1 rg\n0 0 {width} {height} re f\n0.4 0.4 0.4 RG\n0.8 w\n0 0 {width} {height} re S\n"
    );
    appearance.push_str(&format!("BT\n/F1 {font_size} Tf\n0 0 0 rg\n"));
    let mut baseline = height - f64::from(font_size) - 4.0;
    for line in wrap_pdf_text(contents, 44) {
        if baseline < 4.0 {
            break;
        }
        appearance.push_str(&format!(
            "1 0 0 1 5 {baseline} Tm\n({}) Tj\n",
            escape_pdf_text(&line)
        ));
        baseline -= f64::from(font_size) + 2.0;
    }
    appearance.push_str("ET\nQ\n");

    let appearance_id = incremental.new_document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "FormType" => 1,
            "BBox" => vec![0.into(), 0.into(), width.into(), height.into()],
            "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 0.into(), 0.into()],
            "Resources" => dictionary! {
                "Font" => dictionary! {
                    "F1" => dictionary! {
                        "Type" => "Font",
                        "Subtype" => "Type1",
                        "BaseFont" => "Helvetica",
                    }
                }
            },
        },
        appearance.into_bytes(),
    ));
    let annotation = dictionary! {
        "Type" => "Annot",
        "Subtype" => "FreeText",
        "Rect" => vec![rect[0].into(), rect[1].into(), rect[2].into(), rect[3].into()],
        "Contents" => Object::string_literal(contents),
        "DA" => Object::string_literal(format!("/Helv {font_size} Tf 0 g")),
        "F" => 4,
        "P" => page_id,
        "T" => Object::string_literal("Columba"),
        "AP" => dictionary! { "N" => appearance_id },
    };
    let annotation_id = incremental.new_document.add_object(annotation);
    save_incremental_annotation(path, page_id, incremental, annotation_id)
}

pub fn add_signature_annotation(
    path: &Path,
    page_index: usize,
    rect: [f64; 4],
    contents: &str,
    font_size: f32,
) -> Result<(), String> {
    if contents.trim().is_empty() {
        return Err("Type a signature first".to_string());
    }
    let mut incremental = IncrementalDocument::load(path)
        .map_err(|error| format!("Could not open PDF for annotation: {error}"))?;
    if incremental.get_prev_documents().is_encrypted() {
        return Err("Incremental annotations are not supported for encrypted PDFs".to_string());
    }
    let page_id = incremental
        .get_prev_documents()
        .get_pages()
        .get(&((page_index + 1) as u32))
        .copied()
        .ok_or_else(|| format!("Page {} does not exist", page_index + 1))?;

    let width = rect[2] - rect[0];
    let height = rect[3] - rect[1];
    let baseline = (height - f64::from(font_size)) / 2.0;
    let appearance = format!(
        "q\n0.10 0.16 0.35 rg\nBT\n/F1 {font_size} Tf\n1 0 0 1 5 {baseline} Tm\n({}) Tj\nET\nQ\n",
        escape_pdf_text(contents)
    );
    let appearance_id = incremental.new_document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "FormType" => 1,
            "BBox" => vec![0.into(), 0.into(), width.into(), height.into()],
            "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 0.into(), 0.into()],
            "Resources" => dictionary! {
                "Font" => dictionary! {
                    "F1" => dictionary! {
                        "Type" => "Font",
                        "Subtype" => "Type1",
                        "BaseFont" => "Times-Italic",
                    }
                }
            },
        },
        appearance.into_bytes(),
    ));
    let annotation = dictionary! {
        "Type" => "Annot",
        "Subtype" => "FreeText",
        "Rect" => vec![rect[0].into(), rect[1].into(), rect[2].into(), rect[3].into()],
        "Contents" => Object::string_literal(contents),
        "DA" => Object::string_literal(format!("/TiIt {font_size} Tf 0.1 0.16 0.35 rg")),
        "F" => 4,
        "P" => page_id,
        "T" => Object::string_literal("Columba"),
        "AP" => dictionary! { "N" => appearance_id },
    };
    let annotation_id = incremental.new_document.add_object(annotation);
    save_incremental_annotation(path, page_id, incremental, annotation_id)
}

pub fn add_stamp_annotation(
    path: &Path,
    page_index: usize,
    rect: [f64; 4],
    contents: &str,
    font_size: f32,
) -> Result<(), String> {
    if contents.trim().is_empty() {
        return Err("Type stamp text first".to_string());
    }
    let mut incremental = IncrementalDocument::load(path)
        .map_err(|error| format!("Could not open PDF for annotation: {error}"))?;
    if incremental.get_prev_documents().is_encrypted() {
        return Err("Incremental annotations are not supported for encrypted PDFs".to_string());
    }
    let page_id = incremental
        .get_prev_documents()
        .get_pages()
        .get(&((page_index + 1) as u32))
        .copied()
        .ok_or_else(|| format!("Page {} does not exist", page_index + 1))?;

    let width = rect[2] - rect[0];
    let height = rect[3] - rect[1];
    let text = contents.trim().to_uppercase();
    let baseline = (height - f64::from(font_size)) / 2.0;
    let appearance = format!(
        "q\n0.82 0.10 0.10 RG\n2 w\n2 2 {} {} re S\n0.82 0.10 0.10 rg\nBT\n/F1 {font_size} Tf\n1 0 0 1 8 {baseline} Tm\n({}) Tj\nET\nQ\n",
        (width - 4.0).max(0.0),
        (height - 4.0).max(0.0),
        escape_pdf_text(&text)
    );
    let appearance_id = incremental.new_document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "FormType" => 1,
            "BBox" => vec![0.into(), 0.into(), width.into(), height.into()],
            "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 0.into(), 0.into()],
            "Resources" => dictionary! {
                "Font" => dictionary! {
                    "F1" => dictionary! {
                        "Type" => "Font",
                        "Subtype" => "Type1",
                        "BaseFont" => "Helvetica-Bold",
                    }
                }
            },
        },
        appearance.into_bytes(),
    ));
    let annotation = dictionary! {
        "Type" => "Annot",
        "Subtype" => "Stamp",
        "Rect" => vec![rect[0].into(), rect[1].into(), rect[2].into(), rect[3].into()],
        "Contents" => Object::string_literal(text.as_str()),
        "C" => vec![0.82.into(), 0.10.into(), 0.10.into()],
        "F" => 4,
        "P" => page_id,
        "T" => Object::string_literal("Columba"),
        "AP" => dictionary! { "N" => appearance_id },
    };
    let annotation_id = incremental.new_document.add_object(annotation);
    save_incremental_annotation(path, page_id, incremental, annotation_id)
}

pub fn rotate_pages(path: &Path, page_index: Option<usize>, delta: i32) -> Result<(), String> {
    let mut incremental = IncrementalDocument::load(path)
        .map_err(|error| format!("Could not open PDF for rotation: {error}"))?;
    if incremental.get_prev_documents().is_encrypted() {
        return Err("Incremental page rotation is not supported for encrypted PDFs".to_string());
    }
    let pages = incremental.get_prev_documents().get_pages();
    let targets: Vec<ObjectId> = match page_index {
        Some(index) => vec![
            pages
                .get(&((index + 1) as u32))
                .copied()
                .ok_or_else(|| format!("Page {} does not exist", index + 1))?,
        ],
        None => pages.values().copied().collect(),
    };
    for page_id in targets {
        let current = incremental
            .get_prev_documents()
            .get_dictionary(page_id)
            .ok()
            .and_then(|page| inherited_object(incremental.get_prev_documents(), page, b"Rotate"))
            .and_then(|object| object.as_i64().ok())
            .unwrap_or(0);
        let next = (current + i64::from(delta)).rem_euclid(360);
        incremental
            .opt_clone_object_to_new_document(page_id)
            .map_err(|error| format!("Could not prepare page for rotation: {error}"))?;
        let page = incremental
            .new_document
            .get_dictionary_mut(page_id)
            .map_err(|error| format!("Could not prepare page: {error}"))?;
        page.set("Rotate", next);
    }

    let temporary = path.with_file_name(format!(
        ".{}.columba-rotation-{}.pdf",
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "document.pdf".to_string()),
        std::process::id()
    ));
    if let Err(error) = incremental.save(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not save rotated PDF: {error}"));
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not replace PDF with rotated copy: {error}"));
    }
    Ok(())
}

pub fn delete_page(path: &Path, page_index: usize) -> Result<(), String> {
    let mut document = LopdfDocument::load(path)
        .map_err(|error| format!("Could not open PDF for page deletion: {error}"))?;
    if document.is_encrypted() {
        return Err("Page deletion is not supported for encrypted PDFs".to_string());
    }
    if document.get_pages().len() <= 1 {
        return Err("A PDF must keep at least one page".to_string());
    }
    let page_number = (page_index + 1) as u32;
    if !document.get_pages().contains_key(&page_number) {
        return Err(format!("Page {} does not exist", page_index + 1));
    }
    document.delete_pages(&[page_number]);
    document.prune_objects();
    document.renumber_objects();

    let temporary = path.with_file_name(format!(
        ".{}.columba-delete-page-{}.pdf",
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "document.pdf".to_string()),
        std::process::id()
    ));
    if let Err(error) = document.save(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not save PDF after page deletion: {error}"));
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!(
            "Could not replace PDF after page deletion: {error}"
        ));
    }
    Ok(())
}

fn rebuild_page_tree(document: &mut LopdfDocument, page_ids: &[ObjectId]) -> Result<(), String> {
    let inherited_keys: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
    let mut inherited_values = Vec::with_capacity(page_ids.len());
    for page_id in page_ids {
        let page = document
            .get_dictionary(*page_id)
            .map_err(|error| format!("Could not read page tree: {error}"))?;
        let mut values = Vec::new();
        for key in inherited_keys {
            if page.get(key).is_err()
                && let Some(object) = inherited_object(document, page, key)
            {
                values.push((key, object.clone()));
            }
        }
        inherited_values.push(values);
    }
    let pages_id = document.new_object_id();
    for (page_id, values) in page_ids.iter().zip(inherited_values) {
        let page = document
            .get_dictionary_mut(*page_id)
            .map_err(|error| format!("Could not update page tree: {error}"))?;
        for (key, object) in values {
            page.set(key, object);
        }
        page.set("Parent", pages_id);
    }
    let kids: Vec<Object> = page_ids.iter().copied().map(Object::Reference).collect();
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => page_ids.len() as i64,
        }),
    );
    document
        .catalog_mut()
        .map_err(|error| format!("Could not read document catalog: {error}"))?
        .set("Pages", pages_id);
    document.prune_objects();
    Ok(())
}

pub fn move_page(path: &Path, from_index: usize, to_index: usize) -> Result<(), String> {
    if from_index == to_index {
        return Ok(());
    }
    let mut document = LopdfDocument::load(path)
        .map_err(|error| format!("Could not open PDF for page reordering: {error}"))?;
    if document.is_encrypted() {
        return Err("Page reordering is not supported for encrypted PDFs".to_string());
    }
    let pages = document.get_pages();
    if from_index >= pages.len() || to_index >= pages.len() {
        return Err("Page does not exist".to_string());
    }
    let mut page_ids: Vec<ObjectId> = pages.values().copied().collect();
    let page_id = page_ids.remove(from_index);
    page_ids.insert(to_index, page_id);
    rebuild_page_tree(&mut document, &page_ids)?;

    let temporary = path.with_file_name(format!(
        ".{}.columba-reorder-{}.pdf",
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "document.pdf".to_string()),
        std::process::id()
    ));
    if let Err(error) = document.save(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not save reordered PDF: {error}"));
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not replace reordered PDF: {error}"));
    }
    Ok(())
}

pub fn extract_page(path: &Path, page_index: usize, output: &Path) -> Result<(), String> {
    if path == output {
        return Err("Choose a different output file".to_string());
    }
    let mut document = LopdfDocument::load(path)
        .map_err(|error| format!("Could not open PDF for extraction: {error}"))?;
    if document.is_encrypted() {
        return Err("Page extraction is not supported for encrypted PDFs".to_string());
    }
    let page_count = document.get_pages().len();
    if page_index >= page_count {
        return Err(format!("Page {} does not exist", page_index + 1));
    }
    let keep = (page_index + 1) as u32;
    let mut remove: Vec<u32> = (1..=page_count as u32)
        .filter(|page| *page != keep)
        .collect();
    remove.sort_unstable_by(|left, right| right.cmp(left));
    for page in remove {
        document.delete_pages(&[page]);
    }
    document.prune_objects();
    document.renumber_objects();

    let temporary = output.with_file_name(format!(
        ".{}.columba-extract-{}.pdf",
        output
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "page.pdf".to_string()),
        std::process::id()
    ));
    if let Err(error) = document.save(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not save extracted page: {error}"));
    }
    if let Err(error) = std::fs::rename(&temporary, output) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not write extracted page: {error}"));
    }
    Ok(())
}

pub fn extract_page_range(
    path: &Path,
    first_page: usize,
    last_page: usize,
    output: &Path,
) -> Result<(), String> {
    if path == output {
        return Err("Choose a different output file".to_string());
    }
    if first_page > last_page {
        return Err("Invalid page range".to_string());
    }
    let mut document = LopdfDocument::load(path)
        .map_err(|error| format!("Could not open PDF for extraction: {error}"))?;
    if document.is_encrypted() {
        return Err("Page extraction is not supported for encrypted PDFs".to_string());
    }
    let page_count = document.get_pages().len();
    if last_page >= page_count {
        return Err(format!("Page {} does not exist", last_page + 1));
    }
    let keep_start = (first_page + 1) as u32;
    let keep_end = (last_page + 1) as u32;
    let mut remove: Vec<u32> = (1..=page_count as u32)
        .filter(|page| *page < keep_start || *page > keep_end)
        .collect();
    remove.sort_unstable_by(|left, right| right.cmp(left));
    for page in remove {
        document.delete_pages(&[page]);
    }
    document.prune_objects();
    document.renumber_objects();

    let temporary = output.with_file_name(format!(
        ".{}.columba-extract-{}.pdf",
        output
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "part.pdf".to_string()),
        std::process::id()
    ));
    if let Err(error) = document.save(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not save extracted pages: {error}"));
    }
    if let Err(error) = std::fs::rename(&temporary, output) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not write extracted pages: {error}"));
    }
    Ok(())
}

pub fn split_document_after(
    path: &Path,
    split_after: usize,
    directory: &Path,
) -> Result<Vec<PathBuf>, String> {
    let document = LopdfDocument::load(path)
        .map_err(|error| format!("Could not open PDF for splitting: {error}"))?;
    let page_count = document.get_pages().len();
    if split_after + 1 >= page_count {
        return Err("There are no pages after the current page".to_string());
    }
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "document".to_string());
    let first = directory.join(format!("{stem}-part-1.pdf"));
    let second = directory.join(format!("{stem}-part-2.pdf"));
    extract_page_range(path, 0, split_after, &first)?;
    extract_page_range(path, split_after + 1, page_count - 1, &second)?;
    Ok(vec![first, second])
}

pub fn merge_pdf(path: &Path, source_path: &Path) -> Result<usize, String> {
    if path == source_path {
        return Err("Choose a different PDF to merge".to_string());
    }
    let mut target = LopdfDocument::load(path)
        .map_err(|error| format!("Could not open current PDF for merging: {error}"))?;
    let mut source = LopdfDocument::load(source_path)
        .map_err(|error| format!("Could not open PDF to merge: {error}"))?;
    if target.is_encrypted() || source.is_encrypted() {
        return Err("Merging encrypted PDFs is not supported".to_string());
    }
    let source_page_count = source.get_pages().len();
    if source_page_count == 0 {
        return Err("The PDF to merge has no pages".to_string());
    }
    let source_page_ids: Vec<ObjectId> = source.get_pages().values().copied().collect();
    rebuild_page_tree(&mut source, &source_page_ids)?;
    source.renumber_objects_with(target.max_id + 1);
    let source_max_id = source.max_id;
    let source_page_ids: Vec<ObjectId> = source.get_pages().values().copied().collect();
    let mut page_ids: Vec<ObjectId> = target.get_pages().values().copied().collect();
    page_ids.extend(source_page_ids);
    target.objects.extend(source.objects);
    target.max_id = target.max_id.max(source_max_id);
    rebuild_page_tree(&mut target, &page_ids)?;
    target.prune_objects();

    let temporary = path.with_file_name(format!(
        ".{}.columba-merge-{}.pdf",
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "document.pdf".to_string()),
        std::process::id()
    ));
    if let Err(error) = target.save(&temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not save merged PDF: {error}"));
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("Could not replace PDF with merged copy: {error}"));
    }
    Ok(source_page_count)
}

pub struct OcrTextLine {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub font_size: f64,
}

pub fn add_ocr_text_layer(
    path: &Path,
    page_index: usize,
    page_width: f64,
    page_height: f64,
    lines: &[OcrTextLine],
) -> Result<(), String> {
    let lines: Vec<&OcrTextLine> = lines
        .iter()
        .filter(|line| !line.text.trim().is_empty())
        .collect();
    if lines.is_empty() {
        return Err("No text was recognized".to_string());
    }
    let mut incremental = IncrementalDocument::load(path)
        .map_err(|error| format!("Could not open PDF for OCR: {error}"))?;
    if incremental.get_prev_documents().is_encrypted() {
        return Err("OCR text layers are not supported for encrypted PDFs".to_string());
    }
    let page_id = incremental
        .get_prev_documents()
        .get_pages()
        .get(&((page_index + 1) as u32))
        .copied()
        .ok_or_else(|| format!("Page {} does not exist", page_index + 1))?;

    let mut appearance = String::from("q\nBT\n3 Tr\n");
    for line in &lines {
        appearance.push_str(&format!(
            "/F1 {} Tf\n1 0 0 1 {} {} Tm\n({}) Tj\n",
            line.font_size,
            line.x,
            line.y,
            escape_pdf_text(line.text.trim())
        ));
    }
    appearance.push_str("ET\nQ\n");
    let page_width = page_width.max(1.0);
    let page_height = page_height.max(1.0);
    let appearance_id = incremental.new_document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "FormType" => 1,
            "BBox" => vec![0.into(), 0.into(), page_width.into(), page_height.into()],
            "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 0.into(), 0.into()],
            "Resources" => dictionary! {
                "Font" => dictionary! {
                    "F1" => dictionary! {
                        "Type" => "Font",
                        "Subtype" => "Type1",
                        "BaseFont" => "Helvetica",
                    }
                }
            },
        },
        appearance.into_bytes(),
    ));
    let contents = lines
        .iter()
        .map(|line| line.text.trim())
        .collect::<Vec<_>>()
        .join("\n");
    let annotation = dictionary! {
        "Type" => "Annot",
        "Subtype" => "FreeText",
        "Rect" => vec![0.into(), 0.into(), page_width.into(), page_height.into()],
        "Contents" => Object::string_literal(contents),
        "F" => 4,
        "P" => page_id,
        "T" => Object::string_literal("Columba OCR"),
        "AP" => dictionary! { "N" => appearance_id },
    };
    let annotation_id = incremental.new_document.add_object(annotation);
    save_incremental_annotation(path, page_id, incremental, annotation_id)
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

    fn write_test_pdf(path: &Path, page_count: usize) {
        let mut document = LopdfDocument::with_version("1.4");
        let pages_id = document.new_object_id();
        let mut kids = Vec::new();
        for _ in 0..page_count {
            let page = document.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
            });
            kids.push(page.into());
        }
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => kids,
                "Count" => page_count as i64,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog);
        document.save(path).unwrap();
    }

    fn write_test_form_pdf(path: &Path) {
        let mut document = LopdfDocument::with_version("1.7");
        let pages_id = document.new_object_id();
        let page_id = document.new_object_id();
        let field_id = document.add_object(dictionary! {
            "Type" => "Annot",
            "Subtype" => "Widget",
            "FT" => "Tx",
            "T" => Object::string_literal("name"),
            "Rect" => vec![0.into(), 0.into(), 200.into(), 30.into()],
            "P" => page_id,
            "DA" => Object::string_literal("/Helv 12 Tf 0 g"),
        });
        document.objects.insert(
            page_id,
            Object::Dictionary(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
                "Annots" => vec![Object::Reference(field_id)],
            }),
        );
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page_id)],
                "Count" => 1,
            }),
        );
        let acroform_id = document.add_object(dictionary! {
            "Fields" => vec![Object::Reference(field_id)],
        });
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
            "AcroForm" => Object::Reference(acroform_id),
        });
        document.trailer.set("Root", catalog);
        document.save(path).unwrap();
    }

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
    fn saves_markup_annotation_incrementally() {
        let mut document = LopdfDocument::with_version("1.4");
        let pages_id = document.new_object_id();
        let page = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
        });
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page.into()],
                "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog);
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-annotation-test-{}.pdf",
            std::process::id()
        ));
        document.save(&path).unwrap();

        add_markup_annotation(
            &path,
            0,
            MarkupKind::Highlight,
            &[[10.0, 100.0, 80.0, 100.0, 10.0, 90.0, 80.0, 90.0]],
            [1.0, 0.8, 0.2],
            "test",
        )
        .unwrap();
        let loaded = LopdfDocument::load(&path).unwrap();
        let first_page = loaded.page_iter().next().unwrap();
        let annotations = loaded.get_page_annotations(first_page).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(annotations.len(), 1);
    }

    #[test]
    fn saves_ink_annotation_incrementally() {
        let mut document = LopdfDocument::with_version("1.4");
        let pages_id = document.new_object_id();
        let page = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
        });
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page.into()],
                "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog);
        let path =
            std::env::temp_dir().join(format!("columba-pdf-ink-test-{}.pdf", std::process::id()));
        document.save(&path).unwrap();

        add_ink_annotation(
            &path,
            0,
            &[vec![[20.0, 40.0], [45.0, 55.0], [70.0, 40.0]]],
            [0.5, 0.7, 1.0],
            1.5,
        )
        .unwrap();
        let loaded = LopdfDocument::load(&path).unwrap();
        let first_page = loaded.page_iter().next().unwrap();
        let annotations = loaded.get_page_annotations(first_page).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(annotations.len(), 1);
    }

    #[test]
    fn saves_and_reads_note_annotation() {
        let mut document = LopdfDocument::with_version("1.4");
        let pages_id = document.new_object_id();
        let page = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
        });
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page.into()],
                "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog);
        let path =
            std::env::temp_dir().join(format!("columba-pdf-note-test-{}.pdf", std::process::id()));
        document.save(&path).unwrap();

        add_note_annotation(&path, 0, [50.0, 60.0, 74.0, 84.0], "Remember this").unwrap();
        let notes = extract_notes(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].len(), 1);
        assert_eq!(notes[0][0].contents, "Remember this");
        assert_eq!(notes[0][0].rect, [50.0, 60.0, 74.0, 84.0]);
    }

    #[test]
    fn saves_text_box_annotation() {
        let mut document = LopdfDocument::with_version("1.4");
        let pages_id = document.new_object_id();
        let page = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
        });
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page.into()],
                "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog);
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-text-box-test-{}.pdf",
            std::process::id()
        ));
        document.save(&path).unwrap();

        add_text_box_annotation(&path, 0, [20.0, 30.0, 240.0, 130.0], "Hello", 10.0).unwrap();
        let loaded = LopdfDocument::load(&path).unwrap();
        let first_page = loaded.page_iter().next().unwrap();
        let annotations = loaded.get_page_annotations(first_page).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(annotations.len(), 1);
    }

    #[test]
    fn saves_signature_and_stamp_annotations() {
        let mut document = LopdfDocument::with_version("1.4");
        let pages_id = document.new_object_id();
        let page = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
        });
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page.into()],
                "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog);
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-signature-test-{}.pdf",
            std::process::id()
        ));
        document.save(&path).unwrap();

        add_signature_annotation(&path, 0, [20.0, 40.0, 300.0, 88.0], "Jonathon", 18.0).unwrap();
        add_stamp_annotation(&path, 0, [320.0, 40.0, 520.0, 100.0], "APPROVED", 16.0).unwrap();
        let loaded = LopdfDocument::load(&path).unwrap();
        let first_page = loaded.page_iter().next().unwrap();
        let annotations = loaded.get_page_annotations(first_page).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(annotations.len(), 2);
    }

    #[test]
    fn rotates_pages_incrementally() {
        let mut document = LopdfDocument::with_version("1.4");
        let pages_id = document.new_object_id();
        let page = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
        });
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page.into()],
                "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog);
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-rotation-test-{}.pdf",
            std::process::id()
        ));
        document.save(&path).unwrap();

        rotate_pages(&path, Some(0), 90).unwrap();
        let loaded = LopdfDocument::load(&path).unwrap();
        let first_page = loaded.page_iter().next().unwrap();
        let rotation = loaded
            .get_dictionary(first_page)
            .unwrap()
            .get(b"Rotate")
            .unwrap()
            .as_i64()
            .unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(rotation, 90);
    }

    #[test]
    fn deletes_page_and_updates_page_tree() {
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
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-delete-page-test-{}.pdf",
            std::process::id()
        ));
        document.save(&path).unwrap();

        delete_page(&path, 0).unwrap();
        let loaded = LopdfDocument::load(&path).unwrap();
        let pages = loaded.get_pages();
        let _ = std::fs::remove_file(&path);
        assert_eq!(pages.len(), 1);
    }

    #[test]
    fn reorders_pages_and_keeps_page_objects() {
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
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-reorder-test-{}.pdf",
            std::process::id()
        ));
        document.save(&path).unwrap();

        move_page(&path, 0, 1).unwrap();
        let loaded = LopdfDocument::load(&path).unwrap();
        let pages = loaded.get_pages();
        let _ = std::fs::remove_file(&path);
        assert_eq!(pages.get(&1), Some(&second));
        assert_eq!(pages.get(&2), Some(&first));
    }

    #[test]
    fn extracts_one_page_to_a_new_pdf() {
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
        let third = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
        });
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![first.into(), second.into(), third.into()],
                "Count" => 3,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        document.trailer.set("Root", catalog);
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-extract-test-{}.pdf",
            std::process::id()
        ));
        let output = std::env::temp_dir().join(format!(
            "columba-pdf-extract-output-{}.pdf",
            std::process::id()
        ));
        document.save(&path).unwrap();

        extract_page(&path, 1, &output).unwrap();
        let original = LopdfDocument::load(&path).unwrap();
        let extracted = LopdfDocument::load(&output).unwrap();
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&output);
        assert_eq!(original.get_pages().len(), 3);
        assert_eq!(extracted.get_pages().len(), 1);
    }

    #[test]
    fn merges_another_pdf_into_the_current_document() {
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-merge-target-{}.pdf",
            std::process::id()
        ));
        let source = std::env::temp_dir().join(format!(
            "columba-pdf-merge-source-{}.pdf",
            std::process::id()
        ));
        write_test_pdf(&path, 2);
        write_test_pdf(&source, 3);
        let merged = merge_pdf(&path, &source).unwrap();
        let loaded = LopdfDocument::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&source);
        assert_eq!(merged, 3);
        assert_eq!(loaded.get_pages().len(), 5);
    }

    #[test]
    fn splits_document_after_current_page() {
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-split-source-{}.pdf",
            std::process::id()
        ));
        write_test_pdf(&path, 3);
        let directory =
            std::env::temp_dir().join(format!("columba-pdf-split-output-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let outputs = split_document_after(&path, 1, &directory).unwrap();
        let first = LopdfDocument::load(&outputs[0]).unwrap();
        let second = LopdfDocument::load(&outputs[1]).unwrap();
        let _ = std::fs::remove_file(&path);
        for output in &outputs {
            let _ = std::fs::remove_file(output);
        }
        let _ = std::fs::remove_dir(&directory);
        assert_eq!(first.get_pages().len(), 2);
        assert_eq!(second.get_pages().len(), 1);
    }

    #[test]
    fn reads_and_fills_text_form_fields() {
        let path =
            std::env::temp_dir().join(format!("columba-pdf-form-test-{}.pdf", std::process::id()));
        write_test_form_pdf(&path);
        let fields = read_form_fields(&path).unwrap();
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].name, "name");
        assert_eq!(fields[0].kind, FormFieldKind::Text);
        fill_form_fields(&path, &[("name".to_string(), "Ada Lovelace".to_string())]).unwrap();
        let fields = read_form_fields(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(fields[0].value, "Ada Lovelace");
    }

    #[test]
    fn adds_searchable_ocr_text_layer() {
        let path = std::env::temp_dir().join(format!(
            "columba-pdf-ocr-layer-test-{}.pdf",
            std::process::id()
        ));
        write_test_pdf(&path, 1);
        add_ocr_text_layer(
            &path,
            0,
            612.0,
            792.0,
            &[OcrTextLine {
                text: "HELLO OCR".to_string(),
                x: 50.0,
                y: 100.0,
                font_size: 12.0,
            }],
        )
        .unwrap();
        let layout = extract_text_layout(&path);
        let _ = std::fs::remove_file(&path);
        assert!(layout.pages[0].iter().any(|word| word.text == "HELLO"));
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
