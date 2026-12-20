#!/bin/bash
set -euo pipefail

APP=columba
APP_ID=org.siriusos.Columba
ROOT=$(cd "$(dirname "$0")/.." && pwd)
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)

APPDIR=$(mktemp -d)
chmod 755 "$APPDIR"
trap 'rm -rf "$APPDIR"' EXIT

mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
  "$APPDIR/usr/share/metainfo" \
  "$APPDIR/usr/lib/columba/poppler/bin" \
  "$APPDIR/usr/lib/columba/poppler/lib"

install -m755 "$TARGET/release/$APP" "$APPDIR/usr/bin/$APP"
install -m644 "$ROOT/packaging/$APP_ID.desktop" "$APPDIR/usr/share/applications/$APP_ID.desktop"
install -m644 "$ROOT/packaging/$APP_ID.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/$APP_ID.svg"
install -m644 "$ROOT/packaging/$APP_ID.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/$APP_ID.png"
install -m644 "$ROOT/packaging/$APP_ID.metainfo.xml" "$APPDIR/usr/share/metainfo/$APP_ID.metainfo.xml"

# Bundle the Poppler CLI tools privately, with their own library directory.
# The wrappers only set LD_LIBRARY_PATH for the helper process, so the bundled
# libraries cannot interfere with the host GTK/libadwaita stack.
POPPLER_DIR="$APPDIR/usr/lib/columba/poppler"
TOOLS=(pdfinfo pdftoppm pdftotext pdftohtml)
LIB_LIST=$(mktemp)
for tool in "${TOOLS[@]}"; do
  src=$(command -v "$tool" || true)
  if [ -z "$src" ] || [ ! -x "$src" ]; then
    echo "Missing required helper: $tool (install poppler-utils)" >&2
    exit 1
  fi
  install -m755 "$src" "$POPPLER_DIR/bin/$tool"
  ldd "$src" | awk '/=> \// {print $3}' >> "$LIB_LIST"
  cat > "$APPDIR/usr/bin/$tool" <<WRAPPER
#!/bin/sh
if [ -n "\${APPDIR:-}" ]; then
  POPPLER="\$APPDIR/usr/lib/columba/poppler"
else
  HERE=\$(dirname "\$(readlink -f "\$0")")
  POPPLER="\$HERE/../lib/columba/poppler"
fi
LD_LIBRARY_PATH="\$POPPLER/lib\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}" exec "\$POPPLER/bin/$tool" "\$@"
WRAPPER
  chmod 755 "$APPDIR/usr/bin/$tool"
done

sort -u "$LIB_LIST" | while IFS= read -r lib; do
  base=$(basename "$lib")
  case "$base" in
    libc.so.*|libm.so.*|libdl.so.*|libpthread.so.*|librt.so.*|libresolv.so.*|libutil.so.*|ld-linux*) continue ;;
  esac
  install -Dm755 "$(readlink -f "$lib")" "$POPPLER_DIR/lib/$base"
done
rm -f "$LIB_LIST"

# Catch broken bundling before the AppImage is assembled.
"$APPDIR/usr/bin/pdfinfo" -v >/dev/null
"$APPDIR/usr/bin/pdftoppm" -v >/dev/null

cp "$APPDIR/usr/share/applications/$APP_ID.desktop" "$APPDIR/$APP_ID.desktop"
cp "$APPDIR/usr/share/icons/hicolor/scalable/apps/$APP_ID.svg" "$APPDIR/$APP_ID.svg"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/$APP_ID.png" "$APPDIR/$APP_ID.png"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/$APP_ID.png" "$APPDIR/.DirIcon"

cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
HERE=$(dirname "$(readlink -f "$0")")
export APPDIR="$HERE"
export PATH="$HERE/usr/bin${PATH:+:$PATH}"
export XDG_DATA_DIRS="$HERE/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
exec "$HERE/usr/bin/columba" "$@"
RUN
chmod +x "$APPDIR/AppRun"
chmod -R a+rX "$APPDIR"

TOOL="${APPIMAGETOOL:-$TARGET/appimagetool-x86_64.AppImage}"
if [ ! -x "$TOOL" ]; then
  curl -fsSL --retry 3 -o "$TOOL" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$TOOL"
fi
TOOL=$(readlink -f "$TOOL")

mkdir -p "$ROOT/dist"
(
  cd "$ROOT/dist"
  ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" -n \
    -u "gh-releases-zsync|jonathonp3|sirius-os-document-viewer|latest|Columba-*.AppImage.zsync" \
    "$APPDIR" "Columba-$VERSION.AppImage"
)

IMAGE="$ROOT/dist/Columba-$VERSION.AppImage"
if command -v zsyncmake >/dev/null 2>&1; then
  zsyncmake -u "gh-releases-zsync|jonathonp3|sirius-os-document-viewer|latest|Columba-*.AppImage.zsync" \
    -o "$IMAGE.zsync" "$IMAGE"
fi
