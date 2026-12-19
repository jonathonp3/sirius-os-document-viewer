# Sirius OS Columba

Columba is the native document viewer for Sirius OS. It belongs to the same
constellation-named app family as Vela (files), Sagitta (text editor), Auriga
(photos), and Pictor (video).

**Status:** initial setup. App code has not been started yet.

## First milestone

- Native GTK4 + libadwaita desktop app named **Columba**
- Open a PDF from Files, a command-line path, or the Open dialog
- Single-page PDF rendering with an internal page viewer
- Previous / next page navigation and page-number entry
- Zoom in / out / reset and fit-to-width
- Keyboard navigation and opening
- Clear errors for missing files, invalid PDFs, and missing Poppler tools
- Automated tests for the non-UI logic

PDF rendering uses the `pdfinfo` and `pdftoppm` utilities from
`poppler-utils` for this first milestone. That keeps the initial viewer small
and avoids adding a second PDF parser to the app.

## Not in the first milestone

- Editing, annotation, signing, OCR, or form filling
- EPUB, Office/OpenDocument, Markdown, or image viewing
- Continuous scrolling, tabs, search, or printing
- Cloud sync, plugins, or network access
- AppImage packaging

Those can be added after the PDF viewer is reliable.

## Documentation

- [Product specification](docs/SPEC.md)
- [Development and checks](docs/DEVELOPMENT.md)
- [Packaging plan](docs/PACKAGING.md)
- [First prompt for Vega](docs/FIRST_PROMPT.md)

## Data and configuration

Columba will render PDF pages into temporary files under the user cache
directory and will not modify source documents. Vela remains the file manager;
Columba is a viewer, not an editor.
