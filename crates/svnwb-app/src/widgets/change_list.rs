//! 改动列表自绘控件：虚拟列表 + 状态着色 + 独立勾选框命中区。
//!
//! 状态机在 `svnwb_core::change_list`；这里只负责绘制和把一次点击/悬停/右键翻译成
//! [`ChangeListFrame`]，由应用层应用到状态机。

use crate::icons::status_icon;
use cpui::accesskit::Role;
use cpui::{Font, FontWeight, IconName, Rect, Response, Sizing, Ui};
use svnwb_core::change_list::{ChangeListState, Modifiers};
use svnwb_core::status::{ChangeEntry, status_visual};
use svnwb_core::theme::{Palette, Rgb};

// 单行高度由主题令牌派生：`theme.row_height + 4.0`（当前 38），见 `show`。
/// 勾选框热区宽度：从行左缘 0 到这个宽度内都算点中勾选框。
pub const CHECK_ZONE_WIDTH: f32 = 46.0;
/// 状态列起始 x。
pub const STATUS_X: f32 = 48.0;
/// 状态列宽度。
pub const STATUS_WIDTH: f32 = 136.0;
/// 修订列起始 x。
pub const REV_X: f32 = STATUS_X + STATUS_WIDTH;
/// 修订列宽度。
pub const REV_WIDTH: f32 = 74.0;
/// 路径列起始 x。
pub const PATH_X: f32 = REV_X + REV_WIDTH;

const CHECK_BOX: f32 = 16.0;
const CHECK_X: f32 = 16.0;

/// 一次正文点击的类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowClick {
    Body(Modifiers),
    Checkbox,
}

/// 本帧绘制后产生的交互结果（由应用层应用到状态机）。
#[derive(Debug, Clone)]
pub struct ChangeListFrame {
    /// 整个列表的响应（供 `scroll_to_row` 等使用）。
    pub list_response: Response,
    /// 当前悬停行。
    pub hovered: Option<usize>,
    /// 主键点击行：正文或勾选框。
    pub clicked: Option<(usize, RowClick)>,
    /// 双击正文行。
    pub double_clicked: Option<usize>,
    /// 右键点击行及其响应（用于挂载上下文菜单）。
    pub secondary: Option<(usize, Response)>,
    /// 当前挂载上下文菜单那一行的本帧最新响应（不含过期的右键状态）。
    pub context_response: Option<Response>,
}

fn fit_text(p: &cpui::Painter<'_>, font: Font, text: &str, max_width: f32) -> String {
    if max_width <= 0.0 || p.measure(font, text) <= max_width {
        return text.to_owned();
    }
    let ellipsis = '…';
    if p.measure(font, "…") > max_width {
        return String::new();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let mut candidate = out.clone();
        candidate.push(ch);
        candidate.push(ellipsis);
        if p.measure(font, &candidate) > max_width {
            break;
        }
        out.push(ch);
    }
    out.push(ellipsis);
    out
}

fn draw_checkbox(
    p: &mut cpui::Painter<'_>,
    checked: bool,
    palette: &Palette,
    row_bg: Rgb,
    row_height: f32,
) {
    let x = CHECK_X;
    let y = (row_height - CHECK_BOX) / 2.0;
    let box_rect = Rect::new(x, y, CHECK_BOX, CHECK_BOX);
    let bg = cpui::Color::hex(row_bg.hex_u32());

    if checked {
        let fg = cpui::Color::hex(palette.accent_fill.hex_u32());
        p.rounded(box_rect, 4.0, fg);
        let tick = cpui::Color::hex(palette.on_accent.hex_u32());
        p.line((x + 3.8, y + 8.2), (x + 6.8, y + 11.2), 2.0, tick);
        p.line((x + 6.8, y + 11.2), (x + 12.2, y + 4.8), 2.0, tick);
    } else {
        let border = cpui::Color::hex(palette.border_strong.hex_u32());
        p.rounded(box_rect, 4.0, border);
        p.rounded(
            Rect::new(x + 1.2, y + 1.2, CHECK_BOX - 2.4, CHECK_BOX - 2.4),
            3.0,
            bg,
        );
    }
}

fn draw_row(
    p: &mut cpui::Painter<'_>,
    palette: &Palette,
    entry: &ChangeEntry,
    selected: bool,
    hovered: bool,
    checked: bool,
) {
    let (w, h) = p.size();
    let visual = status_visual(entry.status, palette);
    let row_bg = if selected {
        palette.up_cur_bg
    } else if hovered {
        palette.hover_bg
    } else {
        palette.card_bg
    };
    if selected || hovered {
        let bg = cpui::Color::hex(row_bg.hex_u32());
        p.rounded(Rect::new(4.0, 2.0, w - 8.0, h - 4.0), 6.0, bg);
    }

    draw_checkbox(p, checked, palette, row_bg, h);
    // 文字基线偏移随行高派生（行高 38 时分别为 9 / 10）。
    let text_y = (h - 20.0) / 2.0;
    let rev_y = (h - 18.0) / 2.0;

    let status_font = Font::ui(15.0).weight(FontWeight::MEDIUM);
    let rev_font = Font::mono(13.5);
    let path_font = Font::mono(14.0);
    let fg = cpui::Color::hex(visual.foreground.hex_u32());
    let muted = cpui::Color::hex(palette.muted.hex_u32());
    let text = cpui::Color::hex(palette.text.hex_u32());
    let dim = cpui::Color::hex(palette.dim.hex_u32());

    // 状态图标（线性图标）+ 短标签
    let icon_rect = Rect::new(STATUS_X + 2.0, (h - 16.0) / 2.0, 16.0, 16.0);
    p.icon(status_icon(entry.status), icon_rect, fg);
    let short = entry
        .status
        .label()
        .split_once(' ')
        .map_or(entry.status.label(), |(_, label)| label);
    p.text(status_font, (STATUS_X + 23.0, text_y), short, fg);
    if entry.is_locked() {
        let lock_color = cpui::Color::hex(palette.warning.hex_u32());
        p.icon(
            IconName::Lock,
            Rect::new(STATUS_X + STATUS_WIDTH - 20.0, (h - 15.0) / 2.0, 15.0, 15.0),
            lock_color,
        );
    }

    p.text(
        rev_font,
        (REV_X, rev_y),
        entry.revision_label(),
        if selected { text } else { dim },
    );

    if w > PATH_X + 40.0 {
        let name = entry.path.rsplit('/').next().unwrap_or(&entry.path);
        let icon_name = crate::icons::file_icon(name, false);
        let icon_color = muted;
        p.icon(
            icon_name,
            Rect::new(PATH_X, (h - 16.0) / 2.0, 16.0, 16.0),
            icon_color,
        );
        let label = fit_text(p, path_font, &entry.path, w - PATH_X - 32.0);
        let path_color = if matches!(entry.status, svnwb_core::status::ItemStatus::Ignored) {
            muted
        } else {
            text
        };
        p.text(path_font, (PATH_X + 22.0, text_y - 0.5), label, path_color);
    }
}

/// 绘制改动列表；调用方在返回后把交互结果应用到 [`ChangeListState`]。
///
/// `context_row` 是当前挂着上下文菜单的行；每帧把该行的最新响应放入
/// [`ChangeListFrame::context_response`]，供菜单在后续帧继续声明。
pub fn show(
    ui: &mut Ui<'_>,
    state: &ChangeListState,
    palette: &Palette,
    context_row: Option<usize>,
) -> ChangeListFrame {
    let mut hovered = None;
    let mut clicked = None;
    let mut double_clicked = None;
    let mut secondary = None;
    let mut context_response = None;
    let pointer = ui.pointer();
    let command = ui.input().command;
    let shift = ui.input().shift;
    let row_height = ui.theme().row_height + 4.0;
    let selection = state.selection();
    let checked = state.checked();
    let items = state.items();

    let list_response = ui
        .list(items.len())
        .row_height(row_height)
        .fill()
        .show(|ui, row| {
            let entry = &items[row];
            let selected = selection.contains(&row);
            let is_checked = checked.contains(&row);
            let description = match (is_checked, entry.lock_summary()) {
                (true, Some(lock)) => format!("已勾选 · {lock}"),
                (false, Some(lock)) => format!("未勾选 · {lock}"),
                (true, None) => "已勾选".to_owned(),
                (false, None) => "未勾选".to_owned(),
            };
            let response = ui
                .canvas(Sizing::FILL, row_height)
                .aria_role(Role::ListItem)
                .aria_label(format_args!(
                    "{} · {} · {}",
                    entry.status.label(),
                    entry.revision_label(),
                    entry.path
                ))
                .aria_description(description)
                .paint(|p| {
                    let hovered = p.response().hovered();
                    draw_row(p, palette, entry, selected, hovered, is_checked)
                });

            if context_row == Some(row) {
                context_response = Some(response);
            }
            if response.hovered() {
                hovered = Some(row);
            }
            if response.secondary_clicked() {
                secondary = Some((row, response));
            } else if response.clicked() {
                let relative_x = pointer.map(|(x, _)| x - response.rect().x);
                let checkbox_hit = relative_x.is_some_and(|x| (0.0..CHECK_ZONE_WIDTH).contains(&x));
                if checkbox_hit {
                    clicked = Some((row, RowClick::Checkbox));
                } else if response.clicks() >= 2 {
                    double_clicked = Some(row);
                } else {
                    clicked = Some((
                        row,
                        RowClick::Body(Modifiers {
                            ctrl: ui.input().command || command,
                            shift: ui.input().shift || shift,
                        }),
                    ));
                }
            }
        });

    ChangeListFrame {
        list_response,
        hovered,
        clicked,
        double_clicked,
        secondary,
        context_response,
    }
}
