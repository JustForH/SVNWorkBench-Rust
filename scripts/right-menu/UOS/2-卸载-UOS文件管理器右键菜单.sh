#!/bin/bash
# ============================================================
# 2-卸载-UOS文件管理器右键菜单
# 仅适用于 UOS / deepin（使用 dde-file-manager）。
# 移除安装脚本写入的两个系统菜单扩展 .desktop 并重启文件管理器。
# 用法：
#   bash scripts/right-menu/UOS/2-卸载-UOS文件管理器右键菜单.sh
#   bash dist/right-menu/UOS/2-卸载-UOS文件管理器右键菜单.sh
#   bash /usr/share/svnworkbench/right-menu/UOS/2-卸载-UOS文件管理器右键菜单.sh
# 需要管理员权限（sudo）。
# ============================================================

if [ -z "${BASH_VERSION:-}" ]; then
    exec bash "$0" "$@"
fi
set -u

die() {
    echo "错误：$*" >&2
    exit 1
}

have() {
    command -v "$1" >/dev/null 2>&1
}

SCRIPT_PATH="$0"
if have readlink; then
    SCRIPT_PATH=$(readlink -f "$0" 2>/dev/null || printf '%s' "$0")
fi
SCRIPT_DIR=$(cd "$(dirname "$SCRIPT_PATH")" >/dev/null 2>&1 && pwd) || die "无法定位脚本目录"

DESK_DIR="${SVNWB_UOS_MENU_DIR:-/usr/share/deepin/dde-file-manager/oem-menuextensions}"
DESK_FILE="${DESK_DIR}/svnworkbench-open.desktop"
DESK_FILE_EMPTY="${DESK_DIR}/svnworkbench-open-empty.desktop"

if [ "$(id -u)" -ne 0 ] && ! have sudo; then
    die "删除 ${DESK_DIR} 下的菜单文件需要管理员权限，但未找到 sudo。请用 root 运行。"
fi

run_root() {
    if [ "$(id -u)" -eq 0 ]; then
        "$@"
    else
        sudo "$@"
    fi
}

REMOVED=0
if [ -e "$DESK_FILE" ] || [ -e "$DESK_FILE_EMPTY" ]; then
    run_root rm -f "$DESK_FILE" "$DESK_FILE_EMPTY" || die "删除菜单文件失败"
    REMOVED=1
    echo "SVNWorkBench 右键菜单已移除"
else
    echo "未找到 SVNWorkBench 右键菜单（可能尚未安装）"
fi

if [ "$REMOVED" -eq 1 ] && have killall; then
    killall dde-file-manager >/dev/null 2>&1 || true
fi

echo "卸载脚本目录：${SCRIPT_DIR}"
