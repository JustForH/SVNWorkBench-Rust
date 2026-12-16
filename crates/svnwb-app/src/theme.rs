//! 把 `svnwb-core` 的语义色板映射为 CPUI 的 `Theme` 令牌。
//!
//! 目标观感：扁平、1px 细边框、强调色只用于主操作/选中/焦点、无立体浮雕；
//! 同时保留 Winc 式的克制圆角、宽松行高与清晰的层级。

use cpui::{Color, Theme};
use svnwb_core::theme::{Palette, Rgb};

/// `Rgb` → CPUI `Color`。
pub fn color(rgb: Rgb) -> Color {
    Color::hex(rgb.hex_u32())
}

fn alpha(rgb: Rgb, value: f32) -> Color {
    color(rgb).alpha(value)
}

fn tilt(rgb: Rgb, dark: bool, amount: f64) -> Rgb {
    let target = if dark {
        Rgb::new(255, 255, 255)
    } else {
        Rgb::new(0, 0, 0)
    };
    rgb.mix(target, amount)
}

/// 由色板生成一套 CPUI 主题。浅色/深色皮肤都同时填入明暗两个槽位，锁定外观，
/// 避免系统明暗切换把皮肤换掉。
pub fn cpui_theme(palette: &Palette) -> Theme {
    let dark = palette.dark;
    let base = if dark { Theme::dark() } else { Theme::light() };
    let danger = palette.tree.deleted;
    let danger_hover = tilt(danger, dark, 0.10);
    let danger_active = tilt(danger, dark, 0.18);
    let success = palette.tree.added;
    let warning = palette.tree.conflicted;

    Theme {
        background: color(palette.app_bg),
        foreground: color(palette.text),
        surface: color(palette.surface),
        muted: color(palette.head_bg),
        muted_foreground: color(palette.muted),
        border: color(palette.border),
        border_strong: color(palette.border.mix(palette.muted, 0.45)),
        accent: color(palette.accent),
        accent_hover: color(palette.accent_hover),
        accent_active: color(tilt(palette.accent_hover, dark, 0.12)),
        accent_foreground: color(palette.on_accent),
        secondary: color(palette.hover_bg),
        secondary_foreground: color(palette.text),
        danger: color(danger),
        danger_hover: color(danger_hover),
        danger_active: color(danger_active),
        danger_foreground: color(danger.readable_on()),
        success: color(success),
        success_foreground: color(success.readable_on()),
        warning: color(warning),
        warning_foreground: color(warning.readable_on()),
        ring: alpha(palette.accent, 0.38),
        shadow: alpha(Rgb::new(0, 0, 0), if dark { 0.35 } else { 0.08 }),
        scrim: alpha(Rgb::new(0, 0, 0), if dark { 0.55 } else { 0.30 }),
        tooltip: color(if dark { palette.surface } else { palette.text }),
        tooltip_foreground: color(if dark { palette.text } else { palette.surface }),
        selection: alpha(palette.accent, 0.24),
        font_size: 14.0,
        font_size_sm: 12.0,
        font_size_heading: 17.0,
        font_size_title: 22.0,
        radius_sm: 2.0,
        radius: 3.0,
        radius_lg: 6.0,
        control_height_sm: 28.0,
        control_height: 32.0,
        control_height_lg: 40.0,
        row_height: 32.0,
        spacing: 8.0,
        // 主题切换要求“立即生效、不重建控件”：关闭全局过渡。
        // 这同时规避 CPUI 0.3.0 在主题淡入未结束时再次打开下拉菜单的交互问题。
        motion: 0.0,
        disabled_opacity: 0.5,
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use svnwb_core::theme::palette_for;

    #[test]
    fn clear_sky_maps_to_flat_light_tokens() {
        let p = palette_for("晴空");
        let t = cpui_theme(&p);
        assert!(!t.is_dark());
        assert_eq!(t.background, color(p.app_bg));
        assert_eq!(t.surface, color(p.surface));
        assert_eq!(t.accent, color(p.accent));
        assert_eq!(t.border, color(p.border));
        assert_eq!(t.control_height, 32.0);
        assert!(t.radius <= 3.0);
        assert_eq!(t.motion, 0.0, "主题切换必须立即生效");
    }

    #[test]
    fn dark_skin_maps_to_dark_theme() {
        let t = cpui_theme(&palette_for("深空"));
        assert!(t.is_dark());
        assert_eq!(t.background, Color::hex(0x1c1c1e));
    }
}
