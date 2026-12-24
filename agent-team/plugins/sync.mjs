#!/usr/bin/env node
// 从 shared/team-intake.md 生成各 harness 插件内的副本，避免协议漂移。
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(fileURLToPath(import.meta.url));
const body = readFileSync(resolve(root, "shared/team-intake.md"), "utf8").trimEnd();

const skillDescription =
  "将用户需求交给 Tradex Agents Team 自动受理与编排：创建任务分支/worktree、通过 teamctl 调度 Product、Architect、Implementer、QA、Reviewer、Release，并保留人工审批与门禁。";

const skill = `---
name: team
description: ${skillDescription}
---

${body}
`;

writeFileSync(resolve(root, "opencode/team-intake.md"), `${body}\n`);
writeFileSync(resolve(root, "deepseek-harness/team-intake.md"), `${body}\n`);
writeFileSync(resolve(root, "codex/plugins/agents-team/skills/team/SKILL.md"), skill);
writeFileSync(resolve(root, "claude-code/skills/team/SKILL.md"), skill);
writeFileSync(resolve(root, "pi/skills/team/SKILL.md"), skill);

const prompt = `---
description: 把需求交给 Tradex Agents Team 自动受理与编排
argument-hint: "<需求>"
---

${body}

## 用户需求

$ARGUMENTS
`;
writeFileSync(resolve(root, "pi/prompts/team.md"), prompt);
console.log("Synced plugin skill copies from shared/team-intake.md");
