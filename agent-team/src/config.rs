//! 配置模型、YAML 加载与一致性校验。

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// 配置目录相对仓库根目录的路径。
pub const CONFIG_DIR: &str = "agent-team/config";
/// 角色、模板与配置所在目录的相对路径。
pub const TEAM_DIR: &str = "agent-team";

/// 团队状态机与分支配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeamConfig {
    /// 配置协议版本。
    pub version: u32,
    /// 默认集成分支（也是仓库默认分支）。
    pub default_branch: String,
    /// 长期分支、发布/热修分支与版本号规则。
    #[serde(default)]
    pub branch_policy: BranchPolicyConfig,
    /// 任务类型到分支前缀的映射。
    pub branch_prefixes: BTreeMap<String, String>,
    /// 状态定义。
    pub states: BTreeMap<String, StateConfig>,
    /// GitHub 集成策略。
    #[serde(default)]
    pub github: GithubConfig,
    /// PR 自动评审/修复/合并策略。
    #[serde(default)]
    pub auto_merge: AutoMergeConfig,
}

/// 分支策略配置：集成分支、生产分支与发布/热修前缀。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BranchPolicyConfig {
    /// 长期集成分支（也是默认分支）。
    pub integration: String,
    /// 长期生产分支。
    pub production: String,
    /// 发布分支前缀，格式 `<prefix>x.y.z`。
    pub release_prefix: String,
    /// 热修分支前缀，格式 `<prefix>x.y.z`。
    pub hotfix_prefix: String,
    /// 回合并冲突解决分支前缀，格式 `<prefix><描述>`，目标固定为集成分支且禁止自动合并。
    pub backmerge_prefix: String,
    /// 版本号段数，固定为 3。
    pub version_segments: u32,
}

impl Default for BranchPolicyConfig {
    fn default() -> Self {
        Self {
            integration: "dev".to_owned(),
            production: "main".to_owned(),
            release_prefix: "release/".to_owned(),
            hotfix_prefix: "hotfix/".to_owned(),
            backmerge_prefix: "backmerge/".to_owned(),
            version_segments: 3,
        }
    }
}

/// PR 自动修复与合并配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutoMergeConfig {
    /// 是否允许自动合并通过评审和 CI 的 PR。
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 合并方式：squash / merge / rebase。
    #[serde(default = "default_merge_method")]
    pub merge_method: String,
    /// 合并后是否删除远端分支。
    #[serde(default = "default_true")]
    pub delete_branch: bool,
    /// 单次自动维护中允许的评审-修复轮次上限。
    #[serde(default = "default_max_rounds")]
    pub max_rounds: u32,
}

impl Default for AutoMergeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            merge_method: default_merge_method(),
            delete_branch: true,
            max_rounds: default_max_rounds(),
        }
    }
}

fn default_merge_method() -> String {
    "squash".to_owned()
}

fn default_max_rounds() -> u32 {
    3
}

/// GitHub 集成开关。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GithubConfig {
    /// 流程到达终止状态时是否自动同步 Issue/评论并创建 PR。
    #[serde(default = "default_true")]
    pub auto_pr_on_complete: bool,
}

impl Default for GithubConfig {
    fn default() -> Self {
        Self {
            auto_pr_on_complete: true,
        }
    }
}

fn default_true() -> bool {
    true
}

/// 单个流程状态定义。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateConfig {
    /// 负责该状态的角色名称。
    pub owner: String,
    /// 离开该状态前必须存在的任务产物。
    #[serde(default)]
    pub required_artifacts: Vec<String>,
    /// 离开该状态前必须通过的显式门禁列表。
    #[serde(default)]
    pub gates: Vec<String>,
    /// 离开该状态前必须通过的门禁配置 profile。
    #[serde(default)]
    pub profile: Option<String>,
    /// 离开该状态前必须存在的人工审批名称。
    #[serde(default)]
    pub approval: Option<String>,
    /// 正常下一状态。
    #[serde(default)]
    pub next: Option<String>,
    /// 失败/退回状态。
    #[serde(default)]
    pub on_failure: Option<String>,
    /// 同一阶段允许的最大重试次数。
    #[serde(default)]
    pub max_attempts: Option<u32>,
    /// 是否为终止状态。
    #[serde(default)]
    pub terminal: bool,
}

/// 可执行门禁配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatesConfig {
    /// 门禁名称到命令配置的映射。
    pub gates: BTreeMap<String, GateConfig>,
    /// 门禁 profile 到门禁名称列表的映射。
    pub profiles: BTreeMap<String, Vec<String>>,
}

/// 单个门禁命令配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateConfig {
    /// 可执行程序。
    pub program: String,
    /// 命令参数。
    #[serde(default)]
    pub args: Vec<String>,
    /// 额外环境变量。
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// 超时时间（秒）。
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}

/// 外部 Agent CLI 适配配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolConfig {
    /// 工具名称。
    pub name: String,
    /// 可执行程序。
    pub program: String,
    /// 参数模板；必须包含 `{prompt}` 占位符。
    #[serde(default)]
    pub args: Vec<String>,
    /// 额外环境变量。
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// 超时时间（秒）。
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}

/// 已配置名称的 Agent 定义与 Issue 路由配置。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentsConfig {
    /// 具名 Agent 列表。
    pub agents: Vec<AgentConfig>,
    /// Issue 路由策略。
    #[serde(default)]
    pub issue_routing: IssueRoutingConfig,
}

/// 具名 Agent 定义。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConfig {
    /// Agent 唯一标识。
    pub id: String,
    /// Agent 展示名称。
    pub name: String,
    /// 对应流程角色名称。
    pub role: String,
    /// 可选 GitHub 账号名，用于 Issue 指派。
    #[serde(default)]
    pub github_login: Option<String>,
    /// 负责的代码路径前缀。
    #[serde(default)]
    pub areas: Vec<String>,
}

/// Issue 自动路由配置。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IssueRoutingConfig {
    /// 没有匹配到 area 时默认指派的 Agent ID。
    #[serde(default = "default_routing_agent")]
    pub default_agent: String,
    /// 自动创建 Issue 的评审级别。
    #[serde(default = "default_issue_severities")]
    pub issue_severities: Vec<String>,
}

impl Default for IssueRoutingConfig {
    fn default() -> Self {
        Self {
            default_agent: default_routing_agent(),
            issue_severities: default_issue_severities(),
        }
    }
}

fn default_routing_agent() -> String {
    "implementer".to_owned()
}

fn default_issue_severities() -> Vec<String> {
    vec!["P0".to_owned(), "P1".to_owned()]
}

impl AgentsConfig {
    /// 按 ID 查询具名 Agent。
    pub fn by_id(&self, id: &str) -> Option<&AgentConfig> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    /// 按 ID 或展示名称（大小写不敏感）查询具名 Agent。
    pub fn find(&self, key: &str) -> Option<&AgentConfig> {
        self.by_id(key).or_else(|| {
            self.agents
                .iter()
                .find(|agent| agent.name.eq_ignore_ascii_case(key))
        })
    }

    /// 按流程角色查询第一个具名 Agent。
    pub fn first_by_role(&self, role: &str) -> Option<&AgentConfig> {
        self.agents.iter().find(|agent| agent.role == role)
    }

    /// 根据文件路径匹配负责的开发者 Agent，未命中时使用默认 Agent。
    pub fn route_for_file(&self, file: Option<&str>) -> Option<&AgentConfig> {
        if let Some(file) = file {
            let normalized = file.replace('\\', "/");
            for agent in &self.agents {
                if agent.role != "implementer" {
                    continue;
                }
                if agent.areas.iter().any(|area| {
                    let area = area.trim_end_matches('/');
                    normalized == area || normalized.starts_with(&format!("{area}/"))
                }) {
                    return Some(agent);
                }
            }
        }
        self.by_id(&self.issue_routing.default_agent)
    }
}

/// 已加载并解析的全部团队配置。
#[derive(Debug, Clone)]
pub struct ConfigBundle {
    /// 当前仓库根目录。
    pub repo_root: PathBuf,
    /// 团队状态机配置。
    pub team: TeamConfig,
    /// 门禁配置。
    pub gates: GatesConfig,
    /// 具名 Agent 与 Issue 路由配置。
    pub agents: AgentsConfig,
    /// 可用工具配置。
    pub tools: BTreeMap<String, ToolConfig>,
    /// 产品界面审美评分表（`ui-rubric.yaml`，可选）。
    pub ui_rubric: Option<UiRubric>,
}

/// 产品界面审美评分表：维度、可机检项与阈值。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiRubric {
    /// 评分表版本。
    pub version: u32,
    /// 评分维度列表。
    pub dimensions: Vec<UiRubricDimension>,
    /// 视觉评审（视觉模型 / 人工兜底）配置。
    #[serde(default)]
    pub visual_review: UiVisualReview,
}

/// 单个审美评分维度。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiRubricDimension {
    /// 维度 ID（稳定标识）。
    pub id: String,
    /// 维度名称。
    pub name: String,
    /// 可机检指标字段（manifest `metrics` 中对应项，可空）。
    #[serde(default)]
    pub automated: Vec<String>,
    /// 人工/视觉评审要点。
    #[serde(default)]
    pub manual_checks: Vec<String>,
    /// 判定说明或阈值。
    #[serde(default)]
    pub threshold: String,
    /// 该维度不达标时的严重级别（P0/P1/P2/P3）。
    #[serde(default = "default_rubric_severity")]
    pub severity: String,
}

/// 视觉评审与降级策略。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UiVisualReview {
    /// 是否启用视觉模型评审。
    pub enabled: bool,
    /// 是否必须由视觉模型完成（否则允许降级）。
    pub model_required: bool,
    /// 降级路径说明。
    pub fallback: String,
}

impl Default for UiVisualReview {
    fn default() -> Self {
        Self {
            enabled: true,
            model_required: false,
            fallback: "metrics-plus-manual".to_owned(),
        }
    }
}

fn default_rubric_severity() -> String {
    "P1".to_owned()
}

impl UiRubric {
    /// 生成注入角色 prompt 的评分表摘要。
    pub fn summary(&self) -> String {
        let mut summary = String::new();
        for dimension in &self.dimensions {
            summary.push_str(&format!(
                "- `{}` {}（默认不达标级别 {}）\n",
                dimension.id, dimension.name, dimension.severity
            ));
            if !dimension.automated.is_empty() {
                summary.push_str(&format!("  - 机检：{}\n", dimension.automated.join("、")));
            }
            for check in &dimension.manual_checks {
                summary.push_str(&format!("  - 评审：{check}\n"));
            }
            if !dimension.threshold.trim().is_empty() {
                summary.push_str(&format!("  - 阈值/判定：{}\n", dimension.threshold));
            }
        }
        summary.push_str(&format!(
            "- 视觉评审：enabled={}，modelRequired={}，降级路径 `{}`（无视觉模型时必须如实记录降级事实）\n",
            self.visual_review.enabled, self.visual_review.model_required, self.visual_review.fallback
        ));
        summary
    }
}

impl ConfigBundle {
    /// 从仓库根目录加载全部配置。
    pub fn load(repo_root: &Path) -> Result<Self> {
        let config_dir = repo_root.join(CONFIG_DIR);
        let team: TeamConfig = load_yaml(&config_dir.join("team.yaml"))?;
        let gates: GatesConfig = load_yaml(&config_dir.join("gates.yaml"))?;
        let agents: AgentsConfig = load_yaml(&config_dir.join("agents.yaml"))?;
        let tools_dir = config_dir.join("tools");
        let mut tools = BTreeMap::new();
        if tools_dir.exists() {
            for entry in fs::read_dir(&tools_dir)
                .with_context(|| format!("读取工具配置目录失败: {}", tools_dir.display()))?
            {
                let entry = entry.context("读取工具配置目录项失败")?;
                let path = entry.path();
                let extension = path.extension().and_then(|value| value.to_str());
                if !matches!(extension, Some("yaml" | "yml")) {
                    continue;
                }
                let tool: ToolConfig = load_yaml(&path)?;
                let key = tool.name.clone();
                if tools.insert(key.clone(), tool).is_some() {
                    bail!("工具配置名称重复: {key}");
                }
            }
        }
        let rubric_path = config_dir.join("ui-rubric.yaml");
        let ui_rubric = if rubric_path.is_file() {
            Some(load_yaml::<UiRubric>(&rubric_path)?)
        } else {
            None
        };
        Ok(Self {
            repo_root: repo_root.to_path_buf(),
            team,
            gates,
            agents,
            tools,
            ui_rubric,
        })
    }

    /// 校验配置内部引用与仓库内必需文件。
    pub fn validate(&self) -> Result<()> {
        if let Some(rubric) = &self.ui_rubric {
            if rubric.version != 1 {
                bail!("不支持的 ui-rubric.yaml version: {}", rubric.version);
            }
            if rubric.dimensions.is_empty() {
                bail!("ui-rubric.yaml 至少需要一个评分维度");
            }
            let mut ids = BTreeSet::new();
            for dimension in &rubric.dimensions {
                if dimension.id.trim().is_empty() || dimension.name.trim().is_empty() {
                    bail!("ui-rubric.yaml 维度 id 与 name 不能为空");
                }
                if !ids.insert(dimension.id.clone()) {
                    bail!("ui-rubric.yaml 维度 id 重复: {}", dimension.id);
                }
                if !matches!(dimension.severity.as_str(), "P0" | "P1" | "P2" | "P3") {
                    bail!(
                        "ui-rubric.yaml 维度 {} 的 severity 必须是 P0/P1/P2/P3，当前: {}",
                        dimension.id,
                        dimension.severity
                    );
                }
            }
        }
        if self.team.version != 1 {
            bail!("不支持的 team.yaml version: {}", self.team.version);
        }
        if self.team.default_branch.trim().is_empty() {
            bail!("default_branch 不能为空");
        }
        let policy = &self.team.branch_policy;
        for (field, value) in [
            ("integration", &policy.integration),
            ("production", &policy.production),
        ] {
            if value.trim().is_empty() {
                bail!("branch_policy.{field} 不能为空");
            }
            if value.contains('/') || value.chars().any(char::is_whitespace) {
                bail!("branch_policy.{field} 非法: `{value}`（长期分支名不能包含 `/` 或空白）");
            }
        }
        if policy.integration == policy.production {
            bail!(
                "branch_policy.integration 与 production 不能相同: `{}`",
                policy.integration
            );
        }
        if self.team.default_branch != policy.integration {
            bail!(
                "默认分支必须为集成分支 `{}`，当前 default_branch: `{}`",
                policy.integration,
                self.team.default_branch
            );
        }
        for (field, prefix) in [
            ("release_prefix", &policy.release_prefix),
            ("hotfix_prefix", &policy.hotfix_prefix),
            ("backmerge_prefix", &policy.backmerge_prefix),
        ] {
            if prefix.trim().is_empty() {
                bail!("branch_policy.{field} 不能为空");
            }
            if !prefix.ends_with('/') {
                bail!("branch_policy.{field} 必须以 `/` 结尾: `{prefix}`");
            }
            let base = prefix.trim_end_matches('/');
            if base == policy.integration || base == policy.production {
                bail!("branch_policy.{field} 不能与长期分支名冲突: `{prefix}`");
            }
        }
        if policy.release_prefix == policy.hotfix_prefix
            || policy.release_prefix == policy.backmerge_prefix
            || policy.hotfix_prefix == policy.backmerge_prefix
        {
            bail!(
                "branch_policy 的 release_prefix、hotfix_prefix 与 backmerge_prefix 不能相同: `{}`, `{}`, `{}`",
                policy.release_prefix,
                policy.hotfix_prefix,
                policy.backmerge_prefix
            );
        }
        let prefix_pairs = [
            ("release_prefix", policy.release_prefix.as_str()),
            ("hotfix_prefix", policy.hotfix_prefix.as_str()),
            ("backmerge_prefix", policy.backmerge_prefix.as_str()),
        ];
        for (index, (field_a, prefix_a)) in prefix_pairs.iter().enumerate() {
            for (field_b, prefix_b) in prefix_pairs.iter().skip(index + 1) {
                if prefix_a.starts_with(prefix_b) || prefix_b.starts_with(prefix_a) {
                    bail!(
                        "branch_policy.{field_a} 与 {field_b} 不能存在前缀包含关系: `{prefix_a}` 与 `{prefix_b}`"
                    );
                }
            }
        }
        if policy.version_segments != 3 {
            bail!(
                "branch_policy.version_segments 仅支持 3（x.y.z 三段版本号），当前: {}",
                policy.version_segments
            );
        }
        if self.team.branch_prefixes.is_empty() {
            bail!("branch_prefixes 不能为空");
        }
        for (kind, prefix) in &self.team.branch_prefixes {
            if kind.trim().is_empty() || prefix.trim().is_empty() {
                bail!("branch_prefixes 包含空的类型或前缀");
            }
            if matches!(kind.as_str(), "release" | "hotfix") {
                bail!(
                    "branch_prefixes 不得使用保留任务类型 `{kind}`（发布/热修由 branch_policy 管理）"
                );
            }
            if prefix.starts_with(&policy.release_prefix)
                || prefix.starts_with(&policy.hotfix_prefix)
                || prefix.starts_with(&policy.backmerge_prefix)
            {
                bail!(
                    "branch_prefixes.{kind} 不能以 `{}`、`{}` 或 `{}` 开头: `{prefix}`",
                    policy.release_prefix,
                    policy.hotfix_prefix,
                    policy.backmerge_prefix
                );
            }
            let base = prefix.trim_end_matches('/');
            if base == policy.integration || base == policy.production {
                bail!("branch_prefixes.{kind} 不能使用长期分支名作为前缀: `{prefix}`");
            }
        }
        if !self.team.states.contains_key("intake") {
            bail!("states 必须包含初始状态 intake");
        }
        for name in self.gates.gates.keys() {
            if name.trim().is_empty() {
                bail!("门禁名称不能为空");
            }
        }
        for (profile, names) in &self.gates.profiles {
            for name in names {
                if !self.gates.gates.contains_key(name) {
                    bail!("profile {profile} 引用了不存在的门禁: {name}");
                }
            }
        }
        for (name, gate) in &self.gates.gates {
            if gate.program.trim().is_empty() {
                bail!("门禁 {name} 的 program 不能为空");
            }
        }
        let mut reachable = BTreeSet::new();
        let mut queue = VecDeque::from(["intake".to_owned()]);
        while let Some(current) = queue.pop_front() {
            if !reachable.insert(current.clone()) {
                continue;
            }
            let state = self
                .team
                .states
                .get(&current)
                .with_context(|| format!("状态引用不存在: {current}"))?;
            self.validate_state(&current, state)?;
            for next in [state.next.as_ref(), state.on_failure.as_ref()]
                .into_iter()
                .flatten()
            {
                if !self.team.states.contains_key(next) {
                    bail!("状态 {current} 引用了不存在的状态: {next}");
                }
                queue.push_back(next.clone());
            }
        }
        for name in self.team.states.keys() {
            if !reachable.contains(name) {
                bail!("状态 {name} 从 intake 不可达");
            }
        }
        for (name, tool) in &self.tools {
            if tool.name.trim().is_empty() || tool.program.trim().is_empty() {
                bail!("工具 {name} 的 name/program 不能为空");
            }
            if !tool.args.iter().any(|arg| arg.contains("{prompt}")) {
                bail!("工具 {name} 的 args 必须包含 {{prompt}} 占位符");
            }
        }
        self.validate_agents()?;
        match self.team.auto_merge.merge_method.as_str() {
            "squash" | "merge" | "rebase" => {}
            other => bail!("auto_merge.merge_method 非法: {other}（支持 squash/merge/rebase）"),
        }
        if self.team.auto_merge.max_rounds == 0 {
            bail!("auto_merge.max_rounds 必须大于 0");
        }
        let team_dir = self.repo_root.join(TEAM_DIR);
        for state in self.team.states.values() {
            let role_path = team_dir.join("roles").join(format!("{}.md", state.owner));
            if !role_path.is_file() {
                bail!("缺少角色定义文件: {}", role_path.display());
            }
        }
        for template in [
            "brief.md",
            "design.md",
            "test-plan.md",
            "product-review.md",
            "review.md",
            "release.md",
            "handoff.md",
        ] {
            let path = team_dir.join("templates").join(template);
            if !path.is_file() {
                bail!("缺少模板文件: {}", path.display());
            }
        }
        for schema in [
            "task-state.schema.json",
            "gate-result.schema.json",
            "tool-config.schema.json",
            "handoff.schema.json",
        ] {
            let path = team_dir.join("schemas").join(schema);
            if !path.is_file() {
                bail!("缺少 Schema 文件: {}", path.display());
            }
            let content = fs::read_to_string(&path)
                .with_context(|| format!("读取 Schema 失败: {}", path.display()))?;
            serde_json::from_str::<serde_json::Value>(&content)
                .with_context(|| format!("Schema 不是合法 JSON: {}", path.display()))?;
        }
        Ok(())
    }

    fn validate_agents(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        for agent in &self.agents.agents {
            if agent.id.trim().is_empty()
                || !agent
                    .id
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
            {
                bail!("非法 Agent ID: {}", agent.id);
            }
            if !ids.insert(agent.id.clone()) {
                bail!("Agent ID 重复: {}", agent.id);
            }
            if agent.name.trim().is_empty() {
                bail!("Agent {} 的 name 不能为空", agent.id);
            }
            let role_path = self
                .repo_root
                .join(TEAM_DIR)
                .join("roles")
                .join(format!("{}.md", agent.role));
            if !role_path.is_file() {
                bail!("Agent {} 引用了不存在的角色: {}", agent.id, agent.role);
            }
            if let Some(login) = &agent.github_login
                && login.trim().is_empty()
            {
                bail!("Agent {} 的 github_login 不能为空字符串", agent.id);
            }
        }
        if self.agents.first_by_role("reviewer").is_none() {
            bail!("agents.yaml 必须至少配置一个 reviewer 角色 Agent");
        }
        if self
            .agents
            .by_id(&self.agents.issue_routing.default_agent)
            .is_none()
        {
            bail!(
                "issue_routing.default_agent 不存在: {}",
                self.agents.issue_routing.default_agent
            );
        }
        for severity in &self.agents.issue_routing.issue_severities {
            if !matches!(severity.as_str(), "P0" | "P1" | "P2" | "P3") {
                bail!("issue_routing.issue_severities 包含非法级别: {severity}");
            }
        }
        Ok(())
    }

    fn validate_state(&self, name: &str, state: &StateConfig) -> Result<()> {
        if state.owner.trim().is_empty() {
            bail!("状态 {name} 的 owner 不能为空");
        }
        if state.terminal {
            if state.next.is_some() {
                bail!("终止状态 {name} 不应配置 next");
            }
        } else if state.next.is_none() {
            bail!("非终止状态 {name} 必须配置 next");
        }
        if let Some(profile) = &state.profile
            && !self.gates.profiles.contains_key(profile)
        {
            bail!("状态 {name} 引用了不存在的门禁 profile: {profile}");
        }
        for gate in &state.gates {
            if !self.gates.gates.contains_key(gate) {
                bail!("状态 {name} 引用了不存在的门禁: {gate}");
            }
        }
        if state.on_failure.is_some() && state.max_attempts.is_none_or(|value| value == 0) {
            bail!("状态 {name} 配置 on_failure 时必须设置正整数 max_attempts");
        }
        Ok(())
    }

    /// 返回初始状态配置。
    pub fn initial_state(&self) -> Result<&StateConfig> {
        self.team
            .states
            .get("intake")
            .context("缺少初始状态 intake")
    }

    /// 返回任务类型对应的分支前缀。
    pub fn branch_prefix(&self, task_type: &str) -> Result<&str> {
        self.team
            .branch_prefixes
            .get(task_type)
            .map(String::as_str)
            .with_context(|| {
                format!(
                    "未知任务类型: {task_type}（可选: {}）",
                    self.team
                        .branch_prefixes
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
    }
}

fn load_yaml<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let content =
        fs::read_to_string(path).with_context(|| format!("读取配置失败: {}", path.display()))?;
    serde_norway::from_str(&content).with_context(|| format!("解析 YAML 失败: {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{ConfigBundle, TEAM_DIR, TeamConfig};
    use std::path::Path;

    fn repo_root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root")
    }

    fn valid_config() -> ConfigBundle {
        ConfigBundle::load(repo_root()).expect("load config")
    }

    #[test]
    fn repository_team_configuration_is_valid() {
        let repo_root = repo_root();
        let config = valid_config();
        config.validate().expect("validate config");
        assert_eq!(config.team.default_branch, "dev");
        assert_eq!(config.team.branch_policy.integration, "dev");
        assert_eq!(config.team.branch_policy.production, "main");
        assert_eq!(config.team.branch_policy.release_prefix, "release/");
        assert_eq!(config.team.branch_policy.hotfix_prefix, "hotfix/");
        assert_eq!(config.team.branch_policy.backmerge_prefix, "backmerge/");
        assert_eq!(config.team.branch_policy.version_segments, 3);
        assert!(config.team.states.contains_key("qa"));
        let qa = config.team.states.get("qa").expect("qa state");
        assert_eq!(qa.next.as_deref(), Some("product_review"));
        let product_review = config
            .team
            .states
            .get("product_review")
            .expect("product_review state");
        assert_eq!(product_review.owner, "product-manager");
        assert_eq!(product_review.required_artifacts, ["product-review.md"]);
        assert_eq!(product_review.on_failure.as_deref(), Some("implementing"));
        assert_eq!(product_review.max_attempts, Some(3));
        assert_eq!(product_review.next.as_deref(), Some("review"));
        let review = config.team.states.get("review").expect("review state");
        assert_eq!(review.next.as_deref(), Some("ready_for_release"));
        let product_manager = config
            .agents
            .by_id("product-manager")
            .expect("product-manager agent");
        assert_eq!(product_manager.name, "Iris");
        assert_eq!(product_manager.role, "product-manager");
        assert!(product_manager.areas.is_empty());
        assert!(product_manager.github_login.is_none());
        assert!(config.tools.contains_key("opencode"));
        assert!(config.tools.contains_key("codex"));
        assert_eq!(
            config
                .agents
                .first_by_role("reviewer")
                .map(|agent| agent.name.as_str()),
            Some("Critic")
        );
        assert_eq!(
            config
                .agents
                .route_for_file(Some("trade-app/src/main.rs"))
                .map(|agent| agent.id.as_str()),
            Some("implementer-desktop")
        );
        assert!(repo_root.join(TEAM_DIR).join("roles/product.md").is_file());
        assert!(
            repo_root
                .join(TEAM_DIR)
                .join("roles/product-manager.md")
                .is_file()
        );
        assert!(
            repo_root
                .join(TEAM_DIR)
                .join("templates/product-review.md")
                .is_file()
        );
    }

    #[test]
    fn validates_branch_policy_consistency() {
        let mut config = valid_config();
        config.team.default_branch = "main".to_owned();
        let error = config.validate().expect_err("default != integration");
        assert!(error.to_string().contains("默认分支必须为集成分支"));

        let mut config = valid_config();
        config.team.branch_policy.integration = "main".to_owned();
        let error = config.validate().expect_err("integration == production");
        assert!(error.to_string().contains("不能相同"));

        let mut config = valid_config();
        config.team.branch_policy.release_prefix = "release".to_owned();
        let error = config.validate().expect_err("prefix without slash");
        assert!(error.to_string().contains("必须以 `/` 结尾"));

        let mut config = valid_config();
        config.team.branch_policy.hotfix_prefix = "release/".to_owned();
        let error = config.validate().expect_err("same prefixes");
        assert!(error.to_string().contains("不能相同"));

        let mut config = valid_config();
        config.team.branch_policy.backmerge_prefix = "hotfix/".to_owned();
        let error = config.validate().expect_err("same backmerge prefix");
        assert!(error.to_string().contains("不能相同"));

        let mut config = valid_config();
        config.team.branch_policy.backmerge_prefix = "backmerge".to_owned();
        let error = config
            .validate()
            .expect_err("backmerge prefix without slash");
        assert!(error.to_string().contains("必须以 `/` 结尾"));

        let mut config = valid_config();
        config.team.branch_policy.version_segments = 2;
        let error = config.validate().expect_err("version segments");
        assert!(error.to_string().contains("仅支持 3"));

        let mut config = valid_config();
        config.team.branch_policy.hotfix_prefix = "release/hotfix/".to_owned();
        let error = config.validate().expect_err("nested hotfix prefix");
        assert!(error.to_string().contains("前缀包含关系"));

        let mut config = valid_config();
        config.team.branch_policy.backmerge_prefix = "release/backmerge/".to_owned();
        let error = config.validate().expect_err("nested backmerge prefix");
        assert!(error.to_string().contains("前缀包含关系"));

        let mut config = valid_config();
        config.team.branch_policy.release_prefix = "hotfix/release/".to_owned();
        let error = config.validate().expect_err("reverse nested prefix");
        assert!(error.to_string().contains("前缀包含关系"));

        let mut config = valid_config();
        config
            .team
            .branch_prefixes
            .insert("release".to_owned(), "rel/".to_owned());
        let error = config.validate().expect_err("reserved task type");
        assert!(error.to_string().contains("保留任务类型"));

        let mut config = valid_config();
        config
            .team
            .branch_prefixes
            .insert("feature".to_owned(), "release/foo/".to_owned());
        let error = config.validate().expect_err("ordinary prefix conflict");
        assert!(error.to_string().contains("不能以"));

        let mut config = valid_config();
        config
            .team
            .branch_prefixes
            .insert("feature".to_owned(), "backmerge/x".to_owned());
        let error = config.validate().expect_err("backmerge prefix conflict");
        assert!(error.to_string().contains("不能以"));

        let mut config = valid_config();
        config
            .team
            .branch_prefixes
            .insert("feature".to_owned(), "dev/".to_owned());
        let error = config.validate().expect_err("long branch prefix");
        assert!(error.to_string().contains("长期分支名"));
    }

    #[test]
    fn legacy_config_without_branch_policy_reports_actionable_error() {
        let legacy: TeamConfig = serde_norway::from_str(
            "version: 1\ndefault_branch: main\nbranch_prefixes:\n  feature: feat/\nstates: {}\n",
        )
        .expect("parse legacy team config");
        assert_eq!(legacy.branch_policy.integration, "dev");
        let mut config = valid_config();
        config.team = legacy;
        let error = config.validate().expect_err("legacy default main");
        assert!(error.to_string().contains("默认分支必须为集成分支"));
    }
}
