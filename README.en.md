# SVNWorkBench

**A TortoiseSVN-style Subversion desktop workbench for Linux — built for UOS, Kylin and deepin, with macOS and Windows builds too.**

SVNWorkBench is a native Subversion desktop workbench written in Rust with [CPUI](https://github.com/DEEIX-AI/cpui) (X11 and Wayland). Every SVN operation shells out to the system `svn` command line, so behavior matches the CLI exactly — no bundled protocol implementation.

![Working copy](docs/images/workspace-light.png)

## Download

Latest release: **v0.12.0**

- Linux x86_64 / ARM64: `.deb` and AppImage (built against a glibc 2.23 baseline, runs on Kylin V10 and UOS 20)
- macOS aarch64 / x86_64: `.app` zip (not verified on the author's own Mac — the author has no macOS device; a user has reported it runs, feedback welcome)
- Windows x86_64: zip

GitHub Releases: https://github.com/JustForH/SVNWorkBench-Rust/releases
Gitee mirror (faster in mainland China): https://gitee.com/JustFor_H/SVNWorkBench-Rust

Requirements: system `svn` and `curl` (`sudo apt install subversion curl`). On macOS, install Subversion e.g. via `brew install subversion`. On Windows, install TortoiseSVN (with command-line tools) or SlikSVN and make sure `svn.exe` is on `PATH`.

## Why

Our workplace moved to a domestic Linux distribution, but SVN stayed — and the comfortable GUI client was gone. The CLI works, but picking changes, reading diffs and browsing history are simply faster in a GUI. So this was built: a complete TortoiseSVN-style workflow on Linux, calling the system `svn` for everything.

## Features

- **Working copy**: changes grouped by status, checkbox-select then add/commit/revert/delete/update in batch; commit-message history and focus-expanding multi-line commit box; quick working-copy switching with aliases; file lock/unlock
- **Repository browser**: lazy-loaded directory tree synced with the entry list, keyboard navigation, search and sorting, checkout/export, sparse checkout by depth; credential prompt with retry on auth failure
- **Diff**: standalone non-modal side-by-side diff with character/word-level inline highlighting, jump between changes, cross-line selection copy — no external meld needed
- **Built-in SVN terminal**: type svn subcommands directly, with completion and history; expandable to fill the workspace, so rare commands don't force a context switch
- **History**: revision list, changed files, whole-revision and per-file diff, reverse-merge to undo a revision
- **TortoiseSVN-style workflow**: update to revision, cleanup, conflict resolution (five strategies), switch/relocate, create branch/tag
- **File-manager context menus**: UOS/deepin file manager, Kylin Caja, and Kylin SP1 Peony
- **Interface**: four built-in light/dark themes plus custom JSON themes, Ctrl+K command palette, collapsible sidebars, X11 and Wayland

![Repository browser](docs/images/repository-browser.png)

![Diff](docs/images/diff-dialog.png)

## License

MIT

---

If SVNWorkBench saves you time, a star helps other people stuck on the same problem find it.
