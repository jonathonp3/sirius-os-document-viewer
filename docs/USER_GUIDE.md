# Columba User Guide

This guide covers Columba 0.22.0 and later. Columba is the native document
viewer for Sirius OS. It opens PDFs plus EPUB, DOCX, ODT, PPTX, and RTF files,
and includes reading, search, annotations, forms, OCR, and page organization.

## Quick start

### Open a document

1. Click the **Open** button in the header, or press **Ctrl+O**.
2. Choose a PDF, EPUB, DOCX, ODT, PPTX, or RTF file.
3. You can also:
   - Drag a file from Vela onto Columba.
   - Run `columba /path/to/document.pdf` from a terminal.
   - Choose a file from **Menu → Recent Documents**.

PDF files open directly. EPUB and Office/OpenDocument files are converted to a
cached PDF first, then opened in the same viewer. The original EPUB/Office file
is not modified.

### Example: read and search a PDF

1. Open `manual.pdf`.
2. Press **Ctrl+F**.
3. Type `warranty`.
4. Press Enter. Columba jumps to a page containing the match.
5. Close the search bar with **Escape**.
6. Drag over a paragraph to select text, then press **Ctrl+C** to copy it.

To copy all extractable text from the current page, press **Ctrl+Shift+C** or
use **Menu → Copy Page Text**.

## Window and navigation

The header contains:

- Open
- Sidebar
- Print
- Previous and next page
- Page number entry
- Zoom out, zoom in, and fit width
- Search
- Annotate menu
- Ink drawing toggle
- Fullscreen
- Main menu

### Keyboard shortcuts

| Action | Shortcut |
| --- | --- |
| Open | Ctrl+O |
| Search | Ctrl+F |
| Print | Ctrl+P |
| Settings | Ctrl+, |
| Copy selected text | Ctrl+C |
| Copy page text | Ctrl+Shift+C |
| Zoom in | Ctrl+= or Ctrl++ |
| Zoom out | Ctrl+- |
| Fit width | Ctrl+0 |
| Previous page | Page Up |
| Next page | Page Down |
| First page | Home |
| Last page | End |
| Toggle sidebar | F9 |
| Toggle fullscreen | F11 |
| Cancel mode / close search / leave fullscreen | Escape |

### Tabs

Opening another document adds a tab. Click a tab to switch to it. Use the close
button on the tab to close it.

### Sidebar

Press **F9** or click the sidebar button to show:

- Page thumbnails
- PDF outline/bookmarks, when the PDF contains an outline

Click a thumbnail or outline entry to jump to that page.

### Search

Search scans the extracted text of every page. Use the **Wrap search around
document** setting if you want a search to continue from the beginning after
reaching the last page.

Search uses PDF text and OCR text layers. A scanned page without OCR will not
have searchable text until you run OCR on it.

## Annotations

Open the **Annotate** menu (the document-and-pencil button) to add annotations.
Annotation actions save into the PDF immediately. Existing PDF objects are
preserved with incremental updates where possible.

The PDF file must be writable. If the file is read-only or the folder does not
allow writes, Columba shows an error in the status area.

### Highlight, underline, or strikeout

1. Select text by dragging across it.
2. Open the **Annotate** menu.
3. Choose **Highlight**, **Underline**, or **Strikeout**.

The annotation is saved with the selected text as its contents, and the page
is re-rendered.

Example: select a sentence in a contract, choose **Highlight**, then close and
reopen the PDF to confirm the highlight is still present.

### Freehand ink

1. Click the **Ink** button in the header.
2. Drag directly on a page to draw.
3. Release to save the stroke.
4. Draw more strokes if needed, then press **Escape** or click the Ink button
   again to stop.

Ink is saved as a PDF `Ink` annotation with a rendered appearance.

### Sticky note

1. Open the **Annotate** menu and choose **Sticky Note**.
2. Click the page where the note should be placed.
3. Type the note text and choose **Add Note**.
4. Click the yellow note icon later to read the note.

Sticky notes are saved as PDF `Text` annotations. Notes already present in a
PDF can also be opened by clicking their icons.

### Text box

1. Open the **Annotate** menu and choose **Text Box**.
2. Click the page to place the box.
3. Type the text and choose **Add Text**.

The text is wrapped inside the box and saved as a visible PDF `FreeText`
annotation.

### Signature

1. Open the **Annotate** menu and choose **Signature**.
2. Click the page where the signature goes.
3. Type the signature text and choose **Add Signature**.

The signature is saved as a `FreeText` annotation using an italic signature
font.

### Stamp

1. Open the **Annotate** menu and choose **Stamp**.
2. Click the page.
3. Edit the stamp text. The default is `APPROVED`.
4. Choose **Add Stamp**.

The text is converted to uppercase and saved as a bordered red PDF `Stamp`
annotation.

### Example: review and sign a PDF

1. Open `agreement.pdf`.
2. Select an important clause and choose **Highlight**.
3. Choose **Sticky Note**, click beside the clause, and add a comment.
4. Choose **Signature**, click the signature line, and type your name.
5. Close and reopen the PDF. The highlight, note, and signature remain.

Encrypted/password-protected PDFs are not supported for incremental
annotation updates.

## Form filling

1. Open a fillable PDF.
2. Choose **Menu → Fill Form Fields…**.
3. Edit the listed text fields.
4. Toggle checkboxes and choose values for radio buttons and choice fields.
5. Choose **Save Form**.

Columba regenerates the field appearances so the values display in the viewer.
Only editable text, checkbox, radio, and choice fields are listed. Push-button
and signature fields are not editable through this dialog.

Example: open a membership form, type a name and address, tick the consent
checkbox, choose a membership type, then save and reopen the form to verify the
values.

If the dialog reports **No editable form fields found**, the PDF may not
contain AcroForm fields or may only contain unsupported field types.

## OCR

Use OCR on scanned pages that contain images of text but no extractable text.
The OCR engine runs locally with bundled models.

1. Open the scanned PDF.
2. Navigate to the page to recognize.
3. Choose **Menu → OCR Current Page**.
4. Wait for **OCR text layer added** in the status area.
5. Search or select text on the page.

OCR runs in the background. Only one OCR job runs at a time. The models are
English/Latin. OCR does not replace the page image; it adds an invisible text
layer.

Example: open a scanned receipt, run OCR on the page, press **Ctrl+F**, and
search for the total amount or merchant name.

OCR does not support encrypted PDFs. Re-running OCR on a page with an existing
OCR layer can add duplicate text.

If the OCR models cannot be found, use the AppImage build (which bundles them)
or point `COLUMBA_OCR_MODELS` at a directory containing
`text-detection.onnx` and `text-recognition.onnx`.

## Page organization

These actions are in the main menu.

### Rotate pages

- **Rotate Page Right** — rotate the current page clockwise
- **Rotate Page Left** — rotate the current page counter-clockwise
- **Rotate All Pages Right** — rotate every page clockwise

Rotation is saved with an incremental PDF update and the document reloads.

### Delete current page

Choose **Delete Current Page**. Confirm the prompt. Columba removes the page,
cleans up its page-tree references and unreferenced objects, and reloads the
document. A PDF must keep at least one page.

### Move a page

Choose **Move Page Up** or **Move Page Down**. The page-tree order changes and
the document reloads at the moved page. Page objects, annotations, and inherited
page attributes are preserved.

### Extract current page

1. Navigate to the page to extract.
2. Choose **Extract Current Page…**.
3. Pick an output filename and save.

The source PDF is unchanged. The new PDF contains the extracted page with its
annotations and resources.

### Merge another PDF

1. Open the PDF that should grow.
2. Choose **Merge PDF…**.
3. Choose the PDF to append.

The chosen PDF’s pages are appended to the current document. The merged result
replaces the current document; the appended source file is unchanged.

### Split after the current page

1. Navigate to the last page that belongs in the first part.
2. Choose **Split After Current Page…**.
3. Choose an output folder.

Columba writes two PDFs into that folder:

- `<name>-part-1.pdf` — pages through the current page
- `<name>-part-2.pdf` — pages after the current page

### Example: clean up a scanned packet

1. Open `packet.pdf`.
2. Use **Rotate Page Right** on any sideways pages.
3. Use **Move Page Up** to move a cover page to the front.
4. Use **Delete Current Page** to remove a blank page.
5. Use **Split After Current Page…** to separate chapters.
6. Use **Extract Current Page…** to save one page as its own file.

## Document formats

Supported formats:

- PDF
- EPUB
- DOCX
- ODT
- PPTX
- RTF

EPUB and Office/OpenDocument files are converted to cached PDFs with the
pure-Rust `ebook-rs` engine and then opened in Columba’s normal viewer. The
source file is not modified.

Converted files are stored under the user cache directory, for example
`~/.cache/columba-converted/`. Because the viewer is displaying the converted
PDF, annotations, form edits, and page operations apply to that cached copy,
not to the original EPUB/Office file. Reopening the original source may replace
the cached PDF with a fresh conversion.

Example: open `book.epub`, use search and the outline sidebar to navigate, then
use the normal reading controls. Open `report.odt` the same way.

## Settings, recent documents, printing, and About

### Settings

Choose **Menu → Settings** or press **Ctrl+,**.

- **Remember last read page** — reopen a PDF at the last viewed page
- **Wrap search around document** — continue searching from the beginning after
  the last page

### Recent documents

Choose **Menu → Recent Documents** to reopen previously opened files. Only
original files are recorded there; converted temporary PDFs are not.

### Print

Press **Ctrl+P** or choose **Print**. Columba renders every page and opens the
GTK print dialog. Printing is a snapshot of the current document.

### Help

Choose **Menu → Help** to open this guide inside Columba.

### About

Choose **Menu → About Columba** to see application and version information.

## Safety and file locations

- Annotation edits, form fills, rotations, page deletion, page reordering, and
  merges can modify the source PDF. Keep a backup if the document matters.
- Extraction and splitting write new files and leave the source unchanged.
- EPUB, Office, and OpenDocument conversions use a cache directory.
- Columba does not upload documents or OCR text to a network service.
- `columba --version` prints the application version.

## Troubleshooting

### The PDF will not open

- Password-protected PDFs are not supported yet.
- Check that the file exists and is readable.
- Try opening the file from a terminal to see a clear error message.

### An annotation or form save fails

- Check that the PDF’s folder is writable.
- Read-only files and locations without write permission cannot be updated.
- Incremental annotations are not supported for encrypted PDFs.

### Search finds nothing on a scanned page

Run **OCR Current Page**, wait for the text layer to be added, then search
again. OCR only recognizes English/Latin text with the bundled models.

### Form fields are missing

Use **Fill Form Fields…**. Only text, checkbox, radio, and choice fields are
shown. If the PDF has no AcroForm fields, the dialog reports that no editable
fields were found.

### A converted EPUB or Office file loses edits after reopening

Annotations and page edits are applied to the cached converted PDF, not to the
original EPUB/Office file. Treat converted documents as viewing copies. Keep
the original source file and reopen it if the conversion changes.

### Gearlever updates

The published AppImage assets include `.sha256` and `.zsync` files. Gearlever
uses the zsync file to update the application.
