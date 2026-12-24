// dsh-agents-team: DeepSeek Harness bundle for the Tradex Agents Team workflow.
// Registers the embedded `team` skill and the `/team <requirement>` human command.
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";

const name = "agents-team";
const inject = ["commands", "skills"];

const protocol = readFileSync(new URL("../team-intake.md", import.meta.url), "utf8").trimEnd();

const skillDescription =
  "将用户需求交给 Tradex Agents Team 自动受理与编排：创建任务分支/worktree、通过 teamctl 调度 Product、Architect、Implementer、QA、Reviewer、Release，并保留人工审批与门禁。";

function userMessage(text) {
  return Object.freeze({
    id: randomUUID(),
    role: "user",
    content: [{ type: "text", text }],
    source: { kind: "user" },
  });
}

export function apply(ctx) {
  ctx.effect(() =>
    ctx.skills.register({
      name: "team",
      description: skillDescription,
      source: "runtime",
      provider: "agents-team",
      content: protocol,
    }),
  );

  ctx.effect(() =>
    ctx.commands.register({
      name: "team",
      description: "把需求交给 Tradex Agents Team 自动受理与编排",
      input: { hint: "<需求>" },
      handler: ({ agent, rawInput }) => {
        const requirement = rawInput.trim();
        if (requirement === "") {
          return {
            kind: "error",
            text: "用法: /team <需求>",
          };
        }
        agent.followup(userMessage(`## 用户需求\n\n${requirement}`));
        return {
          kind: "success",
          text: "已将需求交给 Agents Team 受理。",
        };
      },
    }),
  );
}

export { name, inject };
