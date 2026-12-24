# Agents Team 多工具插件

同一套 Agents Team 协议（`teamctl` 状态机 + 角色文档 + 门禁）通过薄插件接入不同 Coding Agent CLI。
核心协议只在 [`shared/team-intake.md`](shared/team-intake.md) 维护，执行
`node agent-team/plugins/sync.mjs` 同步到各工具插件内的副本。

## 支持矩阵

| 工具 | 插件位置 | 触发方式 | 安装方式 |
| --- | --- | --- | --- |
| OpenCode | `opencode/` | `/team <需求>` | 项目 `.opencode/plugins/agents-team/` 自动发现，或 `plugins` 配置本地路径 |
| Codex | `codex/` | `$team <需求>` 或 `/skills` | `codex plugin marketplace add agent-team/plugins/codex` 后 `codex plugin add agents-team@tradex-agents-team` |
| Claude Code | `claude-code/` | `/agents-team:team <需求>` | 复制/链接到 `~/.claude/skills/agents-team` 或通过 `--plugin-dir` / marketplace 加载 |
| DeepSeek Harness | `deepseek-harness/` | `/team <需求>`（同时提供模型 `team` skill） | `dsh plugin --profile web add agent-team/plugins/deepseek-harness` |
| Pi CLI | `pi/` | `/team <需求>`（同时提供 `/skill:team` 和 `team` skill） | `pi install agent-team/plugins/pi` |

## 一键安装

```bash
# OpenCode：安装到当前项目
./agent-team/plugins/install.sh opencode

# Codex：注册本地 marketplace 并安装插件
./agent-team/plugins/install.sh codex

# Claude Code：安装到用户级 skills 目录
./agent-team/plugins/install.sh claude-code

# DeepSeek Harness：安装到 web profile（可传其他 profile 名）
./agent-team/plugins/install.sh deepseek-harness web

# Pi CLI：安装到用户 settings
./agent-team/plugins/install.sh pi
```

安装后仍需目标仓库包含 `agent-team/`（`teamctl` 控制平面、角色文档与 `config/`）。
如果 `teamctl` 未加入 `PATH`，插件协议会让 Agent 自动回退到
`cargo run -q -p agent-team --`，无需全局安装。

## 插件职责

插件本身不复制业务实现，只做三件事：

1. 向 harness 注册一个 `/team` 类入口（命令 / prompt template / skill）；
2. 把用户需求与 [`shared/team-intake.md`](shared/team-intake.md) 中的编排协议交给模型；
3. 由模型调用 `teamctl` 创建任务分支/worktree，并按状态机与人工审批推进。

## 注意

- 人工审批门禁 `design_review`、`release_review` 仍会暂停等待用户确认。
- 插件协议要求 Agent 不直接修改业务代码、不在 `main` 提交、不绕过门禁。
- Claude Code 插件安装为 skill 后带插件名前缀：`/agents-team:team`。
