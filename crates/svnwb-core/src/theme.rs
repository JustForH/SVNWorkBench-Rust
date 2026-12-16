//! 主题库、派生色板与对比度计算。
//!
//! 10 套内置皮肤与原 SVNWorkBench 保持同一份色值和同一套派生算法；JSON 自定义主题
//! 使用同样的 8 个基础键，经 [`palette_for_spec`] 得到一整套语义色。

use std::fmt;

/// 8 位 RGB 颜色（不透明）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    /// 由三个通道构造颜色。
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// 解析 `#RRGGBB` 或 `#RGB`（`#` 可省略）。
    pub fn from_hex(value: &str) -> Option<Self> {
        let s = value.trim().strip_prefix('#').unwrap_or(value.trim());
        let expanded;
        let s = if s.len() == 3 {
            expanded = s.chars().flat_map(|c| [c, c]).collect::<String>();
            expanded.as_str()
        } else {
            s
        };
        if s.len() != 6 || !s.is_ascii() {
            return None;
        }
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    /// 小写 `#rrggbb` 文本。
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// 0xRRGGBB 数值形式（供 CPUI 的 `Color::hex` 使用）。
    pub const fn hex_u32(self) -> u32 {
        (self.r as u32) << 16 | (self.g as u32) << 8 | self.b as u32
    }

    /// 把 `self` 按 `amount`（0~1）混向 `other`。
    pub fn mix(self, other: Self, amount: f64) -> Self {
        let a = amount.clamp(0.0, 1.0);
        let mix = |x: u8, y: u8| py_round(f64::from(x) + (f64::from(y) - f64::from(x)) * a);
        Self {
            r: mix(self.r, other.r),
            g: mix(self.g, other.g),
            b: mix(self.b, other.b),
        }
    }

    /// 在浅色/深色底上挑一个可读的前景色：优先白字，白字对比度不足 2.8 时用深色字。
    pub fn readable_on(self) -> Self {
        if contrast_ratio(WHITE, self) >= 2.8 {
            WHITE
        } else {
            Rgb::new(0x11, 0x11, 0x11)
        }
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

const WHITE: Rgb = Rgb::new(255, 255, 255);
const BLACK: Rgb = Rgb::new(0, 0, 0);

/// 与 Python `round()` 对齐：恰好 .5 时取偶数。
fn py_round(value: f64) -> u8 {
    let floor = value.floor();
    let frac = value - floor;
    let rounded = if (frac - 0.5).abs() < 1e-9 {
        let i = floor as i64;
        if i % 2 == 0 { i } else { i + 1 }
    } else {
        value.round() as i64
    };
    rounded.clamp(0, 255) as u8
}

fn channel_luminance(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// 相对亮度（WCAG 2.x）。
pub fn luminance(color: Rgb) -> f64 {
    0.2126 * channel_luminance(color.r)
        + 0.7152 * channel_luminance(color.g)
        + 0.0722 * channel_luminance(color.b)
}

/// 两色对比度（1.0 ~ 21.0）。
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let (mut l1, mut l2) = (luminance(a), luminance(b));
    if l1 < l2 {
        std::mem::swap(&mut l1, &mut l2);
    }
    (l1 + 0.05) / (l2 + 0.05)
}

/// 亮度低于 0.45 视为深色。
pub fn is_dark(color: Rgb) -> bool {
    luminance(color) < 0.45
}

/// 保证 `color` 在 `bg` 上至少达到 `minimum` 对比度；不够就朝黑/白方向调。
pub fn ensure_contrast(color: Rgb, bg: Rgb, minimum: f64) -> Rgb {
    if contrast_ratio(color, bg) >= minimum {
        return color;
    }
    let target = if is_dark(bg) { WHITE } else { BLACK };
    for step in 1..=10 {
        let candidate = color.mix(target, f64::from(step) / 10.0);
        if contrast_ratio(candidate, bg) >= minimum {
            return candidate;
        }
    }
    target
}

fn tint_for_text(panel: Rgb, accent: Rgb, text: Rgb, amount: f64, minimum: f64) -> Rgb {
    for step in (1..=10).rev() {
        let candidate = panel.mix(accent, amount * f64::from(step) / 10.0);
        if contrast_ratio(candidate, text) >= minimum {
            return candidate;
        }
    }
    panel
}

/// 一套主题的 8 个基础键（内置皮肤与 JSON 自定义主题共用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeSpec {
    pub name: String,
    pub bg: Rgb,
    pub panel: Rgb,
    pub primary: Rgb,
    pub primary_active: Rgb,
    pub accent: Rgb,
    pub text: Rgb,
    pub text_dim: Rgb,
    pub border: Rgb,
}

/// 内置皮肤（8 个基础键的原始文本）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinTheme {
    pub name: &'static str,
    pub bg: &'static str,
    pub panel: &'static str,
    pub primary: &'static str,
    pub primary_active: &'static str,
    pub accent: &'static str,
    pub text: &'static str,
    pub text_dim: &'static str,
    pub border: &'static str,
}

impl BuiltinTheme {
    fn color(value: &str) -> Rgb {
        Rgb::from_hex(value).unwrap_or_default()
    }

    /// 转成统一的 [`ThemeSpec`]。
    pub fn spec(&self) -> ThemeSpec {
        ThemeSpec {
            name: self.name.to_owned(),
            bg: Self::color(self.bg),
            panel: Self::color(self.panel),
            primary: Self::color(self.primary),
            primary_active: Self::color(self.primary_active),
            accent: Self::color(self.accent),
            text: Self::color(self.text),
            text_dim: Self::color(self.text_dim),
            border: Self::color(self.border),
        }
    }
}

/// 默认皮肤名。
pub const THEME_DEFAULT: &str = "晴空";

/// 固定顺序（菜单与测试依赖它，不随 HashMap 顺序变化）。
pub const THEME_ORDER: [&str; 10] = [
    "青野", "晴空", "深空", "暖阳", "素纸", "极光", "原木", "青竹", "雾灰", "暗金",
];

/// 10 套内置皮肤，色值与原 SVNWorkBench 完全一致。
pub const BUILTIN_THEMES: [BuiltinTheme; 10] = [
    BuiltinTheme {
        name: "青野",
        bg: "#EDEDED",
        panel: "#F7F7F7",
        primary: "#07C160",
        primary_active: "#06AD56",
        accent: "#10AEFF",
        text: "#191919",
        text_dim: "#888888",
        border: "#D6D6D6",
    },
    BuiltinTheme {
        name: "晴空",
        bg: "#F2F6FA",
        panel: "#FFFFFF",
        primary: "#0099FF",
        primary_active: "#0088E6",
        accent: "#12B7F5",
        text: "#000000",
        text_dim: "#666666",
        border: "#D6E4F0",
    },
    BuiltinTheme {
        name: "深空",
        bg: "#1C1C1E",
        panel: "#2C2C2E",
        primary: "#5E5CE6",
        primary_active: "#4B49CC",
        accent: "#32D74B",
        text: "#F2F2F7",
        text_dim: "#8E8E93",
        border: "#38383A",
    },
    BuiltinTheme {
        name: "暖阳",
        bg: "#FDF6E3",
        panel: "#EEE8D5",
        primary: "#268BD2",
        primary_active: "#1E6EA8",
        accent: "#2AA198",
        text: "#657B83",
        text_dim: "#93A1A1",
        border: "#E4D8B0",
    },
    BuiltinTheme {
        name: "素纸",
        bg: "#FFFFFF",
        panel: "#F7F7F5",
        primary: "#2383E2",
        primary_active: "#1B6DBF",
        accent: "#0F7B6C",
        text: "#37352F",
        text_dim: "#9B9A97",
        border: "#E9E9E7",
    },
    BuiltinTheme {
        name: "极光",
        bg: "#0F172A",
        panel: "#1E293B",
        primary: "#38BDF8",
        primary_active: "#0EA5E9",
        accent: "#818CF8",
        text: "#F8FAFC",
        text_dim: "#94A3B8",
        border: "#334155",
    },
    BuiltinTheme {
        name: "原木",
        bg: "#FDFCF8",
        panel: "#FFFFFF",
        primary: "#D97757",
        primary_active: "#C4643F",
        accent: "#5F7A61",
        text: "#333333",
        text_dim: "#777777",
        border: "#E8E4D9",
    },
    BuiltinTheme {
        name: "青竹",
        bg: "#C7EDCC",
        panel: "#E5F4E8",
        primary: "#3F8F51",
        primary_active: "#327342",
        accent: "#256B3A",
        text: "#1A331E",
        text_dim: "#4A6A52",
        border: "#A8D8B0",
    },
    BuiltinTheme {
        name: "雾灰",
        bg: "#F0F4F8",
        panel: "#FFFFFF",
        primary: "#7F9EB2",
        primary_active: "#6A8B9E",
        accent: "#9CA8B8",
        text: "#2C3A47",
        text_dim: "#7A8997",
        border: "#D6E0E8",
    },
    BuiltinTheme {
        name: "暗金",
        bg: "#121212",
        panel: "#1E1E1E",
        primary: "#D4AF37",
        primary_active: "#B5952F",
        accent: "#F3E5AB",
        text: "#E0E0E0",
        text_dim: "#888888",
        border: "#2C2C2C",
    },
];

/// 按名称查内置皮肤。
pub fn builtin_theme(name: &str) -> Option<&'static BuiltinTheme> {
    BUILTIN_THEMES.iter().find(|theme| theme.name == name)
}

/// 缺失/未知的内置皮肤名回退“晴空”。
pub fn normalize_theme(name: Option<&str>) -> &'static str {
    let trimmed = name.unwrap_or("").trim();
    builtin_theme(trimmed).map_or(THEME_DEFAULT, |theme| theme.name)
}

/// 内置皮肤的 [`ThemeSpec`]；未知名称回退“晴空”。
pub fn builtin_spec(name: &str) -> ThemeSpec {
    builtin_theme(name)
        .unwrap_or_else(|| builtin_theme(THEME_DEFAULT).expect("default theme exists"))
        .spec()
}

/// 状态语义色（修改蓝 / 新增绿 / 删除红 / 冲突橙 / 灰）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeColors {
    pub modified: Rgb,
    pub added: Rgb,
    pub deleted: Rgb,
    pub conflicted: Rgb,
    pub gray: Rgb,
}

/// 状态行浅底色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeBackgrounds {
    pub modified: Rgb,
    pub added: Rgb,
    pub deleted: Rgb,
    pub conflicted: Rgb,
    pub gray: Rgb,
}

/// 运行日志各标签的前景色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogColors {
    pub cmd: Rgb,
    pub ok: Rgb,
    pub err: Rgb,
    pub warn: Rgb,
    pub info: Rgb,
}

/// 由 8 个基础键推导出的完整语义色板。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub app_bg: Rgb,
    pub surface: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    pub accent_hover: Rgb,
    pub accent_alt: Rgb,
    pub accent_dim: Rgb,
    pub hover_bg: Rgb,
    pub pressed_bg: Rgb,
    pub head_bg: Rgb,
    pub tab_bg: Rgb,
    pub tab_hover_bg: Rgb,
    pub scroll_bg: Rgb,
    pub scroll_hover_bg: Rgb,
    pub disabled_fg: Rgb,
    pub up_hover_bg: Rgb,
    pub up_cur_bg: Rgb,
    pub on_accent: Rgb,
    pub on_accent_disabled: Rgb,
    pub log: LogColors,
    pub tree: TreeColors,
    pub tree_bg: TreeBackgrounds,
}

/// 按 8 个基础键计算整套语义色板。
pub fn palette_for_spec(spec: &ThemeSpec) -> Palette {
    let (bg, panel) = (spec.bg, spec.panel);
    let text = spec.text;
    let muted = spec.text_dim;
    let accent = spec.primary;
    let accent_active = spec.primary_active;
    let accent_alt = spec.accent;

    // 状态色保持语义，只按面板明暗调对比度；深色皮肤下自动提亮。
    let status_mod = ensure_contrast(Rgb::new(0x1d, 0x4e, 0xd8), panel, 3.5);
    let status_add = ensure_contrast(Rgb::new(0x15, 0x80, 0x3d), panel, 3.5);
    let status_del = ensure_contrast(Rgb::new(0xdc, 0x26, 0x26), panel, 3.5);
    let status_conf = ensure_contrast(Rgb::new(0xb4, 0x53, 0x09), panel, 3.5);
    let status_gray = ensure_contrast(muted, panel, 3.0);

    let dark = is_dark(panel);
    let tint = if dark { 0.28 } else { 0.18 };
    let tree_bg = TreeBackgrounds {
        modified: panel.mix(status_mod, tint),
        added: panel.mix(status_add, tint),
        deleted: panel.mix(status_del, tint),
        conflicted: panel.mix(status_conf, tint),
        gray: panel.mix(status_gray, if dark { 0.18 } else { 0.10 }),
    };
    // 当前行用固定的“选中蓝”，不跟皮肤主色走，避免与新增（绿）/修改（蓝）撞色。
    let cur_amount = if dark { 0.55 } else { 0.45 };
    let accent_dim = accent.mix(bg, 0.55);
    let on_accent = accent.readable_on();

    Palette {
        dark,
        app_bg: bg,
        surface: panel,
        border: spec.border,
        text,
        muted,
        accent,
        accent_hover: accent_active,
        accent_alt,
        accent_dim,
        hover_bg: panel.mix(text, 0.06),
        pressed_bg: panel.mix(text, 0.14),
        head_bg: panel.mix(text, 0.05),
        tab_bg: bg.mix(spec.border, 0.50),
        tab_hover_bg: bg.mix(text, 0.08),
        scroll_bg: spec.border.mix(muted, 0.35),
        scroll_hover_bg: muted,
        disabled_fg: muted.mix(bg, 0.45),
        up_hover_bg: panel.mix(accent, 0.10),
        up_cur_bg: tint_for_text(panel, Rgb::new(0x3b, 0x82, 0xf6), text, cur_amount, 2.2),
        on_accent,
        on_accent_disabled: on_accent.mix(accent_dim, 0.35),
        log: LogColors {
            cmd: ensure_contrast(accent, panel, 3.5),
            ok: status_add,
            err: status_del,
            warn: status_conf,
            info: ensure_contrast(accent_alt, panel, 3.0),
        },
        tree: TreeColors {
            modified: status_mod,
            added: status_add,
            deleted: status_del,
            conflicted: status_conf,
            gray: status_gray,
        },
        tree_bg,
    }
}

/// 按名称计算内置皮肤的色板；未知名称回退“晴空”。
pub fn palette_for(name: &str) -> Palette {
    palette_for_spec(&builtin_spec(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_library_has_ten_themes_in_fixed_order() {
        assert_eq!(BUILTIN_THEMES.len(), 10);
        let names: Vec<&str> = BUILTIN_THEMES.iter().map(|t| t.name).collect();
        assert_eq!(names, THEME_ORDER);
        assert_eq!(THEME_DEFAULT, "晴空");
    }

    #[test]
    fn every_builtin_hex_value_is_valid() {
        for theme in &BUILTIN_THEMES {
            for value in [
                theme.bg,
                theme.panel,
                theme.primary,
                theme.primary_active,
                theme.accent,
                theme.text,
                theme.text_dim,
                theme.border,
            ] {
                assert_eq!(value.len(), 7, "{value}");
                assert!(value.starts_with('#'), "{value}");
                assert!(Rgb::from_hex(value).is_some(), "{value}");
            }
        }
    }

    #[test]
    fn builtin_spot_colors_match_original() {
        let expected = [
            ("青野", "#EDEDED", "#07C160"),
            ("晴空", "#F2F6FA", "#0099FF"),
            ("深空", "#1C1C1E", "#5E5CE6"),
            ("暖阳", "#FDF6E3", "#268BD2"),
            ("素纸", "#FFFFFF", "#2383E2"),
            ("极光", "#0F172A", "#38BDF8"),
            ("原木", "#FDFCF8", "#D97757"),
            ("青竹", "#C7EDCC", "#3F8F51"),
            ("雾灰", "#F0F4F8", "#7F9EB2"),
            ("暗金", "#121212", "#D4AF37"),
        ];
        for (name, bg, primary) in expected {
            let theme = builtin_theme(name).expect(name);
            assert_eq!(theme.bg, bg, "{name}");
            assert_eq!(theme.primary, primary, "{name}");
        }
    }

    #[test]
    fn normalize_theme_falls_back_to_default() {
        assert_eq!(normalize_theme(None), "晴空");
        assert_eq!(normalize_theme(Some("")), "晴空");
        assert_eq!(normalize_theme(Some("火星")), "晴空");
        assert_eq!(normalize_theme(Some(" 深空 ")), "深空");
    }

    #[test]
    fn clear_sky_palette_matches_original() {
        let p = palette_for("晴空");
        assert!(!p.dark);
        assert_eq!(p.app_bg.to_hex(), "#f2f6fa");
        assert_eq!(p.surface.to_hex(), "#ffffff");
        assert_eq!(p.accent.to_hex(), "#0099ff");
        assert_eq!(p.accent_hover.to_hex(), "#0088e6");
        assert_eq!(p.accent_alt.to_hex(), "#12b7f5");
        assert_eq!(p.border.to_hex(), "#d6e4f0");
        assert_eq!(p.text.to_hex(), "#000000");
        assert_eq!(p.muted.to_hex(), "#666666");
        assert_eq!(p.on_accent.to_hex(), "#ffffff");
        assert_eq!(p.tree.modified.to_hex(), "#1d4ed8");
        assert_eq!(p.tree.added.to_hex(), "#15803d");
        assert_eq!(p.tree.deleted.to_hex(), "#dc2626");
        assert_eq!(p.tree.conflicted.to_hex(), "#b45309");
        assert_eq!(p.tree.gray.to_hex(), "#666666");
    }

    #[test]
    fn all_builtin_palettes_meet_contrast_contracts() {
        for name in THEME_ORDER {
            let p = palette_for(name);
            assert!(
                contrast_ratio(p.text, p.surface) >= 3.5,
                "{name}: text/surface"
            );
            assert!(
                contrast_ratio(p.on_accent, p.accent) >= 2.8,
                "{name}: on_accent/accent"
            );
            assert!(
                contrast_ratio(p.up_cur_bg, p.text) >= 2.2,
                "{name}: up_cur_bg/text"
            );
            for (key, color) in [
                ("modified", p.tree.modified),
                ("added", p.tree.added),
                ("deleted", p.tree.deleted),
                ("conflicted", p.tree.conflicted),
            ] {
                assert!(
                    contrast_ratio(color, p.surface) >= 3.49,
                    "{name}: {key} on surface"
                );
            }
        }
    }

    #[test]
    fn deep_space_lifts_status_colors_for_dark_panel() {
        let p = palette_for("深空");
        assert!(p.dark);
        assert_ne!(p.tree.modified.to_hex(), "#1d4ed8");
        assert_ne!(p.tree.added.to_hex(), "#15803d");
        assert!(contrast_ratio(p.tree.added, p.surface) >= 3.49);
    }

    #[test]
    fn color_mix_and_contrast_follow_python_reference() {
        assert_eq!(
            Rgb::from_hex("#000000")
                .unwrap()
                .mix(Rgb::from_hex("#ffffff").unwrap(), 0.5)
                .to_hex(),
            "#808080"
        );
        assert!((contrast_ratio(Rgb::new(0, 0, 0), Rgb::new(255, 255, 255)) - 21.0).abs() < 1e-6);
        assert_eq!(Rgb::new(0x12, 0x34, 0x56).to_hex(), "#123456");
        assert_eq!(Rgb::from_hex("#ABC").unwrap().to_hex(), "#aabbcc");
        assert_eq!(Rgb::from_hex("nope"), None);
    }
}
