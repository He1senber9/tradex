//! 本地交易所子账户暂存。
//!
//! 账户管理中的币安 / OKX 子账户列表保存在用户配置目录，文件权限与登录会话
//! 一致；凭证仅用于本地账户列表，不写入日志。

use std::{
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use trade_domain::models::exchange_account::ExchangeAccountKind;
use uuid::Uuid;

/// 支持的交易所子账户类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ExchangeProvider {
    Binance,
    Okx,
}

impl ExchangeProvider {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Binance => "币安",
            Self::Okx => "OKX",
        }
    }

    pub(crate) const fn account_type_label(self) -> &'static str {
        match self {
            Self::Binance => "币安子账户",
            Self::Okx => "OKX 子账户",
        }
    }

    pub(crate) const fn default_name(self) -> &'static str {
        match self {
            Self::Binance => "币安子账户",
            Self::Okx => "OKX 子账户",
        }
    }
}

/// 账户列表中保存的交易所子账户。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedExchangeAccount {
    pub(crate) id: Uuid,
    pub(crate) provider: ExchangeProvider,
    /// 币安账户类型（现货 / 合约）；OKX 统一账户忽略。
    #[serde(default)]
    pub(crate) account_kind: ExchangeAccountKind,
    pub(crate) account_name: String,
    pub(crate) api_key: String,
    pub(crate) api_secret: String,
    #[serde(default)]
    pub(crate) passphrase: String,
}

fn accounts_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("TRADEX_ACCOUNTS_FILE")
        && !path.trim().is_empty()
    {
        return Some(PathBuf::from(path));
    }
    if let Ok(session_file) = std::env::var("TRADEX_SESSION_FILE")
        && !session_file.trim().is_empty()
    {
        return PathBuf::from(session_file)
            .parent()
            .map(|dir| dir.join("accounts.json"));
    }
    if cfg!(target_os = "windows") {
        return std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join("tradex").join("accounts.json"));
    }
    if let Some(config_home) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(
            PathBuf::from(config_home)
                .join("tradex")
                .join("accounts.json"),
        );
    }
    if let Some(home) = std::env::var_os("HOME") {
        return Some(
            PathBuf::from(home)
                .join(".config")
                .join("tradex")
                .join("accounts.json"),
        );
    }
    std::env::current_dir()
        .ok()
        .map(|dir| dir.join(".tradex-accounts.json"))
}

/// 读取本地账户列表；文件不存在或内容损坏时返回空列表。
pub(crate) fn load() -> Vec<SavedExchangeAccount> {
    let Some(path) = accounts_path() else {
        return Vec::new();
    };
    match load_from(&path) {
        Ok(accounts) => accounts,
        Err(_) => {
            let _ = std::fs::remove_file(&path);
            Vec::new()
        }
    }
}

/// 保存本地账户列表。
pub(crate) fn save(accounts: &[SavedExchangeAccount]) -> io::Result<()> {
    let path = accounts_path()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "无法确定本地账户存储路径"))?;
    save_to(&path, accounts)
}

fn load_from(path: &Path) -> io::Result<Vec<SavedExchangeAccount>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let accounts: Vec<SavedExchangeAccount> = serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            Ok(accounts)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

fn save_to(path: &Path, accounts: &[SavedExchangeAccount]) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(accounts)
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
    use super::{ExchangeProvider, SavedExchangeAccount, load_from, save_to};
    use trade_domain::models::exchange_account::ExchangeAccountKind;
    use uuid::Uuid;

    #[test]
    fn saves_and_loads_exchange_accounts() {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "tradex-accounts-{}-{}.json",
            std::process::id(),
            Uuid::new_v4()
        ));
        let accounts = vec![SavedExchangeAccount {
            id: Uuid::new_v4(),
            provider: ExchangeProvider::Binance,
            account_kind: ExchangeAccountKind::Futures,
            account_name: "测试子账户".to_owned(),
            api_key: "key".to_owned(),
            api_secret: "secret".to_owned(),
            passphrase: String::new(),
        }];
        save_to(&path, &accounts).expect("save accounts");
        assert_eq!(load_from(&path).expect("load accounts"), accounts);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn legacy_account_without_kind_defaults_to_spot() {
        let legacy = r#"[{"id":"35c19f31-c492-45f2-9f78-63c75cd31a08","provider":"binance","account_name":"bn_vann_001","api_key":"key","api_secret":"secret"}]"#;
        let accounts: Vec<SavedExchangeAccount> =
            serde_json::from_str(legacy).expect("legacy accounts parse");
        assert_eq!(accounts[0].account_kind, ExchangeAccountKind::Spot);
    }
}
