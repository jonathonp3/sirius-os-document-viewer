# Packaging plan

No AppImage is produced during initial setup.

When the viewer is ready, follow the Sirius OS release pattern:

```text
Columba-<version>.AppImage
Columba-<version>.AppImage.sha256
Columba-<version>.AppImage.zsync
```

- App ID: `org.siriusos.Columba`
- Desktop entry: `packaging/org.siriusos.Columba.desktop`
- Metadata: `packaging/org.siriusos.Columba.metainfo.xml`
- Release feed: `latest` tag, matching Vela, Sagitta, Auriga, and Pictor
- Packaging must account for the `pdfinfo` and `pdftoppm` utilities, either by
  bundling them or by declaring the required runtime package explicitly.
- Do not build or copy AppImages locally; CI builds and publishes them.
- Gearlever is the intended installation/update path for users.
