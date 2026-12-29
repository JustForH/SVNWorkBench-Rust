#!/bin/sh
# 构建 macOS 应用包：dist/SVNWorkBench.app 与 dist/SVNWorkBench-<version>-<arch>.zip
# 仅在 macOS 上运行；产物使用 ad-hoc 签名，未做 Developer ID 签名与公证。
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

if [ "$(uname -s)" != "Darwin" ]; then
    echo "build-macos.sh 仅支持在 macOS 上运行" >&2
    exit 1
fi

VERSION=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
MACHINE=${SVNWB_MACOS_ARCH:-$(uname -m)}
case "$MACHINE" in
    arm64|aarch64) MAC_ARCH=aarch64 ;;
    x86_64|amd64) MAC_ARCH=x86_64 ;;
    *) echo "unsupported architecture: $MACHINE" >&2; exit 1 ;;
esac
BIN=${SVNWB_BIN:-target/release/svnworkbench}
cargo build --release --locked -p svnwb

APP="$ROOT/dist/SVNWorkBench.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
install -m 0755 "$BIN" "$APP/Contents/MacOS/svnworkbench"
install -m 0644 assets/svnworkbench.icns "$APP/Contents/Resources/svnworkbench.icns"
install -m 0644 LICENSE "$APP/Contents/Resources/LICENSE"
install -m 0644 NOTICE "$APP/Contents/Resources/NOTICE"
printf 'APPL????' > "$APP/Contents/PkgInfo"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>zh_CN</string>
    <key>CFBundleDisplayName</key>
    <string>SVNWorkBench</string>
    <key>CFBundleExecutable</key>
    <string>svnworkbench</string>
    <key>CFBundleIconFile</key>
    <string>svnworkbench</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.justforh.svnworkbench</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>SVNWorkBench</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
    <key>NSHumanReadableCopyright</key>
    <string>Copyright © 2026 SVNWorkBench contributors</string>
</dict>
</plist>
EOF

plutil -lint "$APP/Contents/Info.plist"
if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "$APP"
    codesign --verify --deep --strict "$APP"
fi

OUT="$ROOT/dist/SVNWorkBench-${VERSION}-${MAC_ARCH}.zip"
rm -f "$OUT"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$OUT"
echo "built $OUT"
