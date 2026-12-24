import { spawnSync } from "node:child_process";

export const teamPermissions = [
  // 保留 OpenCode 基础策略，再追加 Agents Team Lead 的更严格限制。
  { action: "*", resource: "*", effect: "allow" },
  { action: "read", resource: "*.env", effect: "ask" },
  { action: "read", resource: "*.env.*", effect: "ask" },
  { action: "read", resource: "*.env.example", effect: "allow" },
  { action: "question", resource: "*", effect: "allow" },
  { action: "edit", resource: "*", effect: "deny" },
  { action: "edit", resource: "*docs/tasks/*/*.md", effect: "allow" },
  { action: "subagent", resource: "*", effect: "deny" },
  // 仅放行主导排所需命令，并由 permission hook 拒绝元字符与自动审批。
  { action: "shell", resource: "*", effect: "deny" },
  { action: "shell", resource: "cd *", effect: "allow" },
  { action: "shell", resource: "teamctl *", effect: "allow" },
  { action: "shell", resource: "cargo run -q -p agent-team -- *", effect: "allow" },
  { action: "shell", resource: "git status*", effect: "allow" },
];

const SAFE_TEAM_COMMANDS = [
  /^cd (?:"[^"`$;&|<>\n()]+"|'[^']+'|[^\s`$;&|<>\n()]+)$/,
  /^teamctl(?: (?:[^`$;&|<>\n()"']|"[^"]*"|'[^']*')+)?$/,
  /^cargo run -q -p agent-team --(?: (?:[^`$;&|<>\n()"']|"[^"]*"|'[^']*')*)?$/,
  /^git status(?: [^`$;&|<>\n()"']*)?$/,
];

/**
 * 校验 OpenCode team Agent 的 shell 命令：只允许协议内的简单命令，
 * 拒绝重定向/管道/命令替换/分号等元字符组合，并禁止模型自行执行审批命令。
 */
export function isAllowedTeamShell(command) {
  if (typeof command !== "string" || command.trim() === "") return false;
  if (/[`$;|<>()\n\r]/.test(command)) return false;
  if (/\btask\s+approve\b/.test(command)) return false;
  const segments = command.split(/\s*&&\s*/);
  return segments.every((segment) => SAFE_TEAM_COMMANDS.some((pattern) => pattern.test(segment)));
}

export function createPermissionHook() {
  return (event) => {
    if (event.action !== "shell" || event.agent !== "team") return;
    const resources = Array.isArray(event.resources) ? event.resources : [];
    const command = resources.join("\n");
    if (!isAllowedTeamShell(command)) {
      event.effect = "deny";
      event.message =
        "Agents Team Lead 只允许执行经过校验的 teamctl/cargo/git status/cd 简单命令；审批请由用户运行 /team-approve。";
    }
  };
}

export function createTeamCommand(ctx) {
  return {
    name: "team",
    description: "把需求交给 Tradex Agents Team 自动受理与编排",
    execute: async ({ sessionID, prompt, delivery }) => {
      const requirement = (prompt.text ?? "").trim();
      if (requirement === "") {
        // 空需求不切换 Agent、不触发模型调用；直接返回让用户补充需求。
        return;
      }
      await ctx.session.switchAgent({ sessionID, agent: "team" });
      await ctx.session.prompt({
        ...prompt,
        sessionID,
        text: `## 用户需求\n\n${requirement}`,
        delivery,
      });
    },
  };
}

function runTeamctl(args, cwd) {
  let result = spawnSync("teamctl", args, { cwd, encoding: "utf8" });
  if (result.error && result.error.code === "ENOENT") {
    result = spawnSync("cargo", ["run", "-q", "-p", "agent-team", "--", ...args], {
      cwd,
      encoding: "utf8",
    });
  }
  if (result.error) throw result.error;
  if (result.status !== 0) {
    const detail = (result.stderr || result.stdout || "").trim();
    throw new Error(detail === "" ? `teamctl 执行失败（exit=${result.status}）` : detail);
  }
  return result.stdout ?? "";
}

export function createTeamApproveCommand(ctx) {
  return {
    name: "team-approve",
    description: "由用户人工确认 Agents Team 审批门禁：/team-approve <task-id> <design_review|release_review> [worktree]",
    execute: async ({ sessionID, prompt, delivery }) => {
      const parts = (prompt.text ?? "").trim().split(/\s+/).filter(Boolean);
      const [taskId, gate, worktree] = parts;
      if (!taskId || (gate !== "design_review" && gate !== "release_review")) {
        throw new Error(
          "用法: /team-approve <task-id> <design_review|release_review> [worktree]",
        );
      }
      const cwd = worktree || ctx.location?.directory || process.cwd();
      runTeamctl(
        [
          "task",
          "approve",
          taskId,
          "--gate",
          gate,
          "--by",
          "user",
          "--note",
          "OpenCode 用户通过 /team-approve 人工确认",
        ],
        cwd,
      );
      await ctx.session.prompt({
        ...prompt,
        sessionID,
        text: `用户已通过 /team-approve 人工确认任务 \`${taskId}\` 的 \`${gate}\`，请基于最新状态继续推进。`,
        delivery,
      });
    },
  };
}
