# Development

## Toolchain

- Rust stable, Rust 2024 edition
- GTK 4 development files
- libadwaita development files
- `poppler-utils` on `PATH` for PDF metadata and page rendering
- A desktop session for manual GUI testing

This host currently has GTK 4, libadwaita, and the `pdfinfo`/`pdftoppm`
commands. The first milestone intentionally uses those commands instead of a
native Poppler binding.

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

- Keep PDF commands isolated in one module so a future native backend can
  replace them.
- Keep GTK widgets on the main thread; do page rendering on a worker thread.
- Do not block the GTK main loop while waiting for `pdftoppm` or `pdftotext`.
- Do not write into the source PDF's directory.
- Do not add features outside [SPEC.md](SPEC.md) without changing the spec first.
