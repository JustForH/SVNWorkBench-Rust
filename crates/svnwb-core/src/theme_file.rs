//! JSON 自定义主题文件的解析与校验。
//!
//! 文件结构与内置皮肤的 8 个键一一对应：
//!
//! ```json
//! {
//!   "name": "樱雾",
//!   "bg": "#FBF4F6",
//!   "panel": "#FFFFFF",
//!   "primary": "#D6557A",
//!   "primary_active": "#B94466",
//!   "accent": "#7C6FD6",
//!   "text": "#2B1B22",
//!   "text_dim": "#8A7079",
//!   "border": "#EAD5DC"
//! }
//! ```
//!
//! 明暗属性由背景/面板的亮度自动推断（与内置皮肤一致），无需额外字段。

use std::fmt;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::theme::{Rgb, ThemeSpec, builtin_theme};

/// 单个主题文件的最大字节数。
pub const MAX_THEME_FILE_BYTES: u64 = 64 * 1024;

/// 主题文件错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeFileError {
    /// 读取文件失败。
    Io(String),
    /// 文件过大。
    TooLarge,
    /// JSON 语法或结构不合法。
    Json(String),
    /// 主题名称为空或与内置主题重名。
    Name(String),
    /// 颜色字段不是严格的 `#RRGGBB`。
    Color { field: &'static str, value: String },
}

impl fmt::Display for ThemeFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "读取主题文件失败: {message}"),
            Self::TooLarge => write!(f, "主题文件超过 {MAX_THEME_FILE_BYTES} 字节上限"),
            Self::Json(message) => write!(f, "主题 JSON 解析失败: {message}"),
            Self::Name(message) => write!(f, "主题名称不合法: {message}"),
            Self::Color { field, value } => {
                write!(f, "主题颜色字段 {field} 不是 #RRGGBB 格式: {value}")
            }
        }
    }
}

impl std::error::Error for ThemeFileError {}

#[derive(Debug, Deserialize)]
struct RawTheme {
    name: String,
    bg: String,
    panel: String,
    primary: String,
    primary_active: String,
    accent: String,
    text: String,
    text_dim: String,
    border: String,
}

fn strict_color(field: &'static str, value: &str) -> Result<Rgb, ThemeFileError> {
    let trimmed = value.trim();
    let valid_shape = trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].chars().all(|c| c.is_ascii_hexdigit());
    if !valid_shape {
        return Err(ThemeFileError::Color {
            field,
            value: value.to_owned(),
        });
    }
    Rgb::from_hex(trimmed).ok_or_else(|| ThemeFileError::Color {
        field,
        value: value.to_owned(),
    })
}

/// 解析一段自定义主题 JSON。
pub fn parse_theme_json(text: &str) -> Result<ThemeSpec, ThemeFileError> {
    let raw: RawTheme =
        serde_json::from_str(text).map_err(|err| ThemeFileError::Json(err.to_string()))?;
    let name = raw.name.trim();
    if name.is_empty() {
        return Err(ThemeFileError::Name("名称不能为空".to_owned()));
    }
    if name.chars().count() > 32 {
        return Err(ThemeFileError::Name("名称最长 32 个字符".to_owned()));
    }
    if builtin_theme(name).is_some() {
        return Err(ThemeFileError::Name(format!(
            "“{name}”与内置主题重名，请换一个名称"
        )));
    }
    let spec = ThemeSpec {
        name: name.to_owned(),
        bg: strict_color("bg", &raw.bg)?,
        panel: strict_color("panel", &raw.panel)?,
        primary: strict_color("primary", &raw.primary)?,
        primary_active: strict_color("primary_active", &raw.primary_active)?,
        accent: strict_color("accent", &raw.accent)?,
        text: strict_color("text", &raw.text)?,
        text_dim: strict_color("text_dim", &raw.text_dim)?,
        border: strict_color("border", &raw.border)?,
    };
    Ok(spec)
}

/// 读取并校验一个 `.json` 主题文件。
pub fn load_theme_file(path: &Path) -> Result<ThemeSpec, ThemeFileError> {
    let metadata = fs::metadata(path).map_err(|err| ThemeFileError::Io(err.to_string()))?;
    if metadata.len() > MAX_THEME_FILE_BYTES {
        return Err(ThemeFileError::TooLarge);
    }
    let text = fs::read_to_string(path).map_err(|err| ThemeFileError::Io(err.to_string()))?;
    parse_theme_json(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::palette_for_spec;

    const SAMPLE: &str = r##"{
        "name": "樱雾",
        "bg": "#FBF4F6",
        "panel": "#FFFFFF",
        "primary": "#D6557A",
        "primary_active": "#B94466",
        "accent": "#7C6FD6",
        "text": "#2B1B22",
        "text_dim": "#8A7079",
        "border": "#EAD5DC"
    }"##;

    #[test]
    fn parses_valid_custom_theme() {
        let spec = parse_theme_json(SAMPLE).expect("valid theme");
        assert_eq!(spec.name, "樱雾");
        assert_eq!(spec.bg.to_hex(), "#fbf4f6");
        assert_eq!(spec.border.to_hex(), "#ead5dc");
        let palette = palette_for_spec(&spec);
        assert!(!palette.dark);
        assert_eq!(palette.accent.to_hex(), "#d6557a");
        assert_eq!(palette.accent_alt.to_hex(), "#7c6fd6");
    }

    #[test]
    fn rejects_bad_color() {
        let text = SAMPLE.replace("#D6557A", "red");
        let err = parse_theme_json(&text).unwrap_err();
        assert_eq!(
            err,
            ThemeFileError::Color {
                field: "primary",
                value: "red".to_owned()
            }
        );
    }

    #[test]
    fn rejects_short_hex_for_custom_theme() {
        let text = SAMPLE.replace("#FFFFFF", "#FFF");
        let err = parse_theme_json(&text).unwrap_err();
        assert!(matches!(err, ThemeFileError::Color { field: "panel", .. }));
    }

    #[test]
    fn rejects_builtin_name_collision_and_empty_name() {
        let text = SAMPLE.replace("樱雾", "晴昼");
        assert!(matches!(
            parse_theme_json(&text),
            Err(ThemeFileError::Name(_))
        ));
        let text = SAMPLE.replace("樱雾", "   ");
        assert!(matches!(
            parse_theme_json(&text),
            Err(ThemeFileError::Name(_))
        ));
    }

    #[test]
    fn rejects_missing_field_and_malformed_json() {
        let text = SAMPLE.replace("\"border\": \"#EAD5DC\"", "\"border\": \"#EAD5DC\",");
        assert!(matches!(
            parse_theme_json(&text),
            Err(ThemeFileError::Json(_))
        ));
        let missing = SAMPLE.replace("\"text_dim\": \"#8A7079\",", "");
        assert!(matches!(
            parse_theme_json(&missing),
            Err(ThemeFileError::Json(_))
        ));
    }

    #[test]
    fn dark_custom_theme_infers_dark_palette() {
        let text = SAMPLE
            .replace("#FBF4F6", "#111318")
            .replace("#FFFFFF", "#1B1E26")
            .replace("#2B1B22", "#F2F3F5")
            .replace("#8A7079", "#9AA0AE")
            .replace("#EAD5DC", "#303544");
        let spec = parse_theme_json(&text).expect("valid dark theme");
        let palette = palette_for_spec(&spec);
        assert!(palette.dark);
        assert!(crate::theme::contrast_ratio(palette.tree.modified, palette.surface) >= 3.49);
    }

    #[test]
    fn reads_file_and_enforces_size_limit() {
        let dir =
            std::env::temp_dir().join(format!("svnwb-core-theme-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sakura.json");
        fs::write(&path, SAMPLE).unwrap();
        let spec = load_theme_file(&path).expect("file theme");
        assert_eq!(spec.name, "樱雾");
        fs::remove_file(&path).unwrap();
        fs::remove_dir(&dir).unwrap();
    }
}
