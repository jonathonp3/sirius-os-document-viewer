use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ocrs::{ImageSource, OcrEngine, OcrEngineParams, TextItem};
use rten::Model;

use crate::pdf;

fn model_paths() -> Result<(PathBuf, PathBuf), String> {
    let mut directories = Vec::new();
    if let Ok(directory) = std::env::var("COLUMBA_OCR_MODELS") {
        directories.push(PathBuf::from(directory));
    }
    if let Ok(executable) = std::env::current_exe()
        && let Some(prefix) = executable.parent().and_then(Path::parent)
    {
        directories.push(prefix.join("share/columba/models"));
    }
    directories.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("packaging/models"));
    if let Ok(data_home) = std::env::var("XDG_DATA_HOME") {
        directories.push(PathBuf::from(data_home).join("columba/models"));
    }
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
    for directory in data_dirs.split(':').filter(|entry| !entry.is_empty()) {
        directories.push(PathBuf::from(directory).join("columba/models"));
    }
    for directory in directories {
        let detection = directory.join("text-detection.onnx");
        let recognition = directory.join("text-recognition.onnx");
        if detection.is_file() && recognition.is_file() {
            return Ok((detection, recognition));
        }
    }
    Err(
        "OCR language models were not found. Use the Columba AppImage or place \
         text-detection.onnx and text-recognition.onnx in packaging/models."
            .to_string(),
    )
}

pub fn ocr_page(path: &Path, page_index: usize) -> Result<String, String> {
    let (detection_path, recognition_path) = model_paths()?;
    let detection_model = Model::load_file(&detection_path)
        .map_err(|error| format!("Could not load OCR detection model: {error}"))?;
    let recognition_model = Model::load_file(&recognition_path)
        .map_err(|error| format!("Could not load OCR recognition model: {error}"))?;
    let engine = OcrEngine::new(OcrEngineParams {
        detection_model: Some(detection_model),
        recognition_model: Some(recognition_model),
        ..Default::default()
    })
    .map_err(|error| format!("Could not start OCR engine: {error}"))?;

    let timestamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let directory =
        std::env::temp_dir().join(format!("columba-ocr-{}-{timestamp}", std::process::id()));
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not prepare OCR cache: {error}"))?;
    let result = (|| -> Result<String, String> {
        let image_path = pdf::render_page(path, page_index + 1, &directory)?;
        let image = image::open(&image_path)
            .map_err(|error| format!("Could not load OCR page image: {error}"))?
            .into_rgb8();
        let (image_width, image_height) = image.dimensions();
        let source = ImageSource::from_bytes(image.as_raw(), image.dimensions())
            .map_err(|error| format!("Could not prepare OCR image: {error}"))?;
        let input = engine
            .prepare_input(source)
            .map_err(|error| format!("Could not prepare OCR input: {error}"))?;
        let words = engine
            .detect_words(&input)
            .map_err(|error| format!("Could not detect OCR words: {error}"))?;
        let lines = engine.find_text_lines(&input, &words);
        let recognized = engine
            .recognize_text(&input, &lines)
            .map_err(|error| format!("Could not recognize OCR text: {error}"))?;
        let (page_width, page_height) = pdf::page_dimensions(path, page_index)
            .ok_or_else(|| format!("Could not read dimensions for page {}", page_index + 1))?;
        let scale_x = page_width / f64::from(image_width);
        let scale_y = page_height / f64::from(image_height);
        let mut ocr_lines = Vec::new();
        let mut text = String::new();
        for line in recognized.into_iter().flatten() {
            let line_text = line.to_string();
            let line_text = line_text.trim();
            if line_text.is_empty() {
                continue;
            }
            let rect = line.bounding_rect();
            let left = f64::from(rect.left()) * scale_x;
            let top = f64::from(rect.top()) * scale_y;
            let height = f64::from(rect.height()) * scale_y;
            ocr_lines.push(pdf::OcrTextLine {
                text: line_text.to_string(),
                x: left,
                y: page_height - top - height,
                font_size: height.clamp(4.0, 72.0),
            });
            text.push_str(line_text);
            text.push('\n');
        }
        if ocr_lines.is_empty() {
            return Err("No text was recognized on this page".to_string());
        }
        pdf::add_ocr_text_layer(path, page_index, page_width, page_height, &ocr_lines)?;
        Ok(text)
    })();
    let _ = std::fs::remove_dir_all(&directory);
    result
}
