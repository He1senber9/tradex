# 分支管理模型

本文件是 Tradex 仓库分支职责、命名、PR 流向、保护规则与迁移约束的单一事实来源。
`AGENTS.md`、`agent-team/`、插件协议与 CI 均以此模型为准。

## 长期与阶段性分支

| 分支 | 类型 | 来源 | PR 目标 | 生命周期与职责 |
| --- | --- | --- | --- | --- |
| `main` | 长期生产分支 | 仅接收发布/热修 PR 合入 | 不主动向其他分支提普通任务 PR | 唯一生产分支，只包含已发布且可回滚的代码；禁止直接推送、force push、删除 |
| `dev` | 长期集成分支 / 仓库默认分支 | 仓库初始建立，接收普通任务与回合并 PR | 普通任务合入目标 | 集成日常功能与修复；禁止直接推送、force push、删除 |
| `release/x.y.z` | 阶段性发布分支 | 从 `dev` 切出 | `main` | 仅包含发布稳定化修复；验证与人工发布评审后通过 PR 合入 `main`，合入后回合并 `dev` 并删除 |
| `hotfix/x.y.z` | 阶段性生产热修分支 | 从 `main` 切出 | `main` | 仅包含生产紧急修复；验证与人工发布评审后通过 PR 合入 `main`，合入后回合并 `dev` 并删除 |
| `backmerge/*` | 回合并冲突解决辅助分支 | 从 `dev` 切出并合并 `main`（例如 `backmerge/main-into-dev`） | `dev` | 仅用于人工解决回合并冲突；作为 `BackMerge` 流向禁止自动合并，PR 合并后清理 |
| `feat/*`、`fix/*`、`refactor/*`、`docs/*`、`chore/*` | 普通研发任务分支 | 默认从 `dev` 切出（`teamctl task new`） | `dev` | 单任务短生命周期；评审问题继续在原分支修复，合并后清理 |

- `team.yaml` 中 `default_branch: dev`，`branch_policy` 固定 `integration: dev`、`production: main`、`release_prefix: release/`、`hotfix_prefix: hotfix/`、`backmerge_prefix: backmerge/`、`version_segments: 3`。
- `x.y.z` 必须是恰好三段非负 ASCII 整数，例如 `release/1.4.0`、`hotfix/0.0.1`。`release/1.4`、`release/1.4.0.1`、`release/v1.4.0`、`release/1.4.0-beta`、`release/`、`hotfix/a.b.c` 均非法。
- 普通任务前缀由 `config/team.yaml` 的 `branch_prefixes` 配置，不得与 `release/`、`hotfix/`、`backmerge/` 或长期分支名冲突。
- 旧生产分支 `master` 已废弃，待管理员按迁移清单确认并清理远端引用；在清理完成前它不再属于任何合法分支类别，以 `master` 作为任务基线、PR 源或 PR 目标都会被 `teamctl` 按未知/非法分支拒绝。

## 合入与回合并规则

1. 普通研发任务：从最新 `dev` 创建任务分支与 worktree，开发/评审/CI 通过后创建目标为 `dev` 的 PR，不直接向 `main` 或 `dev` 推送。
2. 发布流程：从 `dev` 切出 `release/x.y.z`，完成稳定性修复与验证；在 `main` 目标 PR 上通过 CI 与人工发布评审，合入后发布。随后通过独立 PR 将 `main` 回合并到 `dev`，再删除 `release/x.y.z`。
3. 热修流程：从 `main` 切出 `hotfix/x.y.z`，仅包含紧急修复；通过 `main` 目标 PR 与人工发布评审合入并发布。随后通过独立 PR 将 `main` 回合并到 `dev`，再删除 `hotfix/x.y.z`。
4. 回合并 PR 必须保持 `main -> dev` 方向；出现冲突时在回合并 PR 或基于 `dev` 的 `backmerge/*` 分支（例如 `backmerge/main-into-dev`）人工解决并重新通过 CI，该辅助分支 PR 同样为 `BackMerge` 流向且不得自动合并，不得 force push、跳过检查或直接推送长期分支。
5. 所有 PR 合并均需通过 CI 检查和评审流程；`release/*`、`hotfix/*` 与回合并 PR 不得绕过发布/热修检查单，`teamctl pr auto` 不会自动合并目标为生产分支或回合并流向的 PR。
6. 合并后清理阶段性分支只针对已合入的 `release/*` 与 `hotfix/*`；不得自动删除 `main`/`dev` 或强制重写共享分支历史。

## PR 目标矩阵与 `teamctl` 行为

| PR 源分支（head） | PR 目标分支（base） | 结论 |
| --- | --- | --- |
| 普通任务分支（`feat/*` 等已配置前缀） | `dev` | 允许；可进入现有评审/修复/自动合并流程 |
| `release/x.y.z` 或 `hotfix/x.y.z` | `main` | 允许；`ManualRelease`，必须人工发布评审，禁止自动合并 |
| `main` | `dev` | 允许；`BackMerge`，必须人工检查，禁止自动合并 |
| `backmerge/*`（如 `backmerge/main-into-dev`） | `dev` | 允许；`BackMerge`，必须人工检查，禁止自动合并 |
| `dev` | 任意 | 拒绝：默认分支不得作为 PR 源分支或自建 PR |
| `main` | 非 `dev` | 拒绝：生产分支只能作为回合并 PR 源分支 |
| `backmerge/*` | 非 `dev` | 拒绝：回合并辅助分支只能合入 `dev` |
| 普通任务分支 | `main` 或其他目标 | 拒绝：普通任务只能合入 `dev` |
| `release/x.y.z` / `hotfix/x.y.z` | 非 `main` | 拒绝：发布/热修只能合入 `main` |
| `master` / 旧任务分支 | 任意 | 拒绝：`master` 为已废弃分支名；非法版本名或未知前缀同样拒绝 |

- `teamctl task new` 未指定 `--base` 时使用 `default_branch`（`dev`）；基线解析优先本地分支，其次 `origin/<base>`。创建任务分支时使用 `git worktree add --no-track`，即使起点为 `origin/<base>`（如 `origin/dev`）也不会把任务分支上游设为长期分支。基线不存在时返回 `基线分支不存在: \`<base>\``，且不会创建任务目录、分支或 worktree。普通任务只能基于集成分支 `dev` 创建，显式使用生产分支 `main`、已废弃的 `master` 或其他非集成分支作为基线都会被拒绝；历史任务 `baseBranch: main` 保持只读兼容。
- 发布/热修任务通过 `teamctl task new --type release|hotfix --branch release/x.y.z|hotfix/x.y.z --title <title>` 创建：`release` 强制以集成分支 `dev` 为默认基线，`hotfix` 强制以生产分支 `main` 为默认基线；非法版本名、缺失 `--branch` 或 `--base` 与规定基线不符时在创建任何任务目录/分支/worktree 之前失败。创建后可继续使用 `teamctl github sync <task-id> --pr` 推送并按分支类型创建目标为 `main` 的 PR。
- `teamctl github sync <task-id> --pr` 在任何推送或 `gh` 写操作前解析目标分支并校验其存在于远端（`git ls-remote origin refs/heads/<target>`，仅本地同名分支不算通过）；目标分支缺失时报 `目标分支不存在: \`<target>\`；请先创建/同步目标分支`。失败不改变任务 `github` 字段，已有 `pr_number` 时不重建 PR。
- 错误分支类型不会回退到默认分支。发布/热修与回合并 PR 由人工按检查单处理；`teamctl pr auto` 对非 `AutoMerge` 流向返回 `skipped` 并说明原因，非法流向（包括 Draft 或冲突 PR）始终报错且不执行合并。

## 分支保护与 CI 覆盖

GitHub 远端必须配置并由管理员按 [`branch-migration-checklist.md`](branch-migration-checklist.md) 验证：

- 仓库默认分支为 `dev`。
- `main`、`dev` 启用保护：禁止直接推送、禁止 force push、禁止删除；合并必须通过 PR 并满足必需 CI 状态检查（`test`、`cross-platform (windows-latest)`）。
- `main` 仅接受来自 `release/x.y.z` 或 `hotfix/x.y.z` 的 PR；GitHub 原生规则无法完整限制源分支类型，由 `teamctl` 预检、评审与发布/热修检查单双重约束。
- `dev` 接受普通任务分支、`main -> dev` 回合并 PR 与 `backmerge/* -> dev` 回合并 PR。
- `release/**`、`hotfix/**` 存续期间至少禁止 force push 与删除，合入与清理遵循检查单。
- `.github/workflows/ci.yml` 的 `push` 与 `pull_request` 触发分支为 `main`、`dev`、`release/**`、`hotfix/**`，保留 `merge_group`、Linux `test` 与 Windows `cross-platform (windows-latest)` 检查及步骤。
- `.github/workflows/macos.yml` 的 `push` 覆盖 `main`、`dev`、`release/**`、`hotfix/**`，保留每日 `schedule` 与 `workflow_dispatch`。

> 远端保护、默认分支切换和必需检查状态上下文必须由管理员按清单实际执行并记录验证输出；在未执行前不得声称远端保护已生效。本地仅能验证配置、测试、YAML 触发分支与命令输出。

## 失败与边界场景

| 场景 | 期望行为 | 验证方式 |
| --- | --- | --- |
| 非法版本分支名（`release/1.4`、`hotfix/1.4.0.1` 等） | 拒绝创建/同步 PR，错误提示期望 `x.y.z` 三段非负整数 | `branch.rs` 单测、`workflow.rs` 集成测试 |
| 错误 PR 目标（普通任务 -> `main`、`release`/`hotfix` -> `dev`、`backmerge/*` -> 非 `dev`） | 拒绝流向并给出可操作错误，不推送/不创建 PR | `branch.rs`、`workflow.rs` |
| 未知前缀或空分支名 | 拒绝，不静默归类或回退到默认分支 | `branch.rs` 单测 |
| 已废弃 `master` 作为基线/PR 源或目标 | 拒绝，不推送、不调用 `gh pr create` | `workflow.rs` 集成测试 |
| `dev` 作为任意 PR 源、`main` 作为非 `dev` 目标的 PR 源 | 拒绝，不推送、不调用 `gh pr create`；`main -> dev` 为合法 `BackMerge` 流向（需人工检查、不自动合并） | `workflow.rs` 集成测试 |
| 基线分支或目标分支不存在 | 明确报错，不留下任务目录/分支/worktree 半成品，不推送；仅本地存在同名目标分支不算远端存在 | `workflow.rs` 集成测试 |
| 回合并冲突 | 流程停止在人工处理，在回合并 PR 或 `backmerge/*` 辅助分支解决冲突并重新通过 CI，禁止 force push | 检查单人工核对 |
| CI 失败或评审未通过 | 保持 PR 打开，修复后重跑检查/评审；不得自动合并生产分支 | 检查单、`teamctl pr auto`（生产流向返回 `skipped`） |
| force push 与直接推送长期分支 | 禁止；由保护规则与 `teamctl`/插件协议约束 | 迁移清单、`grep`、插件测试 |
| 历史任务 `state.json` 的 `baseBranch` | 可读取、展示并继续推进状态机；普通任务 PR 仍自动指向 `dev`，不重写历史 `state.json` | `workflow.rs` 兼容用例 |

## 迁移摘要

历史分支模型曾以 `master` 为生产分支，现按 GitHub 约定统一迁移为 `main`：

1. 仓库配置、源码/测试、CI 触发分支、文档与插件协议已统一使用 `main`（生产）/`dev`（集成）。
2. 管理员按 [`branch-migration-checklist.md`](branch-migration-checklist.md) 核对 `main` 与 `dev` 保护规则和必需 CI 检查，确认 `main` 包含已发布内容后清理旧远端 `master`。
3. 回滚优先回退代码/文档 PR；远端配置错误时按迁移清单恢复保护规则与历史引用，不 force push 或重写共享分支历史。

## 相关检查单与流程文档

- [`release-checklist.md`](release-checklist.md)：普通发布检查单。
- [`hotfix-checklist.md`](hotfix-checklist.md)：生产热修检查单。
- [`branch-migration-checklist.md`](branch-migration-checklist.md)：GitHub 分支迁移、保护与回滚清单。
- `agent-team/README.md`：`teamctl` 配置、命令与 PR 自动流程说明。
