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
  // 仅放行主导排所需命令。注意这是纵深防御，不是完整沙箱。
  { action: "shell", resource: "*", effect: "deny" },
  { action: "shell", resource: "cd *", effect: "allow" },
  { action: "shell", resource: "teamctl *", effect: "allow" },
  { action: "shell", resource: "cargo run -q -p agent-team -- *", effect: "allow" },
  { action: "shell", resource: "git status*", effect: "allow" },
];

export function createTeamCommand(ctx) {
  return {
    name: "team",
    description: "把需求交给 Tradex Agents Team 自动受理与编排",
    execute: async ({ sessionID, prompt, delivery }) => {
      await ctx.session.switchAgent({ sessionID, agent: "team" });
      const requirement = (prompt.text ?? "").trim();
      const text =
        requirement === ""
          ? "请提供需要 Agents Team 受理的需求内容，例如：/team 给行情页增加按周聚合的收益曲线"
          : `## 用户需求\n\n${requirement}`;
      await ctx.session.prompt({
        ...prompt,
        sessionID,
        text,
        delivery,
      });
    },
  };
}
