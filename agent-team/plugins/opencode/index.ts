import { readFileSync } from "node:fs";
import { Plugin } from "@opencode/plugin";

const protocol = readFileSync(new URL("./team-intake.md", import.meta.url), "utf8");

export default Plugin.define({
  id: "agents-team",
  async setup(ctx) {
    await ctx.agent.transform((editor) => {
      editor.update("team", (agent) => {
        agent.description = "Tradex Agents Team Lead：自动受理需求并通过 teamctl 编排角色团队";
        agent.mode = "primary";
        agent.system = protocol;
        agent.permissions = [
          { action: "edit", resource: "*", effect: "deny" },
          { action: "edit", resource: "*docs/tasks/*", effect: "allow" },
          // 仅放行主导排所需的命令，避免 Lead 通过 shell 绕过 edit 限制修改业务代码。
          { action: "shell", resource: "*", effect: "deny" },
          { action: "shell", resource: "cd *", effect: "allow" },
          { action: "shell", resource: "teamctl *", effect: "allow" },
          { action: "shell", resource: "cargo run *", effect: "allow" },
          { action: "shell", resource: "git status*", effect: "allow" },
          { action: "shell", resource: "git diff*", effect: "allow" },
          { action: "shell", resource: "git log*", effect: "allow" },
        ];
      });
    });

    await ctx.command.transform((editor) => {
      editor.add({
        name: "team",
        description: "把需求交给 Tradex Agents Team 自动受理与编排",
        execute: async ({ sessionID, prompt, delivery }) => {
          const requirement = (prompt.text ?? "").trim();
          if (requirement === "") {
            await ctx.session.prompt({
              ...prompt,
              sessionID,
              text: "请提供需要 Agents Team 受理的需求内容，例如：/team 给行情页增加按周聚合的收益曲线",
              delivery,
            });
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
      });
    });
  },
});
