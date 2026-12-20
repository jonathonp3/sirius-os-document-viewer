# Sirius OS Columba

Columba is the native document viewer for Sirius OS. It belongs to the same
constellation-named app family as Vela (files), Sagitta (text editor), Auriga
(photos), and Pictor (video).

**Status:** packaged tabbed PDF reader with text selection, recent documents, sidebar, settings, printing, and Gearlever-ready AppImage releases.

## Implemented so far

- Native GTK4 + libadwaita app named **Columba**
- Open a PDF from Files, a command-line path, the Open dialog, or drag-and-drop from Vela
- Open dialog remembers the last used directory
- Continuous vertical page view with lazy page rendering
- Previous / next page navigation and page-number entry
- Zoom in / out and fit-to-width
- Search across document text, jumping to matching pages
- Mouse text selection on pages and per-page text copy
- Tabbed documents with switching and closing
- Recent Documents window
- Thumbnails and PDF outline sidebar
- Settings window for reading position and search wrapping
- About window
- Fullscreen with F11 / Escape
- Print via the GTK print dialog and Ctrl+P
- Remembers the last read page per document
- Clear errors for missing files, unsupported encrypted PDFs, and missing Poppler tools
- Rust PDF backend for document structure, page metadata, and outlines
- Unit tests for page metadata and PDF text layout parsing

PDF structure, page metadata, and outlines use the `lopdf` Rust PDF library.
Page rendering and text extraction use `pdftoppm` and `pdftotext` from
`poppler-utils`. The AppImage bundles private copies of those tools and their
libraries so normal installs do not depend on host Poppler tools.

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

- EPUB, Office/OpenDocument, and other formats
- Annotations, forms, signing, OCR, and page organization

## Documentation

- [Product specification](docs/SPEC.md)
- [Development and checks](docs/DEVELOPMENT.md)
- [Packaging plan](docs/PACKAGING.md)
- [First prompt for Vega](docs/FIRST_PROMPT.md)

## Data and configuration

Columba will render PDF pages into temporary files under the user cache
directory and will not modify source documents. Vela remains the file manager;
Columba is a viewer, not an editor.
