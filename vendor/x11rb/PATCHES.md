# 本地补丁

基于 crates.io 发布的 `x11rb 0.13.2`（MIT/Apache-2.0），仅包含一项旧系统兼容补丁：

- `src/xcb_ffi/raw_ffi/ffi.rs`：`dl-libxcb` 模式加载 `libxcb.so.1` 时，把
  `xcb_send_request_with_fds64`（libxcb 1.13 才提供，Kylin V10 为 1.11.1）改为可选符号；
  缺失时使用回退实现：逐个调用 libxcb 1.11 已有的 `xcb_send_fd` 把 FD 排入下一次请求，
  再调用 `xcb_send_request64` 发送。用于 softbuffer 在旧版 libxcb 下仍能走 MIT-SHM
  的 `shm_attach_fd` 共享内存路径。
