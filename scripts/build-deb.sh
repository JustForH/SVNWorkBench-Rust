#!/bin/sh
# 构建 Debian/Ubuntu 软件包：dist/svnworkbench-linux_<version>-1_<arch>.deb
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
VERSION=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
ARCH=${SVNWB_DEB_ARCH:-$(dpkg --print-architecture)}
BIN=${SVNWB_BIN:-target/release/svnworkbench}
cargo build --release --locked -p svnwb
STAGE="$ROOT/dist/deb/svnworkbench_${VERSION}_${ARCH}"
rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" \
    "$STAGE/usr/bin" \
    "$STAGE/usr/share/applications" \
    "$STAGE/usr/share/icons/hicolor/scalable/apps" \
    "$STAGE/usr/share/icons/hicolor/256x256/apps" \
    "$STAGE/usr/share/svnworkbench/right-menu" \
    "$STAGE/usr/share/doc/svnworkbench"

install -m 0755 "$BIN" "$STAGE/usr/bin/svnworkbench"
install -m 0644 assets/svnworkbench.desktop "$STAGE/usr/share/applications/svnworkbench.desktop"
install -m 0644 assets/svnworkbench.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/svnworkbench.svg"
if command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert -w 256 -h 256 assets/svnworkbench.svg -o "$STAGE/usr/share/icons/hicolor/256x256/apps/svnworkbench.png"
fi
cp -a scripts/right-menu/. "$STAGE/usr/share/svnworkbench/right-menu/"
find "$STAGE/usr/share/svnworkbench/right-menu" -type f -name '*.sh' -exec chmod 0755 {} +
install -m 0644 LICENSE "$STAGE/usr/share/doc/svnworkbench/LICENSE"
install -m 0644 NOTICE "$STAGE/usr/share/doc/svnworkbench/NOTICE"
cat > "$STAGE/usr/share/doc/svnworkbench/copyright" <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: SVNWorkBench
License: MIT
Files: *
Copyright: 2026 SVNWorkBench contributors
License: MIT

Files: usr/bin/svnworkbench
Comment: Statically linked Rust code includes third-party crates under MIT,
 Apache-2.0, BSD-3-Clause, ISC and Zlib licenses (see NOTICE).
License: MIT and Apache-2.0 and BSD-3-Clause and ISC and Zlib
EOF
cat > "$STAGE/DEBIAN/control" <<EOF
Package: svnworkbench
Version: ${VERSION}-1
Section: devel
Priority: optional
Architecture: ${ARCH}
Maintainer: SVNWorkBench Rust Dev <svnworkbench-rust@localhost>
Installed-Size: $(du -sk "$STAGE/usr" | awk '{print $1}')
Depends: libc6 (>= 2.23), libgcc-s1 | libgcc1, libfontconfig1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, subversion | svn, curl, bash
Recommends: zenity | kdialog
Description: Subversion working copy workbench and repository browser
 SVNWorkBench is a Linux desktop application (written in Rust with CPUI)
 for Subversion working copies: status/add/commit/revert/delete/update,
 repository browsing, layered set-depth checkout, export, cat, commit
 history, and built-in read-only two-column diff.
 It invokes the system svn command-line client for all repository operations.
EOF
mkdir -p "$ROOT/dist"
rm -rf "$ROOT/dist/right-menu"
mkdir -p "$ROOT/dist/right-menu"
cp -a "$ROOT/scripts/right-menu/." "$ROOT/dist/right-menu/"
find "$ROOT/dist/right-menu" -type f -name '*.sh' -exec chmod 0755 {} +
OUT="$ROOT/dist/svnworkbench-linux_${VERSION}-1_${ARCH}.deb"
if dpkg-deb --help 2>/dev/null | grep -q -- '--root-owner-group'; then
    dpkg-deb --build --root-owner-group "$STAGE" "$OUT" >/dev/null
else
    fakeroot sh -c 'chown -R root:root "$1"; dpkg-deb --build "$1" "$2"' sh "$STAGE" "$OUT" >/dev/null
fi
rm -rf "$STAGE"
echo "built $OUT"
