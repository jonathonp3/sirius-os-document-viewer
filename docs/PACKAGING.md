# Packaging

Columba is built and published as a Sirius OS AppImage by CI.

```text
Columba-<version>.AppImage
Columba-<version>.AppImage.sha256
Columba-<version>.AppImage.zsync
```

- App ID: `org.siriusos.Columba`
- Desktop entry: `packaging/org.siriusos.Columba.desktop`
- Metadata: `packaging/org.siriusos.Columba.metainfo.xml`
- Release feed: `latest` tag, matching Vela, Sagitta, Auriga, and Pictor
- The AppImage bundles private `pdftoppm` and `pdftotext` helpers plus their
  libraries under `usr/lib/columba/poppler/`; wrappers keep those libraries
  isolated from the host GTK stack. PDF structure and outlines use `lopdf`.
- Do not build or copy AppImages locally; CI builds and publishes them.
- Gearlever is the intended installation/update path for users.
