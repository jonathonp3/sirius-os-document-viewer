# Columba specification

## Identity

| Item | Value |
| --- | --- |
| App name | Columba |
| Repository | `sirius-os-document-viewer` |
| App ID | `org.siriusos.Columba` |
| Binary/package | `columba` |
| Runtime | Rust 2024, GTK 4, libadwaita |
| Initial document format | PDF |
| PDF backend | Pure Rust: `lopdf`, `hayro`, `stet-pdf-reader` |

Columba is a viewer. It does not edit, annotate, sign, convert, or sync files.

## Milestone 1: PDF viewer

### Open

- Start with an optional PDF path passed on the command line.
- **Open** button and `Ctrl+O` use a GTK file dialog filtered to PDFs.
- A missing, unreadable, or malformed PDF produces a clear error without
  crashing or leaving a half-rendered page.
- Report parse or rendering errors clearly without crashing.

### Display

- Show pages continuously in a centered, scrollable vertical view.
- Fit the page to the available width by default.
- Keep a page indicator such as `1 / 12`.
- Show a loading state while a page is being rendered.
- Render visible pages asynchronously and lazily so the window remains responsive.

### Navigation

- Previous and next page buttons.
- A page-number entry that accepts a valid page in the document.
- `PageUp` / `PageDown`, `Home` / `End` as expected.
- Zoom in, zoom out, and reset-to-fit controls.
- `Ctrl+Plus`, `Ctrl+Minus`, and `Ctrl+0` for the same zoom actions.
- Use a reasonable zoom range and keep the current page centered where possible.

### Window and state

- Window title: `<filename> — Columba` when a document is open.
- Empty state explains that a PDF can be opened.
- Only one document is open per window for milestone 1.
- Keep document state separate from rendering processes and temporary files.
- Clean up rendered temporary files on exit where practical.

### Tests

Tests cover at least:

- reading page metadata and outlines through `lopdf`
- page-number bounds and display formatting
- zoom-step clamping
- missing/invalid input error paths that do not require a display

A small generated or fixture PDF may be used in tests if it is kept small and
deterministic. UI behavior must still be checked manually with a real PDF.

## Non-goals for milestone 1

- EPUB, Office/OpenDocument, Markdown, plain text, or image documents
- links, forms, annotations, signing, OCR
- editing or saving
- network access, cloud accounts, telemetry, or plugins

## Tabs and recent documents

Each window can hold multiple PDF tabs. Tabs can be switched and closed, and
successfully opened documents are recorded in the Recent Documents window.

## Text selection

Text selection uses Poppler word bounding boxes over the rendered page.
Selected text can be copied with Ctrl+C; Ctrl+Shift+C or the menu copies the
whole current page text.

## Sidebar, settings, and print support

Columba provides a sidebar with page thumbnails and the PDF outline, plus
Settings and About windows.


Printing uses the GTK print dialog. PDF pages are rendered with Poppler and
fitted to the printer page with margins.

## Markup annotations

Highlight, underline, and strikeout can be applied to a text selection and
saved with an incremental PDF update. Freehand ink is drawn by dragging in ink
mode and saved as an Ink annotation with its stroke list and appearance
stream. Sticky notes are placed by clicking a page, composed in a text window,
and saved as Text annotations with their contents and a rendered note icon.
Existing notes and their contents are read back for click-to-view in Columba.
Text boxes are placed by clicking a page and saved as FreeText annotations with
wrapped text rendered in their appearance stream. Typed signatures are saved as
FreeText annotations using an italic signature font, and text stamps are saved
as Stamp annotations with a bordered rendered appearance. The Rust backend
writes the annotation geometry and appearance data, including the selected text
as markup annotation contents. Existing PDF objects are preserved.

## Page organization

The current page can be rotated left or right, and all pages can be rotated
right. Rotation is saved with an incremental PDF update and the document is
reloaded so rendering, text extraction, and selection overlays use the new
orientation. The current page can be deleted after confirmation; page-tree
references and unreferenced objects are cleaned up before the document
reloads. Pages can also be moved up or down; the page tree is rebuilt while
page object identities, annotations, and inherited page attributes are
preserved. The current page can be extracted to a new PDF through a save
dialog, leaving the source document unchanged. Another PDF can be merged into
the current document, and the document can be split after the current page into
two PDFs in a chosen directory. AcroForm text, checkbox, radio, and choice
fields can be edited in a dialog and saved with regenerated field appearances.

## OCR

The current page can be OCRed offline with bundled Rust OCR models. Recognized
text is written as an invisible text layer so the page becomes searchable and
selectable while retaining its scanned appearance.

## Other document formats

EPUB, DOCX, ODT, PPTX, and RTF files are converted to cached PDFs with the
pure-Rust `ebook-rs` engine and opened in the normal viewer. Their source
documents are not modified by the conversion.

## Packaging

CI builds and publishes `Columba-<version>.AppImage` with checksum and zsync
assets for Gearlever.

## Later milestones

After the PDF viewer is reliable:

1. Image viewing (PNG/JPEG/WebP) if it belongs in Columba rather than Auriga.
2. EPUB and/or OpenDocument/Office viewing, using a documented conversion
   boundary rather than ad-hoc parsing.
3. Annotations, forms, signing, OCR, and page organization.

Any later format must be added to this spec before it is implemented.
