# 本地补丁

基于 crates.io 发布的 `cpui-render 0.3.0`（Apache-2.0），仅包含一项系统兼容补丁：

- `present/wayland.rs` 的 `create_shm_file` 从调用 glibc 2.27 才提供的 `memfd_create`
  包装函数改为直接调用 `SYS_memfd_create` 系统调用（内核 ≥ 3.17 即支持），使产物可在
  glibc 2.23（如 Kylin V10）环境链接并运行，行为与参数（`MFD_CLOEXEC | MFD_ALLOW_SEALING`
  与后续 `F_ADD_SEALS`）保持不变。
