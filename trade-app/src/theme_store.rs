//! 主题偏好持久化。
//!
//! 主题选择写入用户配置目录的 `theme.json`（可用 `TRADEX_THEME_FILE` 覆盖），
//! 应用启动时读取；文件缺失或内容损坏时回退默认深色主题，不阻塞启动。

use std::{
    io,
    path::{Path, PathBuf},
};

use gpui_kit::component::ThemeMode;
use serde::{Deserialize, Serialize};

/// 持久化的主题偏好。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedTheme {
    /// `dark` 或 `light`。
    pub(crate) theme: String,
}

/// 默认主题（深色终端）。
pub(crate) const DEFAULT_THEME: ThemeMode = ThemeMode::Dark;

fn theme_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("TRADEX_THEME_FILE")
        && !path.trim().is_empty()
    {
        return Some(PathBuf::from(path));
    }
    crate::config_path::config_file("theme.json")
}

/// 主题模式的稳定名称。
pub(crate) fn mode_name(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Light => "light",
        _ => "dark",
    }
}

/// 解析主题名称；未知名称返回 `None`。
pub(crate) fn parse_mode(name: &str) -> Option<ThemeMode> {
    match name.trim().to_ascii_lowercase().as_str() {
        "light" => Some(ThemeMode::Light),
        "dark" => Some(ThemeMode::Dark),
        _ => None,
    }
}

/// 在深色与浅色之间切换。
pub(crate) fn toggle(mode: ThemeMode) -> ThemeMode {
    match mode {
        ThemeMode::Light => ThemeMode::Dark,
        _ => ThemeMode::Light,
    }
}

/// 读取本地主题偏好；缺失或损坏时回退 [`DEFAULT_THEME`]。
pub(crate) fn load() -> ThemeMode {
    match theme_path() {
        Some(path) => load_from(&path).unwrap_or(DEFAULT_THEME),
        None => DEFAULT_THEME,
    }
}

/// 保存主题偏好。
pub(crate) fn save(mode: ThemeMode) -> io::Result<()> {
    let path = theme_path()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "无法确定本地主题偏好路径"))?;
    save_to(
        &path,
        &SavedTheme {
            theme: mode_name(mode).to_owned(),
        },
    )
}

fn load_from(path: &Path) -> Option<ThemeMode> {
    let bytes = std::fs::read(path).ok()?;
    let saved: SavedTheme = serde_json::from_slice(&bytes).ok()?;
    parse_mode(&saved.theme)
}

fn save_to(path: &Path, theme: &SavedTheme) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(theme)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    std::fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_THEME, SavedTheme, load_from, mode_name, parse_mode, save_to, toggle};
    use gpui_kit::component::ThemeMode;

    fn temp_path(name: &str) -> std::path::PathBuf {
        crate::config_path::temp_test_path(&format!("tradex-theme-{name}"))
    }

    #[test]
    fn saves_and_loads_theme_preference() {
        let path = temp_path("roundtrip");
        save_to(
            &path,
            &SavedTheme {
                theme: mode_name(ThemeMode::Light).to_owned(),
            },
        )
        .expect("save theme");
        assert_eq!(load_from(&path), Some(ThemeMode::Light));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn missing_or_corrupt_theme_falls_back_to_dark() {
        let missing = temp_path("missing");
        assert_eq!(load_from(&missing), None);
        let corrupt = temp_path("corrupt");
        std::fs::write(&corrupt, b"{ not json").expect("write corrupt theme");
        assert_eq!(load_from(&corrupt), None);
        let unknown = temp_path("unknown");
        save_to(
            &unknown,
            &SavedTheme {
                theme: "solarized".to_owned(),
            },
        )
        .expect("save unknown theme");
        assert_eq!(load_from(&unknown), None);
        assert_eq!(DEFAULT_THEME, ThemeMode::Dark);
        let _ = std::fs::remove_file(corrupt);
        let _ = std::fs::remove_file(unknown);
    }

    #[test]
    fn parses_known_theme_names_and_toggles() {
        assert_eq!(parse_mode("dark"), Some(ThemeMode::Dark));
        assert_eq!(parse_mode("light"), Some(ThemeMode::Light));
        assert_eq!(parse_mode(" Light "), Some(ThemeMode::Light));
        assert_eq!(parse_mode("neon"), None);
        assert_eq!(toggle(ThemeMode::Dark), ThemeMode::Light);
        assert_eq!(toggle(ThemeMode::Light), ThemeMode::Dark);
    }
}
