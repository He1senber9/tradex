//! 分支分类、版本分支命名解析与 PR 目标/流向校验（纯规则，不执行 git/gh）。

use anyhow::{Result, bail};

use crate::config::TeamConfig;

/// 分支类别。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchKind {
    /// 生产分支（`master`）。
    Production,
    /// 集成分支与默认分支（`dev`）。
    Integration,
    /// 迁移前旧分支（`main`），仅保留只读兼容。
    LegacyMain,
    /// 合法发布分支（`release/x.y.z`），携带版本号。
    Release { version: String },
    /// 合法热修分支（`hotfix/x.y.z`），携带版本号。
    Hotfix { version: String },
    /// 回合并冲突解决辅助分支（匹配 `backmerge_prefix`），仅可合入集成分支。
    BackMerge,
    /// 普通任务分支（匹配已配置任务类型前缀）。
    Task,
}

/// PR 合入流向分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrFlow {
    /// 普通任务分支 -> 集成分支，允许现有评审/修复/自动合并流程。
    AutoMerge,
    /// 发布/热修分支 -> 生产分支，必须人工发布评审，禁止自动合并。
    ManualRelease,
    /// 生产分支 -> 集成分支回合并，必须人工检查处理，禁止自动合并。
    BackMerge,
}

/// 解析 `<prefix>x.y.z` 版本分支并返回版本号；要求恰好三段非负 ASCII 整数。
pub fn parse_version_branch(branch: &str, prefix: &str) -> Result<String> {
    let expected = format!("{prefix}x.y.z");
    let Some(version) = branch.strip_prefix(prefix) else {
        bail!("非法版本分支 `{branch}`：期望格式 `{expected}`（x/y/z 为非负整数）");
    };
    let segments: Vec<&str> = version.split('.').collect();
    let valid = segments.len() == 3
        && segments
            .iter()
            .all(|segment| !segment.is_empty() && segment.chars().all(|ch| ch.is_ascii_digit()));
    if !valid {
        bail!("非法版本分支 `{branch}`：期望格式 `{expected}`（x/y/z 为非负整数）");
    }
    Ok(version.to_owned())
}

/// 将分支名分类；未知或非法命名返回明确错误，不静默归类。
pub fn classify_branch(branch: &str, team: &TeamConfig) -> Result<BranchKind> {
    if branch.trim().is_empty() {
        bail!("分支名不能为空");
    }
    if branch != branch.trim() || branch.chars().any(char::is_whitespace) {
        bail!("非法分支命名 `{branch}`：不能包含空白");
    }
    let policy = &team.branch_policy;
    if branch == policy.production {
        return Ok(BranchKind::Production);
    }
    if branch == policy.integration {
        return Ok(BranchKind::Integration);
    }
    if branch == "main" {
        return Ok(BranchKind::LegacyMain);
    }
    if let Some(rest) = branch.strip_prefix(&policy.backmerge_prefix) {
        if rest.is_empty() {
            bail!(
                "非法回合并分支 `{branch}`：`{}` 后必须包含冲突解决分支描述（例如 `{}master-into-dev`）",
                policy.backmerge_prefix,
                policy.backmerge_prefix
            );
        }
        return Ok(BranchKind::BackMerge);
    }
    if branch.starts_with(&policy.release_prefix) {
        let version = parse_version_branch(branch, &policy.release_prefix)?;
        return Ok(BranchKind::Release { version });
    }
    if branch.starts_with(&policy.hotfix_prefix) {
        let version = parse_version_branch(branch, &policy.hotfix_prefix)?;
        return Ok(BranchKind::Hotfix { version });
    }
    for prefix in team.branch_prefixes.values() {
        if let Some(rest) = branch.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return Ok(BranchKind::Task);
        }
    }
    let prefixes = team
        .branch_prefixes
        .values()
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    bail!(
        "未知或非法分支命名 `{branch}`：普通任务需匹配已配置前缀 [{prefixes}]，发布/热修需符合 `{}x.y.z` 或 `{}x.y.z`，回合并需符合 `{}<描述>`",
        policy.release_prefix,
        policy.hotfix_prefix,
        policy.backmerge_prefix
    )
}

/// 解析 PR 目标分支：普通任务 -> 集成分支；`release`/`hotfix` -> 生产分支。
pub fn resolve_pr_target(branch: &str, team: &TeamConfig) -> Result<String> {
    let policy = &team.branch_policy;
    match classify_branch(branch, team)? {
        BranchKind::Integration => bail!("默认分支 `{}` 不得为自身创建 PR", policy.integration),
        BranchKind::Production => bail!(
            "生产分支 `{}` 不得作为任务 PR 源分支；仅允许人工发布/热修流程合入",
            policy.production
        ),
        BranchKind::LegacyMain => bail!(
            "`main` 为迁移前旧分支，禁止创建 PR；请从 `{}` 创建任务分支",
            policy.integration
        ),
        BranchKind::Release { .. } | BranchKind::Hotfix { .. } => Ok(policy.production.clone()),
        BranchKind::BackMerge => Ok(policy.integration.clone()),
        BranchKind::Task => Ok(policy.integration.clone()),
    }
}

/// 校验 PR 的 head -> base 流向；非法流向返回错误，合法流向返回处理类别。
pub fn validate_pr_flow(head: &str, base: &str, team: &TeamConfig) -> Result<PrFlow> {
    let policy = &team.branch_policy;
    match classify_branch(head, team)? {
        BranchKind::Integration => bail!("默认分支 `{head}` 不得作为 PR 源分支"),
        BranchKind::LegacyMain => bail!(
            "`main` 为迁移前旧分支，禁止创建 PR；请从 `{}` 创建任务分支",
            policy.integration
        ),
        BranchKind::Production => {
            if base == policy.integration {
                Ok(PrFlow::BackMerge)
            } else {
                bail!(
                    "生产分支 `{head}` 只能作为回合并 PR 合入集成分支 `{}`，当前目标: `{base}`",
                    policy.integration
                );
            }
        }
        BranchKind::Release { .. } | BranchKind::Hotfix { .. } => {
            if base == policy.production {
                Ok(PrFlow::ManualRelease)
            } else {
                bail!(
                    "发布/热修分支 `{head}` 只能合入生产分支 `{}`，当前目标: `{base}`",
                    policy.production
                );
            }
        }
        BranchKind::BackMerge => {
            if base == policy.integration {
                Ok(PrFlow::BackMerge)
            } else {
                bail!(
                    "回合并分支 `{head}` 只能合入集成分支 `{}`，当前目标: `{base}`",
                    policy.integration
                );
            }
        }
        BranchKind::Task => {
            if base == policy.integration {
                Ok(PrFlow::AutoMerge)
            } else if base == policy.production {
                bail!(
                    "普通任务分支 `{head}` 只能合入集成分支 `{}`，不能直接合入生产分支 `{}`",
                    policy.integration,
                    policy.production
                );
            } else {
                bail!(
                    "普通任务分支 `{head}` 只能合入集成分支 `{}`，当前目标: `{base}`",
                    policy.integration
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BranchKind, PrFlow, classify_branch, parse_version_branch, resolve_pr_target,
        validate_pr_flow,
    };
    use crate::config::{ConfigBundle, TeamConfig};
    use std::path::Path;

    fn team() -> TeamConfig {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root");
        ConfigBundle::load(repo_root).expect("load config").team
    }

    #[test]
    fn parses_only_three_segment_non_negative_versions() {
        assert_eq!(
            parse_version_branch("release/1.4.0", "release/").expect("valid"),
            "1.4.0"
        );
        assert_eq!(
            parse_version_branch("hotfix/0.0.1", "hotfix/").expect("valid"),
            "0.0.1"
        );
        for invalid in [
            "release/1.4",
            "release/1.4.0.1",
            "release/v1.4.0",
            "release/1.4.0-beta",
            "release/",
            "release/1..0",
            "hotfix/a.b.c",
        ] {
            let prefix = if invalid.starts_with("hotfix/") {
                "hotfix/"
            } else {
                "release/"
            };
            let error = parse_version_branch(invalid, prefix).expect_err("must reject");
            assert!(error.to_string().contains("x.y.z"), "{error:#}");
        }
    }

    #[test]
    fn classifies_valid_and_rejects_unknown_branches() {
        let team = team();
        assert_eq!(
            classify_branch("master", &team).expect("master"),
            BranchKind::Production
        );
        assert_eq!(
            classify_branch("dev", &team).expect("dev"),
            BranchKind::Integration
        );
        assert_eq!(
            classify_branch("main", &team).expect("main"),
            BranchKind::LegacyMain
        );
        assert_eq!(
            classify_branch("release/1.4.0", &team).expect("release"),
            BranchKind::Release {
                version: "1.4.0".to_owned()
            }
        );
        assert_eq!(
            classify_branch("hotfix/1.4.1", &team).expect("hotfix"),
            BranchKind::Hotfix {
                version: "1.4.1".to_owned()
            }
        );
        assert_eq!(
            classify_branch("feat/x", &team).expect("task"),
            BranchKind::Task
        );
        assert_eq!(
            classify_branch("backmerge/master-into-dev", &team).expect("backmerge"),
            BranchKind::BackMerge
        );
        assert!(classify_branch("release/1.4", &team).is_err());
        assert!(classify_branch("feature/x", &team).is_err());
        assert!(classify_branch("feat/", &team).is_err());
        assert!(classify_branch("backmerge/", &team).is_err());
        assert!(classify_branch("", &team).is_err());
    }

    #[test]
    fn resolves_pr_targets_and_rejects_protected_heads() {
        let team = team();
        assert_eq!(
            resolve_pr_target("feat/x", &team).expect("task target"),
            "dev"
        );
        assert_eq!(
            resolve_pr_target("release/1.4.0", &team).expect("release target"),
            "master"
        );
        assert_eq!(
            resolve_pr_target("hotfix/1.4.1", &team).expect("hotfix target"),
            "master"
        );
        assert_eq!(
            resolve_pr_target("backmerge/master-into-dev", &team).expect("backmerge target"),
            "dev"
        );
        for (branch, expected) in [
            ("dev", "默认分支"),
            ("master", "生产分支"),
            ("main", "迁移前旧分支"),
            ("release/1.4", "x.y.z"),
            ("hotfix/1.4.0.1", "x.y.z"),
            ("backmerge/", "回合并分支"),
            ("unknown/x", "未知或非法分支命名"),
        ] {
            let error = resolve_pr_target(branch, &team).expect_err("must reject");
            assert!(error.to_string().contains(expected), "{branch}: {error:#}");
        }
    }

    #[test]
    fn validates_pr_flow_matrix() {
        let team = team();
        assert_eq!(
            validate_pr_flow("feat/x", "dev", &team).expect("task -> dev"),
            PrFlow::AutoMerge
        );
        assert_eq!(
            validate_pr_flow("release/1.4.0", "master", &team).expect("release -> master"),
            PrFlow::ManualRelease
        );
        assert_eq!(
            validate_pr_flow("hotfix/1.4.1", "master", &team).expect("hotfix -> master"),
            PrFlow::ManualRelease
        );
        assert_eq!(
            validate_pr_flow("master", "dev", &team).expect("master -> dev"),
            PrFlow::BackMerge
        );
        assert_eq!(
            validate_pr_flow("backmerge/master-into-dev", "dev", &team).expect("backmerge -> dev"),
            PrFlow::BackMerge
        );
        for (head, base) in [
            ("feat/x", "master"),
            ("release/1.4.0", "dev"),
            ("hotfix/1.4.1", "dev"),
            ("backmerge/master-into-dev", "master"),
            ("dev", "master"),
            ("main", "dev"),
            ("release/1.4", "master"),
            ("master", "master"),
        ] {
            assert!(
                validate_pr_flow(head, base, &team).is_err(),
                "{head} -> {base} should be rejected"
            );
        }
    }
}
