# Agent rules

Read [docs/SPEC.md](docs/SPEC.md), [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md),
and [docs/PACKAGING.md](docs/PACKAGING.md) before changing code.

## Hard rules

1. **Build only what the spec says.** Milestone 1 is a PDF viewer. Do not add
   EPUB, Office, images, search, editing, annotations, tabs, printing, cloud
   services, or plugins unless the spec is changed first.

2. **Use the documented PDF backend.** For milestone 1, call `pdfinfo` and
   `pdftoppm` from `poppler-utils`; do not add a second PDF parser or a native
   Poppler binding.

3. **Do not modify source documents.** Render into a temporary/cache directory.
   Never write into the PDF's directory and never overwrite the input.

4. **Do not build AppImages locally.** Packaging scripts are CI-only. Local
   `cargo build`, `cargo test`, `cargo fmt`, and `cargo clippy` are fine.

5. **Do not copy anything into `~/.local/appimages/`.** Gearlever owns that
   installation and update state.

6. **Never push `main`.** Work on an `agent/<task>` branch. The supported
   publisher is `sirius-runner --push --pr`, which validates first and opens a
   draft PR. A human merges.

7. **Never force-push, rewrite shared history, merge, tag, or delete branches.**

8. **Do not commit build output or secrets.** `target/`, AppImages, model files,
   logs, tokens, and local paths do not belong in the repository.

9. **Tests are the gate.** A change is not done because it compiles. Run
   `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
   `cargo test`, and `cargo build`. GUI changes need a manual run outside the
   sandbox.

10. **Bump the version for shippable changes.** Update the app version and
    metainfo release entry once packaging metadata exists. Docs-only changes do
    not need a bump.

11. **Report unverified work as unverified.** Passing compile checks do not
    prove PDF rendering or UI behavior.

12. **Keep background work cancellable.** A page render or open operation must
    not block the GTK main loop and must not leave the user staring at a frozen
    window.

## Where code will go

- GTK app and UI: `src/`
- Packaging and metadata: `packaging/`
- Product and agent docs: `docs/`
