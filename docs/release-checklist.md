# 发布检查单（`release/x.y.z`）

适用场景：普通版本发布，从 `dev` 切出 `release/x.y.z`，验证后通过 PR 合入 `main`，发布完成并将 `main` 回合并到 `dev`。流程与边界规则见 [`branching.md`](branching.md)。

> 本检查单由 Release/Lead 主持，QA 与 Reviewer 共同核对；所有结论必须来自实际命令输出、CI 链接与评审记录。

## 1. 分支创建与来源

- [ ] 确认当前 `main`、`dev` 均已同步最新远端（`git fetch --prune`）。
- [ ] 发布分支从最新 `dev` 创建，名称严格匹配 `release/x.y.z`（三段非负整数，例如 `release/1.4.0`）；创建任务时使用 `teamctl task new --type release --branch release/x.y.z`（默认基线与显式 `--base` 均必须为 `dev`）。
  ```bash
  # Linux / macOS / Git Bash
  git switch dev
  git pull --ff-only origin dev
  teamctl task new --type release --title "Release 1.4.0" --branch release/1.4.0 --id release-1-4-0
  # 进入输出的 worktree 目录开发、验证并提交
  ```
  ```powershell
  # Windows PowerShell
  git switch dev
  git pull --ff-only origin dev
  teamctl task new --type release --title "Release 1.4.0" --branch release/1.4.0 --id release-1-4-0
  # 进入输出的 worktree 目录开发、验证并提交
  ```
- [ ] 不使用 `release/1.4`、`release/1.4.0.1`、`release/v1.4.0`、`release/1.4.0-beta` 等非法名称；不得从 `main` 或其他分支切出。
- [ ] 记录发布分支基线提交 SHA。

## 2. 变更范围与门禁验证

- [ ] 变更仅包含本次发布稳定化修复与必要文档/测试，不混入未确认需求或无关重构。
- [ ] 已运行并记录仓库质量门禁：
  ```bash
  cargo fmt --all -- --check
  cargo check --workspace --all-targets
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
  ```
- [ ] `teamctl` 相关任务已完成 QA、Review、人工 `release_review` 审批与门禁记录。
- [ ] 确认 `.github/workflows/ci.yml` 在 `release/**` 推送触发，Linux `test`、Windows `cross-platform (windows-latest)` 检查通过；`macos.yml` 推送触发保留定时/手动策略。
- [ ] 检查相关 PR 的必需状态上下文与仓库保护配置一致（不重命名既有 job）。

## 3. 评审与 PR 合入 `main`

- [ ] 创建 PR：head 为 `release/x.y.z`，base 为 `main`，标题/正文含变更摘要、验证证据、风险与回滚方案。
- [ ] `teamctl github sync <task-id> --pr` 解析的 PR 目标为 `main`；未出现错误流向或非法分支名。
- [ ] 所有评审 findings（P0/P1/P2/P3）有明确结论；P0/P1 已生成跟踪 Issue 并指派，修复仍在原分支完成。
- [ ] CI 检查全部通过，人工发布评审（`release_review`）已记录，检查单逐项勾选。
- [ ] 未使用自动合并生产分支；`teamctl pr auto` 对 `release/x.y.z -> main` 只返回 `skipped`，由人工通过 PR 合并。
- [ ] 合并采用仓库允许的方式，不 force push、不跳过 CI、不直接向 `main` 推送。

## 4. 发布动作

- [ ] 按发布说明执行人工发布/部署步骤并记录版本、时间、执行人与结果。
- [ ] 记录发布后健康检查、关键指标或接口验证结果。
- [ ] 无自动化标签发布或制品发布工具被额外引入。

## 5. 回合并到 `dev`

- [ ] 发布合入 `main` 后，通过独立 PR 将 `main` 回合并到 `dev`（head `main`，base `dev`）。
- [ ] 回合并 PR 经 CI 与人工检查，确认 `main` 修复与发布内容未丢失。
- [ ] 若出现冲突：在回合并 PR 或基于 `dev` 的 `backmerge/main-into-dev` 类 `backmerge/*` 辅助分支人工解决，保留历史并重新通过 CI；禁止 force push、禁止跳过检查或直接推送 `dev`/`main`。
  ```bash
  # Linux / macOS / Git Bash 与 Windows PowerShell 均使用标准 git 命令
  git fetch --prune
  git switch -c backmerge/main-into-dev origin/dev
  git merge --no-ff origin/main
  # 解决冲突后提交并推送新分支，创建 base=dev 的 PR
  git push -u origin backmerge/main-into-dev
  ```
- [ ] 回合并 PR（`main -> dev` 或 `backmerge/* -> dev`）为 `BackMerge` 流向，`teamctl pr auto` 返回 `skipped`，不自动合并，需人工核对后合并。

## 6. 清理与收尾

- [ ] 确认 `release/x.y.z` 已合入 `main` 且 `main` 已回合并 `dev`。
- [ ] 删除已完成的 `release/x.y.z` 远端/本地分支；不删除 `main`、`dev` 等长期分支。
- [ ] 确认跟踪 Issue 已关闭；发布 PR 目标为 `main`（非默认分支），若未因 `Closes #` 自动关闭则手动 `gh issue close <issue-number>` 并备注合并提交。
- [ ] 记录发布 PR、回合并 PR、CI 运行链接与发布结果。

## 7. 异常处理与回滚

- [ ] CI 失败或评审未通过：保持 PR 打开，在原分支修复并重新运行检查；不得绕过门禁。
- [ ] 错误目标/非法分支名/目标分支缺失：立即停止，按 `teamctl` 错误修复分支或目标后重试；不得强行推送。
- [ ] 发布后发现严重问题：记录回滚决策，通过新 PR（目标 `main`）提交回滚/修复并发布；该回滚 PR 的源分支必须命名为 `release/x.y.z` 或 `hotfix/x.y.z`（按第 1 节从 `dev`/`main` 创建并推送，不得使用普通任务分支向 `main` 提 PR，否则会被 `teamctl` 流向校验拒绝）；必要时按发布说明恢复上一稳定版本，禁止 force push 或重写共享历史。
- [ ] 回合并冲突未解决前不得删除发布分支。
- [ ] 所有升级/阻塞问题上报 Release/Lead 与仓库管理员，并保留命令输出与链接。

## 8. 确认记录

| 项目 | 记录 |
| --- | --- |
| 发布分支 | `release/x.y.z` |
| 基线 / 合入提交 |  |
| CI 运行链接 |  |
| 评审与 `release_review` |  |
| 发布结果 |  |
| 回合并 PR |  |
| 分支清理 |  |
| 核对人 / 日期 |  |
