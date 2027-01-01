%global debug_package %{nil}

%global _columba_source_version @COLUMBA_VERSION@
%global _columba_rpm_version %(echo %{_columba_source_version} | tr '-' '.')

Name:           sirius-os-document-viewer
Version:        %{_columba_rpm_version}
Release:        1%{?dist}
Summary:        Native document viewer for Sirius OS
License:        MIT
URL:            https://github.com/jonathonp3/sirius-os-document-viewer
BuildArch:      x86_64

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  binutils
BuildRequires:  pkgconf-pkg-config
BuildRequires:  gtk4-devel
BuildRequires:  libadwaita-devel

Requires:       gtk4
Requires:       libadwaita

Source0:        sirius-os-document-viewer-%{_columba_source_version}.tar.gz
Source1:        sirius-os-document-viewer-%{_columba_source_version}-vendor.tar.xz

%description
Columba is the native document viewer for Sirius OS. It is a Rust GTK4 and
libadwaita application for PDF, EPUB, DOCX, ODT, PPTX, and RTF documents, with
offline OCR, annotations, forms, page organization, and search.

The package includes the columba application, desktop entry, icons, AppStream
metadata, OCR model files, license, and README.

%prep
%setup -q -n sirius-os-document-viewer-%{_columba_source_version}
tar -xJf %{SOURCE1}
mkdir -p .cargo
cat > .cargo/config.toml <<'EOF'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
EOF

%build
export CARGO_NET_OFFLINE=true
cargo build --release --locked --offline

%install
install -Dpm0755 target/release/columba %{buildroot}%{_bindir}/columba

install -Dpm0644 packaging/org.siriusos.Columba.desktop \
  %{buildroot}%{_datadir}/applications/org.siriusos.Columba.desktop
install -Dpm0644 packaging/org.siriusos.Columba.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/org.siriusos.Columba.svg
install -Dpm0644 packaging/org.siriusos.Columba.png \
  %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/org.siriusos.Columba.png
install -Dpm0644 packaging/org.siriusos.Columba.metainfo.xml \
  %{buildroot}%{_datadir}/metainfo/org.siriusos.Columba.metainfo.xml

install -d %{buildroot}%{_datadir}/columba/models
install -m0644 packaging/models/text-detection.onnx \
  %{buildroot}%{_datadir}/columba/models/text-detection.onnx
install -m0644 packaging/models/text-recognition.onnx \
  %{buildroot}%{_datadir}/columba/models/text-recognition.onnx

%post
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%postun
update-desktop-database -q %{_datadir}/applications 2>/dev/null || :
gtk-update-icon-cache -q %{_datadir}/icons/hicolor 2>/dev/null || :
appstreamcli refresh-cache --force 2>/dev/null || :

%files
%{_bindir}/columba
%{_datadir}/applications/org.siriusos.Columba.desktop
%{_datadir}/icons/hicolor/scalable/apps/org.siriusos.Columba.svg
%{_datadir}/icons/hicolor/256x256/apps/org.siriusos.Columba.png
%{_datadir}/metainfo/org.siriusos.Columba.metainfo.xml
%{_datadir}/columba/models/text-detection.onnx
%{_datadir}/columba/models/text-recognition.onnx
%license LICENSE
%doc README.md docs

%changelog
* Fri Jan 02 2027 Jonathon P <jonathon@sirius-os> - 0.22.3-1
- Add live agent support with per-window control sockets and an MCP stdio
  server for listing, reading, searching, opening, navigating, and inspecting
  open documents.
- Resolve the active window across multiple Columba instances and preserve
  source paths for converted documents.

* Tue Dec 29 2026 Jonathon P <jonathon@sirius-os> - 0.22.1-1
- Add the initial COPR RPM build for Columba.
- Build with vendored Cargo dependencies for offline builds.
- Include the offline OCR model files.
