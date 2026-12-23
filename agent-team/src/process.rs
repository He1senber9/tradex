//! 子进程执行辅助：统一日志落盘、超时和退出状态。

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};

/// 记录子进程执行结果。
#[derive(Debug, Clone)]
pub struct ProcessResult {
    /// 子进程退出码；超时或被信号终止时为 `None`。
    pub exit_code: Option<i32>,
    /// 是否在超时时间内正常退出且退出码为 0。
    pub success: bool,
    /// 是否因超时被终止。
    pub timed_out: bool,
    /// 执行耗时毫秒。
    pub duration_ms: u64,
}

/// 执行子进程并把 stdout/stderr 写入日志文件。
pub fn run_logged_process(
    program: &str,
    args: &[String],
    cwd: &Path,
    env: &BTreeMap<String, String>,
    timeout_seconds: Option<u64>,
    log_path: &Path,
) -> Result<ProcessResult> {
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("创建日志目录失败: {}", parent.display()))?;
    }
    let log = fs::File::create(log_path)
        .with_context(|| format!("创建进程日志失败: {}", log_path.display()))?;
    let stderr = log
        .try_clone()
        .with_context(|| format!("复制进程日志句柄失败: {}", log_path.display()))?;

    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(stderr));

    let start = Instant::now();
    let mut child = command
        .spawn()
        .with_context(|| format!("启动进程失败: {program} (cwd={})", cwd.display()))?;
    let mut timed_out = false;
    let status = match timeout_seconds {
        Some(seconds) => {
            let timeout = Duration::from_secs(seconds);
            loop {
                if let Some(status) = child.try_wait().context("查询子进程状态失败")? {
                    break Some(status);
                }
                if start.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let status = child.wait().context("等待被终止子进程失败")?;
                    break Some(status);
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        None => Some(child.wait().context("等待子进程失败")?),
    };
    let Some(status) = status else {
        bail!("子进程未返回退出状态: {program}");
    };
    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let exit_code = status.code();
    let success = !timed_out && status.success();
    Ok(ProcessResult {
        exit_code,
        success,
        timed_out,
        duration_ms,
    })
}

/// 将进程调用格式化为可读命令文本，便于写入任务状态。
pub fn format_command(program: &str, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(program.to_owned());
    for arg in args {
        if arg.contains(char::is_whitespace) || arg.contains('"') {
            parts.push(format!("\"{}\"", arg.replace('"', "\\\"")));
        } else {
            parts.push(arg.clone());
        }
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::format_command;

    #[test]
    fn formats_commands_with_quotes_when_needed() {
        let args = vec![
            "fmt".to_owned(),
            "--all".to_owned(),
            "hello world".to_owned(),
        ];
        assert_eq!(
            format_command("cargo", &args),
            "cargo fmt --all \"hello world\""
        );
    }
}
