//! 主题注册表：内置 10 套皮肤 + `<配置目录>/themes/*.json` 自定义主题。

use std::fs;
use std::path::Path;

use svnwb_core::theme::{
    Palette, THEME_DEFAULT, ThemeSpec, builtin_spec, builtin_theme, palette_for_spec,
};
use svnwb_core::theme_file::{ThemeFileError, load_theme_file};

/// 最多加载的自定义主题数量，避免异常目录拖慢启动。
pub const MAX_CUSTOM_THEMES: usize = 64;

/// 一套可用主题的元信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeInfo {
    pub name: String,
    pub custom: bool,
    pub dark: bool,
}

/// 主题注册表。
#[derive(Debug, Clone, Default)]
pub struct ThemeRegistry {
    custom: Vec<ThemeSpec>,
    errors: Vec<String>,
}

impl ThemeRegistry {
    /// 加载 `<配置目录>/themes` 下的自定义主题。
    pub fn load() -> Self {
        Self::load_from_dir(&svnwb_core::paths::themes_dir())
    }

    /// 从指定目录加载 `*.json` 自定义主题；坏文件跳过并记录错误，不影响其余主题。
    pub fn load_from_dir(dir: &Path) -> Self {
        let mut registry = Self::default();
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return registry,
            Err(err) => {
                registry
                    .errors
                    .push(format!("读取主题目录 {} 失败: {err}", dir.display()));
                return registry;
            }
        };

        let mut paths: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            })
            .collect();
        paths.sort();

        for path in paths.into_iter().take(MAX_CUSTOM_THEMES) {
            match load_theme_file(&path) {
                Ok(spec) => {
                    if registry.custom.iter().any(|item| item.name == spec.name) {
                        registry.errors.push(format!(
                            "{}: 自定义主题“{}”重名，已跳过",
                            path.display(),
                            spec.name
                        ));
                    } else {
                        registry.custom.push(spec);
                    }
                }
                Err(err) => registry.errors.push(format!(
                    "{}: {}",
                    path.file_name().and_then(|n| n.to_str()).unwrap_or("主题"),
                    describe_error(&err)
                )),
            }
        }
        registry
    }

    /// 全部主题（内置固定顺序，自定义按名称排序在其后）。
    pub fn infos(&self) -> Vec<ThemeInfo> {
        let mut out: Vec<ThemeInfo> = svnwb_core::theme::THEME_ORDER
            .iter()
            .map(|name| ThemeInfo {
                name: (*name).to_owned(),
                custom: false,
                dark: palette_for_spec(&builtin_spec(name)).dark,
            })
            .collect();
        let mut custom: Vec<ThemeInfo> = self
            .custom
            .iter()
            .map(|spec| ThemeInfo {
                name: spec.name.clone(),
                custom: true,
                dark: palette_for_spec(spec).dark,
            })
            .collect();
        custom.sort_by(|a, b| a.name.cmp(&b.name));
        out.extend(custom);
        out
    }

    /// 自定义主题列表。
    pub fn custom(&self) -> &[ThemeSpec] {
        &self.custom
    }

    /// 加载失败的自定义主题说明。
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// 是否包含某个主题名。
    pub fn contains(&self, name: &str) -> bool {
        builtin_theme(name).is_some() || self.custom.iter().any(|spec| spec.name == name)
    }

    /// 取主题基础色（未知名称回退“晴昼”）。
    pub fn spec(&self, name: &str) -> ThemeSpec {
        if let Some(theme) = builtin_theme(name) {
            return theme.spec();
        }
        if let Some(spec) = self.custom.iter().find(|spec| spec.name == name) {
            return spec.clone();
        }
        builtin_spec(THEME_DEFAULT)
    }

    /// 取主题的完整语义色板（内置主题走 Winc 原始令牌，自定义走派生规则；未知回退默认）。
    pub fn palette(&self, name: &str) -> Palette {
        if builtin_theme(name).is_some() {
            return svnwb_core::theme::palette_for(name);
        }
        match self.custom.iter().find(|spec| spec.name == name) {
            Some(spec) => palette_for_spec(spec),
            None => svnwb_core::theme::palette_for(THEME_DEFAULT),
        }
    }
}

fn describe_error(err: &ThemeFileError) -> String {
    err.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "svnwb-app-theme-registry-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    const GOOD_THEME: &str = r##"{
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
    fn registry_starts_with_four_winc_builtin_themes() {
        let registry = ThemeRegistry::load_from_dir(Path::new("/definitely/not/here"));
        let infos = registry.infos();
        assert_eq!(infos.len(), 4);
        assert!(infos.iter().all(|info| !info.custom));
        assert!(registry.errors().is_empty());
        assert_eq!(registry.spec("不存在").name, THEME_DEFAULT);
        let _ = GOOD_THEME;
    }

    #[test]
    fn loads_custom_theme_and_keeps_bad_files_as_errors() {
        let dir = temp_dir("load");
        fs::write(dir.join("sakura.json"), GOOD_THEME).unwrap();
        fs::write(dir.join("broken.json"), "{ not json").unwrap();
        fs::write(dir.join("ignored.txt"), "not a theme").unwrap();

        let registry = ThemeRegistry::load_from_dir(&dir);
        assert_eq!(registry.custom().len(), 1);
        assert_eq!(registry.custom()[0].name, "樱雾");
        assert_eq!(registry.errors().len(), 1);
        assert!(registry.errors()[0].contains("broken.json"));
        assert!(registry.contains("樱雾"));
        let infos = registry.infos();
        assert_eq!(infos.len(), 5);
        assert!(infos.last().unwrap().custom);
        let palette = registry.palette("樱雾");
        assert_eq!(palette.accent.to_hex(), "#d6557a");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_custom_names_are_skipped_with_error() {
        let dir = temp_dir("dup");
        fs::write(dir.join("a.json"), GOOD_THEME).unwrap();
        fs::write(dir.join("b.json"), GOOD_THEME).unwrap();
        let registry = ThemeRegistry::load_from_dir(&dir);
        assert_eq!(registry.custom().len(), 1);
        assert_eq!(registry.errors().len(), 1);
        assert!(registry.errors()[0].contains("重名"));
        let _ = fs::remove_dir_all(&dir);
    }
}
