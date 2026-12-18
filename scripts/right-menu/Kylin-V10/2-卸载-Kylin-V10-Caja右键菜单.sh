#!/bin/bash
# ============================================================
# 2-卸载-Kylin-V10-Caja右键菜单
# 仅适用于 Kylin V10 / MATE 桌面（使用 Caja 文件管理器）。
# 移除写入 ~/.config/caja/scripts/ 的“使用SVNWorkBench打开”菜单脚本。
# 只操作当前用户目录，不需要 sudo。
# 用法：
#   bash scripts/right-menu/Kylin-V10/2-卸载-Kylin-V10-Caja右键菜单.sh
#   bash dist/right-menu/Kylin-V10/2-卸载-Kylin-V10-Caja右键菜单.sh
#   bash /usr/share/svnworkbench/right-menu/Kylin-V10/2-卸载-Kylin-V10-Caja右键菜单.sh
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

if [ -z "${HOME:-}" ]; then
    die "未设置 HOME，无法定位 Caja 脚本目录"
fi
MENU_SCRIPT="${HOME}/.config/caja/scripts/使用SVNWorkBench打开"

REMOVED=0
if [ -f "$MENU_SCRIPT" ]; then
    rm -f "$MENU_SCRIPT" || die "删除 ${MENU_SCRIPT} 失败"
    REMOVED=1
    echo "SVNWorkBench 右键菜单已移除"
else
    echo "未找到 SVNWorkBench 右键菜单（可能尚未安装）：${MENU_SCRIPT}"
fi

if [ "$REMOVED" -eq 1 ] && have caja; then
    caja -q >/dev/null 2>&1 || killall caja >/dev/null 2>&1 || true
fi

echo "卸载脚本目录：${SCRIPT_DIR}"
