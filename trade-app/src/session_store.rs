//! 本地登录令牌暂存。
//!
//! 登录或连接成功后将服务地址与会话令牌写入用户配置目录，应用重启时读取并
//! 通过 `/auth/me` 校验；令牌失效时删除文件并回到登录页面。

use std::{
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

/// 暂存到本地的登录会话信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedSession {
    pub(crate) base_url: String,
    pub(crate) token: String,
}

fn session_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("TRADEX_SESSION_FILE")
        && !path.trim().is_empty()
    {
        return Some(PathBuf::from(path));
    }
    if cfg!(target_os = "windows") {
        return std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join("tradex").join("session.json"));
    }
    if let Some(config_home) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(
            PathBuf::from(config_home)
                .join("tradex")
                .join("session.json"),
        );
    }
    if let Some(home) = std::env::var_os("HOME") {
        return Some(
            PathBuf::from(home)
                .join(".config")
                .join("tradex")
                .join("session.json"),
        );
    }
    std::env::current_dir()
        .ok()
        .map(|dir| dir.join(".tradex-session.json"))
}

/// 读取暂存的登录会话；文件不存在或内容无效时返回 `None`，无效文件会被清理。
pub(crate) fn load() -> Option<SavedSession> {
    let path = session_path()?;
    match load_from(&path) {
        Ok(session) => session,
        Err(_) => {
            let _ = std::fs::remove_file(&path);
            None
        }
    }
}

/// 保存登录会话到本地文件。
pub(crate) fn save(session: &SavedSession) -> io::Result<()> {
    let path = session_path()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "无法确定本地会话存储路径"))?;
    save_to(&path, session)
}

/// 删除本地暂存的登录会话。
pub(crate) fn clear() {
    if let Some(path) = session_path() {
        clear_from(&path);
    }
}

fn clear_from(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn load_from(path: &Path) -> io::Result<Option<SavedSession>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let session: SavedSession = serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            if session.base_url.trim().is_empty() || session.token.trim().is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "暂存的会话信息不完整",
                ));
            }
            Ok(Some(session))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn save_to(path: &Path, session: &SavedSession) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(session)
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
    use super::{SavedSession, clear_from, load_from, save_to};

    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "tradex-session-{name}-{}-{}.json",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        path
    }

    #[test]
    fn saves_loads_and_clears_session() {
        let path = temp_path("roundtrip");
        let session = SavedSession {
            base_url: "http://localhost:3000".to_owned(),
            token: "test-token".to_owned(),
        };
        save_to(&path, &session).expect("save session");
        assert_eq!(load_from(&path).expect("load session"), Some(session));
        clear_from(&path);
        assert_eq!(load_from(&path).expect("load cleared"), None);
    }

    #[test]
    fn rejects_incomplete_session_file() {
        let path = temp_path("invalid");
        std::fs::write(&path, r#"{"base_url":"http://localhost:3000","token":""}"#)
            .expect("write invalid session");
        assert!(load_from(&path).is_err());
        let _ = std::fs::remove_file(path);
    }
}
