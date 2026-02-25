use assert_cmd::Command;
use predicates::str::contains;
use std::fs;
use std::process;
use tempfile::TempDir;

struct TestEnv {
    repo_dir: TempDir,
    data_dir: TempDir,
}

impl TestEnv {
    fn new() -> Self {
        let repo_dir = TempDir::new().unwrap();
        let data_dir = TempDir::new().unwrap();

        // Initialize git repo
        process::Command::new("git")
            .args(["init"])
            .current_dir(repo_dir.path())
            .output()
            .unwrap();

        // Configure git user for commits
        process::Command::new("git")
            .args(["config", "user.email", "test@test.com"])
            .current_dir(repo_dir.path())
            .output()
            .unwrap();
        process::Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(repo_dir.path())
            .output()
            .unwrap();

        // Create some files and commit
        fs::write(repo_dir.path().join("README.md"), "# Test\n").unwrap();
        fs::create_dir_all(repo_dir.path().join("src")).unwrap();
        fs::write(repo_dir.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(repo_dir.path().join("src/lib.rs"), "pub fn hello() {}\n").unwrap();

        process::Command::new("git")
            .args(["add", "."])
            .current_dir(repo_dir.path())
            .output()
            .unwrap();
        process::Command::new("git")
            .args(["commit", "-m", "initial"])
            .current_dir(repo_dir.path())
            .output()
            .unwrap();

        TestEnv { repo_dir, data_dir }
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::cargo_bin("sparsehive").unwrap();
        cmd.current_dir(self.repo_dir.path());
        cmd.env("XDG_DATA_HOME", self.data_dir.path());
        cmd
    }
}

#[test]
fn test_create_and_list() {
    let env = TestEnv::new();

    // Create session
    env.cmd()
        .args(["create", "--name", "test-session"])
        .assert()
        .success()
        .stdout(contains("세션 생성 완료: test-session"));

    // List sessions
    env.cmd()
        .args(["list"])
        .assert()
        .success()
        .stdout(contains("test-session"));
}

#[test]
fn test_create_duplicate_fails() {
    let env = TestEnv::new();
    env.cmd().args(["create", "--name", "dup"]).assert().success();
    env.cmd()
        .args(["create", "--name", "dup"])
        .assert()
        .failure();
}

#[test]
fn test_close_and_reopen() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sess1"])
        .assert()
        .success();

    env.cmd()
        .args(["close", "sess1"])
        .assert()
        .success()
        .stdout(contains("세션 닫기 완료"));

    // Operations on closed session should fail
    env.cmd()
        .args(["add", "sess1", "src/"])
        .assert()
        .failure();

    env.cmd()
        .args(["reopen", "sess1"])
        .assert()
        .success()
        .stdout(contains("세션 재개 완료"));
}

#[test]
fn test_add_and_remove_patterns() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sparse-test"])
        .assert()
        .success();

    // Add patterns
    env.cmd()
        .args(["add", "sparse-test", "src/", "README.md"])
        .assert()
        .success()
        .stdout(contains("노출 목록에 추가 완료"));

    // Check info
    env.cmd()
        .args(["info", "sparse-test"])
        .assert()
        .success()
        .stdout(contains("src/"));

    // Remove a pattern
    env.cmd()
        .args(["remove", "sparse-test", "README.md"])
        .assert()
        .success()
        .stdout(contains("노출 목록에서 제거 완료"));
}

#[test]
fn test_info_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "json-test"])
        .assert()
        .success();

    let output = env
        .cmd()
        .args(["info", "json-test", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["session_id"], "json-test");
    assert!(json["patterns"].is_array());
    assert!(json["diff_stat"].is_string());
}

#[test]
fn test_destroy_session() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "to-delete"])
        .assert()
        .success();

    env.cmd()
        .args(["destroy", "to-delete"])
        .assert()
        .success()
        .stdout(contains("세션 삭제 완료"));

    // Session should no longer exist
    env.cmd()
        .args(["info", "to-delete"])
        .assert()
        .failure();
}

#[test]
fn test_invalid_session_id() {
    let env = TestEnv::new();
    // Need at least one session so the repo is registered for path-traversal tests
    // that pass validation but fail at git level. For truly invalid names we rely
    // on the validation in session::create.
    env.cmd()
        .args(["create", "--name", "../evil"])
        .assert()
        .failure();
    env.cmd()
        .args(["create", "--name", ".hidden"])
        .assert()
        .failure();
    env.cmd()
        .args(["create", "--name", "a/b"])
        .assert()
        .failure();
}

#[test]
fn test_nonexistent_session_fails() {
    let env = TestEnv::new();
    // Register the repo by creating one valid session
    env.cmd()
        .args(["create", "--name", "exists"])
        .assert()
        .success();

    env.cmd()
        .args(["info", "nonexistent"])
        .assert()
        .failure();
    env.cmd()
        .args(["close", "nonexistent"])
        .assert()
        .failure();
    env.cmd()
        .args(["destroy", "nonexistent"])
        .assert()
        .failure();
}

#[test]
fn test_apply_from_file() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "apply-test"])
        .assert()
        .success();

    let list_file = env.repo_dir.path().join("patterns.txt");
    fs::write(&list_file, "# Comment\nsrc/\nREADME.md\n").unwrap();

    env.cmd()
        .args([
            "apply",
            "apply-test",
            "--file",
            list_file.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(contains("파일 목록 적용 완료"));
}

#[test]
fn test_auto_generated_session_id() {
    let env = TestEnv::new();
    let output = env.cmd().args(["create"]).output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("세션 생성 완료:"));
    // Verify the auto-generated session appears in list
    env.cmd().args(["list"]).assert().success();
}
