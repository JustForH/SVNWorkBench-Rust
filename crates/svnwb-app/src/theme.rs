//! 把 `svnwb-core` 的语义色板映射为 CPUI 的 `Theme` 令牌。
//!
//! 视觉风格：窗框（frame）上放置圆角卡片，细分割线，克制的强调色，
//! 主按钮用 accent_fill，链接/图标用更亮的 accent，语义状态色保持一致。

use cpui::{Color, Theme};
use svnwb_core::theme::{Palette, Rgb, ensure_contrast};

use crate::syntax::TokenKind;

/// `Rgb` → CPUI `Color`。
pub fn color(rgb: Rgb) -> Color {
    Color::hex(rgb.hex_u32())
}

fn alpha(rgb: Rgb, value: f32) -> Color {
    color(rgb).alpha(value)
}

fn mix_ink(rgb: Rgb, dark: bool, amount: f64) -> Rgb {
    let ink = if dark {
        Rgb::new(255, 255, 255)
    } else {
        Rgb::new(0, 0, 0)
    };
    rgb.mix(ink, amount)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyntaxColors {
    pub comment: Color,
    pub keyword: Color,
    pub ty: Color,
    pub string: Color,
    pub number: Color,
    pub constant: Color,
    pub function: Color,
    pub macro_color: Color,
    pub property: Color,
    pub tag: Color,
}

impl SyntaxColors {
    pub fn for_token(&self, kind: TokenKind) -> Color {
        match kind {
            TokenKind::Comment => self.comment,
            TokenKind::Keyword => self.keyword,
            TokenKind::Type => self.ty,
            TokenKind::String => self.string,
            TokenKind::Number => self.number,
            TokenKind::Constant => self.constant,
            TokenKind::Function => self.function,
            TokenKind::Macro => self.macro_color,
            TokenKind::Property => self.property,
            TokenKind::Tag => self.tag,
        }
    }
}

/// 由主题色板派生语法高亮前景色；在弹窗文本底色 `popup_bg` 上保持可读。
pub fn syntax_colors(palette: &Palette) -> SyntaxColors {
    let bg = palette.popup_bg;
    let readable = |rgb: Rgb| ensure_contrast(rgb, bg, 4.5);
    SyntaxColors {
        comment: color(ensure_contrast(palette.muted, bg, 4.0)),
        keyword: color(readable(palette.accent)),
        ty: color(readable(palette.warning.mix(palette.error, 0.22))),
        string: color(readable(palette.success)),
        number: color(readable(palette.warning)),
        constant: color(readable(palette.warning.mix(palette.error, 0.45))),
        function: color(readable(palette.success.mix(palette.accent, 0.35))),
        macro_color: color(readable(palette.error.mix(palette.warning, 0.20))),
        property: color(readable(palette.accent.mix(palette.success, 0.35))),
        tag: color(readable(palette.error)),
    }
}

/// 由语义色板生成一套 CPUI 主题。
///
/// 布局令牌约定：`spacing`（8）与 `row_height`（34）是全界面间距/行高的
/// 基准，调用处以简单偏移派生具体数值（如 `spacing + 2.0`、`row_height - 4.0`），
/// 不再写死字面量。以后调整疏密只改这里的基准值，派生处随之变化；
/// 0–5 的微间距不随密度缩放，仍为字面量。
pub fn cpui_theme(palette: &Palette) -> Theme {
    let dark = palette.dark;
    let danger = palette.error;
    let danger_hover = mix_ink(danger, dark, 0.10);
    let danger_active = mix_ink(danger, dark, 0.18);
    let success = palette.success;
    let warning = palette.warning;
    let secondary = mix_ink(palette.card_bg, dark, 0.08);

    Theme {
        background: color(palette.frame_bg),
        foreground: color(palette.text),
        // CPUI 的浮层（对话框/菜单/输入框）使用 surface：取浮层底色。
        surface: color(palette.popup_bg),
        muted: color(palette.head_bg),
        muted_foreground: color(palette.muted),
        border: color(palette.border),
        border_strong: color(palette.border_strong),
        accent: color(palette.accent_fill),
        accent_hover: color(palette.accent_fill_hover),
        accent_active: color(palette.accent_fill_active),
        accent_foreground: color(palette.on_accent),
        secondary: color(secondary),
        secondary_foreground: color(palette.text),
        danger: color(danger),
        danger_hover: color(danger_hover),
        danger_active: color(danger_active),
        danger_foreground: color(danger.readable_on()),
        success: color(success),
        success_foreground: color(success.readable_on()),
        warning: color(warning),
        warning_foreground: color(warning.readable_on()),
        ring: color(palette.accent_fill).alpha(0.32),
        shadow: alpha(Rgb::new(0, 0, 0), if dark { 0.45 } else { 0.12 }),
        scrim: alpha(Rgb::new(0, 0, 0), if dark { 0.46 } else { 0.28 }),
        tooltip: color(if dark { palette.popup_bg } else { palette.text }),
        tooltip_foreground: color(if dark { palette.text } else { palette.popup_bg }),
        selection: color(palette.selection),
        font_size: 15.0,
        font_size_sm: 13.0,
        font_size_heading: 18.0,
        font_size_title: 23.0,
        radius_sm: 4.0,
        radius: 6.0,
        radius_lg: 12.0,
        control_height_sm: 28.0,
        control_height: 32.0,
        control_height_lg: 38.0,
        row_height: 34.0,
        spacing: 8.0,
        // 轻量过渡：菜单、弹窗、悬停平滑但不过度。
        motion: 0.12,
        disabled_opacity: 0.46,
        ..if dark { Theme::dark() } else { Theme::light() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use svnwb_core::theme::palette_for;

    #[test]
    fn day_theme_maps_to_light_tokens() {
        let p = palette_for("晴昼");
        let t = cpui_theme(&p);
        assert!(!t.is_dark());
        assert_eq!(t.background, color(p.frame_bg));
        assert_eq!(t.foreground, color(p.text));
        assert_eq!(t.surface, color(p.popup_bg));
        assert_eq!(t.accent, color(p.accent_fill));
        assert_eq!(t.radius, 6.0);
        assert_eq!(t.radius_lg, 12.0);
        assert!(t.motion > 0.0);
    }

    #[test]
    fn layout_tokens_match_legacy_hardcoded_values() {
        // 调用处以令牌偏移派生的数值必须与收敛前的硬编码完全相等；
        // 若有意调整疏密，同步更新这里的期望值。
        for name in ["晴昼", "宣纸", "夜航", "远山"] {
            let t = cpui_theme(&palette_for(name));
            assert_eq!(t.spacing, 8.0, "{name}");
            assert_eq!(t.spacing - 2.0, 6.0, "{name}");
            assert_eq!(t.spacing + 2.0, 10.0, "{name}");
            assert_eq!(t.spacing + 4.0, 12.0, "{name}");
            assert_eq!(t.spacing + 6.0, 14.0, "{name}");
            assert_eq!(t.row_height, 34.0, "{name}");
            assert_eq!(t.row_height - 10.0, 24.0, "{name}");
            assert_eq!(t.row_height - 6.0, 28.0, "{name}");
            assert_eq!(t.row_height - 4.0, 30.0, "{name}");
            assert_eq!(t.row_height - 2.0, 32.0, "{name}");
            assert_eq!(t.row_height + 4.0, 38.0, "{name}");
            assert_eq!(t.control_height_sm, 28.0, "{name}");
        }
    }

    #[test]
    fn night_theme_maps_to_dark_tokens() {
        let p = palette_for("夜航");
        let t = cpui_theme(&p);
        assert!(t.is_dark());
        assert_eq!(t.background, Color::hex(0x15171c));
        assert_eq!(t.surface, Color::hex(0x23272e));
    }

    #[test]
    fn syntax_colors_are_readable_and_distinct_for_all_themes() {
        let kinds = [
            TokenKind::Comment,
            TokenKind::Keyword,
            TokenKind::Type,
            TokenKind::String,
            TokenKind::Number,
            TokenKind::Constant,
            TokenKind::Function,
            TokenKind::Macro,
            TokenKind::Property,
            TokenKind::Tag,
        ];
        let to_rgb = |color: Color| {
            Rgb::new(
                (color.r * 255.0).round() as u8,
                (color.g * 255.0).round() as u8,
                (color.b * 255.0).round() as u8,
            )
        };
        for name in ["晴昼", "宣纸", "夜航", "远山"] {
            let palette = palette_for(name);
            let syntax = syntax_colors(&palette);
            for kind in kinds {
                let ink = syntax.for_token(kind);
                assert_eq!(ink.a, 1.0);
                assert!(
                    svnwb_core::theme::contrast_ratio(to_rgb(ink), palette.popup_bg) >= 4.0,
                    "{name} {kind:?} 对比度不足"
                );
            }
            assert_ne!(syntax.keyword, syntax.string);
            assert_ne!(syntax.keyword, syntax.ty);
            assert_ne!(syntax.string, syntax.number);
            assert_ne!(syntax.function, syntax.property);
        }
    }
}
