//! `teamctl` 集成测试：在临时 Git 仓库中验证任务全生命周期。

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use sha2::{Digest, Sha256};
use uuid::Uuid;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create dir");
    for entry in fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("dir entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

fn run_git(cwd: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}\n{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_output(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn workspace_fingerprint(cwd: &Path) -> (String, String) {
    let head = git_output(cwd, &["rev-parse", "HEAD"]);
    let status = git_output(cwd, &["status", "--porcelain=v1"]);
    let diff = git_output(cwd, &["diff", "HEAD", "--binary"]);
    let mut hasher = Sha256::new();
    hasher.update(head.as_bytes());
    hasher.update(b"\n");
    hasher.update(status.as_bytes());
    hasher.update(b"\n");
    hasher.update(diff.as_bytes());
    let fingerprint = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    (head, fingerprint)
}

fn worktree_content_fingerprint(cwd: &Path) -> String {
    let output = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(cwd)
        .output()
        .expect("run git ls-files");
    assert!(output.status.success(), "git ls-files failed");
    let mut paths: Vec<Vec<u8>> = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty() && !path.starts_with(b"docs/tasks/"))
        .map(<[u8]>::to_vec)
        .collect();
    paths.sort();
    paths.dedup();
    let mut hasher = Sha256::new();
    for path in paths {
        hasher.update(b"path\0");
        hasher.update(&path);
        hasher.update(b"\0");
        let relative = std::str::from_utf8(&path).expect("utf-8 path");
        let absolute = cwd.join(relative);
        let metadata = match fs::symlink_metadata(&absolute) {
            Ok(metadata) => metadata,
            Err(_) => {
                hasher.update(b"deleted\0");
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            let target = fs::read_link(&absolute).expect("read symlink");
            hasher.update(b"link\0");
            hasher.update(target.as_os_str().as_encoded_bytes());
            hasher.update(b"\0");
        } else if metadata.is_file() {
            let content = fs::read(&absolute).expect("read worktree file");
            hasher.update(b"file\0");
            hasher.update((content.len() as u64).to_le_bytes());
            hasher.update(&content);
        } else {
            hasher.update(b"other\0");
        }
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

const UI_MATRIX_PAGES: &[&str] = &[
    "market",
    "market-loading",
    "market-error",
    "account",
    "account-login",
    "account-dialog",
    "strategy",
    "strategy-template",
];
const UI_MATRIX_THEMES: &[&str] = &["dark", "light"];
const UI_MATRIX_SIZES: &[(u32, u32)] = &[(960, 760), (1280, 800), (1440, 900)];

fn ui_matrix_shot_specs() -> Vec<(&'static str, &'static str, u32, u32)> {
    let mut specs = Vec::new();
    for page in UI_MATRIX_PAGES {
        for theme in UI_MATRIX_THEMES {
            for &(width, height) in UI_MATRIX_SIZES {
                specs.push((*page, *theme, width, height));
            }
        }
    }
    specs
}

fn write_ui_manifest(
    task_dir: &Path,
    shots: &[serde_json::Value],
    task_id: &str,
    git_head: &str,
    fingerprint: &str,
    content_fingerprint: &str,
) {
    let manifest = serde_json::json!({
        "taskId": task_id,
        "pass": true,
        "shots": shots,
        "failures": [],
        "capture": {
            "gitHead": git_head,
            "fingerprint": fingerprint,
            "contentFingerprint": content_fingerprint,
            "capturedAt": "test",
        },
    });
    fs::write(
        task_dir.join("ui/manifest.json"),
        serde_json::to_string_pretty(&manifest).expect("serialize manifest"),
    )
    .expect("write ui manifest");
}

fn run_teamctl(cwd: &Path, args: &[&str]) -> Output {
    run_teamctl_env(cwd, args, &[])
}

fn run_teamctl_ok(cwd: &Path, args: &[&str]) -> String {
    let output = run_teamctl(cwd, args);
    assert!(
        output.status.success(),
        "teamctl {:?} failed: {}\n{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn run_teamctl_env(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_teamctl"));
    command.args(args).current_dir(cwd);
    for (key, value) in envs {
        command.env(key, value);
    }
    command.output().expect("run teamctl")
}

fn run_teamctl_ok_env(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> String {
    let output = run_teamctl_env(cwd, args, envs);
    assert!(
        output.status.success(),
        "teamctl {:?} failed: {}\n{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn task_workflow_lifecycle_and_retry_limit() {
    let temp_root =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("teamctl-it-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    fs::create_dir_all(&repo).expect("create temp repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));
    // 使用可通过的执行命令，避免测试依赖网络或真实工具。
    fs::write(
        repo.join("agent-team/config/gates.yaml"),
        r#"gates:
  noop:
    program: git
    args: ["status", "--porcelain"]
profiles:
  feature:
    - noop
"#,
    )
    .expect("write test gates");

    run_git(&repo, &["init"]);
    run_git(&repo, &["config", "user.email", "teamctl@example.com"]);
    run_git(&repo, &["config", "user.name", "teamctl test"]);
    run_git(&repo, &["checkout", "-b", "dev"]);
    run_git(&repo, &["add", "-A"]);
    run_git(&repo, &["commit", "-m", "init"]);

    // 本地 bare remote + fake gh，用于验证流程结束自动创建 Issue/PR。
    let remote = temp_root.join("remote.git");
    let remote_arg = remote.to_string_lossy().into_owned();
    run_git(&temp_root, &["init", "--bare", &remote_arg]);
    run_git(&repo, &["remote", "add", "origin", &remote_arg]);
    run_git(&repo, &["push", "origin", "dev"]);
    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'issue' && args[1] === 'create') {
  console.log('https://github.com/example/repo/issues/7');
} else if (args[0] === 'issue' && args[1] === 'comment') {
  process.exit(0);
} else if (args[0] === 'pr' && args[1] === 'create') {
  console.log('https://github.com/example/repo/pull/9');
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");
    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let gh_env = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];

    let validation = run_teamctl_ok(&repo, &["validate"]);
    assert!(validation.contains("配置有效"));

    let worktree = temp_root.join("wt").join("feature-test");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    let created = run_teamctl_ok(
        &repo,
        &[
            "task",
            "new",
            "--type",
            "feature",
            "--title",
            "Test Feature",
            "--id",
            "feature-test",
            "--worktree",
            &worktree_arg,
        ],
    );
    assert!(created.contains("feature-test"));
    let task_dir = worktree.join("docs/tasks/feature-test");
    assert!(task_dir.join("state.json").is_file());
    assert!(task_dir.join("brief.md").is_file());
    let created_state: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(task_dir.join("state.json")).expect("read created state"),
    )
    .expect("parse created state");
    assert_eq!(created_state["baseBranch"], "dev");

    // 模板占位内容未填写时不得进入 planned。
    let incomplete_brief = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!incomplete_brief.status.success());
    fs::write(task_dir.join("brief.md"), valid_brief_markdown()).expect("write brief");
    run_teamctl_ok(&worktree, &["requirement", "check", "feature-test"]);
    // intake -> planned
    run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
    // planned 需要设计文档与人工审批
    let missing_design = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!missing_design.status.success());
    fs::write(
        task_dir.join("design.md"),
        "# design\n\n## 实施步骤\n1. test\n",
    )
    .expect("write design");
    let missing_approval = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!missing_approval.status.success());
    run_teamctl_ok(
        &worktree,
        &[
            "task",
            "approve",
            "feature-test",
            "--gate",
            "design_review",
            "--by",
            "tester",
        ],
    );
    run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
    run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
    run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
    let status = run_teamctl_ok(&worktree, &["task", "status", "feature-test", "--json"]);
    let state: serde_json::Value = serde_json::from_str(&status).expect("state json");
    assert_eq!(state["phase"], "qa");

    // qa: 先缺 test-plan，再补产物与门禁
    let missing_plan = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!missing_plan.status.success());
    fs::write(task_dir.join("test-plan.md"), "# test plan\n").expect("write test plan");
    run_teamctl_ok(&worktree, &["gate", "run", "feature-test"]);
    run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);

    // QA 通过后进入 product_review；缺少 product-review.md 时禁止推进且阶段不变
    let after_qa = serde_json::from_str::<serde_json::Value>(&run_teamctl_ok(
        &worktree,
        &["task", "status", "feature-test", "--json"],
    ))
    .expect("state");
    assert_eq!(after_qa["phase"], "product_review");
    let missing_product_review = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!missing_product_review.status.success());
    let missing_review_state = serde_json::from_str::<serde_json::Value>(&run_teamctl_ok(
        &worktree,
        &["task", "status", "feature-test", "--json"],
    ))
    .expect("state");
    assert_eq!(missing_review_state["phase"], "product_review");

    // 报告缺少结论或结论为“需修改”时同样禁止进入 review，阶段保持不变
    fs::write(task_dir.join("product-review.md"), "# product review\n")
        .expect("write product review without conclusion");
    let missing_conclusion = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!missing_conclusion.status.success());
    let stderr = String::from_utf8_lossy(&missing_conclusion.stderr);
    assert!(stderr.contains("结论"), "{stderr}");
    fs::write(
        task_dir.join("product-review.md"),
        "# product review\n\n- 结论：**需修改**\n",
    )
    .expect("write product review requesting changes");
    let needs_changes = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!needs_changes.status.success());
    let stderr = String::from_utf8_lossy(&needs_changes.stderr);
    assert!(stderr.contains("需修改"), "{stderr}");
    let blocked_review_state = serde_json::from_str::<serde_json::Value>(&run_teamctl_ok(
        &worktree,
        &["task", "status", "feature-test", "--json"],
    ))
    .expect("state");
    assert_eq!(blocked_review_state["phase"], "product_review");

    // product_review 需修改退回 implementing，独立记录 attempts.productReview，最多 3 次
    for attempt in 1..=3 {
        run_teamctl_ok(
            &worktree,
            &[
                "task",
                "retry",
                "feature-test",
                "--reason",
                &format!("product review {attempt}"),
            ],
        );
        let state = serde_json::from_str::<serde_json::Value>(&run_teamctl_ok(
            &worktree,
            &["task", "status", "feature-test", "--json"],
        ))
        .expect("state");
        assert_eq!(state["phase"], "implementing");
        assert_eq!(state["attempts"]["productReview"], attempt);
        // implementing -> qa -> product_review 以继续下一次退回
        run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
        run_teamctl_ok(&worktree, &["gate", "run", "feature-test"]);
        run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
    }
    let limited_product_review = run_teamctl(&worktree, &["task", "retry", "feature-test"]);
    assert!(!limited_product_review.status.success());
    let stderr = String::from_utf8_lossy(&limited_product_review.stderr);
    assert!(stderr.contains("最大重试次数"));

    // 写入无头 UI 证据：截图、当前 manifest 与 ui-aesthetic 门禁记录（真实执行由 teamctl ui capture 完成）
    let ui_dir = task_dir.join("ui");
    fs::create_dir_all(&ui_dir).expect("create ui dir");
    let all_shots: Vec<serde_json::Value> = ui_matrix_shot_specs()
        .into_iter()
        .map(|(page, theme, width, height)| {
            let name = format!("{page}-{theme}-{width}x{height}.png");
            fs::write(ui_dir.join(&name), b"png").expect("write ui screenshot");
            serde_json::json!({
                "page": page,
                "theme": theme,
                "window": { "width": width, "height": height, "scale": 1.0 },
                "screenshot": name,
                "metrics": { "blocking": false, "violations": [] },
            })
        })
        .collect();
    let (capture_git_head, capture_fingerprint) = workspace_fingerprint(&worktree);
    let capture_content_fingerprint = worktree_content_fingerprint(&worktree);
    // 先制造仅含一张 960x760 截图的局部捕获，确认它不能绕过完整矩阵校验。
    write_ui_manifest(
        &task_dir,
        &all_shots[..1],
        "feature-test",
        &capture_git_head,
        &capture_fingerprint,
        &capture_content_fingerprint,
    );
    let mut evidence_state: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(task_dir.join("state.json")).expect("read state for ui evidence"),
    )
    .expect("parse state for ui evidence");
    let mut record = evidence_state["gates"]["noop"].clone();
    record["gate"] = serde_json::json!("ui-aesthetic");
    record["status"] = serde_json::json!("passed");
    record["log"] = serde_json::json!("ui/run.log");
    evidence_state["gates"]["ui-aesthetic"] = record;
    fs::write(
        task_dir.join("state.json"),
        serde_json::to_string_pretty(&evidence_state).expect("serialize state with ui evidence"),
    )
    .expect("write state with ui evidence");

    // 缺少截图引用与窗口尺寸时仍禁止进入 review
    fs::write(
        task_dir.join("product-review.md"),
        "# product review\n\n结论：通过\n",
    )
    .expect("write product review without ui evidence");
    let missing_ui_evidence = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!missing_ui_evidence.status.success());
    let stderr = String::from_utf8_lossy(&missing_ui_evidence.stderr);
    assert!(stderr.contains("截图文件名"), "{stderr}");
    assert!(stderr.contains("窗口尺寸"), "{stderr}");

    // 补全 product-review.md 并刷新门禁指纹；局部捕获仍必须被拒绝。
    fs::write(
        task_dir.join("product-review.md"),
        "# product review\n\n结论：通过\n\n- 证据：`ui/market-dark-960x760.png`（960×760、1280x800、1440x900）\n",
    )
    .expect("write product review");
    let refresh_ui_gate = |worktree: &Path, task_dir: &Path| {
        let (git_head, fingerprint) = workspace_fingerprint(worktree);
        let mut evidence_state: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(task_dir.join("state.json"))
                .expect("read state for fresh fingerprint"),
        )
        .expect("parse state for fresh fingerprint");
        let record = &mut evidence_state["gates"]["ui-aesthetic"];
        record["gitHead"] = serde_json::json!(git_head);
        record["fingerprint"] = serde_json::json!(fingerprint);
        fs::write(
            task_dir.join("state.json"),
            serde_json::to_string_pretty(&evidence_state)
                .expect("serialize state with fingerprint"),
        )
        .expect("write state with fingerprint");
    };
    refresh_ui_gate(&worktree, &task_dir);
    let partial_manifest = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!partial_manifest.status.success());
    let stderr = String::from_utf8_lossy(&partial_manifest.stderr);
    assert!(stderr.contains("完整默认矩阵"), "{stderr}");
    assert!(stderr.contains("market-loading-dark-960x760"), "{stderr}");
    assert!(stderr.contains("account-login-light-1440x900"), "{stderr}");

    // 完整矩阵缺少任一必需 shot 仍拒绝推进。
    let missing_label = "strategy-template-light-1440x900.png";
    let missing_shot: Vec<serde_json::Value> = all_shots
        .iter()
        .filter(|shot| shot["screenshot"].as_str() != Some(missing_label))
        .cloned()
        .collect();
    let (git_head, fingerprint) = workspace_fingerprint(&worktree);
    let content_fingerprint = worktree_content_fingerprint(&worktree);
    write_ui_manifest(
        &task_dir,
        &missing_shot,
        "feature-test",
        &git_head,
        &fingerprint,
        &content_fingerprint,
    );
    refresh_ui_gate(&worktree, &task_dir);
    let missing_shot_result = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!missing_shot_result.status.success());
    let stderr = String::from_utf8_lossy(&missing_shot_result.stderr);
    assert!(
        stderr.contains("strategy-template-light-1440x900"),
        "{stderr}"
    );

    // 写入完整默认矩阵后进入 review
    let (git_head, fingerprint) = workspace_fingerprint(&worktree);
    let content_fingerprint = worktree_content_fingerprint(&worktree);
    write_ui_manifest(
        &task_dir,
        &all_shots,
        "feature-test",
        &git_head,
        &fingerprint,
        &content_fingerprint,
    );
    refresh_ui_gate(&worktree, &task_dir);
    run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
    let review_state = serde_json::from_str::<serde_json::Value>(&run_teamctl_ok(
        &worktree,
        &["task", "status", "feature-test", "--json"],
    ))
    .expect("state");
    assert_eq!(review_state["phase"], "review");

    // review 失败退回 implementing，并验证最多 3 次重试
    for attempt in 1..=3 {
        run_teamctl_ok(
            &worktree,
            &[
                "task",
                "retry",
                "feature-test",
                "--reason",
                &format!("retry {attempt}"),
            ],
        );
        let state = serde_json::from_str::<serde_json::Value>(&run_teamctl_ok(
            &worktree,
            &["task", "status", "feature-test", "--json"],
        ))
        .expect("state");
        assert_eq!(state["phase"], "implementing");
        assert_eq!(state["attempts"]["review"], attempt);
        // implementing -> qa -> product_review -> review 以继续下一次退回
        run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
        run_teamctl_ok(&worktree, &["gate", "run", "feature-test"]);
        run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
        run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
    }
    let limited = run_teamctl(&worktree, &["task", "retry", "feature-test"]);
    assert!(!limited.status.success());
    let stderr = String::from_utf8_lossy(&limited.stderr);
    assert!(stderr.contains("最大重试次数"));

    // review 通过并进入发布前审批
    fs::write(task_dir.join("review.md"), "# review\n\n结论：通过\n").expect("write review");
    run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
    fs::write(task_dir.join("release.md"), "# release\n").expect("write release");
    let no_approval = run_teamctl(&worktree, &["task", "advance", "feature-test"]);
    assert!(!no_approval.status.success());
    run_teamctl_ok(
        &worktree,
        &[
            "task",
            "approve",
            "feature-test",
            "--gate",
            "release_review",
            "--by",
            "tester",
        ],
    );
    run_teamctl_ok(&worktree, &["gate", "run", "feature-test"]);
    let final_output = run_teamctl_ok_env(&worktree, &["task", "advance", "feature-test"], &gh_env);
    assert!(final_output.contains("Issue 已同步"));
    assert!(final_output.contains("PR 已创建"));
    let final_state: serde_json::Value = serde_json::from_str(&run_teamctl_ok(
        &worktree,
        &["task", "status", "feature-test", "--json"],
    ))
    .expect("final state");
    assert_eq!(final_state["phase"], "released");
    assert_eq!(
        final_state["github"]["issueUrl"],
        "https://github.com/example/repo/issues/7"
    );
    assert_eq!(
        final_state["github"]["prUrl"],
        "https://github.com/example/repo/pull/9"
    );
    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(
        gh_calls.contains("pr create --base dev --head feat/test"),
        "gh calls: {gh_calls}"
    );
    let pr_line = gh_calls
        .lines()
        .find(|line| line.contains("pr create --base dev --head feat/test"))
        .expect("recorded pr create command");
    let body_file = pr_line
        .split_whitespace()
        .skip_while(|arg| *arg != "--body-file")
        .nth(1)
        .expect("pr create should pass --body-file");
    let pr_body = fs::read_to_string(body_file).expect("read created pr body");
    assert!(pr_body.contains("# release"), "pr body: {pr_body}");
    assert!(
        pr_body.trim_end().ends_with("Closes #7"),
        "pr body missing closing keyword: {pr_body}"
    );

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn pr_review_posts_inline_findings_and_assigns_issue_to_named_agent() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-review-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    fs::create_dir_all(&repo).expect("create repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));
    run_git(&repo, &["init"]);
    run_git(&repo, &["checkout", "-b", "dev"]);

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'pr' && args[1] === 'view') {
  console.log(JSON.stringify({
    number: 77,
    title: 'Test PR',
    body: 'PR body',
    headRefName: 'feat/test',
    baseRefName: 'dev',
    headRefOid: 'abc123',
    url: 'https://github.com/example/repo/pull/77',
    files: []
  }));
} else if (args[0] === 'pr' && args[1] === 'diff') {
  console.log('diff --git a/trade-app/src/main.rs b/trade-app/src/main.rs\n+let x = 1;');
} else if (args[0] === 'issue' && args[1] === 'create') {
  console.log('https://github.com/example/repo/issues/101');
} else if (args[0] === 'api') {
  console.log(JSON.stringify({ id: 9, state: 'COMMENTED' }));
} else if (args[0] === 'issue' && args[1] === 'comment') {
  console.log('https://github.com/example/repo/issues/101#issuecomment-1');
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");

    let fake_tool = temp_root.join("fake-review-tool.js");
    fs::write(
        &fake_tool,
        r#"const fs = require('fs');
const path = require('path');
const dir = path.join(process.cwd(), 'docs', 'tasks', 'pr-77-review');
fs.mkdirSync(dir, { recursive: true });
fs.writeFileSync(path.join(dir, 'review-findings.json'), JSON.stringify({
  summary: '发现一个阻塞问题和一个小问题',
  verdict: 'request_changes',
  findings: [
    {
      severity: 'P1',
      file: 'trade-app/src/main.rs',
      line: 12,
      title: '缺少判空',
      body: '这里存在空指针风险，需要补充判空。'
    },
    {
      severity: 'P2',
      file: 'trade-web/src/lib.rs',
      line: 4,
      title: '命名不清晰',
      body: '建议使用更具描述性的名称。'
    }
  ]
}, null, 2));
"#,
    )
    .expect("write fake review tool");
    fs::write(
        repo.join("agent-team/config/tools/opencode.yaml"),
        format!(
            "name: opencode\nprogram: node\nargs:\n  - \"{}\"\n  - \"{{prompt}}\"\ntimeout_seconds: 60\n",
            fake_tool.to_string_lossy().replace('\\', "/")
        ),
    )
    .expect("write fake tool config");

    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];
    let output = run_teamctl_ok_env(&repo, &["review", "pr", "77", "--tool", "opencode"], &envs);
    assert!(output.contains("event=REQUEST_CHANGES"));
    assert!(output.contains("Mira"));
    assert!(output.contains("#101"));

    let payload: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-77-review/review-payload.json"))
            .expect("read payload"),
    )
    .expect("parse payload");
    assert_eq!(payload["event"], "REQUEST_CHANGES");
    let comments = payload["comments"].as_array().expect("comments");
    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0]["path"], "trade-app/src/main.rs");
    assert_eq!(comments[0]["line"], 12);
    assert!(
        comments[0]["body"]
            .as_str()
            .expect("body")
            .contains("Critic")
    );

    let result: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-77-review/review-result.json"))
            .expect("read result"),
    )
    .expect("parse result");
    let issues = result["issues"].as_array().expect("issues");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0]["severity"], "P1");
    assert_eq!(issues[0]["agent_id"], "implementer-desktop");
    assert_eq!(issues[0]["agent_name"], "Mira");
    assert_eq!(issues[0]["assigned_to"], "He1senber9");

    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(gh_calls.contains("issue create"));
    assert!(gh_calls.contains("--assignee He1senber9"));
    assert!(gh_calls.contains("api --method POST repos/{owner}/{repo}/pulls/77/reviews"));

    let issue_body = fs::read_to_string(repo.join("docs/tasks/pr-77-review/issue-1.md"))
        .expect("read issue body");
    assert!(issue_body.contains("所在分支: `feat/test`"));
    assert!(issue_body.contains("不创建新分支"));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn self_authored_pr_review_degrades_to_comment_event() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-self-review-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    fs::create_dir_all(&repo).expect("create repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));
    run_git(&repo, &["init"]);
    run_git(&repo, &["checkout", "-b", "dev"]);

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'pr' && args[1] === 'view') {
  console.log(JSON.stringify({
    number: 99,
    title: 'Self PR',
    body: '',
    state: 'OPEN',
    isDraft: false,
    mergeable: 'MERGEABLE',
    headRefName: 'feat/self',
    baseRefName: 'dev',
    headRefOid: 'self123',
    url: 'https://github.com/example/repo/pull/99',
    files: [],
    author: { login: 'self-user' }
  }));
} else if (args[0] === 'pr' && args[1] === 'diff') {
  console.log('diff --git a/trade-app/src/main.rs b/trade-app/src/main.rs\n+let x = 1;');
} else if (args[0] === 'api' && args[1] === 'user') {
  console.log('self-user');
} else if (args[0] === 'issue' && args[1] === 'create') {
  console.log('https://github.com/example/repo/issues/201');
} else if (args[0] === 'api') {
  console.log(JSON.stringify({ id: 9, state: 'COMMENTED' }));
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");

    let fake_tool = temp_root.join("fake-review-tool.js");
    fs::write(
        &fake_tool,
        r#"const fs = require('fs');
const path = require('path');
const dir = path.join(process.cwd(), 'docs', 'tasks', 'pr-99-review');
fs.mkdirSync(dir, { recursive: true });
fs.writeFileSync(path.join(dir, 'review-findings.json'), JSON.stringify({
  summary: '自建 PR 发现问题',
  verdict: 'request_changes',
  findings: [{
    severity: 'P1',
    file: 'trade-app/src/main.rs',
    line: 12,
    title: '缺少判空',
    body: '需要补充判空。'
  }]
}, null, 2));
"#,
    )
    .expect("write fake review tool");
    fs::write(
        repo.join("agent-team/config/tools/opencode.yaml"),
        format!(
            "name: opencode\nprogram: node\nargs:\n  - \"{}\"\n  - \"{{prompt}}\"\ntimeout_seconds: 60\n",
            fake_tool.to_string_lossy().replace('\\', "/")
        ),
    )
    .expect("write fake tool config");

    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];
    let output = run_teamctl_ok_env(&repo, &["review", "pr", "99", "--tool", "opencode"], &envs);
    assert!(output.contains("event=REQUEST_CHANGES"));
    assert!(output.contains("githubEvent=COMMENT"));

    let payload: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-99-review/review-payload.json"))
            .expect("read payload"),
    )
    .expect("parse payload");
    assert_eq!(payload["event"], "COMMENT");

    let result: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-99-review/review-result.json"))
            .expect("read result"),
    )
    .expect("parse result");
    assert_eq!(result["event"], "REQUEST_CHANGES");
    assert_eq!(result["githubEvent"], "COMMENT");
    assert_eq!(result["selfAuthored"], true);
    assert!(result["githubError"].is_null());

    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(gh_calls.contains("api user --jq .login"));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn second_review_uses_incremental_diff_and_previous_findings() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-inc-review-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    fs::create_dir_all(&repo).expect("create repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));
    run_git(&repo, &["init"]);
    run_git(&repo, &["checkout", "-b", "dev"]);

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    let gh_counter = temp_root.join("gh-counter.txt");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'pr' && args[1] === 'view') {
  const counterFile = process.env.FAKE_GH_COUNTER;
  const count = (fs.existsSync(counterFile) ? Number(fs.readFileSync(counterFile, 'utf8').trim()) : 0) + 1;
  fs.writeFileSync(counterFile, String(count));
  const head = count === 1 ? 'aaaa1111' : count === 2 ? 'bbbb2222' : 'cccc3333';
  console.log(JSON.stringify({
    number: 66,
    title: 'Incremental PR',
    body: '',
    state: 'OPEN',
    isDraft: false,
    mergeable: 'MERGEABLE',
    headRefName: 'feat/inc',
    baseRefName: 'dev',
    headRefOid: head,
    url: 'https://github.com/example/repo/pull/66',
    files: [],
    author: { login: 'pr-author' }
  }));
} else if (args[0] === 'pr' && args[1] === 'diff') {
  console.log('diff --git a/trade-app/src/inc.txt b/trade-app/src/inc.txt\n+full diff');
} else if (args[0] === 'api' && args[1] === 'user') {
  console.log('reviewer-user');
} else if (args[0] === 'api' && args.some((arg) => arg.includes('/compare/'))) {
  if (args.includes('--jq')) {
    if (args.some((arg) => arg.includes('bbbb2222...cccc3333'))) {
      console.log('diverged');
    } else if (args.some((arg) => arg.includes('aaaa1111...bbbb2222'))) {
      console.log('ahead');
    } else {
      console.error('unexpected compare args: ' + args.join(' '));
      process.exit(2);
    }
  } else {
    if (!args.some((arg) => arg.includes('/compare/aaaa1111...bbbb2222'))) {
      console.error('unexpected compare args: ' + args.join(' '));
      process.exit(2);
    }
    console.log('diff --git a/trade-app/src/inc.txt b/trade-app/src/inc.txt\n+incremental fix');
  }
} else if (args[0] === 'api') {
  console.log(JSON.stringify({ id: 1 }));
} else if (args[0] === 'issue' && args[1] === 'create') {
  console.log('https://github.com/example/repo/issues/301');
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");

    let fake_tool = temp_root.join("fake-review-tool.js");
    let tool_log = temp_root.join("tool.log");
    fs::write(
        &fake_tool,
        r#"const fs = require('fs');
const path = require('path');
const prompt = process.argv[2] || '';
if (process.env.FAKE_TOOL_LOG) {
  fs.appendFileSync(process.env.FAKE_TOOL_LOG, '===CALL===\n' + prompt + '\n');
}
const dir = path.join(process.cwd(), 'docs', 'tasks', 'pr-66-review');
fs.mkdirSync(dir, { recursive: true });
if (prompt.includes('增量评审')) {
  fs.writeFileSync(path.join(dir, 'review-findings.json'), JSON.stringify({
    summary: '增量复审通过',
    verdict: 'approve',
    findings: []
  }, null, 2));
} else {
  fs.writeFileSync(path.join(dir, 'review-findings.json'), JSON.stringify({
    summary: '全量评审发现问题',
    verdict: 'request_changes',
    findings: [{
      severity: 'P2',
      file: 'trade-app/src/inc.txt',
      line: 1,
      title: '问题',
      body: '请修复。'
    }]
  }, null, 2));
}
"#,
    )
    .expect("write fake review tool");
    fs::write(
        repo.join("agent-team/config/tools/opencode.yaml"),
        format!(
            "name: opencode\nprogram: node\nargs:\n  - \"{}\"\n  - \"{{prompt}}\"\ntimeout_seconds: 60\n",
            fake_tool.to_string_lossy().replace('\\', "/")
        ),
    )
    .expect("write fake tool config");

    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let gh_counter_arg = gh_counter.to_string_lossy().into_owned();
    let tool_log_arg = tool_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
        ("FAKE_GH_COUNTER", gh_counter_arg.as_str()),
        ("FAKE_TOOL_LOG", tool_log_arg.as_str()),
    ];
    let first = run_teamctl_ok_env(&repo, &["review", "pr", "66", "--tool", "opencode"], &envs);
    assert!(first.contains("event=REQUEST_CHANGES"));
    let second = run_teamctl_ok_env(&repo, &["review", "pr", "66", "--tool", "opencode"], &envs);
    assert!(second.contains("event=APPROVE"));
    assert!(second.contains("githubEvent=APPROVE"));

    let result: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-66-review/review-result.json"))
            .expect("read result"),
    )
    .expect("parse result");
    assert_eq!(result["reviewScope"], "incremental");
    assert_eq!(result["previousReviewedHead"], "aaaa1111");
    assert_eq!(result["reviewedHead"], "bbbb2222");
    assert_eq!(result["githubEvent"], "APPROVE");
    assert!(result["githubError"].is_null());

    let progress: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-66-review/review-progress.json"))
            .expect("read progress"),
    )
    .expect("parse progress");
    assert_eq!(progress["lastReviewedHead"], "bbbb2222");
    assert_eq!(progress["scope"], "incremental");

    let previous = fs::read_to_string(repo.join("docs/tasks/pr-66-review/previous-findings.json"))
        .expect("read previous findings");
    assert!(previous.contains("全量评审发现问题"));
    let incremental_diff =
        fs::read_to_string(repo.join("docs/tasks/pr-66-review/pr-incremental.diff"))
            .expect("read incremental diff");
    assert!(incremental_diff.contains("incremental fix"));

    let mut prompts = fs::read_to_string(&tool_log).expect("read tool log");
    let mut calls: Vec<&str> = prompts
        .split("===CALL===\n")
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].contains("全量评审"));
    assert!(calls[1].contains("增量评审 `aaaa1111..bbbb2222`"));
    assert!(calls[1].contains("pr-incremental.diff"));
    assert!(calls[1].contains("previous-findings.json"));

    // 第三次历史被改写（compare status=diverged）时必须回退全量评审。
    let third = run_teamctl_ok_env(&repo, &["review", "pr", "66", "--tool", "opencode"], &envs);
    assert!(third.contains("event=REQUEST_CHANGES"));
    assert!(third.contains("githubEvent=REQUEST_CHANGES"));
    let final_result: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-66-review/review-result.json"))
            .expect("read final result"),
    )
    .expect("parse final result");
    assert_eq!(final_result["reviewScope"], "full");
    assert_eq!(final_result["previousReviewedHead"], "bbbb2222");
    assert_eq!(final_result["reviewedHead"], "cccc3333");

    prompts = fs::read_to_string(&tool_log).expect("read tool log");
    calls = prompts
        .split("===CALL===\n")
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(calls.len(), 3);
    assert!(calls[2].contains("全量评审"));
    assert!(!calls[2].contains("增量评审"));

    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(gh_calls.contains("/compare/aaaa1111...bbbb2222"));
    assert!(gh_calls.contains("/compare/bbbb2222...cccc3333"));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn self_review_rejection_retries_comment_when_account_probe_fails() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-self-retry-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    fs::create_dir_all(&repo).expect("create repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));
    run_git(&repo, &["init"]);
    run_git(&repo, &["checkout", "-b", "dev"]);

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'pr' && args[1] === 'view') {
  console.log(JSON.stringify({
    number: 98,
    title: 'Self PR',
    body: '',
    state: 'OPEN',
    isDraft: false,
    mergeable: 'MERGEABLE',
    headRefName: 'feat/self',
    baseRefName: 'dev',
    headRefOid: 'self456',
    url: 'https://github.com/example/repo/pull/98',
    files: [],
    author: { login: 'self-user' }
  }));
} else if (args[0] === 'pr' && args[1] === 'diff') {
  console.log('diff --git a/trade-app/src/main.rs b/trade-app/src/main.rs\n+let x = 1;');
} else if (args[0] === 'api' && args[1] === 'user') {
  console.error('error: not authenticated');
  process.exit(1);
} else if (args[0] === 'api' && args.includes('POST')) {
  const inputIndex = args.indexOf('--input');
  const payload = JSON.parse(fs.readFileSync(args[inputIndex + 1], 'utf8'));
  if (payload.event !== 'COMMENT') {
    console.error('gh: Unprocessable Entity (HTTP 422) {"errors":["Review Can not request changes on your own pull request"]}');
    process.exit(1);
  }
  console.log(JSON.stringify({ id: 12, state: 'COMMENTED' }));
} else if (args[0] === 'api') {
  console.log(JSON.stringify({ id: 1 }));
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");

    let fake_tool = temp_root.join("fake-review-tool.js");
    fs::write(
        &fake_tool,
        r#"const fs = require('fs');
const path = require('path');
const dir = path.join(process.cwd(), 'docs', 'tasks', 'pr-98-review');
fs.mkdirSync(dir, { recursive: true });
fs.writeFileSync(path.join(dir, 'review-findings.json'), JSON.stringify({
  summary: '发现问题',
  verdict: 'request_changes',
  findings: [{
    severity: 'P2',
    file: 'trade-app/src/main.rs',
    line: 12,
    title: '小问题',
    body: '建议修复。'
  }]
}, null, 2));
"#,
    )
    .expect("write fake review tool");
    fs::write(
        repo.join("agent-team/config/tools/opencode.yaml"),
        format!(
            "name: opencode\nprogram: node\nargs:\n  - \"{}\"\n  - \"{{prompt}}\"\ntimeout_seconds: 60\n",
            fake_tool.to_string_lossy().replace('\\', "/")
        ),
    )
    .expect("write fake tool config");

    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];
    let output = run_teamctl_ok_env(&repo, &["review", "pr", "98", "--tool", "opencode"], &envs);
    assert!(output.contains("event=REQUEST_CHANGES"));
    assert!(output.contains("githubEvent=COMMENT"));

    let payload: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-98-review/review-payload-comment.json"))
            .expect("read fallback comment payload"),
    )
    .expect("parse fallback comment payload");
    assert_eq!(payload["event"], "COMMENT");

    let result: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-98-review/review-result.json"))
            .expect("read result"),
    )
    .expect("parse result");
    assert_eq!(result["event"], "REQUEST_CHANGES");
    assert_eq!(result["githubEvent"], "COMMENT");
    assert!(result["githubError"].is_null());

    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert_eq!(
        gh_calls
            .lines()
            .filter(|line| line.contains("api --method POST"))
            .count(),
        2
    );

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn review_tool_failure_preserves_previous_findings_and_progress() {
    let repo = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-preserve-{}", Uuid::new_v4()));
    fs::create_dir_all(&repo).expect("create repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));
    run_git(&repo, &["init"]);
    run_git(&repo, &["checkout", "-b", "dev"]);

    let artifact_dir = repo.join("docs/tasks/pr-70-review");
    fs::create_dir_all(&artifact_dir).expect("create artifact dir");
    let old_findings = r#"{"summary":"上一轮发现","verdict":"request_changes","findings":[{"severity":"P1","file":"trade-app/src/main.rs","line":1,"title":"历史问题","body":"仍未修复"}]}"#;
    fs::write(artifact_dir.join("review-findings.json"), old_findings).expect("write old findings");
    fs::write(
        artifact_dir.join("review-progress.json"),
        r#"{"lastReviewedHead":"aaaa1111","reviewedAt":"2026-12-24T00:00:00Z","scope":"full"}"#,
    )
    .expect("write progress");

    let fake_gh = repo.join("fake-gh.js");
    let gh_log = repo.join("gh.log");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'pr' && args[1] === 'view') {
  console.log(JSON.stringify({
    number: 70,
    title: 'Failure PR',
    body: '',
    state: 'OPEN',
    isDraft: false,
    mergeable: 'MERGEABLE',
    headRefName: 'feat/fail',
    baseRefName: 'dev',
    headRefOid: 'bbbb2222',
    url: 'https://github.com/example/repo/pull/70',
    files: [],
    author: { login: 'pr-author' }
  }));
} else if (args[0] === 'pr' && args[1] === 'diff') {
  console.log('diff --git a/trade-app/src/main.rs b/trade-app/src/main.rs\n+full');
} else if (args[0] === 'api' && args[1] === 'user') {
  console.log('reviewer-user');
} else if (args[0] === 'api' && args.some((arg) => arg.includes('/compare/'))) {
  if (args.includes('--jq')) {
    console.log('ahead');
  } else {
    console.log('diff --git a/trade-app/src/main.rs b/trade-app/src/main.rs\n+incremental');
  }
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");

    let fake_tool = repo.join("fake-review-tool.js");
    fs::write(&fake_tool, "process.exit(1);\n").expect("write failing tool");
    fs::write(
        repo.join("agent-team/config/tools/opencode.yaml"),
        format!(
            "name: opencode\nprogram: node\nargs:\n  - \"{}\"\n  - \"{{prompt}}\"\ntimeout_seconds: 60\n",
            fake_tool.to_string_lossy().replace('\\', "/")
        ),
    )
    .expect("write fake tool config");

    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];
    let output = run_teamctl_env(&repo, &["review", "pr", "70", "--tool", "opencode"], &envs);
    assert!(!output.status.success());

    let findings = fs::read_to_string(artifact_dir.join("review-findings.json"))
        .expect("findings should be restored");
    assert!(findings.contains("上一轮发现"));
    let progress: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(artifact_dir.join("review-progress.json")).expect("read progress"),
    )
    .expect("parse progress");
    assert_eq!(progress["lastReviewedHead"], "aaaa1111");

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn pr_auto_refuses_merge_when_head_changes_after_review() {
    let temp_root =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("teamctl-head-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    fs::create_dir_all(&repo).expect("create repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    let gh_counter = temp_root.join("gh-counter.txt");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'pr' && args[1] === 'view') {
  const counterFile = process.env.FAKE_GH_COUNTER;
  const count = (fs.existsSync(counterFile) ? Number(fs.readFileSync(counterFile, 'utf8').trim()) : 0) + 1;
  fs.writeFileSync(counterFile, String(count));
  const head = count >= 3 ? 'head222' : 'head111';
  console.log(JSON.stringify({
    number: 89,
    title: 'Head Change PR',
    body: '',
    state: 'OPEN',
    isDraft: false,
    mergeable: 'MERGEABLE',
    headRefName: 'feat/auto',
    baseRefName: 'dev',
    headRefOid: head,
    url: 'https://github.com/example/repo/pull/89',
    files: []
  }));
} else if (args[0] === 'pr' && args[1] === 'diff') {
  console.log('diff --git a/trade-app/src/fixed.txt b/trade-app/src/fixed.txt\n+ok');
} else if (args[0] === 'pr' && args[1] === 'checks') {
  console.log(JSON.stringify([{ name: 'test', state: 'SUCCESS', bucket: 'pass' }]));
} else if (args[0] === 'pr' && args[1] === 'merge') {
  console.log('Merged pull request #89');
} else if (args[0] === 'api') {
  console.log(JSON.stringify({ id: 1 }));
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");

    let fake_tool = temp_root.join("fake-tool.js");
    fs::write(
        &fake_tool,
        r#"const fs = require('fs');
const path = require('path');
const prompt = process.argv[2] || '';
if (prompt.includes('PR Review Session')) {
  const dir = path.join(process.cwd(), 'docs', 'tasks', 'pr-89-review');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'review-findings.json'), JSON.stringify({
    summary: '通过',
    verdict: 'approve',
    findings: []
  }, null, 2));
} else {
  console.error('unexpected tool prompt');
  process.exit(2);
}
"#,
    )
    .expect("write fake tool");
    fs::write(
        repo.join("agent-team/config/tools/opencode.yaml"),
        format!(
            "name: opencode\nprogram: node\nargs:\n  - \"{}\"\n  - \"{{prompt}}\"\ntimeout_seconds: 60\n",
            fake_tool.to_string_lossy().replace('\\', "/")
        ),
    )
    .expect("write fake tool config");

    run_git(&repo, &["init"]);
    run_git(&repo, &["config", "user.email", "teamctl@example.com"]);
    run_git(&repo, &["config", "user.name", "teamctl test"]);
    run_git(&repo, &["checkout", "-b", "dev"]);
    run_git(&repo, &["add", "-A"]);
    run_git(&repo, &["commit", "-m", "init"]);
    run_git(&repo, &["branch", "feat/auto"]);
    let worktree = temp_root.join("wt-auto");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    run_git(&repo, &["worktree", "add", &worktree_arg, "feat/auto"]);

    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let gh_counter_arg = gh_counter.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
        ("FAKE_GH_COUNTER", gh_counter_arg.as_str()),
    ];
    let output = run_teamctl_ok_env(
        &repo,
        &["pr", "auto", "--pr", "89", "--tool", "opencode"],
        &envs,
    );
    assert!(output.contains("status=head_changed"));
    assert!(output.contains("rounds=1"));

    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(!gh_calls.contains("pr merge"));
    let result: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-89-review/review-result.json"))
            .expect("read result"),
    )
    .expect("parse result");
    assert_eq!(result["reviewedHead"], "head111");

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn pr_auto_refuses_merge_when_flow_changes_after_review() {
    let temp_root =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("teamctl-flow-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    fs::create_dir_all(&repo).expect("create repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    let gh_counter = temp_root.join("gh-counter.txt");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'pr' && args[1] === 'view') {
  const counterFile = process.env.FAKE_GH_COUNTER;
  const count = (fs.existsSync(counterFile) ? Number(fs.readFileSync(counterFile, 'utf8').trim()) : 0) + 1;
  fs.writeFileSync(counterFile, String(count));
  const base = count >= 3 ? 'main' : 'dev';
  console.log(JSON.stringify({
    number: 90,
    title: 'Flow Change PR',
    body: '',
    state: 'OPEN',
    isDraft: false,
    mergeable: 'MERGEABLE',
    headRefName: 'feat/auto',
    baseRefName: base,
    headRefOid: 'deadbeef',
    url: 'https://github.com/example/repo/pull/90',
    files: []
  }));
} else if (args[0] === 'pr' && args[1] === 'diff') {
  console.log('diff --git a/trade-app/src/fixed.txt b/trade-app/src/fixed.txt\n+ok');
} else if (args[0] === 'pr' && args[1] === 'checks') {
  console.log(JSON.stringify([{ name: 'test', state: 'SUCCESS', bucket: 'pass' }]));
} else if (args[0] === 'pr' && args[1] === 'merge') {
  console.log('Merged pull request #90');
} else if (args[0] === 'api') {
  console.log(JSON.stringify({ id: 1 }));
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");

    let fake_tool = temp_root.join("fake-tool.js");
    fs::write(
        &fake_tool,
        r#"const fs = require('fs');
const path = require('path');
const prompt = process.argv[2] || '';
if (prompt.includes('PR Review Session')) {
  const dir = path.join(process.cwd(), 'docs', 'tasks', 'pr-90-review');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'review-findings.json'), JSON.stringify({
    summary: '通过',
    verdict: 'approve',
    findings: []
  }, null, 2));
} else {
  console.error('unexpected tool prompt');
  process.exit(2);
}
"#,
    )
    .expect("write fake tool");
    fs::write(
        repo.join("agent-team/config/tools/opencode.yaml"),
        format!(
            "name: opencode\nprogram: node\nargs:\n  - \"{}\"\n  - \"{{prompt}}\"\ntimeout_seconds: 60\n",
            fake_tool.to_string_lossy().replace('\\', "/")
        ),
    )
    .expect("write fake tool config");

    run_git(&repo, &["init"]);
    run_git(&repo, &["config", "user.email", "teamctl@example.com"]);
    run_git(&repo, &["config", "user.name", "teamctl test"]);
    run_git(&repo, &["checkout", "-b", "dev"]);
    run_git(&repo, &["add", "-A"]);
    run_git(&repo, &["commit", "-m", "init"]);
    run_git(&repo, &["branch", "feat/auto"]);
    let worktree = temp_root.join("wt-auto");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    run_git(&repo, &["worktree", "add", &worktree_arg, "feat/auto"]);

    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let gh_counter_arg = gh_counter.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
        ("FAKE_GH_COUNTER", gh_counter_arg.as_str()),
    ];
    let output = run_teamctl_env(
        &repo,
        &["pr", "auto", "--pr", "90", "--tool", "opencode"],
        &envs,
    );
    assert!(!output.status.success(), "flow change must be rejected");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("只能合入集成分支"), "{stderr}");
    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(!gh_calls.contains("pr merge"), "{gh_calls}");

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn pr_auto_fixes_in_place_reviews_and_merges_same_branch() {
    let temp_root =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("teamctl-auto-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    fs::create_dir_all(&repo).expect("create repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'pr' && args[1] === 'view') {
  console.log(JSON.stringify({
    number: 88,
    title: 'Auto PR',
    body: '',
    state: 'OPEN',
    isDraft: false,
    mergeable: 'MERGEABLE',
    headRefName: 'feat/auto',
    baseRefName: 'dev',
    headRefOid: 'deadbeef',
    url: 'https://github.com/example/repo/pull/88',
    files: []
  }));
} else if (args[0] === 'pr' && args[1] === 'diff') {
  console.log('diff --git a/trade-app/src/fixed.txt b/trade-app/src/fixed.txt\n+fixed');
} else if (args[0] === 'pr' && args[1] === 'checks') {
  console.log(JSON.stringify([{ name: 'test', state: 'SUCCESS', bucket: 'pass' }]));
} else if (args[0] === 'pr' && args[1] === 'merge') {
  console.log('Merged pull request #88');
} else if (args[0] === 'pr' && args[1] === 'list') {
  console.log(JSON.stringify([{ number: 88 }]));
} else if (args[0] === 'repo' && args[1] === 'view') {
  console.log('example/repo');
} else if (args[0] === 'api' && args[1] === 'graphql') {
  console.log(JSON.stringify({ data: { repository: { pullRequest: { reviewThreads: { nodes: [] } } } } }));
} else if (args[0] === 'api' && args.includes('POST')) {
  console.error('gh: Unprocessable Entity (simulated self-PR review rejection)');
  process.exit(1);
} else if (args[0] === 'api') {
  console.log(JSON.stringify({ id: 1 }));
} else if (args[0] === 'issue' && args[1] === 'create') {
  console.log('https://github.com/example/repo/issues/301');
} else if (args[0] === 'issue' && args[1] === 'comment') {
  console.log('ok');
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");

    let fake_tool = temp_root.join("fake-tool.js");
    fs::write(
        &fake_tool,
        r#"const fs = require('fs');
const path = require('path');
const prompt = process.argv[2] || '';
if (prompt.includes('PR Review Session')) {
  const marker = path.join(process.cwd(), '.review-called');
  const dir = path.join(process.cwd(), 'docs', 'tasks', 'pr-88-review');
  fs.mkdirSync(dir, { recursive: true });
  let findings = [];
  if (!fs.existsSync(marker)) {
    fs.writeFileSync(marker, '1');
    findings = [{
      severity: 'P2',
      file: 'trade-app/src/fixed.txt',
      line: 1,
      title: '缺少修复',
      body: '需要在同一 PR 分支修复'
    }];
  }
  fs.writeFileSync(path.join(dir, 'review-findings.json'), JSON.stringify({
    summary: findings.length ? '发现问题' : '通过',
    verdict: findings.length ? 'request_changes' : 'approve',
    findings
  }, null, 2));
} else if (prompt.includes('PR Auto-Fix Session')) {
  fs.mkdirSync(path.join(process.cwd(), 'trade-app', 'src'), { recursive: true });
  fs.writeFileSync(path.join(process.cwd(), 'trade-app', 'src', 'fixed.txt'), 'fixed on same branch\n');
} else {
  console.error('unexpected tool prompt');
  process.exit(2);
}
"#,
    )
    .expect("write fake tool");
    fs::write(
        repo.join("agent-team/config/tools/opencode.yaml"),
        format!(
            "name: opencode\nprogram: node\nargs:\n  - \"{}\"\n  - \"{{prompt}}\"\ntimeout_seconds: 60\n",
            fake_tool.to_string_lossy().replace('\\', "/")
        ),
    )
    .expect("write fake tool config");

    run_git(&repo, &["init"]);
    run_git(&repo, &["config", "user.email", "teamctl@example.com"]);
    run_git(&repo, &["config", "user.name", "teamctl test"]);
    run_git(&repo, &["checkout", "-b", "dev"]);
    run_git(&repo, &["add", "-A"]);
    run_git(&repo, &["commit", "-m", "init"]);

    let remote = temp_root.join("remote.git");
    let remote_arg = remote.to_string_lossy().into_owned();
    run_git(&temp_root, &["init", "--bare", &remote_arg]);
    run_git(&repo, &["remote", "add", "origin", &remote_arg]);
    run_git(&repo, &["branch", "feat/auto"]);
    let worktree = temp_root.join("wt-auto");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    run_git(&repo, &["worktree", "add", &worktree_arg, "feat/auto"]);

    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];
    let output = run_teamctl_ok_env(
        &repo,
        &["pr", "auto", "--pr", "88", "--tool", "opencode"],
        &envs,
    );
    assert!(output.contains("status=merged"));
    assert!(output.contains("rounds=2"));

    let fixed = worktree.join("trade-app/src/fixed.txt");
    assert!(
        fixed.is_file(),
        "fix should be written on the existing PR worktree"
    );
    let log = run_git_output(&worktree, &["log", "-1", "--pretty=%s"]);
    assert!(log.contains("fix: address PR #88 review findings (round 1)"));

    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(gh_calls.contains("pr merge 88 --squash --delete-branch"));
    assert!(gh_calls.contains("--match-head-commit deadbeef"));

    let review_result: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo.join("docs/tasks/pr-88-review/review-result.json"))
            .expect("read review result"),
    )
    .expect("parse review result");
    assert_eq!(review_result["event"], "APPROVE");
    assert!(
        review_result["githubError"]
            .as_str()
            .is_some_and(|error| error.contains("Unprocessable Entity"))
    );

    let _ = fs::remove_dir_all(&temp_root);
}

fn init_repo_with_dev(repo: &Path) {
    fs::create_dir_all(repo).expect("create temp repo");
    copy_dir(&repo_root().join("agent-team"), &repo.join("agent-team"));
    run_git(repo, &["init"]);
    run_git(repo, &["config", "user.email", "teamctl@example.com"]);
    run_git(repo, &["config", "user.name", "teamctl test"]);
    run_git(repo, &["checkout", "-b", "dev"]);
    run_git(repo, &["add", "-A"]);
    run_git(repo, &["commit", "-m", "init"]);
}

fn write_fake_gh(path: &Path) {
    fs::write(
        path,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'issue' && args[1] === 'create') {
  console.log('https://github.com/example/repo/issues/7');
} else if (args[0] === 'issue' && args[1] === 'comment') {
  process.exit(0);
} else if (args[0] === 'pr' && args[1] === 'create') {
  console.log('https://github.com/example/repo/pull/9');
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");
}

fn write_task_state(
    worktree: &Path,
    id: &str,
    branch: &str,
    base_branch: &str,
    phase: &str,
) -> PathBuf {
    let task_dir = worktree.join("docs/tasks").join(id);
    fs::create_dir_all(&task_dir).expect("create task dir");
    let state = serde_json::json!({
        "taskId": id,
        "type": "feature",
        "title": "Test Task",
        "phase": phase,
        "branch": branch,
        "worktree": worktree.to_string_lossy(),
        "baseBranch": base_branch,
        "baseCommit": "0000000000000000000000000000000000000000",
        "createdAt": "2026-12-24T00:00:00Z",
        "updatedAt": "2026-12-24T00:00:00Z",
        "attempts": {},
        "approvals": {},
        "gates": {},
        "github": {},
        "history": []
    });
    fs::write(
        task_dir.join("state.json"),
        serde_json::to_string_pretty(&state).expect("serialize state"),
    )
    .expect("write state");
    task_dir
}

fn git_ref_exists(repo: &Path, reference: &str) -> bool {
    Command::new("git")
        .args(["show-ref", "--verify", "--quiet", reference])
        .current_dir(repo)
        .status()
        .expect("run git show-ref")
        .success()
}

#[test]
fn task_new_missing_baseline_leaves_no_partial_artifacts() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-missing-base-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);

    let worktree = temp_root.join("wt").join("missing");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    let output = run_teamctl(
        &repo,
        &[
            "task",
            "new",
            "--type",
            "feature",
            "--title",
            "Missing Base",
            "--id",
            "feature-missing",
            "--base",
            "missing",
            "--worktree",
            &worktree_arg,
        ],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("基线分支不存在"), "{stderr}");
    assert!(!worktree.exists());
    assert!(!repo.join("docs/tasks/feature-missing").exists());
    assert!(!git_ref_exists(&repo, "refs/heads/feat/missing"));

    // 未显式指定 --base 时默认基线为 dev；dev 缺失时同样不得产生半成品。
    let repo_without_dev = temp_root.join("repo-main-only");
    fs::create_dir_all(&repo_without_dev).expect("create repo");
    copy_dir(
        &repo_root().join("agent-team"),
        &repo_without_dev.join("agent-team"),
    );
    run_git(&repo_without_dev, &["init"]);
    run_git(
        &repo_without_dev,
        &["config", "user.email", "teamctl@example.com"],
    );
    run_git(&repo_without_dev, &["config", "user.name", "teamctl test"]);
    run_git(&repo_without_dev, &["checkout", "-b", "main"]);
    run_git(&repo_without_dev, &["add", "-A"]);
    run_git(&repo_without_dev, &["commit", "-m", "init"]);
    let worktree2 = temp_root.join("wt").join("missing-default");
    let worktree2_arg = worktree2.to_string_lossy().into_owned();
    let output = run_teamctl(
        &repo_without_dev,
        &[
            "task",
            "new",
            "--type",
            "feature",
            "--title",
            "Missing Default Base",
            "--id",
            "feature-default-missing",
            "--worktree",
            &worktree2_arg,
        ],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("基线分支不存在: `dev`"), "{stderr}");
    assert!(!worktree2.exists());
    assert!(
        !repo_without_dev
            .join("docs/tasks/feature-default-missing")
            .exists()
    );
    assert!(!git_ref_exists(
        &repo_without_dev,
        "refs/heads/feat/default-missing"
    ));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn task_new_rejects_production_base_and_invalid_release_hotfix_inputs_without_artifacts() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-invalid-new-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);
    run_git(&repo, &["branch", "main"]);
    run_git(&repo, &["branch", "master"]);

    for (index, args, expected) in [
        (
            0,
            vec![
                "task",
                "new",
                "--type",
                "feature",
                "--title",
                "Production Base",
                "--id",
                "feature-main-base",
                "--base",
                "main",
            ],
            "不能作为新任务基线",
        ),
        (
            1,
            vec![
                "task",
                "new",
                "--type",
                "feature",
                "--title",
                "Deprecated Master Base",
                "--id",
                "feature-master-base",
                "--base",
                "master",
            ],
            "未知或非法分支命名",
        ),
        (
            2,
            vec![
                "task",
                "new",
                "--type",
                "release",
                "--title",
                "Bad Release Name",
                "--id",
                "release-bad-name",
                "--branch",
                "release/1.4",
            ],
            "x.y.z",
        ),
        (
            3,
            vec![
                "task",
                "new",
                "--type",
                "release",
                "--title",
                "Wrong Release Base",
                "--id",
                "release-wrong-base",
                "--branch",
                "release/1.4.0",
                "--base",
                "main",
            ],
            "基线必须为 `dev`",
        ),
        (
            4,
            vec![
                "task",
                "new",
                "--type",
                "hotfix",
                "--title",
                "Wrong Hotfix Base",
                "--id",
                "hotfix-wrong-base",
                "--branch",
                "hotfix/1.4.1",
                "--base",
                "dev",
            ],
            "基线必须为 `main`",
        ),
        (
            5,
            vec![
                "task",
                "new",
                "--type",
                "release",
                "--title",
                "Missing Branch",
                "--id",
                "release-missing-branch",
            ],
            "--branch",
        ),
        (
            6,
            vec![
                "task",
                "new",
                "--type",
                "hotfix",
                "--title",
                "Wrong Hotfix Prefix",
                "--id",
                "hotfix-wrong-prefix",
                "--branch",
                "release/1.4.0",
            ],
            "x.y.z",
        ),
        (
            7,
            vec![
                "task",
                "new",
                "--type",
                "feature",
                "--title",
                "Ordinary With Branch",
                "--id",
                "feature-with-branch",
                "--branch",
                "feat/custom",
            ],
            "仅 release/hotfix",
        ),
    ] {
        let worktree = temp_root.join(format!("wt-{index}"));
        let worktree_arg = worktree.to_string_lossy().into_owned();
        let mut full_args = args.into_iter().map(str::to_owned).collect::<Vec<String>>();
        full_args.extend(["--worktree".to_owned(), worktree_arg]);
        let arg_refs = full_args.iter().map(String::as_str).collect::<Vec<_>>();
        let output = run_teamctl(&repo, &arg_refs);
        assert!(!output.status.success(), "case {index} must fail");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(expected),
            "case {index}: expected `{expected}`, got: {stderr}"
        );
        assert!(!worktree.exists(), "case {index} left worktree");
    }
    for branch in [
        "feat/main-base",
        "feat/master-base",
        "release/1.4",
        "hotfix/1.4.1",
        "feat/with-branch",
    ] {
        assert!(
            !git_ref_exists(&repo, &format!("refs/heads/{branch}")),
            "branch {branch} must not be created"
        );
    }
    assert!(!repo.join("docs/tasks").exists());

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn task_new_rolls_back_worktree_and_branch_when_initialization_fails() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-init-fail-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);
    fs::create_dir_all(repo.join("docs")).expect("create docs");
    // 让任务目录初始化在 worktree 创建后失败，验证统一的失败回滚路径。
    fs::write(repo.join("docs/tasks"), "not a directory").expect("write blocking file");
    run_git(&repo, &["add", "docs/tasks"]);
    run_git(&repo, &["commit", "-m", "add blocking file"]);

    let worktree = temp_root.join("wt-init-fail");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    let output = run_teamctl(
        &repo,
        &[
            "task",
            "new",
            "--type",
            "feature",
            "--title",
            "Init Failure",
            "--id",
            "feature-init-fail",
            "--worktree",
            &worktree_arg,
        ],
    );
    assert!(!output.status.success());
    assert!(!worktree.exists(), "worktree must be rolled back");
    assert!(!git_ref_exists(&repo, "refs/heads/feat/init-fail"));
    let worktree_list = run_git_output(&repo, &["worktree", "list", "--porcelain"]);
    assert!(
        !worktree_list.contains(&worktree_arg),
        "worktree registration must be rolled back: {worktree_list}"
    );

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn task_new_origin_dev_fallback_does_not_track_base_branch() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-origin-base-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);
    let origin_dev_head = {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&repo)
            .output()
            .expect("run git rev-parse");
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };

    let remote = temp_root.join("remote.git");
    let remote_arg = remote.to_string_lossy().into_owned();
    run_git(&temp_root, &["init", "--bare", &remote_arg]);
    run_git(&repo, &["remote", "add", "origin", &remote_arg]);
    run_git(&repo, &["push", "origin", "dev"]);
    run_git(&repo, &["checkout", "--detach"]);
    run_git(&repo, &["branch", "-D", "dev"]);
    assert!(!git_ref_exists(&repo, "refs/heads/dev"));
    assert!(git_ref_exists(&repo, "refs/remotes/origin/dev"));

    let worktree = temp_root.join("wt").join("origin-fallback");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    run_teamctl_ok(
        &repo,
        &[
            "task",
            "new",
            "--type",
            "feature",
            "--title",
            "Origin Dev Fallback",
            "--id",
            "feature-origin-fallback",
            "--worktree",
            &worktree_arg,
        ],
    );
    assert!(git_ref_exists(&repo, "refs/heads/feat/origin-fallback"));
    let head = {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&worktree)
            .output()
            .expect("run git rev-parse");
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    assert_eq!(head, origin_dev_head);
    for key in [
        "branch.feat/origin-fallback.remote",
        "branch.feat/origin-fallback.merge",
    ] {
        let output = Command::new("git")
            .args(["config", "--get", key])
            .current_dir(&repo)
            .output()
            .expect("run git config");
        assert!(
            !output.status.success() || String::from_utf8_lossy(&output.stdout).trim().is_empty(),
            "{key} must not be set: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }

    let state: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(worktree.join("docs/tasks/feature-origin-fallback/state.json"))
            .expect("read created state"),
    )
    .expect("parse created state");
    assert_eq!(state["baseBranch"], "dev");

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn release_and_hotfix_prs_target_main() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-release-pr-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);
    run_git(&repo, &["branch", "main"]);

    let remote = temp_root.join("remote.git");
    let remote_arg = remote.to_string_lossy().into_owned();
    run_git(&temp_root, &["init", "--bare", &remote_arg]);
    run_git(&repo, &["remote", "add", "origin", &remote_arg]);
    run_git(&repo, &["push", "origin", "main"]);
    let remote_for_show = remote.clone();

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    write_fake_gh(&fake_gh);
    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];

    for (task_type, branch, id, slug, expected_base) in [
        (
            "release",
            "release/1.4.0",
            "release-task",
            "release-wt",
            "dev",
        ),
        ("hotfix", "hotfix/1.4.1", "hotfix-task", "hotfix-wt", "main"),
    ] {
        let worktree = temp_root.join(slug);
        let worktree_arg = worktree.to_string_lossy().into_owned();
        let created = run_teamctl_ok(
            &repo,
            &[
                "task",
                "new",
                "--type",
                task_type,
                "--title",
                "Test Release Task",
                "--id",
                id,
                "--branch",
                branch,
                "--worktree",
                &worktree_arg,
            ],
        );
        assert!(created.contains(branch), "{created}");
        let state: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(worktree.join("docs/tasks").join(id).join("state.json"))
                .expect("read created state"),
        )
        .expect("parse created state");
        assert_eq!(state["branch"], branch);
        assert_eq!(state["baseBranch"], expected_base);
        let output = run_teamctl_ok_env(&worktree, &["github", "sync", id, "--pr"], &envs);
        assert!(output.contains("PR 已创建"), "{output}");
    }

    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(
        gh_calls.contains("pr create --base main --head release/1.4.0"),
        "gh calls: {gh_calls}"
    );
    assert!(
        gh_calls.contains("pr create --base main --head hotfix/1.4.1"),
        "gh calls: {gh_calls}"
    );
    assert!(!gh_calls.contains("pr create --base dev"), "{gh_calls}");
    assert!(git_ref_exists(&remote_for_show, "refs/heads/release/1.4.0"));
    assert!(git_ref_exists(&remote_for_show, "refs/heads/hotfix/1.4.1"));
    assert!(git_ref_exists(&remote_for_show, "refs/heads/main"));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn github_sync_rejects_protected_or_invalid_source_branches_before_push() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-protected-pr-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);
    run_git(&repo, &["branch", "main"]);
    let remote = temp_root.join("remote.git");
    let remote_arg = remote.to_string_lossy().into_owned();
    run_git(&temp_root, &["init", "--bare", &remote_arg]);
    run_git(&repo, &["remote", "add", "origin", &remote_arg]);
    let remote_for_show = remote.clone();

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    write_fake_gh(&fake_gh);
    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];

    for (id, branch, expected) in [
        ("protected-dev", "dev", "默认分支 `dev` 不得为自身创建 PR"),
        (
            "protected-main",
            "main",
            "生产分支 `main` 不得作为任务 PR 源分支",
        ),
        ("protected-master", "master", "未知或非法分支命名"),
        ("invalid-release", "release/1.4", "x.y.z"),
        ("invalid-hotfix", "hotfix/1.4.0.1", "x.y.z"),
        ("unknown-prefix", "unknown/x", "未知或非法分支命名"),
    ] {
        write_task_state(&repo, id, branch, "dev", "ready_for_release");
        let output = run_teamctl_env(&repo, &["github", "sync", id, "--pr"], &envs);
        assert!(!output.status.success(), "{branch} should be rejected");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{branch}: {stderr}");
    }
    let gh_calls = fs::read_to_string(&gh_log).unwrap_or_default();
    assert!(!gh_calls.contains("pr create"), "{gh_calls}");
    assert!(!gh_calls.contains("issue create"), "{gh_calls}");
    let remote_refs = Command::new("git")
        .args(["show-ref"])
        .current_dir(&remote_for_show)
        .output()
        .expect("show refs");
    assert!(
        remote_refs.stdout.is_empty(),
        "no branch should be pushed: {}",
        String::from_utf8_lossy(&remote_refs.stdout)
    );

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn github_sync_requires_pr_target_branch_to_exist() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-target-missing-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);
    let remote = temp_root.join("remote.git");
    let remote_arg = remote.to_string_lossy().into_owned();
    run_git(&temp_root, &["init", "--bare", &remote_arg]);
    run_git(&repo, &["remote", "add", "origin", &remote_arg]);
    run_git(&repo, &["push", "origin", "dev"]);
    // 仅本地存在 main 也会被拒绝：PR base 必须存在于远端 origin。
    run_git(&repo, &["branch", "main"]);
    assert!(git_ref_exists(&repo, "refs/heads/main"));

    let worktree = temp_root.join("release-wt");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    run_git(&repo, &["branch", "release/2.0.0"]);
    run_git(&repo, &["worktree", "add", &worktree_arg, "release/2.0.0"]);
    write_task_state(
        &worktree,
        "release-missing-target",
        "release/2.0.0",
        "dev",
        "ready_for_release",
    );

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    write_fake_gh(&fake_gh);
    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];
    let output = run_teamctl_env(
        &worktree,
        &["github", "sync", "release-missing-target", "--pr"],
        &envs,
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("目标分支不存在: `main`"), "{stderr}");
    assert!(!gh_log.exists());
    assert!(!git_ref_exists(&remote, "refs/heads/main"));
    assert!(!git_ref_exists(&remote, "refs/heads/release/2.0.0"));

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn pr_auto_skips_production_flows_and_rejects_invalid_flows() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-auto-flow-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    fs::write(
        &fake_gh,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, args.join(' ') + '\n');
}
if (args[0] === 'pr' && args[1] === 'view') {
  const scenarios = {
    '501': { head: 'release/1.4.0', base: 'main' },
    '502': { head: 'main', base: 'dev' },
    '503': { head: 'feat/x', base: 'main' },
    '504': { head: 'release/1.4.0', base: 'dev' },
    '505': { head: 'feat/x', base: 'main', isDraft: true },
    '506': { head: 'feat/x', base: 'main', mergeable: 'CONFLICTING' },
    '507': { head: 'feat/x', base: 'dev', isDraft: true },
    '508': { head: 'backmerge/main-into-dev', base: 'dev' }
  };
  const scenario = scenarios[args[2]] || { head: 'feat/x', base: 'dev' };
  console.log(JSON.stringify({
    number: Number(args[2]),
    title: 'Flow PR',
    body: '',
    state: 'OPEN',
    isDraft: scenario.isDraft || false,
    mergeable: scenario.mergeable || 'MERGEABLE',
    headRefName: scenario.head,
    baseRefName: scenario.base,
    headRefOid: 'abc123',
    url: 'https://github.com/example/repo/pull/' + args[2],
    files: []
  }));
} else if (args[0] === 'pr' && args[1] === 'merge') {
  console.log('Merged pull request');
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh");
    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];

    for pr in ["501", "502", "507", "508"] {
        let output = run_teamctl_ok_env(
            &repo,
            &["pr", "auto", "--pr", pr, "--tool", "opencode"],
            &envs,
        );
        assert!(output.contains("status=skipped"), "PR {pr}: {output}");
        assert!(output.contains("rounds=0"), "PR {pr}: {output}");
    }
    for (pr, expected) in [
        ("503", "只能合入集成分支"),
        ("504", "只能合入生产分支"),
        ("505", "只能合入集成分支"),
        ("506", "只能合入集成分支"),
    ] {
        let invalid = run_teamctl_env(
            &repo,
            &["pr", "auto", "--pr", pr, "--tool", "opencode"],
            &envs,
        );
        assert!(!invalid.status.success(), "PR {pr} should be rejected");
        let stderr = String::from_utf8_lossy(&invalid.stderr);
        assert!(stderr.contains(expected), "PR {pr}: {stderr}");
    }

    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(!gh_calls.contains("pr merge"), "{gh_calls}");

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn historical_base_branch_task_remains_readable_advanceable_and_targets_dev() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-historical-base-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);
    let remote = temp_root.join("remote.git");
    let remote_arg = remote.to_string_lossy().into_owned();
    run_git(&temp_root, &["init", "--bare", &remote_arg]);
    run_git(&repo, &["remote", "add", "origin", &remote_arg]);
    run_git(&repo, &["push", "origin", "dev"]);
    run_git(&repo, &["branch", "feat/legacy"]);
    let worktree = temp_root.join("legacy-wt");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    run_git(&repo, &["worktree", "add", &worktree_arg, "feat/legacy"]);
    write_task_state(
        &worktree,
        "legacy-task",
        "feat/legacy",
        "main",
        "implementing",
    );

    let status = run_teamctl_ok(&worktree, &["task", "status", "legacy-task", "--json"]);
    let state: serde_json::Value = serde_json::from_str(&status).expect("state json");
    assert_eq!(state["baseBranch"], "main");

    let advanced = run_teamctl_ok(&worktree, &["task", "advance", "legacy-task"]);
    assert!(advanced.contains("qa"), "{advanced}");

    let fake_gh = temp_root.join("fake-gh.js");
    let gh_log = temp_root.join("gh.log");
    write_fake_gh(&fake_gh);
    let fake_gh_arg = fake_gh.to_string_lossy().into_owned();
    let gh_log_arg = gh_log.to_string_lossy().into_owned();
    let envs = [
        ("TEAMCTL_GH_BIN", "node"),
        ("TEAMCTL_GH_PREFIX_ARGS", fake_gh_arg.as_str()),
        ("FAKE_GH_LOG", gh_log_arg.as_str()),
    ];
    let synced = run_teamctl_ok_env(&worktree, &["github", "sync", "legacy-task", "--pr"], &envs);
    assert!(synced.contains("PR 已创建"), "{synced}");
    let gh_calls = fs::read_to_string(&gh_log).expect("read gh log");
    assert!(
        gh_calls.contains("pr create --base dev --head feat/legacy"),
        "{gh_calls}"
    );

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn validate_rejects_missing_product_manager_role_or_product_review_template() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "teamctl-validate-product-review-{}",
        Uuid::new_v4()
    ));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);

    let role = repo.join("agent-team/roles/product-manager.md");
    let role_backup = fs::read_to_string(&role).expect("read product-manager role");
    fs::remove_file(&role).expect("remove product-manager role");
    let missing_role = run_teamctl(&repo, &["validate"]);
    assert!(!missing_role.status.success());
    let stderr = String::from_utf8_lossy(&missing_role.stderr);
    assert!(stderr.contains("product-manager"), "{stderr}");
    fs::write(&role, role_backup).expect("restore product-manager role");

    let template = repo.join("agent-team/templates/product-review.md");
    let template_backup = fs::read_to_string(&template).expect("read product-review template");
    fs::remove_file(&template).expect("remove product-review template");
    let missing_template = run_teamctl(&repo, &["validate"]);
    assert!(!missing_template.status.success());
    let stderr = String::from_utf8_lossy(&missing_template.stderr);
    assert!(stderr.contains("product-review.md"), "{stderr}");
    fs::write(&template, template_backup).expect("restore product-review template");

    let restored = run_teamctl_ok(&repo, &["validate"]);
    assert!(restored.contains("配置有效"), "{restored}");
    let agents = run_teamctl_ok(&repo, &["agents", "list"]);
    assert!(
        agents.contains("product-manager (Iris) role=product-manager"),
        "{agents}"
    );

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn historical_review_task_advances_without_rewriting_base_branch() {
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("teamctl-historical-review-{}", Uuid::new_v4()));
    let repo = temp_root.join("repo");
    init_repo_with_dev(&repo);
    run_git(&repo, &["branch", "feat/legacy-review"]);
    let worktree = temp_root.join("legacy-review-wt");
    let worktree_arg = worktree.to_string_lossy().into_owned();
    run_git(
        &repo,
        &["worktree", "add", &worktree_arg, "feat/legacy-review"],
    );
    let task_dir = write_task_state(
        &worktree,
        "legacy-review",
        "feat/legacy-review",
        "main",
        "review",
    );
    fs::write(task_dir.join("review.md"), "# review\n\n结论：通过\n").expect("write review");

    let status = run_teamctl_ok(&worktree, &["task", "status", "legacy-review", "--json"]);
    let state: serde_json::Value = serde_json::from_str(&status).expect("state json");
    assert_eq!(state["baseBranch"], "main");
    assert_eq!(state["phase"], "review");

    let advanced = run_teamctl_ok(&worktree, &["task", "advance", "legacy-review"]);
    assert!(advanced.contains("ready_for_release"), "{advanced}");
    let status = run_teamctl_ok(&worktree, &["task", "status", "legacy-review", "--json"]);
    let state: serde_json::Value = serde_json::from_str(&status).expect("state json");
    assert_eq!(state["phase"], "ready_for_release");
    assert_eq!(state["baseBranch"], "main");

    let _ = fs::remove_dir_all(&temp_root);
}

fn workflow_text_and_run_script() -> (String, String) {
    let workflow_path = repo_root().join(".github/workflows/auto-close-issues.yml");
    let workflow = fs::read_to_string(&workflow_path)
        .unwrap_or_else(|error| panic!("read {}: {error}", workflow_path.display()));
    let yaml: serde_json::Value = serde_norway::from_str(&workflow)
        .unwrap_or_else(|error| panic!("parse {}: {error}", workflow_path.display()));
    let run_script = yaml["jobs"]["close-related-issues"]["steps"][0]["run"]
        .as_str()
        .expect("workflow step run script")
        .to_owned();
    (workflow, run_script)
}

#[test]
fn pr_merge_workflow_auto_closes_linked_and_referenced_issues() {
    let (workflow, run_script) = workflow_text_and_run_script();
    let workflow_path = repo_root().join(".github/workflows/auto-close-issues.yml");
    let yaml: serde_json::Value =
        serde_norway::from_str(&workflow).expect("workflow yaml should be valid");

    assert_eq!(yaml["name"], "Auto Close Issues");
    let closed_types = yaml["on"]["pull_request"]["types"]
        .as_array()
        .expect("pull_request types");
    assert!(closed_types.iter().any(|value| value == "closed"));
    let trigger_events = yaml["on"]
        .as_object()
        .expect("workflow on should be a mapping")
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    assert_eq!(
        trigger_events,
        vec!["pull_request"],
        "workflow must only trigger on pull_request so hosted runner policies allow the event"
    );
    assert_eq!(yaml["permissions"]["issues"], "write");
    assert_eq!(yaml["permissions"]["pull-requests"], "read");

    let job = &yaml["jobs"]["close-related-issues"];
    assert_eq!(job["if"], "github.event.pull_request.merged == true");
    assert_eq!(job["runs-on"], "ubuntu-latest");
    let step = &job["steps"][0];
    assert_eq!(step["env"]["GH_TOKEN"], "${{ secrets.GITHUB_TOKEN }}");
    assert_eq!(step["env"]["REPO"], "${{ github.repository }}");
    assert_eq!(
        step["env"]["PR_NUMBER"],
        "${{ github.event.pull_request.number }}"
    );
    assert_eq!(
        step["env"]["MERGE_COMMIT"],
        "${{ github.event.pull_request.merge_commit_sha }}"
    );

    for needle in [
        "set -euo pipefail",
        "gh pr view",
        "closingIssuesReferences",
        "gh api --paginate --slurp",
        "repos/${REPO}/issues?state=open&per_page=100",
        "gh issue view",
        "gh issue close",
    ] {
        assert!(
            run_script.contains(needle),
            "{} run script should contain {needle:?}",
            workflow_path.display()
        );
    }
    assert!(
        !run_script.contains("|| true"),
        "workflow must not swallow gh or jq failures"
    );
    assert!(
        !run_script.contains("--limit 200"),
        "workflow must paginate all open issues"
    );
}

#[cfg(unix)]
fn write_auto_close_fake_gh(path: &Path) {
    fs::write(
        path,
        r#"const fs = require('fs');
const args = process.argv.slice(2);
if (process.env.FAKE_GH_LOG) {
  fs.appendFileSync(process.env.FAKE_GH_LOG, JSON.stringify(args) + '\n');
}
const fail = process.env.FAKE_GH_FAIL || '';
if (args[0] === 'pr' && args[1] === 'view') {
  if (fail === 'pr_view') process.exit(1);
  process.stdout.write(process.env.FAKE_GH_CLOSING || '');
} else if (args[0] === 'api') {
  if (fail === 'api') process.exit(1);
  process.stdout.write(fs.readFileSync(process.env.FAKE_GH_ISSUES, 'utf8'));
} else if (args[0] === 'issue' && args[1] === 'view') {
  if (fail === 'issue_view') process.exit(1);
  const closed = (process.env.FAKE_GH_CLOSED || '').split(',').filter(Boolean);
  process.stdout.write(closed.includes(args[2]) ? 'CLOSED\n' : 'OPEN\n');
} else if (args[0] === 'issue' && args[1] === 'close') {
  if (fail === 'issue_close') process.exit(1);
  process.stdout.write('closed ' + args[2] + '\n');
} else {
  console.error('unexpected gh args: ' + args.join(' '));
  process.exit(2);
}
"#,
    )
    .expect("write fake gh for auto close workflow");
}

#[cfg(unix)]
fn install_fake_gh_wrapper(bin_dir: &Path, fake_gh: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(bin_dir).expect("create fake bin dir");
    let wrapper = bin_dir.join("gh");
    fs::write(
        &wrapper,
        format!(
            "#!/usr/bin/env bash\nexec node \"{}\" \"$@\"\n",
            fake_gh.display()
        ),
    )
    .expect("write gh wrapper");
    let mut permissions = fs::metadata(&wrapper)
        .expect("wrapper metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&wrapper, permissions).expect("chmod gh wrapper");
}

#[cfg(unix)]
fn read_gh_calls(log: &Path) -> Vec<Vec<String>> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str::<Vec<String>>(line).expect("parse gh call"))
        .collect()
}

#[cfg(unix)]
fn run_auto_close_script(
    script: &str,
    work_dir: &Path,
    bin_dir: &Path,
    closing_json: &str,
    pages: &serde_json::Value,
    closed: &str,
    fail_mode: &str,
) -> std::process::Output {
    let fake_gh = work_dir.join("fake-gh.js");
    if !fake_gh.exists() {
        write_auto_close_fake_gh(&fake_gh);
    }
    install_fake_gh_wrapper(bin_dir, &fake_gh);
    let pages_path = work_dir.join("pages.json");
    fs::write(
        &pages_path,
        serde_json::to_string(pages).expect("serialize issue pages"),
    )
    .expect("write issue pages");
    let log = work_dir.join("gh.log");
    let _ = fs::remove_file(&log);
    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    Command::new("bash")
        .arg("-c")
        .arg(script)
        .env("PATH", path_env)
        .env("REPO", "example/trade.x")
        .env("PR_NUMBER", "44")
        .env("MERGE_COMMIT", "abc123")
        .env("FAKE_GH_ISSUES", &pages_path)
        .env("FAKE_GH_CLOSING", closing_json)
        .env("FAKE_GH_CLOSED", closed)
        .env("FAKE_GH_FAIL", fail_mode)
        .env("FAKE_GH_LOG", &log)
        .output()
        .expect("run auto close workflow script")
}

#[cfg(unix)]
#[test]
fn auto_close_script_matches_scoped_urls_ignores_code_and_dedupes() {
    let (_, run_script) = workflow_text_and_run_script();
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("auto-close-workflow-{}", Uuid::new_v4()));
    let bin_dir = temp_root.join("bin");
    fs::create_dir_all(&temp_root).expect("create temp root");

    let pages = serde_json::json!([
        [
            {"number": 1, "body": "PR: https://github.com/example/trade.x/pull/44"},
            {"number": 2, "body": "https://github.com/example/trade.x/pull/440"},
            {"number": 3, "body": "https://github.com/other/trade.x/pull/44"}
        ],
        [
            {"number": 4, "body": "```\nhttps://github.com/example/trade.x/pull/44\n```"},
            {"number": 5, "body": "~~~md\nhttps://github.com/example/trade.x/pull/44\n~~~"},
            {"number": 6, "body": "    https://github.com/example/trade.x/pull/44"},
            {"number": 7, "body": "示例 `https://github.com/example/trade.x/pull/44` 用法"},
            {"number": 8, "body": "```\ncode\n```\nhttps://github.com/example/trade.x/pull/44"},
            {"number": 9, "body": "https://github.com/example/tradeX/pull/44"},
            {
                "number": 10,
                "body": "https://github.com/example/trade.x/pull/44",
                "pull_request": {"url": "https://api.github.com/repos/example/trade.x/pulls/10"}
            },
            {"number": 11, "body": null},
            {"number": 12, "body": "``a ` https://github.com/example/trade.x/pull/44``"},
            {"number": 13, "body": "https://github.com/example/trade.x/pull/44?foo=bar"},
            {"number": 14, "body": "https://github.com/example/trade.x/pull/444 and https://github.com/example/trade.x/pull/44"}
        ]
    ]);

    let closing = serde_json::json!({
        "closingIssuesReferences": [
            {
                "number": 1,
                "repository": {"name": "trade.x", "owner": {"login": "example"}},
                "url": "https://github.com/example/trade.x/issues/1"
            },
            {
                "number": 3,
                "repository": {"name": "trade.x", "owner": {"login": "example"}},
                "url": "https://github.com/example/trade.x/issues/3"
            },
            {
                "number": 2,
                "repository": {"name": "other", "owner": {"login": "example"}},
                "url": "https://github.com/example/other/issues/2"
            },
            {
                "number": 99,
                "repository": {"name": "trade.x", "owner": {"login": "other"}},
                "url": "https://github.com/other/trade.x/issues/99"
            }
        ]
    });
    let output = run_auto_close_script(
        &run_script,
        &temp_root,
        &bin_dir,
        &closing.to_string(),
        &pages,
        "3",
        "",
    );
    assert!(
        output.status.success(),
        "script failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let calls = read_gh_calls(&temp_root.join("gh.log"));
    let close_numbers: Vec<String> = calls
        .iter()
        .filter(|args| args[0] == "issue" && args[1] == "close")
        .map(|args| args[2].clone())
        .collect();
    assert_eq!(close_numbers, vec!["1", "8", "13", "14"]);

    let view_numbers: Vec<String> = calls
        .iter()
        .filter(|args| args[0] == "issue" && args[1] == "view")
        .map(|args| args[2].clone())
        .collect();
    assert_eq!(view_numbers, vec!["1", "3", "8", "13", "14"]);

    let pr_view = calls
        .iter()
        .find(|args| args[0] == "pr" && args[1] == "view")
        .expect("pr view call");
    assert!(pr_view.iter().any(|arg| arg == "closingIssuesReferences"));
    let api_call = calls
        .iter()
        .find(|args| args[0] == "api")
        .expect("api call");
    for expected in [
        "--paginate",
        "--slurp",
        "repos/example/trade.x/issues?state=open&per_page=100",
    ] {
        assert!(
            api_call.iter().any(|arg| arg == expected),
            "api call should contain {expected:?}: {api_call:?}"
        );
    }
    for args in calls
        .iter()
        .filter(|args| args[0] == "issue" && args[1] == "close")
    {
        let comment_index = args
            .iter()
            .position(|arg| arg == "--comment")
            .expect("close comment flag");
        assert_eq!(
            args[comment_index + 1],
            "PR #44 已合并（abc123），自动关闭关联 Issue。"
        );
    }

    let _ = fs::remove_dir_all(&temp_root);
}

#[cfg(unix)]
#[test]
fn auto_close_script_succeeds_without_matches() {
    let (_, run_script) = workflow_text_and_run_script();
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("auto-close-empty-{}", Uuid::new_v4()));
    let bin_dir = temp_root.join("bin");
    fs::create_dir_all(&temp_root).expect("create temp root");

    let output = run_auto_close_script(
        &run_script,
        &temp_root,
        &bin_dir,
        r#"{"closingIssuesReferences":[]}"#,
        &serde_json::json!([[]]),
        "",
        "",
    );
    assert!(
        output.status.success(),
        "empty matches should succeed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = read_gh_calls(&temp_root.join("gh.log"));
    assert!(
        !calls.iter().any(|args| args[0] == "issue"),
        "no issue should be viewed or closed: {calls:?}"
    );

    let _ = fs::remove_dir_all(&temp_root);
}

#[cfg(unix)]
#[test]
fn auto_close_script_fails_when_github_commands_fail() {
    let (_, run_script) = workflow_text_and_run_script();
    let temp_root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("auto-close-failures-{}", Uuid::new_v4()));
    let bin_dir = temp_root.join("bin");
    fs::create_dir_all(&temp_root).expect("create temp root");

    for fail_mode in ["pr_view", "api", "issue_view", "issue_close"] {
        let output = run_auto_close_script(
            &run_script,
            &temp_root,
            &bin_dir,
            r#"{"closingIssuesReferences":[{"number":1,"repository":{"name":"trade.x","owner":{"login":"example"}}}]}"#,
            &serde_json::json!([]),
            "",
            fail_mode,
        );
        assert!(
            !output.status.success(),
            "{fail_mode} failure must fail the workflow step: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let _ = fs::remove_dir_all(&temp_root);
}

fn valid_brief_markdown() -> &'static str {
    r#"# 需求文档：测试需求

## 背景与问题
当前缺少该能力。
## 目标
提供该能力。
## 用户场景
测试用户在 Windows/Linux/macOS 上使用。
## 范围与非目标
范围：完成该能力。
非目标：不改权限模型。
## 业务规则与异常场景
非法输入返回 422。
## 验收标准
- [ ] AC-1：功能按预期工作。
## 兼容性与跨平台
三个平台行为一致。
## 风险与依赖
依赖 git 和 node 测试桩。
## 待确认问题
无
## 需求确认
测试用户已确认。
"#
}

fn run_git_output(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}
