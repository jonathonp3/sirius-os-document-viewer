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
- The AppImage has no PDF helper binaries or Poppler dependency; PDF work is
  handled by the Rust crates `lopdf`, `hayro`, and `stet-pdf-reader`.
- Do not build or copy AppImages locally; CI builds and publishes them.
- Gearlever is the intended installation/update path for users.
