#!/bin/bash
# 在 glibc 2.23 基线环境（Ubuntu 16.04 容器 / chroot）中构建并校验 .deb 与 AppImage。
# 由 .github/workflows/release.yml 通过 docker run 调用（仓库挂载在 /work 且以 root 运行）。
# 也可在同等 Ubuntu 16.04 环境中手动执行；产物写入 dist/。
set -euo pipefail
cd "$(dirname "$0")/.."

export DEBIAN_FRONTEND=noninteractive
if [ "$(id -u)" -ne 0 ]; then
    echo "release-baseline-build.sh 需要在 Ubuntu 16.04 基线容器/chroot 内以 root 运行" >&2
    exit 1
fi

VERSION=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
RUST_TOOLCHAIN=${RUST_TOOLCHAIN:-$(awk -F'"' '/^channel = /{print $2; exit}' rust-toolchain.toml)}
DEB_ARCH=${SVNWB_DEB_ARCH:-$(dpkg --print-architecture)}
HOST_CA=target/tools/host-ca-certificates.crt

apt-get update
apt-get install -y --no-install-recommends \
    ca-certificates curl build-essential pkg-config dpkg-dev fakeroot \
    file xz-utils librsvg2-bin desktop-file-utils subversion \
    xvfb xauth fonts-dejavu-core \
    libfontconfig1 libx11-6 libx11-xcb1 libxcursor1 libxi6 libxrandr2 \
    libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libgcrypt20

# 旧版 Ubuntu 16.04 镜像自带的根证书可能过期；使用宿主/工作区提供的最新 CA 证书。
if [ -f "$HOST_CA" ]; then
    cp "$HOST_CA" /etc/ssl/certs/ca-certificates.crt
fi

export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
export RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
export PATH="$CARGO_HOME/bin:$PATH"
if ! command -v cargo >/dev/null 2>&1; then
    curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs -o /tmp/rustup-init.sh
    sh /tmp/rustup-init.sh -y --no-modify-path --profile minimal \
        --default-toolchain "$RUST_TOOLCHAIN"
fi
hash -r
rustc --version
cargo --version

./scripts/build-deb.sh
./scripts/build-appimage.sh

# 1) 二进制需能在当前 glibc 2.23 环境运行，且最高 GLIBC 符号版本不超过 2.23。
test "$(./target/release/svnworkbench --version)" = "svnworkbench ${VERSION}"
MAX_GLIBC=$(objdump -T target/release/svnworkbench |
    grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/^GLIBC_//' | sort -Vu | tail -n1)
echo "binary max GLIBC_${MAX_GLIBC}"
if [ "$(printf '%s\n' 2.23 "$MAX_GLIBC" | sort -V | tail -n1)" != "2.23" ]; then
    echo "错误：二进制需要 GLIBC_${MAX_GLIBC}，高于 glibc 2.23 基线" >&2
    exit 1
fi

# 2) .deb 内容与桌面文件检查。
DEB="dist/svnworkbench-linux_${VERSION}-1_${DEB_ARCH}.deb"
APPIMAGE="dist/SVNWorkBench-${VERSION}-linux-${SVNWB_APPIMAGE_ARCH:-$(uname -m)}.AppImage"
test -f "$DEB"
test -x "$APPIMAGE"
dpkg-deb -c "$DEB" > /tmp/svnwb-deb-contents.txt
grep -q '/usr/share/svnworkbench/right-menu/UOS/' /tmp/svnwb-deb-contents.txt
grep -q '/usr/share/svnworkbench/right-menu/Kylin-V10/' /tmp/svnwb-deb-contents.txt
grep -q '/usr/share/svnworkbench/right-menu/Kylin-V10-SP1/' /tmp/svnwb-deb-contents.txt
desktop-file-validate assets/svnworkbench.desktop
dpkg -i "$DEB" >/dev/null
test "$(svnworkbench --version)" = "svnworkbench ${VERSION}"

# 3) AppImage 在同为 glibc 2.23 的容器里解包运行并输出版本。
APPIMAGE_VERSION=$(APPIMAGE_EXTRACT_AND_RUN=1 "$APPIMAGE" --version)
test "$APPIMAGE_VERSION" = "svnworkbench ${VERSION}"

# 4) X11 无头冒烟：首帧计时打点出现即视为启动与软件渲染成功。
mkdir -p /tmp/.X11-unix
chmod 1777 /tmp/.X11-unix
timeout 20 xvfb-run -a -e /tmp/xvfb.err -s "-screen 0 1280x960x24" \
    sh -c 'SVNWB_TRACE_STARTUP=1 timeout 8 ./target/release/svnworkbench 2>/tmp/svnwb-smoke.err; code=$?; [ "$code" -eq 124 ] || exit "$code"'
cat /tmp/svnwb-smoke.err
grep -q 'SVNWB_FIRST_FRAME_MS=' /tmp/svnwb-smoke.err

echo "release baseline build passed:"
ls -lh "$DEB" "$APPIMAGE"
