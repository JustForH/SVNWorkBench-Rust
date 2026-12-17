//! 把 `svnwb-core` 的 Winc 色板映射为 CPUI 的 `Theme` 令牌。
//!
//! 视觉对齐 Winc：窗框（frame）上放置圆角卡片，细分割线，克制的强调色，
//! 主按钮用 accent_fill，链接/图标用更亮的 accent，语义状态色保持一致。

use cpui::{Color, Theme};
use svnwb_core::theme::{Palette, Rgb};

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

/// 由 Winc 色板生成一套 CPUI 主题。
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
        // CPUI 的浮层（对话框/菜单/输入框）使用 surface：取 Winc popup 底色。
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
        font_size: 13.5,
        font_size_sm: 12.0,
        font_size_heading: 16.0,
        font_size_title: 21.0,
        radius_sm: 4.0,
        radius: 6.0,
        radius_lg: 12.0,
        control_height_sm: 26.0,
        control_height: 30.0,
        control_height_lg: 36.0,
        row_height: 32.0,
        spacing: 8.0,
        // Winc 式轻量过渡：菜单、弹窗、悬停平滑但不过度。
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
    fn winc_day_maps_to_light_tokens() {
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
    fn winc_night_maps_to_dark_tokens() {
        let p = palette_for("夜航");
        let t = cpui_theme(&p);
        assert!(t.is_dark());
        assert_eq!(t.background, Color::hex(0x15171c));
        assert_eq!(t.surface, Color::hex(0x23272e));
    }
}
