import { readFileSync } from "node:fs";
import { Plugin } from "@opencode/plugin";
import { createTeamCommand, teamPermissions } from "./core.js";

const protocol = readFileSync(new URL("./team-intake.md", import.meta.url), "utf8");

export default Plugin.define({
  id: "agents-team",
  async setup(ctx) {
    await ctx.agent.transform((editor) => {
      editor.update("team", (agent) => {
        agent.description = "Tradex Agents Team Lead：自动受理需求并通过 teamctl 编排角色团队";
        agent.mode = "primary";
        agent.system = protocol;
        agent.permissions = teamPermissions;
      });
    });

    await ctx.command.transform((editor) => {
      editor.add(createTeamCommand(ctx));
    });
  },
});
