# Agents Team 多工具插件

同一套 Agents Team 协议（`teamctl` 状态机 + 角色文档 + 门禁）通过薄插件接入不同 Coding Agent CLI。
核心协议只在 [`shared/team-intake.md`](shared/team-intake.md) 维护，执行
`node agent-team/plugins/sync.mjs` 同步到各工具插件内的副本；CI/本地可用
`node agent-team/plugins/sync.mjs --check` 校验副本没有漂移。

## 支持矩阵

| 工具 | 插件位置 | 触发方式 | 安装方式 |
| --- | --- | --- | --- |
| OpenCode | `opencode/` | `/team <需求>` | 项目 `.opencode/plugins/agents-team/` 自动发现，或 `plugins` 配置本地路径 |
| Codex | `codex/` | `$team <需求>` 或 `/skills` | `codex plugin marketplace add agent-team/plugins/codex` 后 `codex plugin add agents-team@tradex-agents-team` |
| Claude Code | `claude-code/` | `/team <需求>`（skills-directory plugin，也支持 `/agents-team:team`） | 复制到 `~/.claude/skills/team` 或用 `--plugin-dir agent-team/plugins/claude-code` 加载 |
| DeepSeek Harness | `deepseek-harness/` | `/team <需求>`（同时提供模型 `team` skill） | `dsh plugin --profile web add agent-team/plugins/deepseek-harness` |
| Pi CLI | `pi/` | `/team <需求>`（同时提供 `/skill:team` 和 `team` skill） | `pi install agent-team/plugins/pi` |

## 一键安装

```bash
# OpenCode：安装到当前项目（若项目已通过 plugins 配置引用本地插件则跳过复制）
./agent-team/plugins/install.sh opencode

# Codex：注册本地 marketplace 并安装插件
./agent-team/plugins/install.sh codex

# Claude Code：安装到 ~/.claude/skills/team（skills-directory plugin）
./agent-team/plugins/install.sh claude-code

# DeepSeek Harness：安装到 web profile（可传其他 profile 名）
./agent-team/plugins/install.sh deepseek-harness web

# Pi CLI：安装到用户 settings
./agent-team/plugins/install.sh pi
```

## 运行前置依赖

- 目标仓库需要包含 `agent-team/`（`teamctl` 控制平面、角色文档与 `config/`）。
- 角色会话通过 `teamctl run --tool <tool>` 执行，当前 `agent-team/config/tools/` 提供了
  `opencode` 和 `codex` 两个适配器；使用其他 harness 时，本机仍需至少安装其中一个
  可用的角色工具 CLI，或在 `agent-team/config/tools/` 中补充对应适配器。
- 如果 `teamctl` 未加入 `PATH`，插件协议会让 Agent 自动回退到
  `cargo run -q -p agent-team --`，无需全局安装。

## 插件职责

插件本身不复制业务实现，只做三件事：

1. 向 harness 注册一个 `/team` 类入口（命令 / prompt template / skill）；
2. 把用户需求与 [`shared/team-intake.md`](shared/team-intake.md) 中的编排协议交给模型；
3. 由模型调用 `teamctl` 创建任务分支/worktree，并按状态机与人工审批推进。

## 本地校验

```bash
node agent-team/plugins/sync.mjs --check
node --test agent-team/plugins/tests/plugins.test.mjs
bash -n agent-team/plugins/install.sh
```

## 注意

- 人工审批门禁 `design_review`、`release_review` 仍会暂停等待用户确认。
- 插件协议要求 Agent 不直接修改业务代码、不在 `master`/`dev` 等长期分支提交、不 force push、不自动合并主干；普通任务默认从 `dev` 创建并合入 `dev`，`release/x.y.z`/`hotfix/x.y.z` 与回合并遵循 `docs/branching.md` 和发布/热修/迁移检查单。共享协议修改后运行 `node agent-team/plugins/sync.mjs` 同步全部工具副本。
- OpenCode `team` Agent 已通过权限规则将 `edit` 限制在任务文档目录，并只放行
  `cd`、`teamctl`、`cargo run -q -p agent-team --`、`git status` 等主导排命令；
  permission hook 会拒绝包含 `;`、`|`、`$()`、重定向等元字符的拼接命令，并禁止
  Agent 自行执行 `teamctl task approve`。
- OpenCode 人工审批由用户运行 `/team-approve <task-id> <design_review|release_review> [worktree]`
  完成，Lead Agent 不能绕过该命令自行记录审批。
