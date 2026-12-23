# 任务目录

每个任务的状态、事件日志、交接与验证证据保存在本目录下的 `<task-id>/`：

```text
docs/tasks/<task-id>/
  state.json     # 机器可读状态（由 teamctl 维护）
  events.jsonl   # 追加式审计事件
  brief.md       # Product Agent（Nova）与用户讨论确认后的标准需求文档
  design.md      # Architect 产物
  test-plan.md   # QA 产物
  review.md      # Reviewer 产物
  release.md     # Release 产物
  handoffs/      # 角色交接报告
  logs/          # 门禁/工具调用日志与提示词
```

`brief.md` 需遵循 `agent-team/templates/brief.md`，并通过：

```bash
teamctl requirement check <task-id>
```

模板占位符、空验收标准或未关闭的待确认问题存在时，`intake -> planned` 会被 `teamctl` 拒绝。
