# Sirius OS Columba

Columba is the native document viewer for Sirius OS. It belongs to the same
constellation-named app family as Vela (files), Sagitta (text editor), Auriga
(photos), and Pictor (video).

**Status:** packaged tabbed document viewer with PDF, EPUB, and
Office/OpenDocument support; annotations, forms, OCR, page organization, search,
recent documents, sidebar, settings, printing, and Gearlever-ready AppImage
releases.

**Download:** [Columba 0.22.3 AppImage](https://github.com/jonathonp3/sirius-os-document-viewer/releases/download/latest/Columba-0.22.3.AppImage) · [Latest release](https://github.com/jonathonp3/sirius-os-document-viewer/releases/tag/latest)

## Highlights

- Native GTK4 + libadwaita application
- Reads PDF, EPUB, DOCX, ODT, PPTX, and RTF documents
- Opens files from the Open dialog, a command-line path, recent documents, or
  drag-and-drop from Vela
- Continuous page view with lazy rendering, tabs, zoom, and page navigation
- Text search, mouse text selection, selected-text copy, and per-page text copy
- Live agent support through an MCP stdio server and local control socket;
  agents can list, read, search, and navigate open documents
- Highlights, underline, strikeout, freehand ink, sticky notes, text boxes,
  signatures, and stamps
- Fillable form support for text, checkbox, radio, and choice fields
- Offline OCR that adds a searchable and selectable text layer
- Page rotation, deletion, reordering, extraction, merging, and splitting
- Thumbnails, PDF outlines, fullscreen, printing, and reading-position settings
- In-app Help and a complete user guide with examples
- Gearlever-ready AppImage releases
- Automatic Sweet and Space-dark libadwaita color overlays matched to GNOME’s GTK theme and light/dark mode

## Theme integration

Columba follows GNOME's GTK theme and light/dark color scheme and includes
bundled libadwaita overlays for the Sweet family and Space-dark. Selecting one
of those themes with the Quick Theme Switcher extension—or changing
`gtk-theme` or `color-scheme` another way—updates the open window without a
restart. There is no per-app switch to enable.

Themes without a bundled overlay use their own libadwaita CSS when present,
otherwise libadwaita's default colors. Per-user overrides live at
`~/.local/share/themes/<gtk-theme>/libadwaita/{light,dark}.css`.

See [App theme integration](https://github.com/jonathonp3/sirius-os-themes/blob/main/docs/app-theme-integration.md)
for the switch flow, bundled variants, and resolution order.

## Supported formats

| Format | Handling |
| --- | --- |
| PDF | Opened directly |
| EPUB | Converted to a cached PDF for viewing |
| DOCX | Converted to a cached PDF for viewing |
| ODT | Converted to a cached PDF for viewing |
| PPTX | Converted to a cached PDF for viewing |
| RTF | Converted to a cached PDF for viewing |

EPUB and Office/OpenDocument files are converted with the pure-Rust `ebook-rs`
engine. The original source file is not modified. Converted copies live under
the user cache directory; annotations and page edits on a converted copy are not
written back to the original EPUB/Office file.

## Reading and navigation

- Previous and next page buttons, page-number entry, Page Up/Down, Home, and End
- Zoom controls, fit-to-width, and keyboard zoom shortcuts
- Tabbed documents with switching and closing
- Thumbnail and outline sidebar toggled with F9
- Fullscreen with F11 and Escape
- Recent Documents window
- Search with optional wrap-around after the last page
- Remember last read page per document

## Annotations

Annotations are written into the PDF immediately and the current page is
re-rendered.

- **Highlight**, **Underline**, and **Strikeout** from the selected text
- **Ink** tool for freehand drawing directly on a page
- **Sticky Note** with a text composer and click-to-read note icons
- **Text Box** with wrapped visible text
- **Signature** using an italic signature font
- **Stamp** with bordered red text, defaulting to `APPROVED`

The PDF must be writable. Incremental annotations are not supported for
encrypted PDFs.

## Forms

Choose **Fill Form Fields…** from the main menu. Columba lists editable
AcroForm text, checkbox, radio, and choice fields, saves their values, and
regenerates field appearances. Push-button and signature fields are not editable
through this dialog.

## OCR

Choose **OCR Current Page** to recognize text on the current page. OCR runs in
the background with bundled pure-Rust `ocrs` models and adds an invisible text
layer, making a scanned page searchable and selectable. The bundled models are
English/Latin.

The AppImage includes the OCR models; local packaging fetches them with
checksum verification from `packaging/download-ocr-models.sh`. The
`COLUMBA_OCR_MODELS` environment variable can point at a directory containing
`text-detection.onnx` and `text-recognition.onnx`.

## Page organization

These actions are available from the main menu:

- Rotate Page Right / Rotate Page Left / Rotate All Pages Right
- Delete Current Page, with confirmation
- Move Page Up / Move Page Down
- Extract Current Page into a new PDF
- Merge PDF, appending another PDF's pages to the current document
- Split After Current Page into `<name>-part-1.pdf` and `<name>-part-2.pdf`

Rotation and annotations use incremental updates where supported. Extraction and
splitting leave the source PDF unchanged.

## Install

Gearlever is the supported way to install and update Columba. See
[docs/gearlever-releases.md](docs/gearlever-releases.md) for the release
contract and update procedure.

The release contains:

```text
Columba-<version>.AppImage
Columba-<version>.AppImage.sha256
Columba-<version>.AppImage.zsync
```

CI builds and publishes these assets to the `latest` release. Gearlever uses the
zsync file for updates.

The AppImage is built in GitHub Actions inside a Fedora 45 container using
Fedora's GTK4 and libadwaita development packages. It bundles the OCR model
files and uses the host Fedora libraries at runtime.

## COPR RPM

Columba is also available as the `sirius-os-document-viewer` RPM from the
Sirius COPR project:

```bash
sudo dnf copr enable jonathonp3/sirius-os
sudo dnf install sirius-os-document-viewer
```

The RPM installs the application and the bundled OCR models under
`/usr/share/columba/models`.

## Help

- Open **Menu → Help** inside Columba for the full in-app guide.
- [User guide with feature walkthroughs and examples](docs/USER_GUIDE.md)

## Agent support

Columba can expose its live viewer state to agents over a per-window local Unix
socket and through a stdio MCP server:

```bash
columba --mcp
```

The MCP process lists tools even when Columba is closed; tool calls need at
least one running Columba window. Agents can list, read, search, focus, open,
and navigate the documents that are actually open in the viewer. Opening and
navigation use Columba's normal paths, including the cached PDF conversion for
EPUB, Office, and RTF files. This first release is read-oriented and does not
add annotation or page-editing mutations.

When multiple windows are open, the bridge follows the active window's instance
socket; `SIRIUS_AGENT_SOCKET` selects one specific instance. See
[docs/AGENT.md](docs/AGENT.md) for the tool list, page semantics, multi-window
socket resolution, and direct control protocol.

## Build and test

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build
```

AppImage packaging and release details are in
[PACKAGING.md](docs/PACKAGING.md). Local development details are in
[DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Backend

Document processing is pure Rust:

- `lopdf` — PDF structure, outlines, page operations, annotations, and saving
- `hayro` — PDF page and thumbnail rendering
- `stet-pdf-reader` / `stet-graphics` — text extraction and word boxes
- `pdfer_forms` — AcroForm inspection and filling
- `ocrs` / `rten` — offline OCR
- `ebook-rs` — EPUB and Office/OpenDocument conversion

No Poppler runtime is required.

## Documentation

- [User guide with feature walkthroughs and examples](docs/USER_GUIDE.md)
- [Product specification](docs/SPEC.md)
- [Development and checks](docs/DEVELOPMENT.md)
- [Packaging plan](docs/PACKAGING.md)
- [Initial project prompt](docs/FIRST_PROMPT.md)

## File safety and data

- Annotation edits, form fills, OCR layers, rotation, page deletion, page
  reordering, and merges can modify the current PDF. Keep a backup of important
  documents.
- Extraction and splitting create new files and leave the source unchanged.
- Converted EPUB/Office copies are stored under the user cache directory.
- Columba does not upload documents or OCR text to a network service.
- `columba --version` prints the application version.

## Known limitations

- Password-protected PDFs are not supported.
- Push-button and signature form fields are not editable in the form dialog.
- OCR currently uses English/Latin models.
- Annotations and page edits made to a converted EPUB/Office copy are not saved
  back to the original file.
- Spreadsheets are not yet supported.

## Still planned

- Additional OCR languages
- Spreadsheet support and more document formats

## Credits

Columba uses the Rust crates listed in [Backend](#backend), along with GTK4 and
libadwaita for its native interface.
