#!/bin/sh
# 构建 AppImage：dist/SVNWorkBench-<version>-<arch>.AppImage
# 若本机没有 appimagetool，会下载 AppImageKit continuous 工具到 target/tools/。
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
VERSION=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
MACHINE=$(uname -m)
case "$MACHINE" in
    x86_64|amd64) AI_ARCH=x86_64 ;;
    aarch64|arm64) AI_ARCH=aarch64 ;;
    *) echo "unsupported architecture: $MACHINE" >&2; exit 1 ;;
esac
BIN=${SVNWB_BIN:-target/release/svnworkbench}
cargo build --release --locked -p svnwb
APPDIR="$ROOT/dist/SVNWorkBench.AppDir"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" \
    "$APPDIR/usr/share/applications" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
    "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
    "$APPDIR/usr/share/svnworkbench/right-menu" \
    "$APPDIR/usr/share/doc/svnworkbench"

install -m 0755 "$BIN" "$APPDIR/usr/bin/svnworkbench"
install -m 0644 assets/svnworkbench.desktop "$APPDIR/svnworkbench.desktop"
install -m 0644 assets/svnworkbench.svg "$APPDIR/svnworkbench.svg"
install -m 0644 assets/svnworkbench.desktop "$APPDIR/usr/share/applications/svnworkbench.desktop"
install -m 0644 assets/svnworkbench.svg "$APPDIR/usr/share/icons/hicolor/scalable/apps/svnworkbench.svg"
cp -a scripts/right-menu/. "$APPDIR/usr/share/svnworkbench/right-menu/"
find "$APPDIR/usr/share/svnworkbench/right-menu" -type f -name '*.sh' -exec chmod 0755 {} +
if command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert -w 256 -h 256 assets/svnworkbench.svg -o "$APPDIR/svnworkbench.png"
    cp "$APPDIR/svnworkbench.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/svnworkbench.png"
    cp "$APPDIR/svnworkbench.png" "$APPDIR/.DirIcon"
else
    cp assets/svnworkbench.svg "$APPDIR/.DirIcon"
fi
install -m 0644 LICENSE "$APPDIR/usr/share/doc/svnworkbench/LICENSE"
install -m 0644 NOTICE "$APPDIR/usr/share/doc/svnworkbench/NOTICE"
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export PATH="$HERE/usr/bin:$PATH"
exec "$HERE/usr/bin/svnworkbench" "$@"
EOF
chmod 0755 "$APPDIR/AppRun"

TOOL_DIR="$ROOT/target/tools"
AI_BIN=${APPIMAGETOOL:-}
if [ -z "$AI_BIN" ]; then
    if command -v appimagetool >/dev/null 2>&1; then
        AI_BIN=$(command -v appimagetool)
    else
        mkdir -p "$TOOL_DIR"
        DL="$TOOL_DIR/appimagetool-${AI_ARCH}.AppImage"
        if [ ! -x "$DL" ]; then
            URL="https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-${AI_ARCH}.AppImage"
            echo "downloading $URL"
            curl -fL --retry 2 --max-time 120 -o "$DL" "$URL"
            chmod +x "$DL"
        fi
        EXTRACTED="$TOOL_DIR/appimagetool-${AI_ARCH}-squashfs-root"
        if [ ! -x "$EXTRACTED/AppRun" ]; then
            rm -rf "$EXTRACTED"
            (cd "$TOOL_DIR" && "$DL" --appimage-extract >/dev/null)
            mv "$TOOL_DIR/squashfs-root" "$EXTRACTED"
        fi
        AI_BIN="$EXTRACTED/AppRun"
    fi
fi

OUT="$ROOT/dist/SVNWorkBench-${VERSION}-${AI_ARCH}.AppImage"
rm -rf "$ROOT/dist/right-menu"
mkdir -p "$ROOT/dist/right-menu"
cp -a "$ROOT/scripts/right-menu/." "$ROOT/dist/right-menu/"
find "$ROOT/dist/right-menu" -type f -name '*.sh' -exec chmod 0755 {} +
ARCH="$AI_ARCH" APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=1 ARCH="$AI_ARCH" "$AI_BIN" "$APPDIR" "$OUT"
chmod +x "$OUT"
rm -rf "$APPDIR"
echo "built $OUT"
