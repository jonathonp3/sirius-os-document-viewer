# First prompt: Columba viewer shell

**This file is for the human.** Do not tell the agent to read
`docs/FIRST_PROMPT.md`; it will consume prompt budget. Paste only the task block
into Vega. Select the `sirius-os-document-viewer` workspace in Vega first.

Use a single chat agent for this milestone. The initial project layout and GTK
state are tightly coupled, and a first milestone with parallel children would
create merge conflicts before there is anything to integrate.

## Prompt

```text
You are implementing Milestone 1 of Sirius OS Columba in the current workspace.

Before editing, run `pwd` and `head -5 README.md`. The README must say
"Sirius OS Columba". If it says anything else, stop and report "wrong workspace"
without creating or changing files.

Read first: README.md, AGENTS.md, docs/SPEC.md, docs/DEVELOPMENT.md.

Task: build a compiling native GTK4/libadwaita PDF viewer called Columba.

Milestone 1:
1. Create a Rust 2024 package named `columba` with binary `columba`, app ID
   `org.siriusos.Columba`, GTK 4 and libadwaita.
2. Open a PDF from an optional command-line path and from an Open button /
   Ctrl+O file dialog filtered to PDFs.
3. Use `pdfinfo` to read the page count and `pdftoppm` to render one page at a
   time into a temporary cache directory. Do not add a PDF parser crate or a
   native Poppler binding.
4. Build a responsive single-page viewer: Open, previous/next page, page-number
   entry, zoom out/in/reset, fit-to-width, loading indicator, and error state.
   Render off the GTK main thread and clean up temporary files.
5. Support PageUp/PageDown/Home/End and Ctrl+Plus/Ctrl+Minus/Ctrl+0.
6. Show clear errors for missing files, invalid PDFs, encrypted/unreadable PDFs,
   and missing `pdfinfo`/`pdftoppm`.
7. Add unit tests for page-count parsing, page bounds/formatting, and zoom
   clamping. Add a small deterministic PDF fixture only if it stays tiny.
8. Run:
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   cargo build
9. Do NOT implement EPUB/Office/images, search, printing, editing, annotations,
   tabs, continuous scrolling, cloud/network features, or AppImages.

Commit your work on the current agent branch. Do not push `main`. Use the
configured runner for validated publication (draft PR only). Report files,
commands, test results, and anything deferred. Do not claim the GUI was tested
if you could not launch it with a display.
```

## Short prompt for an 8k slot

```text
Read README.md, AGENTS.md, docs/SPEC.md, docs/DEVELOPMENT.md. Confirm README
says "Sirius OS Columba"; otherwise stop.

Build Milestone 1: Rust 2024 GTK4/libadwaita app `columba`, ID
`org.siriusos.Columba`. Open a PDF via optional CLI path and Ctrl+O/Open dialog.
Use `pdfinfo` + `pdftoppm` (poppler-utils) to read page count and render one page
at a time to a temp/cache dir. Responsive GTK shell with Open, previous/next,
page entry, zoom in/out/reset, fit width, loading and error states, off-main-
thread rendering, cleanup. Keyboard PageUp/PageDown/Home/End and
Ctrl+Plus/Minus/0. Clear errors for bad/missing PDFs and missing poppler tools.
Unit tests for page parsing, page bounds/formatting, zoom clamping. Run fmt,
clippy -D warnings, test, build. No EPUB/images/search/print/edit/annotations/
tabs/continuous scrolling/cloud/AppImage. Commit on the agent branch; do not
push main. Use the runner for draft-PR publication. Report exact checks and any
unverified GUI behavior.
```

## What success looks like

- `cargo test` and `cargo build` pass.
- Columba opens a real PDF and displays page 1.
- Next/previous and page-number navigation render the right pages.
- Zoom/fit controls update the displayed page.
- Errors are understandable and no crash is required to recover.
- The window remains responsive while rendering.
