//! 跨平台本地配置目录解析。
//!
//! 约定：
//! - Windows：`%APPDATA%\tradex`
//! - macOS：`~/Library/Application Support/tradex`
//! - Linux/其他 Unix：`$XDG_CONFIG_HOME/tradex` 或 `~/.config/tradex`
//! - 任意平台可设置 `TRADEX_CONFIG_DIR` 显式覆盖根目录。

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// 配置目录解析使用的平台分类。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfigPlatform {
    Windows,
    MacOs,
    Unix,
}

/// 返回当前编译目标所属平台。
pub(crate) fn current_platform() -> ConfigPlatform {
    #[cfg(target_os = "windows")]
    {
        ConfigPlatform::Windows
    }
    #[cfg(target_os = "macos")]
    {
        ConfigPlatform::MacOs
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        ConfigPlatform::Unix
    }
}

/// 返回当前平台的 `tradex` 配置目录。
pub(crate) fn config_dir() -> Option<PathBuf> {
    resolve_config_dir(
        current_platform(),
        std::env::var_os("TRADEX_CONFIG_DIR"),
        |key| std::env::var_os(key),
    )
}

/// 返回当前平台配置目录下的文件路径。
pub(crate) fn config_file(name: &str) -> Option<PathBuf> {
    config_dir().map(|dir| dir.join(name))
}

/// 兼容旧的 `TRADEX_SESSION_FILE` 覆盖：让账户/代理文件落在会话文件同目录。
pub(crate) fn sibling_of_session_override(name: &str) -> Option<PathBuf> {
    let session = std::env::var("TRADEX_SESSION_FILE").ok()?;
    let session = session.trim();
    if session.is_empty() {
        return None;
    }
    Some(
        Path::new(session)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from(name), |parent| parent.join(name)),
    )
}

/// 使用显式环境值解析配置目录，便于测试不同平台分支。
pub(crate) fn resolve_config_dir<E>(
    platform: ConfigPlatform,
    override_dir: Option<OsString>,
    env: E,
) -> Option<PathBuf>
where
    E: Fn(&str) -> Option<OsString>,
{
    if let Some(dir) = non_empty_path(override_dir) {
        return Some(dir);
    }
    match platform {
        ConfigPlatform::Windows => non_empty_path(env("APPDATA")).map(|dir| dir.join("tradex")),
        ConfigPlatform::MacOs => non_empty_path(env("HOME")).map(|home| {
            home.join("Library")
                .join("Application Support")
                .join("tradex")
        }),
        ConfigPlatform::Unix => {
            if let Some(config_home) = non_empty_path(env("XDG_CONFIG_HOME")) {
                Some(config_home.join("tradex"))
            } else {
                non_empty_path(env("HOME")).map(|home| home.join(".config").join("tradex"))
            }
        }
    }
}

fn non_empty_path(value: Option<OsString>) -> Option<PathBuf> {
    value
        .filter(|value| !value.to_string_lossy().trim().is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
pub(crate) fn temp_test_path(prefix: &str) -> PathBuf {
    let target_root = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("workspace root")
                .join("target")
        });
    let root = target_root.join("tmp").join("trade-app-tests");
    std::fs::create_dir_all(&root).expect("create test temp dir");
    root.join(format!(
        "{prefix}-{}-{}.json",
        std::process::id(),
        uuid::Uuid::new_v4()
    ))
}

#[cfg(test)]
mod tests {
    use super::{ConfigPlatform, resolve_config_dir};
    use std::{ffi::OsString, path::PathBuf};

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| OsString::from(value))
        }
    }

    #[test]
    fn resolves_platform_config_directories() {
        let windows = resolve_config_dir(
            ConfigPlatform::Windows,
            None,
            env(&[("APPDATA", r"C:\Users\demo\AppData\Roaming")]),
        )
        .expect("windows dir");
        assert!(windows.ends_with("tradex"));
        assert_eq!(
            windows,
            PathBuf::from(r"C:\Users\demo\AppData\Roaming").join("tradex")
        );

        let mac = resolve_config_dir(ConfigPlatform::MacOs, None, env(&[("HOME", "/Users/demo")]))
            .expect("mac dir");
        assert_eq!(
            mac,
            PathBuf::from("/Users/demo")
                .join("Library")
                .join("Application Support")
                .join("tradex")
        );

        let linux_xdg = resolve_config_dir(
            ConfigPlatform::Unix,
            None,
            env(&[
                ("XDG_CONFIG_HOME", "/home/demo/.custom"),
                ("HOME", "/home/demo"),
            ]),
        )
        .expect("xdg dir");
        assert_eq!(
            linux_xdg,
            PathBuf::from("/home/demo/.custom").join("tradex")
        );

        let linux_home =
            resolve_config_dir(ConfigPlatform::Unix, None, env(&[("HOME", "/home/demo")]))
                .expect("home dir");
        assert_eq!(
            linux_home,
            PathBuf::from("/home/demo").join(".config").join("tradex")
        );
    }

    #[test]
    fn explicit_override_wins_on_every_platform() {
        for platform in [
            ConfigPlatform::Windows,
            ConfigPlatform::MacOs,
            ConfigPlatform::Unix,
        ] {
            assert_eq!(
                resolve_config_dir(
                    platform,
                    Some(OsString::from("/custom/tradex")),
                    env(&[("APPDATA", r"C:\AppData"), ("HOME", "/home/demo")]),
                ),
                Some(PathBuf::from("/custom/tradex"))
            );
        }
    }

    #[test]
    fn missing_environment_returns_none() {
        assert_eq!(
            resolve_config_dir(ConfigPlatform::Windows, None, env(&[])),
            None
        );
        assert_eq!(
            resolve_config_dir(ConfigPlatform::MacOs, None, env(&[])),
            None
        );
        assert_eq!(
            resolve_config_dir(ConfigPlatform::Unix, None, env(&[])),
            None
        );
    }
}
