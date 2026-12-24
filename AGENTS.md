# Agents Team 通用规则

本仓库使用工具中立的 Agents Team 研发协议，核心规范和可执行控制平面位于：

- `agent-team/README.md`
- `agent-team/config/team.yaml`
- `agent-team/config/gates.yaml`
- `agent-team/config/tools/opencode.yaml`
- `agent-team/config/tools/codex.yaml`
- `agent-team/roles/*.md`
- `docs/tasks/<task-id>/state.json`

硬性规则：

1. 不在 `main` 直接开发或提交；每个任务使用独立分支和 git worktree。
2. 使用 `teamctl` 推进流程，不手改 `state.json` 绕过门禁。
3. 只有 Implementer 角色修改业务代码；QA 和 Reviewer 默认只读。
4. 所有门禁结论必须来自实际命令与日志，不接受口头保证。
5. 不输出或写入密钥、Token、凭证、`.env` 内容。
6. 不推送 `main`、不 force push、不自动合并主干；合并需要人工审批。
7. 流程到达终止状态时自动创建任务分支 PR；PR 合并仍由人工完成。
8. 提交使用 Conventional Commits，PR 描述与发布说明由 Release 角色生成。
9. 任务状态与事件日志必须保留在任务目录，支持审计和换工具继续执行。
10. PR 评审发现 P0/P1 问题必须生成跟踪 Issue，并按 `agents.yaml` 的负责区域与具名 Agent 完成指派。
11. PR 评审问题必须继续在原 PR 分支修复并推送，不创建新分支或新 worktree。
12. 自动合并只允许通过 `teamctl pr auto` 在评审无问题且 CI 检查全部通过后执行，不得绕过门禁。
13. 需求文档 `brief.md` 必须由 Product Agent（Nova）与用户讨论确认，并通过 `teamctl requirement check <task-id>` 后才能从 `intake` 进入 `planned`。
