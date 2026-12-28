# 本地补丁

基于 crates.io 发布的 `cpui 0.3.0`（Apache-2.0），仅包含向后兼容的界面补丁：

- `Dialog::w(width)`：为居中模态对话框指定宽度（逻辑像素）；未调用时保持上游 512px 默认值。
  `Ui::dialog` 内部新增可选 `width` 字段，`Dialog::children` 将宽度交给已有的 `dialog_panel`，
  面板仍受窗口宽度减边距的上限约束，滚动、遮罩、焦点与无障碍语义不变。
- 模态弹窗标题字号改用 `theme.font_size_heading`（原先为正文与标题字号的平均值），在放大正文后保持标题层级。
- `DropdownMenu::w(width)`：为下拉菜单指定宽度，未调用时保持按内容宽度且最小 192px 的行为；
  用于让仓库浏览「最近」下拉框从地址输入框左缘延伸到「最近」按钮右缘。
- `TextInput::text_color_range(range, color)`：为只读/可编辑文本框的指定字节范围指定前景色，
  用于查看内容弹窗的语法高亮；与 `highlight(range, color)` 的背景高亮叠加，不改变选区、
  复制、滚动、输入法、无障碍语义与现有默认颜色。密码框与占位符不绘制前景色范围。
- `Canvas::no_focus_ring()`：键盘聚焦时不绘制主题焦点环，用于自绘光标的终端提示符行；
  未调用时保持上游行为，焦点、按键与输入法语义不变。
- 多行文本选区背景高度覆盖整行 `advance`（`paint.rs` 的 `Content::Text` / `Content::Input`
  与 `rich.rs` 的 `Content::Rich`），并裁剪到节点内容区域，修复行高大于字形高度时多行选区
  之间出现空白条纹的问题；不改变文本布局、选区模型、复制与无障碍语义。
