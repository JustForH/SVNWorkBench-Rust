//! 内置主题库与语义色板。
//!
//! 内置四套配色（晴昼 / 宣纸 / 夜航 / 远山）直接采用精心校准的原始令牌：
//! 窗框（frame）与卡片（card）分层、弹层（popup）、细分割线、克制的强调色与
//! 语义状态色。JSON 自定义主题仍使用 8 个基础色键，经同一套派生规则生成完整色板。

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
/// 浅色差异视图整行背景（新增 / 删除）。
const DIFF_ADDED_BG_LIGHT: Rgb = Rgb::new(0xE6, 0xFF, 0xEC);
const DIFF_DELETED_BG_LIGHT: Rgb = Rgb::new(0xFF, 0xEB, 0xE9);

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

/// 一套主题的 8 个基础键（内置皮肤摘要与 JSON 自定义主题共用）。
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

/// 内置主题摘要（完整令牌见 [`ThemeTokens`]）。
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

/// 默认皮肤名（晴昼）。
pub const THEME_DEFAULT: &str = "晴昼";

/// 固定顺序：两浅（晴昼、宣纸）两深（夜航、远山）。
pub const THEME_ORDER: [&str; 4] = ["晴昼", "宣纸", "夜航", "远山"];

/// 4 套内置主题摘要。
pub const BUILTIN_THEMES: [BuiltinTheme; 4] = [
    BuiltinTheme {
        name: "晴昼",
        bg: "#E9EBEF",
        panel: "#FBFBFC",
        primary: "#2B66D2",
        primary_active: "#2354B0",
        accent: "#2B66D2",
        text: "#24272E",
        text_dim: "#5C6370",
        border: "#DFE2E7",
    },
    BuiltinTheme {
        name: "宣纸",
        bg: "#EAE6DE",
        panel: "#F7F4EE",
        primary: "#2A62C8",
        primary_active: "#2250A4",
        accent: "#2A62C8",
        text: "#2A2824",
        text_dim: "#5F5A52",
        border: "#E0DCD3",
    },
    BuiltinTheme {
        name: "夜航",
        bg: "#15171C",
        panel: "#1B1E24",
        primary: "#3D6FC4",
        primary_active: "#3360AE",
        accent: "#78AEF2",
        text: "#D4D8DF",
        text_dim: "#959CA8",
        border: "#2A2E36",
    },
    BuiltinTheme {
        name: "远山",
        bg: "#1E2127",
        panel: "#252930",
        primary: "#4472C2",
        primary_active: "#3A62AC",
        accent: "#7DB2F2",
        text: "#CED3DB",
        text_dim: "#99A0AC",
        border: "#313640",
    },
];

/// 按名称查找内置主题。
pub fn builtin_theme(name: &str) -> Option<&'static BuiltinTheme> {
    BUILTIN_THEMES.iter().find(|theme| theme.name == name)
}

/// 按名称取内置摘要；未知名称回退默认主题。
pub fn builtin_spec(name: &str) -> ThemeSpec {
    builtin_theme(name).unwrap_or(&BUILTIN_THEMES[0]).spec()
}

/// 旧版内置主题名到当前内置主题名的迁移映射（配置升级用）。
pub fn migrate_legacy_theme_name(name: &str) -> Option<&'static str> {
    match name {
        "晴空" | "青野" | "暖阳" | "青竹" => Some("晴昼"),
        "素纸" | "原木" => Some("宣纸"),
        "深空" | "极光" => Some("夜航"),
        "雾灰" | "暗金" => Some("远山"),
        _ => None,
    }
}

/// 差异行的柔和底色、行内高亮底色与文字色。
#[derive(Debug, Clone, Copy)]
struct DiffTone {
    bg: Rgb,
    inline_bg: Rgb,
    fg: Rgb,
}

/// 内置主题原始令牌。
#[derive(Debug, Clone, Copy)]
struct ThemeTokens {
    dark: bool,
    frame: Rgb,
    card: Rgb,
    popup: Rgb,
    text: Rgb,
    muted: Rgb,
    dim: Rgb,
    accent: Rgb,
    accent_fill: Rgb,
    selection: Rgb,
    error: Rgb,
    warning: Rgb,
    /// 修改、新增、删除、冲突、未跟踪/忽略（状态语义色）。
    git: [Rgb; 5],
    /// 差异视图专用的柔和绿/红（降低饱和度，避免刺眼）。
    diff_added: DiffTone,
    diff_deleted: DiffTone,
}

const fn hex(value: u32) -> Rgb {
    Rgb::new((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

const DAY_TOKENS: ThemeTokens = ThemeTokens {
    dark: false,
    frame: hex(0xE9EBEF),
    card: hex(0xFBFBFC),
    popup: hex(0xFFFFFF),
    text: hex(0x24272E),
    muted: hex(0x5C6370),
    dim: hex(0x9AA0AB),
    accent: hex(0x2B66D2),
    accent_fill: hex(0x2B66D2),
    selection: hex(0xC9DCFA),
    error: hex(0xC2373A),
    warning: hex(0x9A6200),
    git: [
        hex(0x2B66D2),
        hex(0x16805F),
        hex(0xC4432F),
        hex(0xA43F98),
        hex(0x16805F),
    ],
    diff_added: DiffTone {
        bg: DIFF_ADDED_BG_LIGHT,
        inline_bg: hex(0xC5E0D2),
        fg: hex(0x2F6654),
    },
    diff_deleted: DiffTone {
        bg: DIFF_DELETED_BG_LIGHT,
        inline_bg: hex(0xECC8C2),
        fg: hex(0x8E4740),
    },
};

const PAPER_TOKENS: ThemeTokens = ThemeTokens {
    dark: false,
    frame: hex(0xEAE6DE),
    card: hex(0xF7F4EE),
    popup: hex(0xFCFAF6),
    text: hex(0x2A2824),
    muted: hex(0x5F5A52),
    dim: hex(0x9C968C),
    accent: hex(0x2A62C8),
    accent_fill: hex(0x2A62C8),
    selection: hex(0xD6E0EE),
    error: hex(0xBB3434),
    warning: hex(0x935C00),
    git: [
        hex(0x2A62C8),
        hex(0x157A5A),
        hex(0xBC402C),
        hex(0x9D3B92),
        hex(0x157A5A),
    ],
    diff_added: DiffTone {
        bg: DIFF_ADDED_BG_LIGHT,
        inline_bg: hex(0xC7DEC9),
        fg: hex(0x356653),
    },
    diff_deleted: DiffTone {
        bg: DIFF_DELETED_BG_LIGHT,
        inline_bg: hex(0xE9C8BE),
        fg: hex(0x8D473B),
    },
};

const NIGHT_TOKENS: ThemeTokens = ThemeTokens {
    dark: true,
    frame: hex(0x15171C),
    card: hex(0x1B1E24),
    popup: hex(0x23272E),
    text: hex(0xD4D8DF),
    muted: hex(0x959CA8),
    dim: hex(0x656C78),
    accent: hex(0x78AEF2),
    accent_fill: hex(0x3D6FC4),
    selection: hex(0x2C4468),
    error: hex(0xF07F7F),
    warning: hex(0xE2BA6A),
    git: [
        hex(0x72A7EC),
        hex(0x5FBFA0),
        hex(0xEB7F6C),
        hex(0xD898E0),
        hex(0x5FBFA0),
    ],
    diff_added: DiffTone {
        bg: hex(0x20332E),
        inline_bg: hex(0x315247),
        fg: hex(0xA6CDBD),
    },
    diff_deleted: DiffTone {
        bg: hex(0x372827),
        inline_bg: hex(0x583D3A),
        fg: hex(0xDFAFA6),
    },
};

const SLATE_TOKENS: ThemeTokens = ThemeTokens {
    dark: true,
    frame: hex(0x1E2127),
    card: hex(0x252930),
    popup: hex(0x2C3038),
    text: hex(0xCED3DB),
    muted: hex(0x99A0AC),
    dim: hex(0x6C7380),
    accent: hex(0x7DB2F2),
    accent_fill: hex(0x4472C2),
    selection: hex(0x35496B),
    error: hex(0xF08585),
    warning: hex(0xE2BD70),
    git: [
        hex(0x78ABEC),
        hex(0x66C2A5),
        hex(0xEC8573),
        hex(0xDA9DE2),
        hex(0x66C2A5),
    ],
    diff_added: DiffTone {
        bg: hex(0x263830),
        inline_bg: hex(0x36554A),
        fg: hex(0xA9CFBF),
    },
    diff_deleted: DiffTone {
        bg: hex(0x3A2B2A),
        inline_bg: hex(0x5C413E),
        fg: hex(0xE1B3AA),
    },
};

fn tokens_for(name: &str) -> &'static ThemeTokens {
    match name {
        "宣纸" => &PAPER_TOKENS,
        "夜航" => &NIGHT_TOKENS,
        "远山" => &SLATE_TOKENS,
        _ => &DAY_TOKENS,
    }
}

/// 树/列表行的语义背景（悬停/选中之外的状态底色）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeColors {
    pub modified: Rgb,
    pub added: Rgb,
    pub deleted: Rgb,
    pub conflicted: Rgb,
    pub gray: Rgb,
}

/// 状态语义底色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeBackgrounds {
    pub modified: Rgb,
    pub added: Rgb,
    pub deleted: Rgb,
    pub conflicted: Rgb,
    pub gray: Rgb,
}

/// 终端/日志语义色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogColors {
    pub cmd: Rgb,
    pub ok: Rgb,
    pub err: Rgb,
    pub warn: Rgb,
    pub info: Rgb,
}

/// 差异视图配色（新增绿 / 删除红 / hunk 蓝）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffColors {
    pub added_bg: Rgb,
    pub added_inline_bg: Rgb,
    pub deleted_bg: Rgb,
    pub deleted_inline_bg: Rgb,
    pub added_fg: Rgb,
    pub deleted_fg: Rgb,
    pub hunk_fg: Rgb,
    pub meta_fg: Rgb,
    pub header_fg: Rgb,
}

/// 一套完整语义色板。
#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// 窗框背景（卡片间隙、顶栏、状态栏）。
    pub frame_bg: Rgb,
    /// 卡片/主内容底色。
    pub card_bg: Rgb,
    /// 浮层/弹窗/菜单底色。
    pub popup_bg: Rgb,
    /// 与 `frame_bg` 同值，兼容旧调用点。
    pub app_bg: Rgb,
    /// 与 `card_bg` 同值，兼容旧调用点。
    pub surface: Rgb,
    pub border: Rgb,
    pub border_strong: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub dim: Rgb,
    pub accent: Rgb,
    pub accent_hover: Rgb,
    pub accent_alt: Rgb,
    pub accent_dim: Rgb,
    pub accent_fill: Rgb,
    pub accent_fill_hover: Rgb,
    pub accent_fill_active: Rgb,
    pub on_accent: Rgb,
    pub on_accent_disabled: Rgb,
    pub hover_bg: Rgb,
    pub pressed_bg: Rgb,
    pub up_hover_bg: Rgb,
    pub up_cur_bg: Rgb,
    pub selected_unfocused: Rgb,
    pub head_bg: Rgb,
    pub tab_bg: Rgb,
    pub tab_hover_bg: Rgb,
    pub scroll_bg: Rgb,
    pub scroll_hover_bg: Rgb,
    pub disabled_fg: Rgb,
    pub success: Rgb,
    pub warning: Rgb,
    pub danger: Rgb,
    pub error: Rgb,
    pub folder: Rgb,
    pub selection: Rgb,
    pub log: LogColors,
    pub tree: TreeColors,
    pub tree_bg: TreeBackgrounds,
    pub diff: DiffColors,
}

struct PaletteSeed {
    dark: bool,
    frame: Rgb,
    card: Rgb,
    popup: Rgb,
    text: Rgb,
    muted: Rgb,
    dim: Rgb,
    accent: Rgb,
    accent_fill: Rgb,
    accent_fill_hover: Rgb,
    accent_fill_active: Rgb,
    selection: Rgb,
    error: Rgb,
    warning: Rgb,
    git: [Rgb; 5],
    diff_added: DiffTone,
    diff_deleted: DiffTone,
    border: Rgb,
    accent_alt: Rgb,
}

fn build_palette(seed: PaletteSeed) -> Palette {
    let PaletteSeed {
        dark,
        frame,
        card,
        popup,
        text,
        muted,
        dim,
        accent,
        accent_fill,
        accent_fill_hover,
        accent_fill_active,
        selection,
        error,
        warning,
        git,
        diff_added,
        diff_deleted,
        border,
        accent_alt,
    } = seed;
    let ink = if dark { WHITE } else { BLACK };
    let mix_amt = |light: f64, dark_amt: f64| if dark { dark_amt } else { light };
    let selected_bg = card.mix(accent_fill, mix_amt(0.16, 0.32));
    let selected_unfocused = card.mix(accent_fill, mix_amt(0.08, 0.18));
    let hover_bg = card.mix(ink, mix_amt(0.045, 0.05));
    let pressed_bg = card.mix(ink, mix_amt(0.10, 0.11));
    let head_bg = card.mix(ink, mix_amt(0.035, 0.04));
    let border_strong = card.mix(ink, mix_amt(0.18, 0.20));
    let on_accent = if contrast_ratio(WHITE, accent_fill) >= 3.0 {
        WHITE
    } else {
        accent_fill.readable_on()
    };
    let tree_bg = TreeBackgrounds {
        modified: card.mix(git[0], mix_amt(0.10, 0.16)),
        added: card.mix(git[1], mix_amt(0.10, 0.16)),
        deleted: card.mix(git[2], mix_amt(0.10, 0.16)),
        conflicted: card.mix(git[3], mix_amt(0.10, 0.16)),
        gray: card.mix(ink, mix_amt(0.035, 0.04)),
    };
    Palette {
        dark,
        frame_bg: frame,
        card_bg: card,
        popup_bg: popup,
        app_bg: frame,
        surface: card,
        border,
        border_strong,
        text,
        muted,
        dim,
        accent,
        accent_hover: accent_fill_hover,
        accent_alt,
        accent_dim: accent.mix(card, 0.55),
        accent_fill,
        accent_fill_hover,
        accent_fill_active,
        on_accent,
        on_accent_disabled: on_accent.mix(accent_fill.mix(card, 0.35), 0.35),
        hover_bg,
        pressed_bg,
        up_hover_bg: hover_bg,
        up_cur_bg: selected_bg,
        selected_unfocused,
        head_bg,
        tab_bg: card.mix(frame, 0.55),
        tab_hover_bg: card.mix(text, 0.06),
        scroll_bg: card.mix(ink, 0.16),
        scroll_hover_bg: card.mix(ink, 0.32),
        disabled_fg: card.mix(muted, 0.55),
        success: git[1],
        warning,
        danger: error,
        error,
        folder: muted.mix(accent, 0.12),
        selection,
        log: LogColors {
            cmd: accent,
            ok: git[1],
            err: error,
            warn: warning,
            info: accent_alt,
        },
        tree: TreeColors {
            modified: git[0],
            added: git[1],
            deleted: git[2],
            conflicted: git[3],
            gray: muted,
        },
        tree_bg,
        diff: DiffColors {
            added_bg: diff_added.bg,
            added_inline_bg: diff_added.inline_bg,
            deleted_bg: diff_deleted.bg,
            deleted_inline_bg: diff_deleted.inline_bg,
            added_fg: diff_added.fg,
            deleted_fg: diff_deleted.fg,
            hunk_fg: ensure_contrast(accent, card, 3.5),
            meta_fg: muted,
            header_fg: muted,
        },
    }
}

fn palette_for_builtin(name: &str) -> Palette {
    let t = tokens_for(name);
    let ink = if t.dark { WHITE } else { BLACK };
    let border = t.card.mix(ink, if t.dark { 0.07 } else { 0.09 });
    let hover = t.accent_fill.mix(WHITE, 0.10);
    let active = t.accent_fill.mix(BLACK, 0.12);
    build_palette(PaletteSeed {
        dark: t.dark,
        frame: t.frame,
        card: t.card,
        popup: t.popup,
        text: t.text,
        muted: t.muted,
        dim: t.dim,
        accent: t.accent,
        accent_fill: t.accent_fill,
        accent_fill_hover: hover,
        accent_fill_active: active,
        selection: t.selection,
        error: t.error,
        warning: t.warning,
        git: t.git,
        diff_added: t.diff_added,
        diff_deleted: t.diff_deleted,
        border,
        accent_alt: t.accent,
    })
}

/// 按名称计算内置主题色板；未知名称回退默认“晴昼”。
pub fn palette_for(name: &str) -> Palette {
    let canonical = builtin_theme(name)
        .map(|theme| theme.name)
        .unwrap_or(THEME_DEFAULT);
    palette_for_builtin(canonical)
}

/// 按 8 个基础键为 JSON 自定义主题派生完整主题色板。
pub fn palette_for_spec(spec: &ThemeSpec) -> Palette {
    let dark = is_dark(spec.panel);
    let panel = spec.panel;
    let frame = spec.bg;
    let status_mod = ensure_contrast(Rgb::new(0x2b, 0x66, 0xd2), panel, 3.5);
    let status_add = ensure_contrast(Rgb::new(0x16, 0x80, 0x5f), panel, 3.5);
    let status_del = ensure_contrast(Rgb::new(0xc4, 0x43, 0x2f), panel, 3.5);
    let status_conf = ensure_contrast(Rgb::new(0xa4, 0x3f, 0x98), panel, 3.5);
    let warning = ensure_contrast(Rgb::new(0x9a, 0x62, 0x00), panel, 3.0);
    let error = ensure_contrast(spec.primary, panel, 3.0);
    let dim = spec.text_dim.mix(panel, 0.25);
    let diff_added = soft_diff_tone(status_add, panel, spec.text, dark, DIFF_ADDED_BG_LIGHT);
    let diff_deleted = soft_diff_tone(status_del, panel, spec.text, dark, DIFF_DELETED_BG_LIGHT);
    build_palette(PaletteSeed {
        dark,
        frame,
        card: panel,
        popup: panel,
        text: spec.text,
        muted: spec.text_dim,
        dim,
        accent: spec.primary,
        accent_fill: spec.primary,
        accent_fill_hover: spec.primary_active,
        accent_fill_active: spec.primary_active.mix(BLACK, 0.08),
        selection: panel.mix(spec.primary, if dark { 0.32 } else { 0.18 }),
        error,
        warning,
        git: [status_mod, status_add, status_del, status_conf, status_add],
        diff_added,
        diff_deleted,
        border: spec.border,
        accent_alt: spec.accent,
    })
}

/// 自定义主题按状态色向正文色靠拢，生成低饱和的差异红/绿与同色系底色。
fn soft_diff_tone(accent: Rgb, card: Rgb, text: Rgb, dark: bool, light_bg: Rgb) -> DiffTone {
    let soft = accent.mix(text, if dark { 0.30 } else { 0.25 });
    let bg = if dark { card.mix(soft, 0.18) } else { light_bg };
    let inline_bg = bg.mix(soft, if dark { 0.28 } else { 0.24 });
    let fg = ensure_contrast(ensure_contrast(soft, bg, 4.0), inline_bg, 4.0);
    DiffTone { bg, inline_bg, fg }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_library_has_four_builtin_themes_in_fixed_order() {
        assert_eq!(BUILTIN_THEMES.len(), 4);
        let names: Vec<&str> = BUILTIN_THEMES.iter().map(|t| t.name).collect();
        assert_eq!(names, THEME_ORDER);
        assert_eq!(THEME_DEFAULT, "晴昼");
        assert_eq!(THEME_ORDER, ["晴昼", "宣纸", "夜航", "远山"]);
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
    fn builtin_token_colors_match_reference() {
        let day = palette_for("晴昼");
        assert_eq!(day.frame_bg.to_hex(), "#e9ebef");
        assert_eq!(day.card_bg.to_hex(), "#fbfbfc");
        assert_eq!(day.popup_bg.to_hex(), "#ffffff");
        assert_eq!(day.accent.to_hex(), "#2b66d2");
        assert_eq!(day.selection.to_hex(), "#c9dcfa");
        assert!(!day.dark);

        let paper = palette_for("宣纸");
        assert_eq!(paper.frame_bg.to_hex(), "#eae6de");
        assert_eq!(paper.card_bg.to_hex(), "#f7f4ee");
        assert_eq!(paper.accent.to_hex(), "#2a62c8");
        assert!(!paper.dark);

        let night = palette_for("夜航");
        assert_eq!(night.frame_bg.to_hex(), "#15171c");
        assert_eq!(night.card_bg.to_hex(), "#1b1e24");
        assert_eq!(night.popup_bg.to_hex(), "#23272e");
        assert_eq!(night.accent.to_hex(), "#78aef2");
        assert!(night.dark);

        let slate = palette_for("远山");
        assert_eq!(slate.frame_bg.to_hex(), "#1e2127");
        assert_eq!(slate.card_bg.to_hex(), "#252930");
        assert_eq!(slate.accent.to_hex(), "#7db2f2");
        assert!(slate.dark);
    }

    #[test]
    fn unknown_theme_and_legacy_names_are_migrated_or_fallback() {
        assert_eq!(palette_for("不存在"), palette_for("晴昼"));
        assert_eq!(migrate_legacy_theme_name("晴空"), Some("晴昼"));
        assert_eq!(migrate_legacy_theme_name("深空"), Some("夜航"));
        assert_eq!(migrate_legacy_theme_name("素纸"), Some("宣纸"));
        assert_eq!(migrate_legacy_theme_name("暗金"), Some("远山"));
        assert_eq!(migrate_legacy_theme_name("樱雾"), None);
        assert_eq!(builtin_spec("不存在").name, "晴昼");
    }

    #[test]
    fn all_builtin_palettes_meet_contrast_contracts() {
        for name in THEME_ORDER {
            let p = palette_for(name);
            assert!(
                contrast_ratio(p.text, p.card_bg) >= 7.0,
                "{name} 正文对比度不足"
            );
            assert!(
                contrast_ratio(p.muted, p.card_bg) >= 4.0,
                "{name} 次要文字对比度不足"
            );
            assert!(
                contrast_ratio(p.on_accent, p.accent_fill) >= 3.5,
                "{name} 主按钮文字对比度不足"
            );
            assert!(
                contrast_ratio(p.up_cur_bg, p.text) >= 4.0,
                "{name} 选中行正文对比度不足"
            );
            for (label, color) in [
                ("modified", p.tree.modified),
                ("added", p.tree.added),
                ("deleted", p.tree.deleted),
                ("conflicted", p.tree.conflicted),
            ] {
                assert!(
                    contrast_ratio(color, p.card_bg) >= 3.5,
                    "{name} {label} 对比度不足"
                );
            }
            for (label, fg, bg) in [
                ("新增差异行", p.diff.added_fg, p.diff.added_bg),
                ("新增行内", p.diff.added_fg, p.diff.added_inline_bg),
                ("删除差异行", p.diff.deleted_fg, p.diff.deleted_bg),
                ("删除行内", p.diff.deleted_fg, p.diff.deleted_inline_bg),
            ] {
                assert!(contrast_ratio(fg, bg) >= 4.0, "{name} {label}对比度不足");
            }
            assert!(
                p.diff.added_fg.g > p.diff.added_fg.r,
                "{name} 新增差异应保持绿色倾向"
            );
            assert!(
                p.diff.deleted_fg.r > p.diff.deleted_fg.g,
                "{name} 删除差异应保持红色倾向"
            );
        }
    }

    #[test]
    fn light_themes_use_reference_diff_row_backgrounds() {
        for name in ["晴昼", "宣纸"] {
            let p = palette_for(name);
            assert_eq!(p.diff.added_bg.to_hex(), "#e6ffec", "{name} 新增行背景");
            assert_eq!(p.diff.deleted_bg.to_hex(), "#ffebe9", "{name} 删除行背景");
        }
    }

    #[test]
    fn dark_themes_use_separate_frame_and_card() {
        for name in ["夜航", "远山"] {
            let p = palette_for(name);
            assert!(p.dark);
            assert_ne!(p.frame_bg, p.card_bg);
            assert_ne!(p.popup_bg, p.card_bg);
        }
        let day = palette_for("晴昼");
        assert_ne!(day.frame_bg, day.card_bg);
    }

    #[test]
    fn color_mix_and_contrast_helpers_work() {
        assert_eq!(Rgb::from_hex("#fff"), Some(Rgb::new(255, 255, 255)));
        assert_eq!(Rgb::from_hex("123456").unwrap().to_hex(), "#123456");
        assert_eq!(
            Rgb::new(0, 0, 0).mix(Rgb::new(255, 255, 255), 0.5),
            Rgb::new(128, 128, 128)
        );
        assert!(contrast_ratio(WHITE, BLACK) > 20.0);
        assert!(contrast_ratio(ensure_contrast(BLACK, BLACK, 4.5), BLACK) >= 4.5);
    }

    #[test]
    fn custom_spec_palette_derives_accent_and_status() {
        let spec = ThemeSpec {
            name: "樱雾".into(),
            bg: Rgb::from_hex("#FBF4F6").unwrap(),
            panel: Rgb::from_hex("#FFFFFF").unwrap(),
            primary: Rgb::from_hex("#D6557A").unwrap(),
            primary_active: Rgb::from_hex("#B94466").unwrap(),
            accent: Rgb::from_hex("#7C6FD6").unwrap(),
            text: Rgb::from_hex("#2B1B22").unwrap(),
            text_dim: Rgb::from_hex("#8A7079").unwrap(),
            border: Rgb::from_hex("#EAD5DC").unwrap(),
        };
        let p = palette_for_spec(&spec);
        assert!(!p.dark);
        assert_eq!(p.accent, spec.primary);
        assert_eq!(p.accent_alt, spec.accent);
        assert_eq!(p.accent_fill, spec.primary);
        assert_eq!(p.accent_fill_hover, spec.primary_active);
        assert_eq!(p.popup_bg, spec.panel);
        assert_eq!(p.app_bg, spec.bg);
        assert!(contrast_ratio(p.tree.added, p.surface) >= 3.49);
    }
}
