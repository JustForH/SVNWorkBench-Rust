# SVNWorkBench 文件管理器右键菜单脚本

在 Linux 桌面文件管理器中右键打开 SVNWorkBench（当前目录直接作为工作副本参数传入）：

| 桌面 / 文件管理器 | 菜单方式 | 脚本 |
| --- | --- | --- |
| UOS / deepin（dde-file-manager） | 系统级菜单扩展（右键文件夹 / 右键空白处） | `UOS/` |
| Kylin V10 / MATE（Caja） | 用户级脚本（右键 → 脚本） | `Kylin-V10/` |
| Kylin V10 SP1（Peony / UKUI） | 现场编译 Peony 原生 Qt5 插件 | `Kylin-V10-SP1/` |

三套方案互相独立，不要混用；安装/卸载脚本会检查对应的文件管理器命令。

## 快速使用

在源码根目录执行（需先构建过程序），或把 `scripts/right-menu/` 交给打包脚本复制到 `dist/right-menu/` 后执行：

```bash
# UOS / deepin（sudo 写入系统菜单扩展）
bash scripts/right-menu/UOS/1-安装-UOS文件管理器右键菜单.sh

# Kylin V10 / MATE Caja（只写当前用户目录，无需 sudo）
bash scripts/right-menu/Kylin-V10/1-安装-Kylin-V10-Caja右键菜单.sh

# Kylin V10 SP1 Peony（需先安装 qt5-qmake、qtbase5-dev、libpeony-dev 等）
bash scripts/right-menu/Kylin-V10-SP1/1-安装-Kylin-V10-SP1-Peony右键菜单.sh
```

卸载时执行同目录下的 `2-卸载-*.sh`。

## 程序路径解析

未显式传入程序路径时，依次查找：

1. `SVNWB_BIN` 环境变量；
2. `PATH` 中的 `svnworkbench` 与 `/usr/bin/svnworkbench`、`/usr/local/bin/svnworkbench`（`.deb` 安装后直接命中）；
3. 脚本所在目录及其上级目录中的 `svnworkbench`、`target/release/svnworkbench`、`target/debug/svnworkbench`、`dist/svnworkbench`；
4. 上级目录中较新的 `SVNWorkBench-*.AppImage`。

也可把路径作为第一个参数显式传入：

```bash
bash scripts/right-menu/UOS/1-安装-UOS文件管理器右键菜单.sh /path/to/SVNWorkBench-<version>-linux-x86_64.AppImage
```

## 行为说明

- 右键目录：打开该目录；
- 右键普通文件（Caja / Peony）：打开文件所在目录；
- 右键空白处：打开当前目录；
- 打开动作等价于在终端执行 `svnworkbench <目录>`；若目录不是 SVN 工作副本，程序会按现有逻辑提示“当前路径不是 SVN 工作副本”。

Peony 插件与目标机的 Qt / Peony 版本、CPU 架构强相关，因此安装脚本在目标机现场编译，不提供预编译 `.so`。`common.json` 的 `version` 必须与 `pkg-config --modversion peony` 完全一致（可用 `SVNWB_PEONY_VERSION` 覆盖）。
