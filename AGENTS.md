# Agents Team 通用规则

本仓库使用工具中立的 Agents Team 研发协议，核心规范和可执行控制平面位于：

- `agent-team/README.md`
- `agent-team/config/team.yaml`
- `agent-team/config/gates.yaml`
- `agent-team/config/tools/opencode.yaml`
- `agent-team/config/tools/codex.yaml`
- `agent-team/roles/*.md`
- `docs/tasks/<task-id>/state.json`

分支模型（单一事实来源见 `docs/branching.md`）：

- `main`：唯一生产分支，只接收 `release/x.y.z` 或 `hotfix/x.y.z` 的 PR 合入；禁止直接推送、force push、删除。
- `dev`：长期集成分支与 GitHub 默认分支；普通研发任务默认从 `dev` 创建并合入 `dev`；禁止直接推送、force push、删除。
- `release/x.y.z`：从 `dev` 切出，版本号为三段非负整数；通过 PR 合入 `main`，合入后回合并 `dev` 并清理。
- `hotfix/x.y.z`：从 `main` 切出，版本号为三段非负整数；通过 PR 合入 `main`，合入后回合并 `dev` 并清理。

硬性规则：

1. 不在 `main`、`dev` 等长期分支直接开发或提交；普通任务从 `dev` 创建独立任务分支和 git worktree，发布/热修按 `docs/branching.md` 与对应检查单创建阶段性分支。
2. 使用 `teamctl` 推进流程，不手改 `state.json` 绕过门禁。
3. 只有 Implementer 角色修改业务代码；QA、Reviewer 和 Product Manager（产品界面审核）默认只读。
4. 所有门禁结论必须来自实际命令与日志，不接受口头保证。
5. 不输出或写入密钥、Token、凭证、`.env` 内容。
6. 不推送 `main`/`dev` 等长期分支、不 force push、不自动合并主干；PR 合并需要人工审批；`release/*`、`hotfix/*` 与 `main -> dev` 回合并遵循检查单且不得自动合并。
7. 流程到达终止状态时自动创建任务分支 PR；普通任务 PR 目标为 `dev`，`release/x.y.z`/`hotfix/x.y.z` 目标为 `main`，PR 合并仍由人工完成。
8. 提交使用 Conventional Commits，PR 描述与发布说明由 Release 角色生成。
9. 任务状态与事件日志必须保留在任务目录，支持审计和换工具继续执行。
10. PR 评审发现 P0/P1 问题必须生成跟踪 Issue，并按 `agents.yaml` 的负责区域与具名 Agent 完成指派。
11. PR 评审问题必须继续在原 PR 分支修复并推送，不创建新分支或新 worktree。
12. 自动合并只允许通过 `teamctl pr auto` 对普通任务 -> `dev` 的 PR 在评审无问题且 CI 检查全部通过后执行；`release/*`/`hotfix/*` -> `main` 与回合并 PR 只返回 `skipped` 并交由人工处理，不得绕过门禁。
13. 需求文档 `brief.md` 必须由 Product Agent（Nova）与用户讨论确认，并通过 `teamctl requirement check <task-id>` 后才能从 `intake` 进入 `planned`。
14. GitHub 分支迁移、默认分支切换、分支保护与必需 CI 检查按 `docs/branch-migration-checklist.md` 由管理员实际执行并留存验证；发布/热修按 `docs/release-checklist.md`、`docs/hotfix-checklist.md` 核对。
15. PR 合并后必须关闭对应 Issue：PR 正文保留 `Closes #<issue>`；`.github/workflows/auto-close-issues.yml` 在 PR 合并后自动关闭 `closingIssuesReferences` 与正文引用该 PR 的开放 Issue，不得遗留已合 PR 的跟踪 Issue。
16. 流程为 `qa -> product_review -> review`：`product_review` 由只读 Product Manager（Iris，ID: `product-manager`）执行，必须产出 `product-review.md`；存在未解决 P0/P1 产品界面问题时结论必须为“需修改”，通过 `teamctl task retry` 退回 `implementing`（最多 3 次，计数记录在 `state.attempts.productReview`），通过后方可进入 `review`。
