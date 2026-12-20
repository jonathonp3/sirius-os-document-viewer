# Sirius OS Columba

Columba is the native document viewer for Sirius OS. It belongs to the same
constellation-named app family as Vela (files), Sagitta (text editor), Auriga
(photos), and Pictor (video).

**Status:** packaged tabbed document viewer with PDF, EPUB, Office/OpenDocument, annotation, OCR, page-organization, recent-document, sidebar, settings, printing, and Gearlever-ready AppImage support.

## Implemented so far

- Native GTK4 + libadwaita app named **Columba**
- Open a PDF, EPUB, DOCX, ODT, PPTX, or RTF from Files, a command-line path, the Open dialog, or drag-and-drop from Vela
- Convert EPUB and Office/OpenDocument files to cached PDFs for the normal viewer
- Open dialog remembers the last used directory
- Continuous vertical page view with lazy page rendering
- Previous / next page navigation and page-number entry
- Zoom in / out and fit-to-width
- Search across document text, jumping to matching pages
- Mouse text selection on pages and per-page text copy
- Highlight, underline, and strikeout annotations saved incrementally to the PDF
- Freehand ink annotations drawn directly on pages and saved to the PDF
- Sticky-note annotations with a saved text composer and click-to-read note icons
- Visible text-box annotations with wrapped text saved into the PDF
- Typed signature annotations and text stamps saved into the PDF
- Rotate the current page or all pages, saved incrementally to the PDF
- Delete the current page with confirmation
- Move the current page up or down in the page tree
- Extract the current page into a separate PDF
- Merge another PDF into the current document
- Split the document after the current page into two PDFs
- Fill AcroForm text, checkbox, radio, and choice fields and save regenerated appearances
- Offline OCR for the current page adds an invisible searchable and selectable text layer
- In-app Help with the complete user guide and examples
- Tabbed documents with switching and closing
- Recent Documents window
- Thumbnails and PDF outline sidebar
- Settings window for reading position and search wrapping
- About window
- Fullscreen with F11 / Escape
- Print via the GTK print dialog and Ctrl+P
- Remembers the last read page per document
- Clear errors for missing files and unsupported encrypted PDFs
- Pure-Rust PDF backend for structure, outlines, rendering, text extraction, and selection boxes
- Unit tests for page metadata and PDF text layout parsing

The PDF backend is pure Rust: `lopdf` handles document structure, page
metadata, and outlines; `hayro` renders pages; and `stet-pdf-reader` extracts
text and word boxes for search and selection. No Poppler runtime is required.

## Install

Download the latest AppImage from the repository releases and open it with
Gearlever:

```text
Columba-<version>.AppImage
Columba-<version>.AppImage.sha256
Columba-<version>.AppImage.zsync
```

CI builds and publishes these assets; the zsync file is used by Gearlever for
updates.

## Still planned

- Additional OCR languages
- Spreadsheets and more document formats

## Documentation

- [User guide with feature walkthroughs and examples](docs/USER_GUIDE.md)
- [Product specification](docs/SPEC.md)
- [Development and checks](docs/DEVELOPMENT.md)
- [Packaging plan](docs/PACKAGING.md)
- [First prompt for Vega](docs/FIRST_PROMPT.md)

## Data and configuration

Columba renders PDF pages into temporary files under the user cache directory.
Source PDFs are modified only when you explicitly save a markup annotation,
using an incremental PDF update. Vela remains the file manager.
