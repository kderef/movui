#!/usr/bin/env bash
# Build the app for Windows and package it as
#   dist/<bin>-<version>-windows-x64.zip   (portable folder)
#   dist/<bin>-<version>-setup.exe         (NSIS installer)
#
# Runs in MSYS2 UCRT64 (Windows or GitHub Actions). It can also cross-build from Linux
# if you have a mingw sysroot that contains gtk4 + libadwaita (set SYSROOT and CROSS=1).
#
# Options (environment variables):
#   APP_NAME     display name for shortcuts/installer   (default: "Adwaita Demo")
#   SKIP_BUILD=1 reuse the existing exe
#   NO_INSTALLER=1  only make the zip
set -euo pipefail
cd "$(dirname "$0")"

APP_NAME=${APP_NAME:-"Adwaita Demo"}
BIN=$(sed -n 's/^name *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
VERSION=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)

if [[ ${CROSS:-0} == 1 ]]; then
  SYSROOT=${SYSROOT:-/usr/x86_64-w64-mingw32/sys-root/mingw}
  OBJDUMP=${OBJDUMP:-x86_64-w64-mingw32-objdump}
  TARGET=x86_64-pc-windows-gnu
  export PKG_CONFIG_ALLOW_CROSS=1
  export PKG_CONFIG_PATH="$SYSROOT/lib/pkgconfig:$SYSROOT/share/pkgconfig"
  export PKG_CONFIG_LIBDIR="$PKG_CONFIG_PATH"
  export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=${LINKER:-x86_64-w64-mingw32-gcc}
  EXE="target/$TARGET/release/$BIN.exe"
  BUILD=(cargo build --release --target "$TARGET")
else
  SYSROOT=${SYSROOT:-${MINGW_PREFIX:?Run this from an MSYS2 UCRT64 shell, or set CROSS=1}}
  OBJDUMP=${OBJDUMP:-objdump}
  EXE="target/release/$BIN.exe"
  BUILD=(cargo build --release)
fi

STAGE="dist/$BIN"
log() { printf '\033[1m==> %s\033[0m\n' "$*"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$*" >&2; }

# 1. Build ---------------------------------------------------------------------
if [[ ${SKIP_BUILD:-0} != 1 ]]; then
  log "Building $BIN $VERSION"
  "${BUILD[@]}"
fi
[[ -f $EXE ]] || { echo "error: $EXE not found" >&2; exit 1; }

rm -rf "$STAGE"
mkdir -p "$STAGE"
cp "$EXE" "$STAGE/"

# 2. Data files ------------------------------------------------------------------
# Layout mirrors the MSYS2 prefix (exe + DLLs at the top, share/ and lib/ next to them),
# so GLib/GTK find their data relative to the DLLs without any env vars.
log "Copying GSettings schemas"
mkdir -p "$STAGE/share/glib-2.0/schemas"
cp "$SYSROOT"/share/glib-2.0/schemas/org.gtk.gtk4.*.gschema.xml "$STAGE/share/glib-2.0/schemas/" 2>/dev/null \
  || warn "no GTK4 schemas found in $SYSROOT/share/glib-2.0/schemas"
if compgen -G "data/*.gschema.xml" >/dev/null; then cp data/*.gschema.xml "$STAGE/share/glib-2.0/schemas/"; fi
glib-compile-schemas "$STAGE/share/glib-2.0/schemas"
rm -f "$STAGE"/share/glib-2.0/schemas/*.xml

log "Copying icon themes"
mkdir -p "$STAGE/share/icons"
for theme in hicolor Adwaita; do
  if [[ -d $SYSROOT/share/icons/$theme ]]; then
    cp -r "$SYSROOT/share/icons/$theme" "$STAGE/share/icons/"
  else
    warn "icon theme $theme not found (install adwaita-icon-theme)"
  fi
done
# Drop large bitmap cursors and unused sizes; GTK only needs the scalable/symbolic icons.
rm -rf "$STAGE/share/icons/Adwaita/cursors"

EXTRA_BINS=()
PIXBUF="lib/gdk-pixbuf-2.0/2.10.0"
if [[ -d $SYSROOT/$PIXBUF/loaders ]]; then
  log "Copying gdk-pixbuf loaders"
  mkdir -p "$STAGE/$PIXBUF"
  cp -r "$SYSROOT/$PIXBUF/loaders" "$STAGE/$PIXBUF/"
  rm -f "$STAGE/$PIXBUF"/loaders/*.a
  while IFS= read -r -d '' dll; do EXTRA_BINS+=("$dll"); done \
    < <(find "$STAGE/$PIXBUF/loaders" -iname '*.dll' -print0)
  if [[ -f $SYSROOT/$PIXBUF/loaders.cache ]]; then
    # Turn absolute loader paths into paths relative to the app folder;
    # gdk-pixbuf resolves relative paths against its install root.
    sed -E 's#^"[^"]*[/\\]lib[/\\]gdk-pixbuf-2\.0[/\\]#"lib/gdk-pixbuf-2.0/#' \
      "$SYSROOT/$PIXBUF/loaders.cache" > "$STAGE/$PIXBUF/loaders.cache"
  else
    warn "no loaders.cache in sysroot; SVG icons may not load"
  fi
fi

# 3. DLLs --------------------------------------------------------------------------
# Walk the import tables recursively. Anything found in $SYSROOT/bin gets copied;
# anything else (kernel32, user32, ...) is a Windows system DLL and stays out.
log "Collecting DLLs"
declare -A seen=()
queue=("$STAGE/$BIN.exe" "${EXTRA_BINS[@]}")
copied=0
while ((${#queue[@]})); do
  file=${queue[0]}; queue=("${queue[@]:1}")
  while read -r name; do
    key=${name,,}
    [[ -n ${seen[$key]:-} ]] && continue
    seen[$key]=1
    src=$(find "$SYSROOT/bin" -maxdepth 1 -iname "$name" -print -quit)
    [[ -z $src ]] && continue
    cp "$src" "$STAGE/"
    queue+=("$STAGE/$(basename "$src")")
    copied=$((copied + 1))
  done < <("$OBJDUMP" -p "$file" | awk '/DLL Name:/ {print $3}')
done
echo "    $copied DLLs copied"

# Licenses: LGPL needs the user to be able to swap the DLLs, which this layout allows.
# Ship the license texts alongside.
mkdir -p "$STAGE/share/licenses"
for p in gtk4 libadwaita glib2; do
  [[ -d $SYSROOT/share/licenses/$p ]] && cp -r "$SYSROOT/share/licenses/$p" "$STAGE/share/licenses/"
done
true

# 4. Zip ---------------------------------------------------------------------------
ZIP="dist/$BIN-$VERSION-windows-x64.zip"
log "Writing $ZIP"
rm -f "$ZIP"
(cd dist && zip -qr9 "$(basename "$ZIP")" "$BIN")

# 5. Installer -----------------------------------------------------------------------
if [[ ${NO_INSTALLER:-0} != 1 ]]; then
  SETUP="dist/$BIN-$VERSION-setup.exe"
  log "Writing $SETUP"
  makensis -V2 \
    -DAPP_NAME="$APP_NAME" -DAPP_BIN="$BIN" -DAPP_VERSION="$VERSION" \
    -DSTAGE_DIR="$(cd "$STAGE" && pwd -W 2>/dev/null || pwd)" \
    -DOUT_FILE="$(pwd -W 2>/dev/null || pwd)/$SETUP" \
    packaging/installer.nsi
fi

log "Done"
du -sh "$STAGE" dist/*.zip dist/*.exe 2>/dev/null || true
