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

test("install script supports syntax and refuses unsafe claude target", () => {
  execFileSync("bash", ["-n", resolve(root, "install.sh")]);
  assert.throws(() => {
    execFileSync("bash", [resolve(root, "install.sh"), "claude-code", "/tmp/not-team"], {
      stdio: "pipe",
    });
  });
});
