# 任务目录

每个任务的状态、事件日志、交接与验证证据保存在本目录下的 `<task-id>/`：

```text
docs/tasks/<task-id>/
  state.json     # 机器可读状态（由 teamctl 维护）
  events.jsonl   # 追加式审计事件
  brief.md       # Product Agent（Nova）与用户讨论确认后的标准需求文档
  design.md      # Architect 产物
  test-plan.md   # QA 产物
  product-review.md # Product Manager（Iris）UI 审核报告（需引用 ui/ 证据与窗口尺寸）
  ui/            # 无头 UI 证据：PNG 截图 + manifest.json + run.log（teamctl ui capture 生成）
  review.md      # Reviewer 产物
  release.md     # Release 产物
  handoffs/      # 角色交接报告
  logs/          # 门禁/工具调用日志与提示词
```

涉及产品界面的任务，`product_review` 阶段需先执行：

```bash
teamctl ui capture <task-id>                     # 默认三档窗口 × 深浅主题 × 场景矩阵
teamctl ui capture <task-id> --sizes 1440x900 --pages strategy   # 局部调试；不能推进 product_review
```

命令会执行 `trade-app` 的无头 UI 快照 harness，先清理旧产物，再把 PNG 截图、`manifest.json`（元素几何、
对比度与违规指标）和 `run.log` 写入仓库 `.gitignore` 已忽略的 `docs/tasks/<task-id>/ui/`（`--out`
仅允许指向该目录），并把 `ui-aesthetic` 门禁结果记录到 `state.gates`。
`product_review -> review` 推进前会校验该门禁记录的 HEAD/工作区指纹与当前 worktree 一致、当前
`ui/manifest.json` 通过且包含完整默认页面/主题/窗口矩阵（8 场景 × 深浅主题 × 三档窗口）与对应
截图文件、报告引用当前 manifest 中的真实截图文件名并记录窗口尺寸；缺少任一必需 shot 或使用
`--sizes`/`--pages` 局部捕获时拒绝推进。

`brief.md` 需遵循 `agent-team/templates/brief.md`，并通过：

```bash
teamctl requirement check <task-id>
```

模板占位符、空验收标准或未关闭的待确认问题存在时，`intake -> planned` 会被 `teamctl` 拒绝。

分支与兼容说明：

- 新任务默认从 `teamctl` 配置的 `default_branch`（`dev`）创建任务分支和 worktree；普通任务 PR 目标为 `dev`，发布/热修分支（`release/x.y.z`、`hotfix/x.y.z`）PR 目标为 `main`，规则见 `docs/branching.md`。
- `state.json` 中历史任务记录的 `baseBranch: main` 保持只读兼容，可继续读取、展示和推进；不批量改写历史状态，新任务默认使用 `dev`。
- 发布/热修与分支迁移分别按 `docs/release-checklist.md`、`docs/hotfix-checklist.md`、`docs/branch-migration-checklist.md` 执行。
