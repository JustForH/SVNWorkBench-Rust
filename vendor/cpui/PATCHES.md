# 本地补丁

基于 crates.io 发布的 `cpui 0.3.0`（Apache-2.0），仅包含两项向后兼容的界面补丁：

- `Dialog::w(width)`：为居中模态对话框指定宽度（逻辑像素）；未调用时保持上游 512px 默认值。
  `Ui::dialog` 内部新增可选 `width` 字段，`Dialog::children` 将宽度交给已有的 `dialog_panel`，
  面板仍受窗口宽度减边距的上限约束，滚动、遮罩、焦点与无障碍语义不变。
- 模态弹窗标题字号改用 `theme.font_size_heading`（原先为正文与标题字号的平均值），在放大正文后保持标题层级。
