# 需求讨论与文档规范化流程

本流程由具名 Product Agent（`Nova`，ID: `product`）负责，目标是让用户用自然语言描述想法，由 Agent 通过多轮对话整理为可执行需求文档。

## 启动方式

1. 在目标分支/工作区创建任务（默认基于 `dev` 创建任务分支和 worktree；发布/热修分支规则见 `docs/branching.md`）：
   ```bash
   teamctl task new --type feature --title "需求标题"
   ```
2. 进入新 worktree，使用 `agent-team/roles/product.md` 作为 Product Agent 提示词与用户讨论；或由主 Agent 以 Product 角色主持讨论。
3. Product Agent 每轮最多提出 5 个关键问题，并持续更新：
   ```text
   docs/tasks/<task-id>/brief.md
   ```
4. 文档完成后执行校验：
   ```bash
   teamctl requirement check <task-id>
   ```
5. 校验通过且用户确认后，再执行：
   ```bash
   teamctl task advance <task-id>
   ```
   将任务推进到 `planned`，交给 Architect 进行方案设计。

## 讨论轮次建议

### 第 1 轮：理解与范围
- 复述当前理解
- 确认目标、用户和影响模块
- 确认本轮不做什么

### 第 2 轮：业务规则与异常
- 输入/输出规则
- 空数据、边界值、重复操作
- 权限、安全、兼容与迁移约束

### 第 3 轮：验收与跨平台
- 将业务规则转换为 `AC-n` 验收标准
- 确认 Linux / Windows / macOS 要求
- 确认测试与合并要求

### 第 4 轮：文档确认
- 展示完整需求摘要
- 对未决问题逐条确认
- 用户确认后关闭“待确认问题”

## 需求文档校验规则

`teamctl requirement check <task-id>` 会检查：

- 必须包含规范要求的全部章节；
- 不得残留模板占位注释或 `{{...}}` 占位符；
- 至少存在一条非空的 `AC-n` 验收标准；
- 待确认问题必须已关闭（写“无”）；
- 需求确认章节不能为空。

只有校验通过的需求文档才能从 `intake` 推进到 `planned`。
