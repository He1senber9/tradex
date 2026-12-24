# GitHub 分支迁移与保护配置清单

本清单用于把现有仓库从单主干 `main` 迁移到 [`branching.md`](branching.md) 定义的分支模型：`master`（生产）、`dev`（默认集成与仓库默认分支）、`release/x.y.z`、`hotfix/x.y.z`。

> **权限与凭证说明**
>
> - 创建分支、切换默认分支、配置保护与 ruleset 需要仓库管理员权限。
> - 本清单不包含、不要求保存任何 Token/密码/凭证；所有命令复用本机已登录的 `gh` 与 git 凭据。
> - 未实际执行并记录验证输出前，不得声称远端保护或默认分支已生效。
> - 不要在验证完成前删除旧 `main`；不要 force push 或重写共享分支历史。

## 0. 迁移顺序（硬性）

1. 通知协作者并记录迁移前状态（默认分支、`main` SHA、现有保护与 ruleset 备份）。
2. 以 `main` 最新提交保留历史创建远端 `master` 与 `dev`（初始内容一致）。
3. 配置 `master`/`dev` 保护、`release/**`/`hotfix/**` ruleset、必需 CI 检查。
4. 在切换默认分支前验证保护、必需检查和一次测试 PR 的 CI 触发。
5. 切换 GitHub 默认分支为 `dev`。
6. 更新本地工作区、文档与现有打开的 PR（目标 `main` 的任务 PR 改指 `dev` 或基于 `dev` 重新验证）。
7. 人工确认后再决定保留或停用旧 `main`；验证前禁止删除。

## 1. 迁移前记录与备份

### Linux / macOS / Git Bash

```bash
git fetch --prune
REPO="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
MIGRATION_DIR="/tmp/tradex-branch-migration"
mkdir -p "$MIGRATION_DIR"
gh repo view --json defaultBranchRef,nameWithOwner > "$MIGRATION_DIR/repo-before.json"
git rev-parse origin/main | tee "$MIGRATION_DIR/main-sha.txt"
# 仅在 gh api 成功且输出非空时落盘备份，避免空文件影响后续回滚恢复
if gh api "repos/${REPO}/branches/main/protection" > "$MIGRATION_DIR/main-protection-before.json.tmp" 2>/dev/null \
  && [ -s "$MIGRATION_DIR/main-protection-before.json.tmp" ]; then
  mv "$MIGRATION_DIR/main-protection-before.json.tmp" "$MIGRATION_DIR/main-protection-before.json"
  rm -f "$MIGRATION_DIR/main-protection-before.unavailable.txt"
else
  rm -f "$MIGRATION_DIR/main-protection-before.json.tmp" "$MIGRATION_DIR/main-protection-before.json"
  printf '%s\n' "迁移前 main 无保护配置、无权读取或备份失败，无可用保护备份" > "$MIGRATION_DIR/main-protection-before.unavailable.txt"
fi
if gh api "repos/${REPO}/rulesets" > "$MIGRATION_DIR/rulesets-before.json.tmp" 2>/dev/null \
  && [ -s "$MIGRATION_DIR/rulesets-before.json.tmp" ]; then
  mv "$MIGRATION_DIR/rulesets-before.json.tmp" "$MIGRATION_DIR/rulesets-before.json"
  rm -f "$MIGRATION_DIR/rulesets-before.unavailable.txt"
else
  rm -f "$MIGRATION_DIR/rulesets-before.json.tmp" "$MIGRATION_DIR/rulesets-before.json"
  printf '%s\n' "迁移前 ruleset 无现成配置、无权读取或备份失败，无可用 ruleset 备份" > "$MIGRATION_DIR/rulesets-before.unavailable.txt"
fi
git ls-remote --heads origin main master dev | tee "$MIGRATION_DIR/remote-heads-before.txt"
```

### Windows PowerShell

```powershell
git fetch --prune
$Repo = (gh repo view --json nameWithOwner --jq .nameWithOwner).Trim()
$MigrationDir = "$env:TEMP\tradex-branch-migration"
New-Item -ItemType Directory -Force -Path $MigrationDir | Out-Null
gh repo view --json defaultBranchRef,nameWithOwner | Set-Content "$MigrationDir\repo-before.json"
(git rev-parse origin/main).Trim() | Set-Content "$MigrationDir\main-sha.txt"
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
function Save-GhJsonBackup {
  param([string]$Endpoint, [string]$Destination)
  $tmp = "$Destination.tmp"
  $json = gh api $Endpoint 2>$null
  if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace(($json -join "`n"))) {
    [System.IO.File]::WriteAllText($tmp, ($json -join "`n"), $Utf8NoBom)
    if ((Test-Path $tmp) -and ((Get-Item $tmp).Length -gt 0)) {
      Move-Item -Force $tmp $Destination
      Remove-Item -Force -ErrorAction SilentlyContinue "$Destination.unavailable.txt"
      return
    }
  }
  Remove-Item -Force -ErrorAction SilentlyContinue $tmp, $Destination
  [System.IO.File]::WriteAllText("$Destination.unavailable.txt", "迁移前未获取到有效备份（不存在、无权读取或命令失败）", $Utf8NoBom)
}
Save-GhJsonBackup "repos/$Repo/branches/main/protection" (Join-Path $MigrationDir "main-protection-before.json")
Save-GhJsonBackup "repos/$Repo/rulesets" (Join-Path $MigrationDir "rulesets-before.json")
git ls-remote --heads origin main master dev | Tee-Object -FilePath (Join-Path $MigrationDir "remote-heads-before.txt")
```

记录 `main` SHA 用于恢复与核对；迁移期间保持旧 `main` 存在。

## 2. 保留历史创建 `master` 与 `dev`

两个分支都以迁移前 `main` 最新提交为起点，不带 `+`（不 force push）。若远端已存在同名分支，先核对 SHA 是否与 `main` 一致，不要覆盖已有提交。

### Linux / macOS / Git Bash

```bash
BASE_SHA="$(git rev-parse origin/main)"
# 如输出已存在，先人工核对其 SHA 是否等于 BASE_SHA
git push origin "${BASE_SHA}:refs/heads/master"
git push origin "${BASE_SHA}:refs/heads/dev"
git ls-remote --heads origin master dev
```

### Windows PowerShell

```powershell
$BaseSha = (git rev-parse origin/main).Trim()
git push origin "${BaseSha}:refs/heads/master"
git push origin "${BaseSha}:refs/heads/dev"
git ls-remote --heads origin master dev
```

## 3. 配置保护规则与必需 CI 检查

CI 工作流 `.github/workflows/ci.yml` 的必需状态检查上下文为：

- `test`
- `cross-platform (windows-latest)`

macOS 检查在 `macos.yml` 中通过 `push`/`schedule`/`workflow_dispatch` 运行，不列为 PR 必需检查，避免 runner 排队阻塞。不要在迁移中重命名现有 job。

`required_approving_review_count` 建议按团队评审能力设为 `0`（仍强制通过 PR 合并）或 `1`；单人仓库自评审可能降级为评论机制，设置过高会阻塞合法合并，请管理员结合团队情况选择并在变更记录中注明。

### 3.1 `master` 与 `dev` 分支保护

准备保护 JSON（`master` 与 `dev` 复用同一文件，Bash 与 PowerShell 字段保持一致）：

```bash
# Linux / macOS / Git Bash：写入迁移目录并应用到 master 与 dev
mkdir -p /tmp/tradex-branch-migration
REPO="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
cat > /tmp/tradex-branch-migration/master-protection.json <<'JSON'
{
  "required_status_checks": {
    "strict": true,
    "contexts": ["test", "cross-platform (windows-latest)"]
  },
  "enforce_admins": true,
  "required_pull_request_reviews": {
    "required_approving_review_count": 0,
    "dismiss_stale_reviews": true,
    "require_code_owner_reviews": false
  },
  "restrictions": null,
  "required_linear_history": false,
  "allow_force_pushes": false,
  "allow_deletions": false,
  "block_creations": false,
  "required_conversation_resolution": true,
  "lock_branch": false,
  "allow_fork_syncing": false
}
JSON
gh api --method PUT "repos/${REPO}/branches/master/protection" --input /tmp/tradex-branch-migration/master-protection.json
gh api --method PUT "repos/${REPO}/branches/dev/protection" --input /tmp/tradex-branch-migration/master-protection.json
```

```powershell
# Windows PowerShell：写入同一迁移目录后应用
$MigrationDir = "$env:TEMP\tradex-branch-migration"
New-Item -ItemType Directory -Force -Path $MigrationDir | Out-Null
$Repo = (gh repo view --json nameWithOwner --jq .nameWithOwner).Trim()
$protectionJson = @'
{
  "required_status_checks": { "strict": true, "contexts": ["test", "cross-platform (windows-latest)"] },
  "enforce_admins": true,
  "required_pull_request_reviews": { "required_approving_review_count": 0, "dismiss_stale_reviews": true, "require_code_owner_reviews": false },
  "restrictions": null,
  "required_linear_history": false,
  "allow_force_pushes": false,
  "allow_deletions": false,
  "block_creations": false,
  "required_conversation_resolution": true,
  "lock_branch": false,
  "allow_fork_syncing": false
}
'@
[System.IO.File]::WriteAllText("$MigrationDir\master-protection.json", $protectionJson, [System.Text.UTF8Encoding]::new($false))
gh api --method PUT "repos/$Repo/branches/master/protection" --input "$MigrationDir\master-protection.json"
gh api --method PUT "repos/$Repo/branches/dev/protection" --input "$MigrationDir\master-protection.json"
```

> `master` 仅接受来自 `release/x.y.z` 或 `hotfix/x.y.z` 的 PR。GitHub 原生分支保护无法完整限制源分支名，需由 `teamctl` 预检、评审与 `docs/release-checklist.md` / `docs/hotfix-checklist.md` 双重核对。

### 3.2 `release/**` 与 `hotfix/**` ruleset

使用仓库 ruleset 对阶段性分支禁止 force push 与删除（不存在时创建；已存在时先查看 ID 再按需更新）：

准备 `release-hotfix-ruleset.json`：

```bash
# Linux / macOS / Git Bash：写入迁移目录并创建 ruleset
mkdir -p /tmp/tradex-branch-migration
REPO="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
cat > /tmp/tradex-branch-migration/release-hotfix-ruleset.json <<'JSON'
{
  "name": "release-hotfix-protection",
  "target": "branch",
  "enforcement": "active",
  "conditions": {
    "ref_name": {
      "include": ["refs/heads/release/**", "refs/heads/hotfix/**"],
      "exclude": []
    }
  },
  "rules": [
    { "type": "non_fast_forward" },
    { "type": "deletion" }
  ]
}
JSON
gh api --method POST "repos/${REPO}/rulesets" --input /tmp/tradex-branch-migration/release-hotfix-ruleset.json
```

```powershell
# Windows PowerShell：写入同一迁移目录后创建
$MigrationDir = "$env:TEMP\tradex-branch-migration"
New-Item -ItemType Directory -Force -Path $MigrationDir | Out-Null
$Repo = (gh repo view --json nameWithOwner --jq .nameWithOwner).Trim()
$rulesetJson = @'
{
  "name": "release-hotfix-protection",
  "target": "branch",
  "enforcement": "active",
  "conditions": {
    "ref_name": {
      "include": ["refs/heads/release/**", "refs/heads/hotfix/**"],
      "exclude": []
    }
  },
  "rules": [
    { "type": "non_fast_forward" },
    { "type": "deletion" }
  ]
}
'@
[System.IO.File]::WriteAllText("$MigrationDir\release-hotfix-ruleset.json", $rulesetJson, [System.Text.UTF8Encoding]::new($false))
gh api --method POST "repos/$Repo/rulesets" --input "$MigrationDir\release-hotfix-ruleset.json"
```

## 4. 切换默认分支前验证

- [ ] 核对 `master`、`dev` 均指向与迁移前 `main` 相同的提交。
- [ ] 核对保护配置与 ruleset 已生效：

```bash
# Linux / macOS / Git Bash
REPO="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
gh api "repos/${REPO}/branches/master/protection"
gh api "repos/${REPO}/branches/dev/protection"
gh api "repos/${REPO}/rulesets"
git ls-remote --heads origin main master dev
```

```powershell
# Windows PowerShell
$Repo = (gh repo view --json nameWithOwner --jq .nameWithOwner).Trim()
gh api "repos/$Repo/branches/master/protection"
gh api "repos/$Repo/branches/dev/protection"
gh api "repos/$Repo/rulesets"
git ls-remote --heads origin main master dev
```

- [ ] 验证直接推送与 force push 被拒绝（仅在测试分支/测试仓库确认，勿在共享分支尝试破坏性操作）。
- [ ] 创建一次临时测试 PR 验证 CI 触发与必需检查上下文（例如从 `dev` 建 `chore/verify-branch-protection`）：

```bash
# Linux / macOS / Git Bash
git fetch --prune
git switch -c chore/verify-branch-protection origin/dev
git commit --allow-empty -m "chore: verify branch protection"
git push -u origin chore/verify-branch-protection
gh pr create --base dev --head chore/verify-branch-protection --title "chore: verify branch protection" --body "验证 CI 与保护规则"
gh pr checks <pr-number>
```

```powershell
# Windows PowerShell
git fetch --prune
git switch -c chore/verify-branch-protection origin/dev
git commit --allow-empty -m "chore: verify branch protection"
git push -u origin chore/verify-branch-protection
gh pr create --base dev --head chore/verify-branch-protection --title "chore: verify branch protection" --body "验证 CI 与保护规则"
gh pr checks <pr-number>
```

- [ ] 确认 `test` 与 `cross-platform (windows-latest)` 状态出现并通过；关闭测试 PR 并清理测试分支：

```bash
# Linux / macOS / Git Bash 与 Windows PowerShell 均使用标准 git/gh 命令
gh pr close <pr-number>
git push origin --delete chore/verify-branch-protection
git switch dev
git branch -D chore/verify-branch-protection
```

## 5. 切换默认分支为 `dev`

只有第 4 步验证通过后才执行：

```bash
# Linux / macOS / Git Bash
REPO="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
gh api --method PATCH "repos/${REPO}" -f default_branch=dev
gh repo view --json defaultBranchRef
```

```powershell
# Windows PowerShell
$Repo = (gh repo view --json nameWithOwner --jq .nameWithOwner).Trim()
gh api --method PATCH "repos/$Repo" -f default_branch=dev
gh repo view --json defaultBranchRef
```

本地工作区与协作者更新：

```bash
# Linux / macOS / Git Bash：更新远端跟踪引用，不重写历史
git fetch --prune
git remote set-head origin -a
git switch dev
git branch --set-upstream-to=origin/dev dev
```

```powershell
# Windows PowerShell
git fetch --prune
git remote set-head origin -a
git switch dev
git branch --set-upstream-to=origin/dev dev
```

若本地只有旧 `main`，可保留为只读历史或按团队约定重命名本地引用；不要删除远端旧 `main`，不要 force push。

## 6. 迁移期间打开的 PR 与历史任务

- 列出目标为 `main` 的打开 PR 并由人工处理：

```bash
# Linux / macOS / Git Bash
gh pr list --state open --base main --json number,headRefName,baseRefName,url
gh pr edit <number> --base dev
```

```powershell
# Windows PowerShell
gh pr list --state open --base main --json number,headRefName,baseRefName,url
gh pr edit <number> --base dev
```

- 改指 `dev` 后如出现差异或冲突，由用户在现有分支上基于 `dev` 合并/变基并重新通过 CI；不自动重写历史分支，不自动关闭 PR。
- 历史任务 `state.json` 中的 `baseBranch: main` 保持原样，可继续读取、展示与推进；不批量迁移历史任务。新任务默认基线为 `dev`。
- 通知协作者拉取最新 `dev`，后续普通任务从 `dev` 切出并按 `teamctl task new` 创建。

## 7. 旧 `main` 的最终处置

- [ ] 确认默认分支已为 `dev`，`master`/`dev` 保护与 CI 验证通过，打开 PR 已人工处理。
- [ ] 由仓库管理员与团队人工确认是保留旧 `main` 作为只读历史，还是按组织策略停用/归档。
- [ ] 在人工确认前禁止删除或 force push 旧 `main`；记录迁移前 `main` SHA 以便恢复。
- [ ] 记录最终决定、执行人与日期。

## 8. 回滚与失败恢复

- **切换默认分支后发现问题且旧 `main` 仍存在**：

  ```bash
  # Linux / macOS / Git Bash
  REPO="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
  gh api --method PATCH "repos/${REPO}" -f default_branch=main
  gh repo view --json defaultBranchRef
  ```

  ```powershell
  # Windows PowerShell
  $Repo = (gh repo view --json nameWithOwner --jq .nameWithOwner).Trim()
  gh api --method PATCH "repos/$Repo" -f default_branch=main
  gh repo view --json defaultBranchRef
  ```

- **保护规则阻塞紧急操作**：使用第 1 步备份恢复前先核对备份存在且非空（Bash 检查 `/tmp/tradex-branch-migration/main-protection-before.json` 与 `rulesets-before.json` 的 `[ -s <file> ]`；PowerShell 检查 `$env:TEMP\tradex-branch-migration\` 下对应文件 `Length -gt 0`）；若只有 `*.unavailable.txt` 或文件为空/缺失，说明没有可用备份，不得以空文件作为 `--input`，需人工核对后临时调整规则或按第 3 步重新创建。恢复/临时调整完成后按第 3 步重新应用并验证；不要通过 force push 或跳过 CI 绕过。
- **`master`/`dev` 初始分支误建**：仅当管理员确认尚未承载共享提交且仍与 `main` 初始 SHA 一致时，可按组织变更流程删除重建；已共享提交不得 force push 或重写。
- **CI 未触发/必需检查上下文不匹配**：核对 `.github/workflows/ci.yml` 触发分支与 GitHub 实际检查名称，修正保护配置后用一个测试 PR 重新验证。
- **回滚后复验**：重新执行

  ```bash
  cargo run -q -p agent-team -- validate
  node agent-team/plugins/sync.mjs --check
  git fetch --prune
  ```

  并用测试 PR 验证默认分支、CI 与保护状态，保留输出记录。不得输出或保存任何 Token/凭证内容。
