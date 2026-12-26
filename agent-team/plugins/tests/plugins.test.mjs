import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

test("plugin copies stay in sync with shared protocol", () => {
  const output = execFileSync(process.execPath, [resolve(root, "sync.mjs"), "--check"], {
    encoding: "utf8",
  });
  assert.match(output, /in sync/);
});

test("shared protocol documents main/dev branch model and protected pushes", () => {
  const shared = readFileSync(resolve(root, "shared/team-intake.md"), "utf8");
  for (const fragment of [
    "`main`",
    "`dev`",
    "release/x.y.z",
    "hotfix/x.y.z",
    "不推送 `main`/`dev`",
    "不 force push",
    "baseBranch: main",
    "docs/branching.md",
    "docs/release-checklist.md",
    "docs/hotfix-checklist.md",
    "docs/branch-migration-checklist.md",
  ]) {
    assert.ok(shared.includes(fragment), `shared protocol missing: ${fragment}`);
  }
  assert.equal(shared.includes("`master`"), false);

  const teamYaml = readFileSync(resolve(root, "../config/team.yaml"), "utf8");
  assert.match(teamYaml, /^default_branch: dev$/m);
  assert.match(teamYaml, /^\s+production: main$/m);
});

test("shared protocol documents product-manager UI review stage", () => {
  const shared = readFileSync(resolve(root, "shared/team-intake.md"), "utf8");
  for (const fragment of [
    "product-manager",
    "product_review",
    "product-review.md",
    "Product Manager",
    "productReview",
  ]) {
    assert.ok(shared.includes(fragment), `shared protocol missing: ${fragment}`);
  }
  const teamYaml = readFileSync(resolve(root, "../config/team.yaml"), "utf8");
  assert.match(teamYaml, /^  product_review:$/m);
  assert.match(teamYaml, /^\s+owner: product-manager$/m);
  const agentsYaml = readFileSync(resolve(root, "../config/agents.yaml"), "utf8");
  assert.match(agentsYaml, /^\s+- id: product-manager$/m);
  assert.match(agentsYaml, /^\s+name: Iris$/m);
});

test("codex, claude-code and pi manifests are valid and reference expected resources", () => {
  const codexPlugin = JSON.parse(
    readFileSync(resolve(root, "codex/plugins/agents-team/.codex-plugin/plugin.json"), "utf8"),
  );
  assert.equal(codexPlugin.name, "agents-team");
  assert.equal(codexPlugin.skills, "./skills/");

  const marketplace = JSON.parse(
    readFileSync(resolve(root, "codex/.agents/plugins/marketplace.json"), "utf8"),
  );
  assert.equal(marketplace.name, "tradex-agents-team");
  assert.ok(marketplace.plugins.some((plugin) => plugin.name === "agents-team"));

  const claudePlugin = JSON.parse(
    readFileSync(resolve(root, "claude-code/.claude-plugin/plugin.json"), "utf8"),
  );
  assert.equal(claudePlugin.name, "agents-team");
  assert.match(readFileSync(resolve(root, "claude-code/SKILL.md"), "utf8"), /^---\nname: team/m);

  const piPackage = JSON.parse(readFileSync(resolve(root, "pi/package.json"), "utf8"));
  assert.ok(piPackage.keywords.includes("pi-package"));
  assert.match(readFileSync(resolve(root, "pi/prompts/team.md"), "utf8"), /\$ARGUMENTS/);
});

test("deepseek harness plugin registers team skill and injects protocol on /team", async () => {
  const { apply, inject, name } = await import(
    resolve(root, "deepseek-harness/lib/index.js")
  );
  assert.equal(name, "agents-team");
  assert.deepEqual(inject, ["commands", "skills"]);

  let skill;
  let command;
  const ctx = {
    effect(fn) {
      return fn();
    },
    skills: {
      register(value) {
        skill = value;
        return () => {};
      },
    },
    commands: {
      register(value) {
        command = value;
        return () => {};
      },
    },
  };
  apply(ctx);

  assert.equal(skill.name, "team");
  assert.match(skill.content, /Agents Team/);
  assert.equal(command.name, "team");

  let delivered;
  const result = command.handler({
    agent: {
      followup(message) {
        delivered = message;
      },
    },
    rawInput: "增加收益曲线",
  });
  assert.equal(result.kind, "success");
  assert.equal(delivered.role, "user");
  assert.match(delivered.content[0].text, /Agents Team/);
  assert.match(delivered.content[0].text, /增加收益曲线/);

  const missing = command.handler({
    agent: {
      followup() {
        throw new Error("should not be called");
      },
    },
    rawInput: "   ",
  });
  assert.equal(missing.kind, "error");
});

test("opencode plugin permissions, shell guard and /team command enforce intake boundaries", async () => {
  const {
    createPermissionHook,
    createTeamCommand,
    isAllowedTeamShell,
    teamPermissions,
  } = await import(resolve(root, "opencode/core.js"));

  const findPermission = (action, resource) =>
    teamPermissions.find((rule) => rule.action === action && rule.resource === resource);

  assert.equal(findPermission("edit", "*")?.effect, "deny");
  assert.equal(findPermission("edit", "*docs/tasks/*/*.md")?.effect, "allow");
  assert.equal(teamPermissions.some((rule) => rule.action === "edit" && rule.resource.includes("state.json")), false);
  assert.equal(findPermission("subagent", "*")?.effect, "deny");
  assert.equal(findPermission("shell", "*")?.effect, "deny");
  assert.equal(teamPermissions.some((rule) => rule.action === "shell" && rule.resource === "git diff*"), false);
  assert.equal(findPermission("read", "*.env")?.effect, "ask");

  assert.equal(isAllowedTeamShell('cd "/tmp/wt" && teamctl task status feature-x'), true);
  assert.equal(isAllowedTeamShell('teamctl task status feature-x; rm -rf /'), false);
  assert.equal(isAllowedTeamShell("cd . && sed -i 's/a/b/' src/lib.rs"), false);
  assert.equal(isAllowedTeamShell("teamctl task status x | cat"), false);
  assert.equal(isAllowedTeamShell("teamctl task status $(whoami)"), false);
  assert.equal(isAllowedTeamShell("teamctl task status x > out.txt"), false);
  assert.equal(isAllowedTeamShell("teamctl task approve feature-x --gate design_review --by user"), false);
  assert.equal(isAllowedTeamShell("cargo run -q -p agent-team -- task approve feature-x --gate design_review"), false);

  const hookEvent = {
    action: "shell",
    agent: "team",
    resources: ["teamctl task status feature-x; rm -rf /"],
    effect: "allow",
  };
  createPermissionHook()(hookEvent);
  assert.equal(hookEvent.effect, "deny");
  assert.match(hookEvent.message, /team-approve/);

  const untouched = { action: "edit", agent: "team", resources: ["src/lib.rs"], effect: "allow" };
  createPermissionHook()(untouched);
  assert.equal(untouched.effect, "allow");

  const calls = [];
  const ctx = {
    session: {
      async switchAgent(input) {
        calls.push(["switchAgent", input]);
      },
      async prompt(input) {
        calls.push(["prompt", input]);
      },
    },
  };
  const command = createTeamCommand(ctx);

  await command.execute({
    sessionID: "ses-1",
    prompt: { text: "增加收益曲线" },
    delivery: "queue",
  });
  assert.deepEqual(calls[0], ["switchAgent", { sessionID: "ses-1", agent: "team" }]);
  assert.equal(calls[1][1].text, "## 用户需求\n\n增加收益曲线");

  calls.length = 0;
  await command.execute({
    sessionID: "ses-2",
    prompt: { text: "   " },
    delivery: "steer",
  });
  assert.deepEqual(calls, []);
});

test("install script supports syntax and refuses unsafe claude target", () => {
  execFileSync("bash", ["-n", resolve(root, "install.sh")]);
  assert.throws(() => {
    execFileSync("bash", [resolve(root, "install.sh"), "claude-code", "/tmp/not-team"], {
      stdio: "pipe",
    });
  });
});
