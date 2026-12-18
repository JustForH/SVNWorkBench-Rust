#!/bin/bash
# ============================================================
# 1-安装-Kylin-V10-Caja右键菜单
# 仅适用于 Kylin V10 / MATE 桌面（使用 Caja 文件管理器）。
#
# 在 ~/.config/caja/scripts/ 下写入菜单脚本“使用SVNWorkBench打开”，之后
# 文件管理器里 右键 -> 脚本 -> 使用SVNWorkBench打开 即启动程序：
#   - 选中目录：打开该目录（工作副本）；
#   - 选中文件：打开文件所在目录；
#   - 空白处右键：打开当前目录。
# 只写当前用户目录，不需要 sudo。
#
# 用法：
#   bash scripts/right-menu/Kylin-V10/1-安装-Kylin-V10-Caja右键菜单.sh [程序路径]
#   bash dist/right-menu/Kylin-V10/1-安装-Kylin-V10-Caja右键菜单.sh [程序路径]
#   bash /usr/share/svnworkbench/right-menu/Kylin-V10/1-安装-Kylin-V10-Caja右键菜单.sh
# 未传路径时自动查找已安装的 svnworkbench、工程 target、dist 里的 AppImage。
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
CAJA_SCRIPTS_DIR="${HOME}/.config/caja/scripts"
MENU_SCRIPT="${CAJA_SCRIPTS_DIR}/使用SVNWorkBench打开"

if ! have caja; then
    die "未检测到 caja，本脚本仅适用于 Kylin V10 / MATE 桌面。
      UOS / deepin 请使用 right-menu/UOS/ 下的脚本；
      Kylin V10 SP1（Peony）请使用 right-menu/Kylin-V10-SP1/ 下的脚本。"
fi

resolve_app() {
    local explicit="${1:-}"
    local candidate dir parent level

    APP_PATH=""
    if [ -n "$explicit" ]; then
        APP_PATH="$explicit"
    elif [ -n "${SVNWB_BIN:-}" ]; then
        APP_PATH="$SVNWB_BIN"
    else
        if have svnworkbench; then
            APP_PATH=$(command -v svnworkbench)
        fi
        if [ -z "$APP_PATH" ]; then
            for candidate in /usr/bin/svnworkbench /usr/local/bin/svnworkbench; do
                if [ -f "$candidate" ]; then
                    APP_PATH="$candidate"
                    break
                fi
            done
        fi
        if [ -z "$APP_PATH" ]; then
            dir="$SCRIPT_DIR"
            level=0
            while [ "$level" -le 5 ]; do
                for candidate in \
                    "$dir/svnworkbench" \
                    "$dir/target/release/svnworkbench" \
                    "$dir/target/debug/svnworkbench" \
                    "$dir/dist/svnworkbench"
                do
                    if [ -f "$candidate" ]; then
                        APP_PATH="$candidate"
                        break 2
                    fi
                done
                candidate=$(ls -1t "$dir"/SVNWorkBench-*.AppImage 2>/dev/null | head -n 1 || true)
                if [ -n "$candidate" ] && [ -f "$candidate" ]; then
                    APP_PATH="$candidate"
                    break
                fi
                parent=$(dirname "$dir")
                [ "$parent" = "$dir" ] && break
                dir="$parent"
                level=$((level + 1))
            done
        fi
    fi

    [ -n "$APP_PATH" ] || die "未找到 svnworkbench 程序。
      请在源码根目录执行本脚本、先构建/安装程序，或显式指定：
      bash $0 /path/to/svnworkbench"
    [ -f "$APP_PATH" ] || die "程序不存在：$APP_PATH"
    APP_PATH=$(cd "$(dirname "$APP_PATH")" && pwd)/$(basename "$APP_PATH")
    if [ ! -x "$APP_PATH" ]; then
        chmod +x "$APP_PATH" 2>/dev/null || die "无法给程序添加执行权限：$APP_PATH"
    fi
    [ -x "$APP_PATH" ] || die "程序不可执行：$APP_PATH"
}

resolve_app "${1:-}"
echo "程序路径: ${APP_PATH}"

mkdir -p "$CAJA_SCRIPTS_DIR" || die "无法创建 Caja 脚本目录 ${CAJA_SCRIPTS_DIR}"
[ -w "$CAJA_SCRIPTS_DIR" ] || die "Caja 脚本目录不可写：${CAJA_SCRIPTS_DIR}"

# 生成 Caja 菜单脚本：APP 用 printf %q 转义，路径含空格/引号也能执行。
{
    printf '#!/bin/bash\n'
    printf '# Caja 右键脚本：使用 SVNWorkBench 打开（由安装脚本生成）\n'
    printf 'APP=%q\n' "${APP_PATH}"
    cat <<'EOF'

SELECTED="${CAJA_SCRIPT_SELECTED_FILE_PATHS:-}"
if [ -z "$SELECTED" ]; then
    # 空白处右键：Caja 给出当前目录 URI（file:// 且百分号编码）。
    CURRENT_URI="${CAJA_SCRIPT_CURRENT_URI:-}"
    case "$CURRENT_URI" in
        file://*) ;;
        *) exit 0 ;;
    esac
    CURRENT_DIR="${CURRENT_URI#file://}"
    printf -v CURRENT_DIR '%b' "${CURRENT_DIR//%/\\x}"
    SELECTED="$CURRENT_DIR"
fi

# 多选时 Caja 用换行分隔；程序一次只打开一个工作副本，取第一个。
SELECTED="${SELECTED%%$'\n'*}"

if [ -d "$SELECTED" ]; then
    TARGET="$SELECTED"
elif [ -e "$SELECTED" ]; then
    # 选中普通文件：打开文件所在目录。
    TARGET="$(dirname -- "$SELECTED")"
else
    exit 0
fi

exec "$APP" "$TARGET"
EOF
} > "$MENU_SCRIPT" || die "写入 ${MENU_SCRIPT} 失败"
chmod 755 "$MENU_SCRIPT" 2>/dev/null || die "无法给 ${MENU_SCRIPT} 添加执行权限"

# 重启 Caja 让“脚本”菜单立即刷新（桌面会话通常会重新拉起）。
if have caja; then
    caja -q >/dev/null 2>&1 || killall caja >/dev/null 2>&1 || true
fi

echo "完成！菜单项：右键 -> 脚本 -> 使用SVNWorkBench打开"
echo "（选中文件时会打开该文件所在目录）"
echo "卸载命令：bash ${SCRIPT_DIR}/2-卸载-Kylin-V10-Caja右键菜单.sh"
