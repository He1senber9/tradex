# 任务目录

每个任务的状态、事件日志、交接与验证证据保存在本目录下的 `<task-id>/`：

```text
docs/tasks/<task-id>/
  state.json     # 机器可读状态（由 teamctl 维护）
  events.jsonl   # 追加式审计事件
  brief.md       # Product 产物
  design.md      # Architect 产物
  test-plan.md   # QA 产物
  review.md      # Reviewer 产物
  release.md     # Release 产物
  handoffs/      # 角色交接报告
  logs/          # 门禁/工具调用日志与提示词
```

任务在独立分支和 worktree 中创建；不要手改 `state.json`，使用 `teamctl` 推进。
