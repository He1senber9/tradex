//! Git、worktree 与工作区指纹操作。

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

/// 执行 git 命令并返回输出；非零退出码转为错误。
pub fn run_git(cwd: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .with_context(|| format!("执行 git 失败: cwd={}", cwd.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("git {} 失败: {}", args.join(" "), stderr.trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// 执行 git 命令并返回原始输出，由调用方检查退出码。
pub fn run_git_raw(cwd: &Path, args: &[&str]) -> Result<std::process::Output> {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .with_context(|| format!("执行 git 失败: cwd={}", cwd.display()))
}

/// 从当前工作目录解析 Git 仓库根目录。
pub fn repo_root_from_cwd() -> Result<PathBuf> {
    let cwd = std::env::current_dir().context("读取当前工作目录失败")?;
    let root = run_git(&cwd, &["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(root))
}

/// 解析主仓库根目录（即使当前位于 linked worktree 中）。
pub fn main_repo_root(repo_root: &Path) -> Result<PathBuf> {
    let common = run_git(repo_root, &["rev-parse", "--git-common-dir"])?;
    let common_path = PathBuf::from(common);
    let absolute = if common_path.is_absolute() {
        common_path
    } else {
        repo_root.join(common_path)
    };
    if absolute.file_name().is_some_and(|name| name == ".git")
        && let Some(parent) = absolute.parent()
    {
        return Ok(parent.to_path_buf());
    }
    Ok(repo_root.to_path_buf())
}

/// 解析主仓库 `.git` 公共目录（在主仓库与 linked worktree 中均可用）。
pub fn common_git_dir(repo_root: &Path) -> Result<PathBuf> {
    let common = run_git(repo_root, &["rev-parse", "--git-common-dir"])?;
    let path = PathBuf::from(common);
    let absolute = if path.is_absolute() {
        path
    } else {
        repo_root.join(path)
    };
    Ok(absolute)
}

/// 计算默认 worktree 根目录，例如 `../tradex-worktrees`。
pub fn default_worktree_root(repo_root: &Path) -> Result<PathBuf> {
    let main = main_repo_root(repo_root)?;
    let name = main
        .file_name()
        .and_then(|name| name.to_str())
        .context("无法从仓库路径解析仓库名称")?;
    let parent = main.parent().context("仓库路径没有父目录")?;
    Ok(parent.join(format!("{name}-worktrees")))
}

/// 当前工作区 HEAD 提交 SHA。
pub fn current_head(worktree: &Path) -> Result<String> {
    run_git(worktree, &["rev-parse", "HEAD"])
}

/// 判断本地分支是否已存在。
pub fn branch_exists(worktree: &Path, branch: &str) -> Result<bool> {
    ref_exists(worktree, &format!("refs/heads/{branch}"))
}

/// 判断远端 `origin` 是否存在分支引用；本地同名分支不能证明远端目标分支存在。
pub fn branch_ref_exists(repo_root: &Path, branch: &str) -> Result<bool> {
    let refspec = format!("refs/heads/{branch}");
    let output = run_git_raw(repo_root, &["ls-remote", "--heads", "origin", &refspec])?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("查询远端分支失败（origin/{branch}）: {}", stderr.trim());
    }
    Ok(!String::from_utf8_lossy(&output.stdout).trim().is_empty())
}

/// 解析 `git worktree add -b <new> <path> <start-point>` 的起点。
/// 优先使用本地 `refs/heads/<branch>`，其次使用远端跟踪 `origin/<branch>`。
pub fn resolve_branch_start_point(repo_root: &Path, branch: &str) -> Result<String> {
    if branch.trim().is_empty() {
        bail!("基线分支不能为空");
    }
    if ref_exists(repo_root, &format!("refs/heads/{branch}"))? {
        return Ok(branch.to_owned());
    }
    if ref_exists(repo_root, &format!("refs/remotes/origin/{branch}"))? {
        return Ok(format!("origin/{branch}"));
    }
    bail!("基线分支不存在: `{branch}`")
}

fn ref_exists(repo_root: &Path, reference: &str) -> Result<bool> {
    let output = run_git_raw(repo_root, &["show-ref", "--verify", "--quiet", reference])?;
    Ok(output.status.success())
}

/// 计算工作区指纹：HEAD + 状态 + 已跟踪文件 diff。
pub fn workspace_fingerprint(worktree: &Path) -> Result<(String, String)> {
    let head = current_head(worktree)?;
    let status = run_git(worktree, &["status", "--porcelain=v1"])?;
    let diff = run_git(worktree, &["diff", "HEAD", "--binary"])?;
    let mut hasher = Sha256::new();
    hasher.update(head.as_bytes());
    hasher.update(b"\n");
    hasher.update(status.as_bytes());
    hasher.update(b"\n");
    hasher.update(diff.as_bytes());
    let fingerprint = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok((head, fingerprint))
}

/// 计算工作区文件内容指纹：只覆盖当前工作树中已跟踪与未忽略的未跟踪文件内容
/// （排除任务产物目录 `docs/tasks/`），不包含 HEAD/索引状态，因此同一份文件内容在
/// 提交前后保持一致（适合绑定 UI 证据）。
pub fn worktree_content_fingerprint(worktree: &Path) -> Result<String> {
    let output = run_git_raw(
        worktree,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("git ls-files 失败: {}", stderr.trim());
    }
    let mut paths: Vec<Vec<u8>> = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty() && !path.starts_with(b"docs/tasks/"))
        .map(<[u8]>::to_vec)
        .collect();
    paths.sort();
    paths.dedup();
    let mut hasher = Sha256::new();
    for path in paths {
        hasher.update(b"path\0");
        hasher.update(&path);
        hasher.update(b"\0");
        let relative = std::str::from_utf8(&path).context("git 路径不是合法 UTF-8")?;
        let absolute = worktree.join(relative);
        let metadata = match std::fs::symlink_metadata(&absolute) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                hasher.update(b"deleted\0");
                continue;
            }
            Err(error) => {
                return Err(error).with_context(|| format!("读取工作区文件元数据失败: {relative}"));
            }
        };
        if metadata.file_type().is_symlink() {
            let target = std::fs::read_link(&absolute)
                .with_context(|| format!("读取符号链接失败: {relative}"))?;
            hasher.update(b"link\0");
            hasher.update(target.as_os_str().as_encoded_bytes());
            hasher.update(b"\0");
        } else if metadata.is_file() {
            let content = std::fs::read(&absolute)
                .with_context(|| format!("读取工作区文件失败: {relative}"))?;
            hasher.update(b"file\0");
            hasher.update((content.len() as u64).to_le_bytes());
            hasher.update(&content);
        } else {
            hasher.update(b"other\0");
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// 解析任务 worktree 路径。
pub fn resolve_worktree(repo_root: &Path, recorded: &str) -> PathBuf {
    let path = PathBuf::from(recorded);
    if path.is_absolute() {
        path
    } else {
        repo_root.join(path)
    }
}

/// 查找已检出指定本地分支的 worktree 路径。
pub fn worktree_for_branch(repo_root: &Path, branch: &str) -> Result<Option<PathBuf>> {
    let output = run_git(repo_root, &["worktree", "list", "--porcelain"])?;
    let target = format!("refs/heads/{branch}");
    let mut current_path: Option<PathBuf> = None;
    for line in output.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            current_path = Some(PathBuf::from(path));
        } else if line.strip_prefix("branch ") == Some(target.as_str())
            && let Some(path) = current_path.take()
        {
            return Ok(Some(path));
        } else if line.is_empty() {
            current_path = None;
        }
    }
    Ok(None)
}

/// 当前工作区所在的本地分支名。
pub fn current_branch(worktree: &Path) -> Result<String> {
    run_git(worktree, &["rev-parse", "--abbrev-ref", "HEAD"])
}

/// 工作区是否存在未提交变更。
pub fn is_clean(worktree: &Path) -> Result<bool> {
    let status = run_git(worktree, &["status", "--porcelain=v1"])?;
    Ok(status.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::resolve_worktree;
    use std::path::Path;

    #[test]
    fn resolves_relative_worktree_against_repo_root() {
        let resolved = resolve_worktree(Path::new("/repo"), "../wt/task");
        assert_eq!(resolved, Path::new("/repo").join("../wt/task"));
    }
}
