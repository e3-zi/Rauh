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
  "$APPDIR/usr/share/icons/hicolor/512x512/apps" \
  "$DIST_DIR"

cp "$ROOT_DIR/target/release/rauh" "$APPDIR/usr/bin/rauh"

if [[ "$BUNDLE_LIBS" == "1" ]]; then
  echo "==> Bundling non-core shared libraries for cross-distro portability..."
  bundle_deps() {
    local target="$1"
    ldd "$target" 2>/dev/null \
      | awk '/=> \// {print $3}' \
      | sort -u \
      | while read -r lib; do
          local base
          base="$(basename "$lib")"
          case "$base" in
            libc.so.*|libm.so.*|libdl.so.*|libpthread.so.*|librt.so.*|ld-linux-*|libresolv.so.*|libnss_*.so.*|libEGL.so.*|libGL.so.*|libGLX.so.*|libGLdispatch.so.*|libvulkan.so.*|libdrm.so.*|libgbm.so.*|libwayland-client.so.*|libwayland-egl.so.*|libwayland-cursor.so.*|libX11.so.*|libX11-xcb.so.*|libxcb.so.*|libexpat.so.*|libfontconfig.so.*)
              continue
              ;;
          esac
          if [[ ! -e "$APPDIR/usr/lib/$base" ]]; then
            cp -L "$lib" "$APPDIR/usr/lib/$base" 2>/dev/null || true
          fi
        done
  }

  bundle_deps "$ROOT_DIR/target/release/rauh"

  echo "==> Bundling gdk-pixbuf loaders (SVG/PNG icons)..."
  QUERY_LOADERS=""
  for cand in \
    /usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders \
    /usr/lib64/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders \
    /usr/lib/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders \
    "$(command -v gdk-pixbuf-query-loaders 2>/dev/null || true)"; do
    if [[ -n "$cand" && -x "$cand" ]]; then
      QUERY_LOADERS="$cand"
      break
    fi
  done

  LOADERS_SRC=""
  for cand in \
    /usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders \
    /usr/lib64/gdk-pixbuf-2.0/2.10.0/loaders \
    /usr/lib/gdk-pixbuf-2.0/2.10.0/loaders; do
    if [[ -d "$cand" ]]; then
      LOADERS_SRC="$cand"
      break
    fi
  done

  if [[ -n "$QUERY_LOADERS" && -n "$LOADERS_SRC" ]]; then
    LOADERS_DST="$APPDIR/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders"
    mkdir -p "$LOADERS_DST"
    for loader in "$LOADERS_SRC"/libpixbufloader-*.so; do
      [[ -f "$loader" ]] || continue
      cp -L "$loader" "$LOADERS_DST/"
      bundle_deps "$loader"
    done
    # Bundle transitive dependencies of newly added libs (e.g. librsvg -> libxml2/libcairo)
    for lib in "$APPDIR/usr/lib"/*.so*; do
      [[ -f "$lib" ]] || continue
      bundle_deps "$lib"
    done
    "$QUERY_LOADERS" "$LOADERS_DST"/libpixbufloader-*.so \
      | sed "s|$APPDIR|@HERE@|g" \
      > "$APPDIR/usr/lib/gdk-pixbuf-2.0/loaders.cache.in"
  else
    echo "WARNING: gdk-pixbuf loaders not found; SVG icons may fail on other distros." >&2
  fi
fi

cat > "$APPDIR/AppRun" << 'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "${0}")")"

# Detect host OS/distro for downstream diagnostics and loader fallbacks.
if [[ -r /etc/os-release ]]; then
  # shellcheck disable=SC1091
  . /etc/os-release
  export RAUH_DETECTED_OS="${ID:-unknown}"
  export RAUH_DETECTED_OS_LIKE="${ID_LIKE:-}"
  export RAUH_DETECTED_OS_PRETTY="${PRETTY_NAME:-${NAME:-Linux}}"
fi

if [[ -d "$HERE/usr/lib" ]] && [[ -n "$(ls -A "$HERE/usr/lib" 2>/dev/null)" ]]; then
  export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi

# Ensure bundled app icons and metainfo are always discoverable (e.g. `rauh` window icon).
export XDG_DATA_DIRS="$HERE/usr/share${XDG_DATA_DIRS:+:$XDG_DATA_DIRS:/usr/local/share:/usr/share}"

# Configure gdk-pixbuf SVG/PNG loaders so icons render across Ubuntu/Debian, Arch/Manjaro, Fedora, and openSUSE.
if [[ -f "$HERE/usr/lib/gdk-pixbuf-2.0/loaders.cache.in" ]]; then
  CACHE_DIR="${XDG_RUNTIME_DIR:-/tmp}"
  CACHE_FILE="$CACHE_DIR/rauh-gdk-pixbuf-loaders-$(basename "$HERE").cache"
  sed "s|@HERE@|$HERE|g" "$HERE/usr/lib/gdk-pixbuf-2.0/loaders.cache.in" > "$CACHE_FILE" 2>/dev/null || true
  if [[ -s "$CACHE_FILE" ]]; then
    export GDK_PIXBUF_MODULE_FILE="$CACHE_FILE"
    export GDK_PIXBUF_MODULEDIR="$HERE/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders"
  fi
elif [[ -z "${GDK_PIXBUF_MODULE_FILE:-}" ]]; then
  for cand in \
    /usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders.cache \
    /usr/lib64/gdk-pixbuf-2.0/2.10.0/loaders.cache \
    /usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache; do
    if [[ -f "$cand" ]]; then
      export GDK_PIXBUF_MODULE_FILE="$cand"
      break
    fi
  done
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

cp "$ROOT_DIR/crates/ui/assets/rauh-icon.png" "$APPDIR/rauh.png"
cp "$ROOT_DIR/crates/ui/assets/rauh-icon.png" "$APPDIR/.DirIcon"
cp "$ROOT_DIR/crates/ui/assets/rauh-icon.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/rauh.png"
cp "$ROOT_DIR/docs/assets/rauh-logo.png" "$APPDIR/usr/share/icons/hicolor/512x512/apps/rauh.png"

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
    <release version="0.2.4" date="2026-12-29"/>
    <release version="0.2.3" date="2026-12-29"/>
    <release version="0.2.2" date="2026-12-29"/>
    <release version="0.2.1" date="2026-12-21"/>
    <release version="0.2.0" date="2026-12-21"/>
    <release version="0.1.5" date="2026-12-21"/>
    <release version="0.1.4" date="2026-12-21"/>
    <release version="0.1.3" date="2026-12-21"/>
    <release version="0.1.2" date="2026-12-21"/>
    <release version="0.1.1" date="2026-12-21"/>
    <release version="0.1.0" date="2026-12-20"/>
  </releases>
</component>
EOF

echo "==> AppDir ready at $APPDIR"
if command -v appimagetool >/dev/null 2>&1; then
  VERSIONED_FILE="$DIST_DIR/Rauh-${VERSION}-x86_64.AppImage"
  OUT_FILE="$DIST_DIR/Rauh-x86_64.AppImage"
  TMP_FILE="$VERSIONED_FILE.new"
  if [[ -n "${APPIMAGE_RUNTIME_FILE:-}" && -f "${APPIMAGE_RUNTIME_FILE}" ]]; then
    if [[ -n "${APPIMAGE_RUNTIME_SHA256:-}" ]]; then
      echo "${APPIMAGE_RUNTIME_SHA256}  ${APPIMAGE_RUNTIME_FILE}" | sha256sum -c -
    fi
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
