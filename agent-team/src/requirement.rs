//! 标准需求文档（`brief.md`）结构校验。

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result};

const REQUIRED_SECTIONS: &[&str] = &[
    "背景与问题",
    "目标",
    "用户场景",
    "范围与非目标",
    "业务规则与异常场景",
    "验收标准",
    "兼容性与跨平台",
    "风险与依赖",
    "待确认问题",
    "需求确认",
];

/// 需求文档校验结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequirementCheck {
    /// 是否完全符合规范。
    pub valid: bool,
    /// 不符合规范的具体问题列表。
    pub issues: Vec<String>,
}

/// 校验指定路径的需求文档。
pub fn check_brief_file(path: &Path) -> Result<RequirementCheck> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("读取需求文档失败: {}", path.display()))?;
    Ok(check_brief_text(&content))
}

/// 校验需求文档文本内容。
pub fn check_brief_text(content: &str) -> RequirementCheck {
    let mut issues = Vec::new();
    if content.contains("{{") || content.contains("}}") {
        issues.push("文档仍包含未替换的 {{...}} 占位符".to_owned());
    }
    if content.contains("TODO") {
        issues.push("文档仍包含 TODO 模板占位注释，请替换为正式内容".to_owned());
    }
    if !content
        .lines()
        .next()
        .is_some_and(|line| line.trim_start().starts_with("# 需求文档："))
    {
        issues.push("文档标题必须为 `# 需求文档：<标题>`".to_owned());
    }

    let sections = parse_sections(content);
    for required in REQUIRED_SECTIONS {
        let Some(body) = sections.get(*required) else {
            issues.push(format!("缺少必需章节：## {required}"));
            continue;
        };
        let visible = strip_html_comments(body).trim().to_owned();
        if visible.is_empty() {
            issues.push(format!("章节 `{required}` 内容不能为空"));
            continue;
        }
        if *required == "验收标准" {
            check_acceptance_criteria(&visible, &mut issues);
        } else if *required == "待确认问题" {
            check_open_questions(&visible, &mut issues);
        }
    }
    RequirementCheck {
        valid: issues.is_empty(),
        issues,
    }
}

fn parse_sections(content: &str) -> BTreeMap<String, String> {
    let mut sections = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in content.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            let title = title.trim().to_owned();
            sections.entry(title.clone()).or_insert_with(String::new);
            current = Some(title);
        } else if let Some(title) = &current
            && let Some(body) = sections.get_mut(title)
        {
            body.push_str(line);
            body.push('\n');
        }
    }
    sections
}

fn strip_html_comments(body: &str) -> String {
    let mut result = String::new();
    let mut rest = body;
    while let Some(start) = rest.find("<!--") {
        result.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    result.push_str(rest);
    result
}

fn check_acceptance_criteria(visible: &str, issues: &mut Vec<String>) {
    let mut count = 0usize;
    for line in visible.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("- [ ] AC-")
            .or_else(|| trimmed.strip_prefix("- [x] AC-"))
            .or_else(|| trimmed.strip_prefix("- [X] AC-"))
        else {
            continue;
        };
        count += 1;
        let after_number = rest
            .split_once('：')
            .or_else(|| rest.split_once(':'))
            .map(|(_, value)| value.trim())
            .unwrap_or("");
        if after_number.is_empty() {
            issues.push("验收标准 AC 条目冒号后不能为空".to_owned());
        }
    }
    if count == 0 {
        issues.push("至少需要一条 `- [ ] AC-1：...` 格式的验收标准".to_owned());
    }
}

fn check_open_questions(visible: &str, issues: &mut Vec<String>) {
    let has_open_item = visible
        .lines()
        .map(str::trim)
        .any(|line| (line.starts_with("- ") || line.starts_with("* ")) && !line.contains("无"));
    if !visible.contains("无") || has_open_item {
        issues.push(
            "待确认问题尚未关闭：与用户确认后写“无”，并将已确认规则移入业务规则/验收标准"
                .to_owned(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{check_brief_file, check_brief_text};
    use std::path::Path;

    fn valid_brief() -> String {
        [
            "# 需求文档：示例需求",
            "",
            "## 背景与问题",
            "当前行为存在问题。",
            "## 目标",
            "提供新能力。",
            "## 用户场景",
            "用户在本地启动服务。",
            "## 范围与非目标",
            "范围：支持新能力。",
            "非目标：不修改权限模型。",
            "## 业务规则与异常场景",
            "非法输入返回 422。",
            "## 验收标准",
            "- [ ] AC-1：新能力可按预期返回结果。",
            "- [ ] AC-2：非法输入被拒绝。",
            "## 兼容性与跨平台",
            "Linux、Windows、macOS 保持一致。",
            "## 风险与依赖",
            "依赖 Docker 和 PostgreSQL。",
            "## 待确认问题",
            "无",
            "## 需求确认",
            "用户已于 2026-12-23 确认范围与验收标准。",
        ]
        .join("\n")
    }

    #[test]
    fn accepts_complete_standard_brief() {
        let check = check_brief_text(&valid_brief());
        assert!(check.valid, "issues: {:?}", check.issues);
    }

    #[test]
    fn rejects_template_placeholders_and_empty_acceptance() {
        let template = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("workspace root")
                .join("agent-team/templates/brief.md"),
        )
        .expect("read template");
        let check = check_brief_text(&template);
        assert!(!check.valid);
        assert!(check.issues.iter().any(|issue| issue.contains("TODO")));
        assert!(
            check
                .issues
                .iter()
                .any(|issue| issue.contains("AC 条目冒号后不能为空") || issue.contains("验收标准"))
        );
    }

    #[test]
    fn rejects_open_questions_and_missing_sections() {
        let mut brief = valid_brief();
        brief = brief.replace("## 待确认问题\n无", "## 待确认问题\n- 是否需要兼容旧接口？");
        brief = brief.replace("## 范围与非目标", "## 范围");
        let check = check_brief_text(&brief);
        assert!(!check.valid);
        assert!(
            check
                .issues
                .iter()
                .any(|issue| issue.contains("待确认问题尚未关闭"))
        );
        assert!(
            check
                .issues
                .iter()
                .any(|issue| issue.contains("范围与非目标"))
        );
    }

    #[test]
    fn returns_error_for_missing_file() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("does-not-exist-brief.md");
        assert!(check_brief_file(&path).is_err());
    }
}
