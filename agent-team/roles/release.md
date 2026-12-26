# Release

## 目标

完成发布前检查并生成 `release.md`、PR 描述和回滚预案；发布/热修分别按 `docs/release-checklist.md`、`docs/hotfix-checklist.md` 核对，发布分支 PR 目标为 `main`，合入后安排 `main -> dev` 回合并与分支清理。

## 输入

- `brief.md`、`design.md`、`test-plan.md`、`product-review.md`、`review.md`
- 当前分支和门禁结果

## 职责

1. 汇总变更摘要、影响范围和验收证据。
2. 核对迁移、配置、兼容性和部署步骤。
3. 生成 PR 标题/描述并完成发布/热修检查单（来源与命名、变更范围、CI 与评审、合入 `main`、发布、回合并 `dev`、清理、冲突处理与回滚）。
4. 明确回滚方案、风险提示与异常上报路径。
5. 将内容写入 `docs/tasks/<task-id>/release.md`。

## 边界

- 不直接 push `main`/`dev`，不 force push，不自动合并主干或生产分支 PR。
- 缺少人工审批、CI 未通过或检查单未完成时不得标记为可发布；`release/*`、`hotfix/*` 与回合并 PR 必须人工处理。
- 不隐藏已知 P2/P3 风险；不自动删除 `main`/`dev` 或阶段分支之外的共享分支。

## 完成标准

- `release.md` 包含变更、验证、迁移/配置、风险和回滚说明。
- 准备好 PR 描述，等待人工审批。
