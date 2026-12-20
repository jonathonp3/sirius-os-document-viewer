# Development

## Toolchain

- Rust stable, Rust 2024 edition
- GTK 4 development files
- libadwaita development files
- A desktop session for manual GUI testing

This host currently has GTK 4 and libadwaita. PDF work is handled entirely by
the Rust crates `lopdf`, `hayro`, and `stet-pdf-reader`.

## Build and checks

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build
```

Once a GUI binary exists, run it outside the agent sandbox to verify PDF
opening, page rendering, zoom, keyboard navigation, and error states.

## Conventions

- Keep PDF parsing, rendering, and extraction isolated in the PDF backend
  module.
- Keep GTK widgets on the main thread; do page rendering on a worker thread.
- Do not block the GTK main loop while rendering pages or extracting text.
- Do not write into the source PDF's directory.
- Do not add features outside [SPEC.md](SPEC.md) without changing the spec first.
