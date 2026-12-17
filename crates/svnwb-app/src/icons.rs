//! 图标映射：文件类型、SVN 状态与常用操作统一使用 CPUI 线性图标。

use cpui::IconName;
use svnwb_core::status::ItemStatus;

/// 文件/目录名称对应图标。
pub fn file_icon(name: &str, is_dir: bool) -> IconName {
    if is_dir {
        return IconName::Folder;
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" | "tif" | "tiff" => {
            IconName::FileImage
        }
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" => IconName::FileArchive,
        "rs" | "py" | "c" | "h" | "cc" | "cpp" | "hpp" | "java" | "kt" | "go" | "js" | "ts"
        | "tsx" | "jsx" | "rb" | "php" | "cs" | "swift" | "lua" | "pl" | "css" | "scss"
        | "html" | "htm" | "xml" | "ui" | "qml" => IconName::FileCode,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" => IconName::FileShell,
        "json" => IconName::FileJson,
        "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "env" | "properties" => {
            IconName::FileConfig
        }
        "md" | "markdown" | "rst" => IconName::FileMarkdown,
        "txt" | "log" | "csv" | "tsv" | "" => IconName::FileText,
        "lock" | "sum" => IconName::FileLock,
        "so" | "a" | "o" | "bin" | "exe" | "dll" | "dylib" | "wasm" => IconName::FileBinary,
        "ttf" | "otf" | "woff" | "woff2" => IconName::FileFont,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => IconName::FileAudio,
        "mp4" | "mkv" | "mov" | "avi" | "webm" => IconName::FileVideo,
        "pdf" | "doc" | "docx" | "odt" | "rtf" => IconName::FileText,
        _ => IconName::File,
    }
}

/// 检出/更新内容树中的行图标：目录按展开状态显示文件夹，文件按扩展名显示类型图标。
pub fn checkout_row_icon(name: &str, is_dir: bool, expanded: bool) -> IconName {
    if is_dir {
        if expanded {
            IconName::FolderOpen
        } else {
            IconName::Folder
        }
    } else {
        file_icon(name, false)
    }
}

/// SVN 状态对应图标。
pub fn status_icon(status: ItemStatus) -> IconName {
    match status {
        ItemStatus::Modified => IconName::Edit,
        ItemStatus::Added | ItemStatus::Replaced => IconName::Plus,
        ItemStatus::Deleted => IconName::Trash,
        ItemStatus::Conflicted => IconName::Alert,
        ItemStatus::Missing | ItemStatus::Obstructed => IconName::Alert,
        ItemStatus::Unversioned => IconName::FilePlus,
        ItemStatus::Ignored => IconName::EyeOff,
        ItemStatus::Normal | ItemStatus::External => IconName::Check,
        ItemStatus::Incomplete => IconName::Loader,
        ItemStatus::Unknown | ItemStatus::None => IconName::Circle,
    }
}

/// 主题是浅色还是深色（主题选择菜单图标）。
pub fn theme_icon(dark: bool) -> IconName {
    if dark { IconName::Moon } else { IconName::Sun }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_extensions_to_file_icons() {
        assert_eq!(file_icon("src", true), IconName::Folder);
        assert_eq!(file_icon("main.rs", false), IconName::FileCode);
        assert_eq!(file_icon("photo.png", false), IconName::FileImage);
        assert_eq!(file_icon("bundle.tar.gz", false), IconName::FileArchive);
        assert_eq!(file_icon("config.toml", false), IconName::FileConfig);
        assert_eq!(file_icon("README.md", false), IconName::FileMarkdown);
        assert_eq!(file_icon("notes.txt", false), IconName::FileText);
        assert_eq!(file_icon("unknown.xyz", false), IconName::File);
        assert_eq!(file_icon(".bashrc", false), IconName::File);
        // 检出行图标：目录用文件夹（展开/折叠），文件按类型
        assert_eq!(checkout_row_icon("src", true, false), IconName::Folder);
        assert_eq!(checkout_row_icon("src", true, true), IconName::FolderOpen);
        assert_eq!(
            checkout_row_icon("main.rs", false, false),
            IconName::FileCode
        );
        assert_eq!(
            checkout_row_icon("readme.txt", false, false),
            IconName::FileText
        );
    }

    #[test]
    fn maps_statuses_to_icons() {
        assert_eq!(status_icon(ItemStatus::Modified), IconName::Edit);
        assert_eq!(status_icon(ItemStatus::Added), IconName::Plus);
        assert_eq!(status_icon(ItemStatus::Deleted), IconName::Trash);
        assert_eq!(status_icon(ItemStatus::Conflicted), IconName::Alert);
        assert_eq!(status_icon(ItemStatus::Unversioned), IconName::FilePlus);
        assert_eq!(status_icon(ItemStatus::Ignored), IconName::EyeOff);
    }
}
