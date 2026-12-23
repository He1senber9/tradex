//! 任务状态、事件日志与原子持久化。

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

/// 当前 UTC 时间的 RFC3339 字符串。
pub fn now_string() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// 单个任务的完整持久化状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskState {
    /// 任务唯一标识。
    pub task_id: String,
    /// 任务类型，例如 feature / bugfix / refactor。
    #[serde(rename = "type")]
    pub task_type: String,
    /// 任务标题。
    pub title: String,
    /// 当前流程状态。
    pub phase: String,
    /// 任务分支。
    pub branch: String,
    /// 任务 worktree 路径。
    pub worktree: String,
    /// 创建分支时的基线分支。
    pub base_branch: String,
    /// 创建分支时的基线提交。
    pub base_commit: String,
    /// 创建时间。
    pub created_at: String,
    /// 最近更新时间。
    pub updated_at: String,
    /// 各状态失败重试次数。
    #[serde(default)]
    pub attempts: BTreeMap<String, u32>,
    /// 人工审批记录。
    #[serde(default)]
    pub approvals: BTreeMap<String, ApprovalRecord>,
    /// 最近一次各门禁执行记录。
    #[serde(default)]
    pub gates: BTreeMap<String, GateRecord>,
    /// GitHub Issue/PR 关联信息。
    #[serde(default)]
    pub github: GithubState,
    /// 状态迁移历史。
    #[serde(default)]
    pub history: Vec<HistoryEvent>,
}

/// 人工审批记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRecord {
    /// 审批人。
    pub by: String,
    /// 审批时间。
    pub approved_at: String,
    /// 备注。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// 门禁执行记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateRecord {
    /// 门禁名称。
    pub gate: String,
    /// passed / failed。
    pub status: String,
    /// 进程退出码。
    pub exit_code: Option<i32>,
    /// 是否超时。
    #[serde(default)]
    pub timed_out: bool,
    /// 耗时毫秒。
    pub duration_ms: u64,
    /// 执行命令文本。
    pub command: String,
    /// 日志相对任务目录路径。
    pub log: String,
    /// 执行时的 HEAD 提交。
    pub git_head: String,
    /// 执行时的工作区指纹。
    pub fingerprint: String,
    /// 执行时间。
    pub executed_at: String,
}

/// GitHub Issue/PR 关联状态。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubState {
    /// Issue 编号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_number: Option<u64>,
    /// Issue URL。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_url: Option<String>,
    /// PR 编号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_number: Option<u64>,
    /// PR URL。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
}

/// 状态迁移历史事件。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEvent {
    /// 发生时间。
    pub at: String,
    /// 原状态。
    pub from: String,
    /// 目标状态。
    pub to: String,
    /// 触发者。
    pub actor: String,
    /// 原因。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// 任务目录存储访问器。
#[derive(Debug, Clone)]
pub struct TaskStore {
    /// 当前仓库根目录。
    pub repo_root: PathBuf,
    /// 任务目录 `docs/tasks/<id>`。
    pub task_dir: PathBuf,
    /// 任务 ID。
    pub id: String,
}

impl TaskStore {
    /// 打开已有任务并确认状态文件存在。
    pub fn open(repo_root: &Path, id: &str) -> Result<Self> {
        validate_task_id(id)?;
        let task_dir = repo_root.join("docs").join("tasks").join(id);
        if !task_dir.join("state.json").is_file() {
            bail!(
                "任务 {} 不存在或缺少 state.json: {}",
                id,
                task_dir.display()
            );
        }
        Ok(Self {
            repo_root: repo_root.to_path_buf(),
            task_dir,
            id: id.to_owned(),
        })
    }

    /// 构造尚未写入磁盘的新任务存储访问器。
    pub fn new(repo_root: &Path, id: &str) -> Result<Self> {
        validate_task_id(id)?;
        Ok(Self {
            repo_root: repo_root.to_path_buf(),
            task_dir: repo_root.join("docs").join("tasks").join(id),
            id: id.to_owned(),
        })
    }

    /// 读取任务状态。
    pub fn load(&self) -> Result<TaskState> {
        let path = self.task_dir.join("state.json");
        let content = fs::read_to_string(&path)
            .with_context(|| format!("读取任务状态失败: {}", path.display()))?;
        serde_json::from_str(&content)
            .with_context(|| format!("解析任务状态失败: {}", path.display()))
    }

    /// 原子写入任务状态。
    pub fn save(&self, state: &TaskState) -> Result<()> {
        let path = self.task_dir.join("state.json");
        let content = serde_json::to_string_pretty(state).context("序列化任务状态失败")?;
        let temp = self.task_dir.join("state.json.tmp");
        fs::write(&temp, content)
            .with_context(|| format!("写入临时状态文件失败: {}", temp.display()))?;
        fs::rename(&temp, &path)
            .with_context(|| format!("替换任务状态文件失败: {}", path.display()))?;
        Ok(())
    }

    /// 追加结构化事件到 `events.jsonl`。
    pub fn append_event(&self, event: &serde_json::Value) -> Result<()> {
        let path = self.task_dir.join("events.jsonl");
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("打开事件日志失败: {}", path.display()))?;
        writeln!(file, "{}", serde_json::to_string(event)?)
            .with_context(|| format!("写入事件日志失败: {}", path.display()))?;
        Ok(())
    }

    /// 获取任务级互斥锁，防止并发修改状态。
    pub fn lock(&self) -> Result<TaskLock> {
        let path = self.task_dir.join("state.lock");
        match OpenOptions::new().create_new(true).write(true).open(&path) {
            Ok(_) => Ok(TaskLock { path }),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                bail!("任务 {} 正在被其他进程操作（存在 state.lock）", self.id)
            }
            Err(error) => Err(error).with_context(|| format!("创建任务锁失败: {}", path.display())),
        }
    }

    /// 返回任务目录下产物的路径。
    pub fn artifact_path(&self, name: &str) -> Result<PathBuf> {
        validate_relative_artifact(name)?;
        Ok(self.task_dir.join(name))
    }

    /// 构造状态事件载荷。
    pub fn state_event(
        &self,
        event_type: &str,
        actor: &str,
        detail: serde_json::Value,
    ) -> serde_json::Value {
        serde_json::json!({
            "ts": now_string(),
            "type": event_type,
            "task": self.id,
            "actor": actor,
            "detail": detail,
        })
    }
}

/// 任务状态修改锁，离开作用域时自动删除锁文件。
pub struct TaskLock {
    path: PathBuf,
}

impl Drop for TaskLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// 校验任务 ID 只包含安全字符，避免路径穿越。
pub fn validate_task_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
    {
        bail!("非法任务 ID: {id}（仅允许 ASCII 字母、数字、-、_）");
    }
    Ok(())
}

/// 校验任务产物是任务目录内的简单相对路径。
pub fn validate_relative_artifact(name: &str) -> Result<()> {
    let path = Path::new(name);
    if name.is_empty() || path.is_absolute() {
        bail!("非法任务产物路径: {name}");
    }
    if path
        .components()
        .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        bail!("任务产物路径不能包含相对跳转: {name}");
    }
    Ok(())
}

/// 创建任务目录的初始事件文件（若不存在）。
pub fn ensure_events_file(store: &TaskStore) -> Result<()> {
    fs::create_dir_all(&store.task_dir)
        .with_context(|| format!("创建任务目录失败: {}", store.task_dir.display()))?;
    let path = store.task_dir.join("events.jsonl");
    if !path.exists() {
        File::create(&path).with_context(|| format!("创建事件日志失败: {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{now_string, validate_relative_artifact, validate_task_id};

    #[test]
    fn validates_task_and_artifact_paths() {
        assert!(validate_task_id("feature-profit-weekly").is_ok());
        assert!(validate_task_id("../escape").is_err());
        assert!(validate_relative_artifact("logs/qa.log").is_ok());
        assert!(validate_relative_artifact("../secret").is_err());
        assert!(validate_relative_artifact("/abs").is_err());
        assert!(now_string().ends_with('Z'));
    }
}
