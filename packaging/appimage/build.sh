#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APPDIR="$ROOT_DIR/target/AppDir"
DIST_DIR="$ROOT_DIR/dist"
BUNDLE_LIBS="${BUNDLE_LIBS:-0}"
OFFLINE_FLAG="${CARGO_OFFLINE---offline}"
VERSION="$(awk -F'"' '/^version = / {print $2; exit}' "$ROOT_DIR/Cargo.toml")"

echo "==> Building Rauh v${VERSION} release binary..."
cargo build --release $OFFLINE_FLAG --manifest-path "$ROOT_DIR/Cargo.toml"

rm -rf "$APPDIR"
mkdir -p \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/lib" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/metainfo" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
  "$DIST_DIR"

cp "$ROOT_DIR/target/release/rauh" "$APPDIR/usr/bin/rauh"

if [[ "$BUNDLE_LIBS" == "1" ]]; then
  echo "==> Bundling non-core shared libraries for cross-distro portability..."
  ldd "$ROOT_DIR/target/release/rauh" \
    | awk '/=> \// {print $3}' \
    | sort -u \
    | while read -r lib; do
        base="$(basename "$lib")"
        case "$base" in
          libc.so.*|libm.so.*|libdl.so.*|libpthread.so.*|librt.so.*|ld-linux-*|libresolv.so.*|libnss_*.so.*|libEGL.so.*|libGL.so.*|libGLX.so.*|libGLdispatch.so.*|libvulkan.so.*|libdrm.so.*|libgbm.so.*|libwayland-client.so.*|libwayland-egl.so.*|libwayland-cursor.so.*|libX11.so.*|libX11-xcb.so.*|libxcb.so.*|libexpat.so.*|libfontconfig.so.*)
            continue
            ;;
        esac
        cp -L "$lib" "$APPDIR/usr/lib/$base" 2>/dev/null || true
      done
fi

cat > "$APPDIR/AppRun" << 'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "${0}")")"
if [[ -d "$HERE/usr/lib" ]] && [[ -n "$(ls -A "$HERE/usr/lib" 2>/dev/null)" ]]; then
  export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
exec "$HERE/usr/bin/rauh" "$@"
EOF
chmod +x "$APPDIR/AppRun"

cat > "$APPDIR/rauh.desktop" << EOF
[Desktop Entry]
Type=Application
Name=Rauh
Comment=Fast Linux package manager (Arch/AUR, APT, Flatpak, Snap, AppImage, Web)
Exec=rauh
Icon=rauh
Terminal=false
Categories=System;PackageManager;
X-AppImage-Version=${VERSION}
EOF
cp "$APPDIR/rauh.desktop" "$APPDIR/usr/share/applications/rauh.desktop"

cat > "$APPDIR/rauh.svg" << 'EOF'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
  <rect width="64" height="64" rx="14" fill="#3584e4"/>
  <path d="M18 24l14-8 14 8v16l-14 8-14-8z" fill="none" stroke="#fff" stroke-width="4" stroke-linejoin="round"/>
  <path d="M18 24l14 8 14-8M32 32v16" fill="none" stroke="#fff" stroke-width="4" stroke-linejoin="round"/>
</svg>
EOF
cp "$APPDIR/rauh.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/rauh.svg"

if command -v rsvg-convert >/dev/null 2>&1; then
  rsvg-convert -w 256 -h 256 "$APPDIR/rauh.svg" -o "$APPDIR/rauh.png"
  cp "$APPDIR/rauh.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/rauh.png"
  rm -f "$APPDIR/.DirIcon"
elif command -v magick >/dev/null 2>&1; then
  magick "$APPDIR/rauh.svg" -resize 256x256 "$APPDIR/rauh.png"
  cp "$APPDIR/rauh.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/rauh.png"
  rm -f "$APPDIR/.DirIcon"
fi

cat > "$APPDIR/usr/share/metainfo/io.github.rauh.Rauh.metainfo.xml" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>io.github.rauh.Rauh</id>
  <name>Rauh</name>
  <summary>Fast, secure, pure-Rust Linux package manager</summary>
  <metadata_license>CC0-1.0</metadata_license>
  <project_license>Zlib</project_license>
  <url type="homepage">https://github.com/e3-zi/Rauh</url>
  <developer id="io.github.rauh">
    <name>Rauh Contributors</name>
  </developer>
  <content_rating type="oars-1.1"/>
  <description>
    <p>Unified Linux package manager written in pure Rust with GTK4 and libadwaita. Supports Arch/AUR, Debian/APT, Flatpak, Snap, AppImage, and Web Applications with zero Python runtime dependencies.</p>
  </description>
  <launchable type="desktop-id">rauh.desktop</launchable>
  <releases>
    <release version="0.1.2" date="2026-12-21"/>
    <release version="0.1.1" date="2026-12-21"/>
    <release version="0.1.0" date="2026-12-21"/>
  </releases>
</component>
EOF

echo "==> AppDir ready at $APPDIR"
if command -v appimagetool >/dev/null 2>&1; then
  VERSIONED_FILE="$DIST_DIR/Rauh-${VERSION}-x86_64.AppImage"
  OUT_FILE="$DIST_DIR/Rauh-x86_64.AppImage"
  TMP_FILE="$VERSIONED_FILE.new"
  if [[ -n "${APPIMAGE_RUNTIME_FILE:-}" && -f "${APPIMAGE_RUNTIME_FILE}" ]]; then
    ARCH=x86_64 appimagetool --runtime-file "$APPIMAGE_RUNTIME_FILE" "$APPDIR" "$TMP_FILE"
  else
    ARCH=x86_64 appimagetool "$APPDIR" "$TMP_FILE"
  fi
  mv -f "$TMP_FILE" "$VERSIONED_FILE"
  cp -f "$VERSIONED_FILE" "$OUT_FILE"
  echo "==> Built $VERSIONED_FILE (and $OUT_FILE)"
else
  echo "appimagetool not found; AppDir prepared at $APPDIR" >&2
  exit 1
fi
