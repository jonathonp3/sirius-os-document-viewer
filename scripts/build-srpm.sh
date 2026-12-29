#!/usr/bin/env bash
# Build an offline-buildable Columba SRPM.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${OUT:-$REPO_ROOT/dist}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$REPO_ROOT/Cargo.toml" | head -1)"

if [ -z "$VERSION" ]; then
  echo "error: could not read version from Cargo.toml" >&2
  exit 1
fi
echo "==> version: $VERSION"

rpmdev-setuptree 2>/dev/null || mkdir -p ~/rpmbuild/{SOURCES,SPECS,RPMS,SRPMS,BUILD,BUILDROOT}

MODELS="$REPO_ROOT/packaging/models"
if [ ! -f "$MODELS/text-detection.onnx" ] || [ ! -f "$MODELS/text-recognition.onnx" ]; then
  echo "==> downloading OCR models"
  bash "$REPO_ROOT/packaging/download-ocr-models.sh"
fi
if [ ! -f "$MODELS/text-detection.onnx" ] || [ ! -f "$MODELS/text-recognition.onnx" ]; then
  echo "error: OCR models are missing after download" >&2
  exit 1
fi

SOURCE_TAR="$HOME/rpmbuild/SOURCES/sirius-os-document-viewer-${VERSION}.tar.gz"
SOURCE_DIR="$(mktemp -d)"
VENDOR_DIR="$(mktemp -d)"
trap 'rm -rf "$SOURCE_DIR" "$VENDOR_DIR"' EXIT

echo "==> source tarball"
SOURCE_TOP="$SOURCE_DIR/sirius-os-document-viewer-${VERSION}"
mkdir -p "$SOURCE_TOP"
tar -C "$REPO_ROOT" \
  --exclude='./.git' --exclude='./target' --exclude='./dist' \
  --exclude='./squashfs-root' --exclude='*.AppImage' --exclude='*.zsync' \
  -cf - . | tar -C "$SOURCE_TOP" -xf -
tar -C "$SOURCE_DIR" -czf "$SOURCE_TAR" "sirius-os-document-viewer-${VERSION}"
ls -lh "$SOURCE_TAR"

echo "==> vendor tarball"
(
  cd "$REPO_ROOT"
  cargo vendor --locked "$VENDOR_DIR/vendor" >/dev/null
)
VENDOR_TAR="$HOME/rpmbuild/SOURCES/sirius-os-document-viewer-${VERSION}-vendor.tar.xz"
tar -C "$VENDOR_DIR" -cJf "$VENDOR_TAR" vendor
ls -lh "$VENDOR_TAR"

echo "==> template spec"
SPEC_SRC="$REPO_ROOT/rpm/sirius-os-document-viewer.spec"
SPEC_DST="$HOME/rpmbuild/SPECS/sirius-os-document-viewer.spec"
sed "s|@COLUMBA_VERSION@|${VERSION}|g" "$SPEC_SRC" > "$SPEC_DST"
if grep -q '@COLUMBA_VERSION@' "$SPEC_DST"; then
  echo "error: @COLUMBA_VERSION@ placeholder still present in generated spec" >&2
  exit 1
fi

echo "==> rpmbuild -bs"
MARKER="$HOME/rpmbuild/SRPMS/.last-build-$$"
touch "$MARKER"
cd "$HOME/rpmbuild/SPECS"
rpmbuild -bs "$SPEC_DST"

echo "==> copy SRPM to $OUT"
mkdir -p "$OUT"
found=0
while IFS= read -r srpm; do
  cp -v "$srpm" "$OUT/"
  found=$((found + 1))
done < <(find "$HOME/rpmbuild/SRPMS" -maxdepth 1 -name 'sirius-os-document-viewer-*.src.rpm' -newer "$MARKER")
rm -f "$MARKER"

if [ "$found" -eq 0 ]; then
  echo "error: rpmbuild -bs did not produce a new .src.rpm" >&2
  exit 1
fi
ls -lh "$OUT"/*.src.rpm
