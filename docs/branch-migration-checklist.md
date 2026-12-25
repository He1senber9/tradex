# 分支迁移与保护核对清单

本清单用于维护 [`branching.md`](branching.md) 定义的 `main`（生产）、`dev`（默认集成与仓库默认分支）、`release/x.y.z`、`hotfix/x.y.z` 与 `backmerge/*` 分支模型，并记录从历史 `master` 生产分支迁移到 `main` 的远端核对与清理步骤。

> 本清单由仓库管理员执行并留存实际命令输出；未执行验证前不得声称远端保护已生效。
> - 禁止 force push、重写共享分支历史或绕过必需 CI 检查。
> - 清理历史 `master` 前必须确认 `main` 保护规则、CI 触发分支与已发布内容一致，并保留备份。

## 1. 迁移前备份

```bash
REPO="$(gh repo view --json nameWithOwner -q .nameWithOwner)"
MIGRATION_DIR="/tmp/tradex-branch-migration"
mkdir -p "$MIGRATION_DIR"
git fetch --prune origin
git ls-remote --heads origin > "$MIGRATION_DIR/remote-heads-before.txt"
gh repo view --json defaultBranchRef --jq .defaultBranchRef.name > "$MIGRATION_DIR/default-branch-before.txt"
gh api "repos/${REPO}/branches/main/protection" > "$MIGRATION_DIR/main-protection-before.json" 2>/dev/null || true
gh api "repos/${REPO}/branches/dev/protection" > "$MIGRATION_DIR/dev-protection-before.json" 2>/dev/null || true
gh api "repos/${REPO}/rulesets" > "$MIGRATION_DIR/rulesets-before.json" 2>/dev/null || true
```

PowerShell 等价命令：

```powershell
$Repo = gh repo view --json nameWithOwner -q .nameWithOwner
$MigrationDir = Join-Path $env:TEMP "tradex-branch-migration"
New-Item -ItemType Directory -Force -Path $MigrationDir | Out-Null
git fetch --prune origin
git ls-remote --heads origin | Set-Content "$MigrationDir\remote-heads-before.txt"
gh repo view --json defaultBranchRef --jq .defaultBranchRef.name | Set-Content "$MigrationDir\default-branch-before.txt"
gh api "repos/$Repo/branches/main/protection" | Set-Content "$MigrationDir\main-protection-before.json"
gh api "repos/$Repo/branches/dev/protection" | Set-Content "$MigrationDir\dev-protection-before.json"
gh api "repos/$Repo/rulesets" | Set-Content "$MigrationDir\rulesets-before.json"
```

- [ ] 记录迁移前 `main`、`dev`、`master`（如存在）提交 SHA、默认分支与保护规则备份。
- [ ] 确认 `main` 已包含 `master` 上全部已发布提交，或确认差异均为未发布改动并有人工记录。

## 2. 仓库配置与 CI 校验

- [ ] `agent-team/config/team.yaml` 为 `default_branch: dev`、`branch_policy.integration: dev`、`branch_policy.production: main`。
- [ ] `teamctl validate` 通过；`teamctl task new` 对普通任务默认使用 `dev`，`hotfix` 默认基线为 `main`，`release` 默认基线为 `dev`。
- [ ] `.github/workflows/ci.yml` 与 `.github/workflows/macos.yml` 的推送/PR 触发分支为 `main`、`dev`、`release/**`、`hotfix/**`。
- [ ] `node agent-team/plugins/sync.mjs --check` 与 `node --test agent-team/plugins/tests/plugins.test.mjs` 通过。

## 3. GitHub 默认分支与保护规则

- [ ] 仓库默认分支为 `dev`：

```bash
gh api --method PATCH "repos/${REPO}" -f default_branch=dev
```

- [ ] `main` 与 `dev` 均启用保护：禁止直接推送、禁止 force push、禁止删除，必需状态检查包含 `test` 与 `cross-platform (windows-latest)`，并启用会话解决。

准备保护 JSON（`main` 与 `dev` 可复用，实际应用前按组织策略核对字段）：

```bash
cat > /tmp/tradex-branch-migration/protection.json <<'JSON'
{
  "required_status_checks": {
    "strict": true,
    "contexts": ["test", "cross-platform (windows-latest)"]
  },
  "enforce_admins": true,
  "required_pull_request_reviews": {
    "required_approving_review_count": 0,
    "dismiss_stale_reviews": true
  },
  "restrictions": null,
  "allow_force_pushes": false,
  "allow_deletions": false,
  "required_conversation_resolution": true
}
JSON
gh api --method PUT "repos/${REPO}/branches/main/protection" --input /tmp/tradex-branch-migration/protection.json
gh api --method PUT "repos/${REPO}/branches/dev/protection" --input /tmp/tradex-branch-migration/protection.json
```

PowerShell：

```powershell
$protectionJson = @'
{
  "required_status_checks": {
    "strict": true,
    "contexts": ["test", "cross-platform (windows-latest)"]
  },
  "enforce_admins": true,
  "required_pull_request_reviews": {
    "required_approving_review_count": 0,
    "dismiss_stale_reviews": true
  },
  "restrictions": null,
  "allow_force_pushes": false,
  "allow_deletions": false,
  "required_conversation_resolution": true
}
'@
[System.IO.File]::WriteAllText("$MigrationDir\protection.json", $protectionJson, [System.Text.UTF8Encoding]::new($false))
gh api --method PUT "repos/$Repo/branches/main/protection" --input "$MigrationDir\protection.json"
gh api --method PUT "repos/$Repo/branches/dev/protection" --input "$MigrationDir\protection.json"
```

- [ ] 按需为 `release/**`、`hotfix/**` 配置至少禁止 force push 与删除的 ruleset；保留既有规则并在修改前备份。
- [ ] 验证保护：

```bash
gh api "repos/${REPO}/branches/main/protection"
gh api "repos/${REPO}/branches/dev/protection"
gh repo view --json defaultBranchRef --jq .defaultBranchRef.name
```

- [ ] 核对 `main` 必需检查上下文与 CI job 名称一致（`test`、`cross-platform (windows-latest)`），不得重命名既有 job。
- [ ] `main` 仅接受来自 `release/x.y.z` 或 `hotfix/x.y.z` 的 PR；GitHub 原生保护无法完整限制源分支名，由 `teamctl` 预检、评审与发布/热修检查单双重核对。

## 4. 清理历史 `master`

仅在 `main`/`dev` 保护与 CI 验证通过、且确认无协作者依赖后执行：

- [ ] 确认 `master` 不再是默认分支，且 `main` 与 `master` 内容一致或旧提交已保留在 `main`/备份中。
- [ ] 检查仍以 `master` 为目标或源的打开 PR 并人工处理。
- [ ] 为删除受保护的 `master`，先按组织流程临时允许删除（或移除该分支保护），执行删除后保留验证记录：

```bash
gh pr list --state open --base master --json number,headRefName,baseRefName,url
gh api --method DELETE "repos/${REPO}/git/refs/heads/master"
git ls-remote --heads origin master
```

- [ ] 本地清理可选：删除过期的本地 `master` 引用与对应 worktree（确认无未提交工作后）：

```bash
git worktree list
git branch -D master
```

- [ ] 确认 `master` 已不存在（`git ls-remote --heads origin master` 无输出），所有新 PR 目标为 `dev` 或 `main`。

## 5. 回滚

- **配置/文档回滚**：回退相关 PR，并重新执行 `teamctl validate`、`cargo test -p agent-team` 与插件同步测试。
- **保护规则错误**：使用第 1 步备份恢复 `main`/`dev` 保护与 rulesets；修改前确认备份文件非空。
- **删除 `master` 后需恢复**：如保留有迁移前 SHA，可按组织审批流程通过新分支或管理员恢复引用；禁止 force push 既有共享分支。
- [ ] 回滚操作同样留存命令输出、保护规则备份与验证记录。
