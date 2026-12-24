//! 本地交易所请求代理配置暂存。
//!
//! 桌面端保存代理开关与地址到用户配置目录，应用重启后恢复；连接服务时会把
//! 本地配置同步到 `trade-web`。默认关闭代理并预填本地代理地址。

use std::{
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

/// 默认本地代理地址。
pub(crate) const DEFAULT_PROXY_URL: &str = "http://127.0.0.1:7897";

/// 暂存到本地的代理配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedProxySetting {
    #[serde(default)]
    pub(crate) enabled: bool,
    pub(crate) proxy_url: String,
}

impl Default for SavedProxySetting {
    fn default() -> Self {
        Self {
            enabled: false,
            proxy_url: DEFAULT_PROXY_URL.to_owned(),
        }
    }
}

fn proxy_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("TRADEX_PROXY_FILE")
        && !path.trim().is_empty()
    {
        return Some(PathBuf::from(path));
    }
    if let Some(path) = crate::config_path::sibling_of_session_override("proxy.json") {
        return Some(path);
    }
    if let Some(path) = crate::config_path::config_file("proxy.json") {
        return Some(path);
    }
    std::env::current_dir()
        .ok()
        .map(|dir| dir.join(".tradex-proxy.json"))
}

/// 读取本地代理配置；文件不存在或损坏时返回默认配置（关闭 + 本地代理）。
pub(crate) fn load() -> SavedProxySetting {
    let Some(path) = proxy_path() else {
        return SavedProxySetting::default();
    };
    match load_from(&path) {
        Ok(setting) => setting,
        Err(_) => {
            let _ = std::fs::remove_file(&path);
            SavedProxySetting::default()
        }
    }
}

/// 保存本地代理配置。
pub(crate) fn save(setting: &SavedProxySetting) -> io::Result<()> {
    let path = proxy_path()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "无法确定本地代理配置存储路径"))?;
    save_to(&path, setting)
}

fn load_from(path: &Path) -> io::Result<SavedProxySetting> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(SavedProxySetting::default()),
        Err(error) => Err(error),
    }
}

fn save_to(path: &Path, setting: &SavedProxySetting) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(setting)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(&bytes)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, &bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_PROXY_URL, SavedProxySetting, load_from, save_to};

    #[test]
    fn defaults_to_disabled_local_proxy() {
        let setting = SavedProxySetting::default();
        assert!(!setting.enabled);
        assert_eq!(setting.proxy_url, DEFAULT_PROXY_URL);
    }

    #[test]
    fn saves_and_loads_proxy_setting() {
        let path = crate::config_path::temp_test_path("tradex-proxy");
        let setting = SavedProxySetting {
            enabled: true,
            proxy_url: "http://127.0.0.1:7890".to_owned(),
        };
        save_to(&path, &setting).expect("save proxy setting");
        assert_eq!(load_from(&path).expect("load proxy setting"), setting);
        let _ = std::fs::remove_file(path);
    }
}
