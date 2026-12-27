# Agent Team Kit

本目录提供与模型/工具无关的 Agent Team 研发流程，并实现 Rust 控制平面 `teamctl`。
OpenCode、Codex 以及其他 Coding Agent CLI 都只是可替换的执行适配器。

## 目录

```text
agent-team/
  config/
    team.yaml            # 状态机、角色 owner、审批与门禁引用
    gates.yaml           # 可执行门禁与 profile
    agents.yaml          # 具名 Agent、负责路径与 Issue 路由/指派账号
    tools/opencode.yaml  # OpenCode CLI 适配配置
    tools/codex.yaml     # Codex CLI 适配配置
  roles/                 # 8 个角色职责与边界
  templates/             # brief/design/test-plan/product-review/review/release/handoff
  schemas/               # 任务状态、门禁、工具、交接 JSON Schema
  src/                   # teamctl 控制平面实现
  tests/                 # 配置、状态机与临时 Git 仓库集成测试
docs/tasks/<task-id>/    # 任务状态、事件、产物、日志、交接
```

## 快速开始

```bash
# 校验配置、角色、模板与 Schema
cargo run -p agent-team -- validate

# 创建任务：默认从 dev 创建分支、worktree、docs/tasks/<id>
cargo run -p agent-team -- task new \
  --type feature \
  --title "收益曲线按周聚合"

# 进入新 worktree 后查看当前阶段与建议操作
cd <worktree>
teamctl task next <task-id>

# 直接调用工具执行角色会话
teamctl run <task-id> --tool opencode --role product
teamctl run <task-id> --tool codex --role architect

# 执行并记录门禁
teamctl gate run <task-id>

# 人工审批并推进状态
teamctl task approve <task-id> --gate design_review --by reviewer
teamctl task advance <task-id>

# 失败退回（最多 3 次，配置在 team.yaml）
teamctl task retry <task-id> --reason "QA failed"

# 同步 GitHub Issue/评论，并在可发布阶段或 --pr 时创建 PR
teamctl github sync <task-id>
teamctl github sync <task-id> --pr

# 自动评审 PR：提交行内评论、变更请求并为严重问题创建/指派 Issue
teamctl review pr 123 --tool opencode
teamctl review pr 123 --tool codex --task <task-id>

# 需求讨论后校验标准需求文档
teamctl requirement check <task-id>

# 无头产品 UI 证据：渲染 trade-app 真实界面 -> PNG + manifest.json + ui-aesthetic 门禁
teamctl ui capture <task-id>
# 局部捕获仅用于本地调试，不能用于推进 product_review
teamctl ui capture <task-id> --sizes 1440x900 --pages strategy

# 自动维护 PR：评审 -> 原分支修复 -> 复评 -> 检查通过后合并
teamctl pr auto --pr 123 --tool opencode
teamctl pr auto --all --tool opencode

# 查看/指派具名 Agent
teamctl agents list
teamctl agents assign 456 --agent Mira
```

流程到达终止状态 `released` 时，如果 `team.yaml` 中
`github.auto_pr_on_complete: true`，`teamctl task advance` 会自动执行 GitHub
同步：创建/更新 Issue、评论进度、推送任务分支并创建 PR。自动创建失败不影响
状态推进，修复 `gh`/网络后执行 `teamctl github sync <task-id> --pr` 补建即可。

## 无头产品 UI 测试与审美门禁

`product_review` 阶段由只读 Product Manager（Iris）执行，必须基于**无头渲染证据**评审：

- `teamctl ui capture <task-id>` 在任务 worktree 执行 `cargo test -p trade-app ui_aesthetic_gate`，
  由 `trade-app` 的无头快照 harness（`gpui::HeadlessAppContext` + WGPU 离屏渲染，不依赖
  X11/Wayland/Xvfb）渲染真实界面，捕获前清理旧产物，输出到仓库层已忽略的
  `docs/tasks/<task-id>/ui/`（`--out` 仅允许指向该证据目录）：
  - `<page>-<theme>-<w>x<h>.png`：8 场景（`market`、`market-loading`、`market-error`、
    `account`、`account-login`、`account-dialog`、`strategy`、`strategy-template`）×
    深色/浅色主题 × 960×760/1280×800/1440×900 截图（默认共 48 张）；
  - `manifest.json`：窗口尺寸、缩放、元素几何、对比度、违规项与 `pass`；
  - `run.log`：测试进程日志。
- 门禁 `ui-aesthetic`（`gates.yaml`，含 `ui` profile）校验：WCAG AA 文本对比度（正文 4.5:1、大字号 3:1）、
  越界/裁剪/重叠、4px 网格、可交互元素命中区（WCAG 2.2 AA 2.5.8，含间距例外）、
  渲染完整性；P1 违规阻断。
- 审美评分表 `agent-team/config/ui-rubric.yaml` 定义 11 个维度（布局网格、留白节奏、
  视觉层级、字体尺度、对比度、token 一致性、交互状态、信息密度、跨尺寸、状态覆盖、
  主题切换）；`visual_review` 支持视觉模型评审 + 指标/人工抽检降级路径。
- `product_review -> review` 推进前校验：`state.gates["ui-aesthetic"]` 通过且其
  `gitHead`/工作区指纹与当前任务 worktree 一致、当前 `ui/manifest.json` 通过且带有
  `ui capture` 写入的捕获指纹元数据（`capture.gitHead` / `fingerprint` /
  `contentFingerprint`；`contentFingerprint` 绑定工作区文件内容，普通 `teamctl gate run`
  刷新门禁记录或旧 schema manifest 无法绕过；通过判定独立要求顶层 `pass == true`、
  `failures` 为空、所有 shot 无 P1 且 `metrics.blocking == false`）、manifest 实际包含上述 8 场景 × 深浅主题 ×
  三档窗口的完整画幅且对应截图文件存在（`--sizes`/`--pages` 局部捕获不能推进）、
  `product-review.md` 引用当前 manifest 中的真实截图文件名并记录 `960×760` 与至少一个更大
  窗口尺寸（`1280x800`/`1440x900`）；不满足则拒绝推进并提示 `teamctl ui capture <task-id>`。
- `trade-app` 无头驱动：`--headless` 或 `ZED_HEADLESS=1` 走 headless 平台并跳过单实例锁；
  `cargo build -p trade-app --features driver` 后可用 `GPUI_KIT_DRIVER=stdin|socket:<path>`
  执行 `find`/`click`/`key`/`wait` 等协议命令（Linux headless 平台未实现 driver 的
  `screenshot`，截图由快照 harness 产出）。
- 平台支持：离屏截图依赖 Linux(WGPU) / macOS(Metal) 的离屏渲染器；Windows 无头模式无图形/文本后端，
  `ui_snapshot` 相关测试在 Windows 上标记 `ignore`，CI 不产出截图证据。

## 分支模型与 PR 目标

分支规则以 `docs/branching.md` 为单一事实来源：

- `main`：唯一生产分支；`dev`：长期集成分支与 GitHub 默认分支。
- 普通任务分支（`feat/`、`fix/`、`refactor/`、`docs/`、`chore/` 等已配置前缀）默认从 `dev` 创建并创建目标为 `dev` 的 PR；新任务显式 `--base main`（生产分支）会被拒绝，历史任务 `baseBranch: main` 仅保留只读兼容。
- 发布/热修使用 `teamctl task new --type release|hotfix --branch release/x.y.z|hotfix/x.y.z` 创建受校验的任务分支与 worktree（`release` 基线为 `dev`，`hotfix` 基线为 `main`）；`release/x.y.z` 从 `dev` 切出，`hotfix/x.y.z` 从 `main` 切出，版本号必须为三段非负整数，PR 目标为 `main`。
- 发布/热修合入 `main` 后，通过独立 PR 将 `main` 回合并到 `dev`，再清理阶段性分支；冲突可在回合并 PR 或 `backmerge/*` 辅助分支解决，该流向不自动合并。
- `dev` 不得作为任意 PR 源分支；`main` 仅可作为 `main -> dev` 回合并 PR 的源分支（需人工检查、不自动合并），不得作为其他目标的 PR 源分支；非法版本命名、未知前缀或错误目标会被 `teamctl` 拒绝且不推送；目标分支须在远端存在（仅本地同名分支会被拒绝）。
- 旧任务 `state.json` 中的 `baseBranch: main` 保持只读兼容，可继续读取和推进；新任务默认基线为 `dev`。
- PR 合并后必须关闭对应 Issue：PR 正文保留 `Closes #<issue>`，同时 `.github/workflows/auto-close-issues.yml` 在 PR 合并（`merged == true`）后自动关闭 `closingIssuesReferences` 与正文引用该 PR 的开放 Issue，包括 `teamctl review` 为 P0/P1 创建的跟踪 Issue；不得遗留已合 PR 的跟踪 Issue。

`team.yaml` 相关配置示例：

```yaml
default_branch: dev
branch_policy:
  integration: dev
  production: main
  release_prefix: release/
  hotfix_prefix: hotfix/
  backmerge_prefix: backmerge/
  version_segments: 3
```

发布、热修与远端迁移/保护核对见 `docs/release-checklist.md`、`docs/hotfix-checklist.md`、`docs/branch-migration-checklist.md`。

## 需求讨论与规范化

Product Agent（**Nova**，ID: `product`）负责与用户多轮讨论并维护标准需求文档：

- 角色提示：`agent-team/roles/product.md`
- 流程说明：`agent-team/workflows/requirement-intake.md`
- 需求模板：`agent-team/templates/brief.md`
- 校验命令：`teamctl requirement check <task-id>`

`brief.md` 必须包含背景、目标、用户场景、范围与非目标、业务规则与异常、可编号验收标准、兼容性与跨平台、风险与依赖、待确认问题、需求确认等章节。`intake` 阶段推进到 `planned` 前，`teamctl` 会强制校验需求文档；模板占位符、空 AC 或未关闭的待确认问题都会被拒绝。

## PR 自动评审与 Issue 指派

- `agents.yaml` 为角色配置具名 Agent（如 `Critic` 负责评审、`Forge`/`Mira` 负责
  不同代码区域的实现、`Iris`/`product-manager` 负责 `product_review` 阶段 UI 审核且不参与
  Issue 路径路由），并记录可选 `github_login` 与负责路径 `areas`。
- `teamctl review pr <number> --tool <tool>` 会：
  1. 通过 `gh pr view/diff` 拉取 PR 元数据和 diff；
  2. 运行 Reviewer Agent，要求输出结构化 findings JSON；
  3. 提交 PR 行内评论（渲染失败时降级为评审正文），按严重级别提交
     `REQUEST_CHANGES` / `APPROVE` / `COMMENT`；如果 PR 由当前 `gh` 登录账号
     创建，GitHub 不允许对自建 PR 提交 `REQUEST_CHANGES`/`APPROVE`，此时评审结论
     仍记录在 `review-result.json` 的 `event` 中，实际提交事件自动降级为
     `COMMENT`（`githubEvent`）；若无法探测当前账号但提交时收到自建 PR 拒绝错误，
     也会自动以 `COMMENT` 重试；
  4. 对 `issue_routing.issue_severities` 中的严重问题（默认 `P0`/`P1`）创建跟踪
     Issue，按文件路径匹配 `areas` 路由给具名开发者 Agent，并指派其配置的
     GitHub 账号；Issue 中记录所在 PR 分支，要求直接在同一分支继续修复并推送，
     不创建新分支或新 worktree；
  5. 将 prompt、diff、findings、review payload、日志与结果保存在
     `docs/tasks/pr-<number>-review/` 或指定 `--task` 的 `reviews/pr-<number>/`；
     同目录的 `review-progress.json` 记录 `lastReviewedHead`，后续评审先确认上一轮
     head 是当前 head 的祖先（force-push/rebase 后自动回退全量），再只拉取上一轮
     head 到当前 head 的增量 compare diff，并附上上一轮 findings 做复审，只报告仍
     存在或新增的问题；上一轮 findings 缺失或评审工具失败时保留旧 findings 并回退
     全量评审；
  6. GitHub 评审提交失败不会中断流程：错误记录在 `review-result.json` 的
     `githubError`，本地 findings 仍保留给 `teamctl pr auto` 继续修复。
- `teamctl agents assign <issue> --agent <id|name>` 可人工改派 Issue。
- `agents.yaml` 默认 GitHub 指派账号为仓库管理员，接入真实开发者或 Agent 账号后
  修改对应 `github_login` 即可。

## PR 自动修复与定期合并

`teamctl pr auto` 把评审、修复、复评和合并串成可重复执行的单次维护循环，适合由
cron、任务计划程序或 OpenCode automation 定期调用：

```bash
teamctl pr auto --pr 123 --tool opencode
teamctl pr auto --all --tool opencode
teamctl pr auto --all --tool opencode --no-merge   # 只评审和修复，不合并
```

单次循环流程：

1. 读取 PR 元数据并立即校验 `headRefName`/`baseRefName` 流向：`AutoMerge`（普通任务
   分支 -> `dev`）、`ManualRelease`（`release/x.y.z`/`hotfix/x.y.z` -> `main`）与
   `BackMerge`（`main -> dev`、`backmerge/* -> dev`）为合法；错误或非法流向始终
   直接报错（包括 Draft、冲突或非 OPEN 的 PR），不执行后续操作。
2. 跳过非 OPEN、Draft 或存在合并冲突的 PR。
3. 对 `ManualRelease` 与 `BackMerge` 返回 `skipped` 并交由人工按检查单处理；仅
   `AutoMerge` 流向继续自动评审/修复/合并。
4. 查找 PR 分支对应的本地 worktree，确认工作区干净；修复始终在现有 PR 分支
   完成，不创建新分支。
5. 执行 Reviewer Agent 评审；若发现问题，按 `agents.yaml` 的 `areas` 分组路由
   给具名开发者 Agent，在同一 worktree 中调用工具修复。
6. 由 `teamctl` 统一执行 `git add/commit/push`（Agent 不直接提交或推送），然后
   自动进入下一轮评审。
7. 评审无问题后重新读取 PR 最新 head，确认仍等于本次评审的 `reviewedHead`；
   head 已变化则返回 `head_changed` 等待下一轮重新评审；一致时检查 `gh pr checks`：
   有 pending/failed 时保持 PR 打开，等待下次定期运行；全部通过后关闭 Agent 创建的
   评审线程，并执行 `gh pr merge --<method> --delete-branch --match-head-commit <sha>`
   （`<sha>` 为已评审且仍为最新的 head）。
8. 超过 `auto_merge.max_rounds`（默认 3）仍未修复则退出并提示人工处理。

`team.yaml` 配置：

```yaml
auto_merge:
  enabled: true
  merge_method: squash   # squash / merge / rebase
  delete_branch: true
  max_rounds: 3
```

定期执行示例：

```bash
# Linux cron：每 30 分钟维护所有打开的 PR
*/30 * * * * cd /path/to/tradex && teamctl pr auto --all --tool opencode >> /var/log/teamctl.log 2>&1

# Windows 任务计划程序：运行 PowerShell 命令
cd E:\Work\Vann\tradex; teamctl pr auto --all --tool opencode
```

也可以由 OpenCode automation 定时发送同等 prompt，或将该命令接入 GitHub Actions
`schedule` workflow（需在 runner 中安装并登录所选 Agent CLI）。

## 状态机

```text
intake(product) -> planned(architect) -> approved(lead) -> implementing(implementer)
  -> qa(qa) -> product_review(product-manager) -> review(reviewer)
  -> ready_for_release(release) -> released(lead)
```

- `planned` 离开前必须有 `design.md` 和 `design_review` 审批。
- `qa` 必须有 `test-plan.md` 且 `feature` profile 门禁对当前工作区指纹通过。
- `product_review` 必须有 `product-review.md`（Product Manager / Iris 只读审核本任务 UI 变更与受影响界面）；`task advance` 会校验报告结论为“通过”，结论缺失或含“需修改”时阻断进入 `review`；需修改时通过 `teamctl task retry` 退回 `implementing`（最多 3 次，计数记录在 `state.attempts.productReview`），存在未解决 P0/P1 不得进入 `review`。
- `review` 必须有 `review.md`；失败可退回 `implementing`。
- `ready_for_release` 必须有 `release.md`、`release_review` 审批，且门禁通过。
- 退回次数上限 `max_attempts: 3`，超过后转人工处理。

## 工具适配

- `agent-team/config/tools/<tool>.yaml` 定义可执行程序、参数模板和超时。
- 参数模板占位符：`{prompt}`（必需）、`{role}`、`{task_id}`、`{worktree}`。
- `teamctl run` 会把角色定义、任务产物和最近交接组装为提示词，写入任务日志目录，再直接调用目标 CLI。
- 如果本机工具 CLI 名称/参数不同，只修改对应 YAML，不需要改 Rust 代码或角色文档。
- 工具运行日志、提示词与退出状态记录在 `docs/tasks/<task-id>/logs/` 与 `events.jsonl`。
- GitHub 同步依赖本机已安装并登录的 `gh` CLI；可用 `TEAMCTL_GH_BIN` 覆盖可执行文件路径。
- 当前环境未安装 `opencode`/`codex`/`gh` 时可先完成配置与状态流程，安装后直接复用同一任务状态。

## 工程约束

- 状态修改使用任务级 `state.lock`，写入采用临时文件替换。
- 每个门禁记录命令、退出码、耗时、日志、Git HEAD 与工作区指纹；代码变化后旧门禁结果自动失效。
- `teamctl validate` 校验分支策略一致性（默认分支为集成 `dev`、长期分支/前缀/三段版本规则）、状态引用、角色文件、模板文件、Schema JSON 和工具占位符。
- `teamctl task new` 基线解析优先本地分支、其次 `origin/<base>`；创建任务分支时使用 `--no-track`，不回退设置指向长期分支的上游；新任务拒绝 `--base main`；缺失基线、非法发布/热修分支或 worktree/初始化失败不会留下任务目录/分支/worktree 半成品。
- 集成测试在临时 Git 仓库中创建真实 worktree 并覆盖分支策略、默认基线、PR 目标/非法流向、自动合并保护、历史 `baseBranch` 兼容与重试上限。
- 不直接推送 `main`/`dev` 等长期分支；`github sync` 只推送任务分支并按分支类型创建目标为 `dev` 或 `main` 的 PR。
