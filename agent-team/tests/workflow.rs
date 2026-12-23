//! `teamctl` 集成测试：在临时 Git 仓库中验证任务全生命周期。

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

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

fn run_teamctl(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_teamctl"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run teamctl")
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
    run_git(&repo, &["checkout", "-b", "main"]);
    run_git(&repo, &["add", "-A"]);
    run_git(&repo, &["commit", "-m", "init"]);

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
        // implementing -> qa -> review 以继续下一次退回
        run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
        run_teamctl_ok(&worktree, &["gate", "run", "feature-test"]);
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
    run_teamctl_ok(&worktree, &["task", "advance", "feature-test"]);
    let final_state: serde_json::Value = serde_json::from_str(&run_teamctl_ok(
        &worktree,
        &["task", "status", "feature-test", "--json"],
    ))
    .expect("final state");
    assert_eq!(final_state["phase"], "released");

    let _ = fs::remove_dir_all(&temp_root);
}
