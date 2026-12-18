#!/bin/bash
# ============================================================
# 1-安装-UOS文件管理器右键菜单
# 仅适用于 UOS / deepin（使用 dde-file-manager）。
#
# 往系统菜单扩展目录写入两个 svnworkbench-open*.desktop，之后在文件
# 管理器里右键文件夹 / 右键空白处 ->“使用 SVNWorkBench 打开”即可启动
# 程序并打开对应目录（作为工作副本参数传入）。
#
# dde-file-manager 6.x 起 EmptyArea 不再展开 %F，因此拆成两个文件：
#   svnworkbench-open.desktop        X-DFM-MenuTypes=SingleDir，Exec 用 %F
#   svnworkbench-open-empty.desktop  X-DFM-MenuTypes=EmptyArea，Exec 用 %p
#
# 用法：
#   bash scripts/right-menu/UOS/1-安装-UOS文件管理器右键菜单.sh [程序路径]
#   bash dist/right-menu/UOS/1-安装-UOS文件管理器右键菜单.sh [程序路径]
#   bash /usr/share/svnworkbench/right-menu/UOS/1-安装-UOS文件管理器右键菜单.sh
# 未传路径时自动查找已安装的 svnworkbench、工程 target、dist 里的 AppImage。
# 写入 /usr/share 需要管理员权限（sudo）。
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

if ! have dde-file-manager; then
    die "未检测到 dde-file-manager，本脚本仅适用于 UOS / deepin。
      Kylin V10 / MATE（Caja）请使用 right-menu/Kylin-V10/ 下的脚本。"
fi
if [ "$(id -u)" -ne 0 ] && ! have sudo; then
    die "写入 ${DESK_DIR} 需要管理员权限，但未找到 sudo。请用 root 运行。"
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

# .desktop 的 Exec 路径加引号并转义反斜杠、双引号与百分号
APP_EXEC=${APP_PATH//\\/\\\\}
APP_EXEC=${APP_EXEC//\"/\\\"}
APP_EXEC=${APP_EXEC//%/%%}

run_root() {
    if [ "$(id -u)" -eq 0 ]; then
        "$@"
    else
        sudo "$@"
    fi
}

run_root mkdir -p "$DESK_DIR" || die "无法创建 ${DESK_DIR}"

write_root_file() {
    local file="$1"
    local content="$2"
    if [ "$(id -u)" -eq 0 ]; then
        printf '%s\n' "$content" > "$file"
    else
        printf '%s\n' "$content" | sudo tee "$file" >/dev/null
    fi
}

CONTENT_DIRECTORY=$(cat <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=使用 SVNWorkBench 打开
Name[zh_CN]=使用 SVNWorkBench 打开
X-Deepin-Vendor=user-custom
X-DFM-MenuTypes=SingleDir
Exec="${APP_EXEC}" %F
EOF
)
if ! write_root_file "$DESK_FILE" "$CONTENT_DIRECTORY"; then
    die "写入 ${DESK_FILE} 失败"
fi

# EmptyArea（右键空白处）：6.x 不展开 %F，必须用 %p 取当前目录。
# %p 是 dde-file-manager 的扩展字段码，desktop-file-validate 会报
# invalid field code，属预期行为，不要改成 %f/%F。
CONTENT_EMPTY=$(cat <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=使用 SVNWorkBench 打开
Name[zh_CN]=使用 SVNWorkBench 打开
X-Deepin-Vendor=user-custom
X-DFM-MenuTypes=EmptyArea
Exec="${APP_EXEC}" %p
EOF
)
if ! write_root_file "$DESK_FILE_EMPTY" "$CONTENT_EMPTY"; then
    die "写入 ${DESK_FILE_EMPTY} 失败"
fi

if have killall; then
    killall dde-file-manager >/dev/null 2>&1 || true
fi

echo "完成！已写入两个菜单项（右键文件夹 / 右键空白处），重启文件管理器后生效"
echo "卸载命令：bash ${SCRIPT_DIR}/2-卸载-UOS文件管理器右键菜单.sh"
