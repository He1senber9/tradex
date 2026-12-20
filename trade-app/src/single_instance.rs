//! 全局单实例保护。
//!
//! 通过在回环地址上独占绑定固定端口实现：进程存活期间端口保持占用，进程退出或
//! 异常终止后由操作系统自动释放，不依赖锁文件清理。第二个实例启动时会收到
//! `AddrInUse` 并立即退出。

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};

/// 单实例检测使用的回环端口。
///
/// 选择高位端口，避免与常见本地服务冲突。
pub(crate) const APP_INSTANCE_PORT: u16 = 47821;

/// 单实例保护错误。
#[derive(Debug, thiserror::Error)]
pub(crate) enum SingleInstanceError {
    /// 已有另一个实例正在运行。
    #[error("trade-app 已在运行，只允许一个进程实例")]
    AlreadyRunning,
    /// 端口绑定失败（非占用原因）。
    #[error("无法绑定单实例检测端口 {port}: {source}")]
    Bind {
        /// 尝试绑定的端口。
        port: u16,
        /// 底层 I/O 错误。
        #[source]
        source: io::Error,
    },
}

/// 进程生命周期内持有的单实例锁。
#[derive(Debug)]
pub(crate) struct SingleInstanceGuard {
    _listener: TcpListener,
}

impl SingleInstanceGuard {
    /// 尝试获取全局单实例锁。
    ///
    /// # Errors
    ///
    /// 端口已被占用时返回 [`SingleInstanceError::AlreadyRunning`]；其他绑定失败
    /// 返回 [`SingleInstanceError::Bind`]。
    pub(crate) fn acquire(port: u16) -> Result<Self, SingleInstanceError> {
        Self::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), port)
    }

    fn bind(addr: SocketAddr, port: u16) -> Result<Self, SingleInstanceError> {
        match TcpListener::bind(addr) {
            Ok(listener) => Ok(Self {
                _listener: listener,
            }),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                Err(SingleInstanceError::AlreadyRunning)
            }
            Err(source) => Err(SingleInstanceError::Bind { port, source }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_instance_is_rejected() {
        let (first, port) = {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral");
            let port = listener.local_addr().expect("local addr").port();
            drop(listener);
            (
                SingleInstanceGuard::acquire(port).expect("first guard"),
                port,
            )
        };

        let error = SingleInstanceGuard::acquire(port).expect_err("second instance rejected");
        assert!(matches!(error, SingleInstanceError::AlreadyRunning));
        drop(first);

        let reacquired = SingleInstanceGuard::acquire(port).expect("port released after drop");
        drop(reacquired);
    }
}
