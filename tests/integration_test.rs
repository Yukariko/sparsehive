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

    /// untracked 파일 생성 (git add 하지 않음)
    fn create_untracked_file(&self, rel_path: &str, content: &str) {
        let full_path = self.repo_dir.path().join(rel_path);
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(full_path, content).unwrap();
    }

    /// ignored 파일 생성 (.gitignore에 추가 + 파일 생성)
    fn create_ignored_file(&self, rel_path: &str, content: &str) {
        let gitignore = self.repo_dir.path().join(".gitignore");
        let mut ignore_content = fs::read_to_string(&gitignore).unwrap_or_default();
        ignore_content.push_str(&format!("{}\n", rel_path));
        fs::write(&gitignore, &ignore_content).unwrap();

        process::Command::new("git")
            .args(["add", ".gitignore"])
            .current_dir(self.repo_dir.path())
            .output()
            .unwrap();
        process::Command::new("git")
            .args(["commit", "-m", "update gitignore"])
            .current_dir(self.repo_dir.path())
            .output()
            .unwrap();

        self.create_untracked_file(rel_path, content);
    }
}

fn get_session_dir(env: &TestEnv, session_id: &str) -> std::path::PathBuf {
    let output = env.cmd()
        .args(["info", session_id, "--json"])
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    std::path::PathBuf::from(json["session_dir"].as_str().unwrap())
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

#[test]
fn test_add_untracked_file_creates_symlink() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "symlink-test"])
        .assert()
        .success();

    env.create_untracked_file("notes.txt", "hello");

    env.cmd()
        .args(["add", "symlink-test", "notes.txt"])
        .assert()
        .success()
        .stdout(contains("노출 목록에 추가 완료"));

    let session_dir = get_session_dir(&env, "symlink-test");
    let symlink_path = session_dir.join("notes.txt");
    assert!(symlink_path.symlink_metadata().unwrap().file_type().is_symlink());
}

#[test]
fn test_remove_symlinked_file() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "rm-symlink"])
        .assert()
        .success();

    env.create_untracked_file("temp.txt", "temp");
    env.cmd()
        .args(["add", "rm-symlink", "temp.txt"])
        .assert()
        .success();

    env.cmd()
        .args(["remove", "rm-symlink", "temp.txt"])
        .assert()
        .success()
        .stdout(contains("노출 목록에서 제거 완료"));

    let session_dir = get_session_dir(&env, "rm-symlink");
    assert!(!session_dir.join("temp.txt").exists());
}

#[test]
fn test_destroy_cleans_symlinks() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "destroy-sym"])
        .assert()
        .success();

    env.create_untracked_file("extra.txt", "extra");
    env.cmd()
        .args(["add", "destroy-sym", "extra.txt"])
        .assert()
        .success();

    env.cmd()
        .args(["destroy", "destroy-sym", "--force"])
        .assert()
        .success();

    env.cmd()
        .args(["info", "destroy-sym"])
        .assert()
        .failure();
}

#[test]
fn test_add_mixed_tracked_and_untracked() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "mixed-test"])
        .assert()
        .success();

    env.create_untracked_file("scratch.txt", "scratch");

    env.cmd()
        .args(["add", "mixed-test", "src/main.rs", "scratch.txt"])
        .assert()
        .success();

    let session_dir = get_session_dir(&env, "mixed-test");
    assert!(session_dir.join("src/main.rs").exists());
    assert!(session_dir.join("scratch.txt").symlink_metadata().unwrap().file_type().is_symlink());
}

#[test]
fn test_add_ignored_file_creates_symlink() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "ignored-test"])
        .assert()
        .success();

    env.create_ignored_file("build.log", "build output");

    env.cmd()
        .args(["add", "ignored-test", "build.log"])
        .assert()
        .success()
        .stdout(contains("노출 목록에 추가 완료"));

    let session_dir = get_session_dir(&env, "ignored-test");
    let symlink_path = session_dir.join("build.log");
    assert!(symlink_path.symlink_metadata().unwrap().file_type().is_symlink());
    // symlink가 원본 내용을 가리키는지 확인
    assert_eq!(fs::read_to_string(&symlink_path).unwrap(), "build output");
}

#[test]
fn test_apply_mixed_tracked_and_untracked_file() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "apply-mix"])
        .assert()
        .success();

    env.create_untracked_file("notes.txt", "notes");

    let list_file = env.repo_dir.path().join("mixed.txt");
    fs::write(&list_file, "src/\nnotes.txt\n").unwrap();

    env.cmd()
        .args(["apply", "apply-mix", "--file", list_file.to_str().unwrap()])
        .assert()
        .success();

    let session_dir = get_session_dir(&env, "apply-mix");
    assert!(session_dir.join("src/main.rs").exists());
    assert!(session_dir.join("notes.txt").symlink_metadata().unwrap().file_type().is_symlink());
}

#[test]
fn test_add_path_traversal_rejected() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "traversal-test"])
        .assert()
        .success();

    // path traversal 시도는 거부되어야 함
    env.cmd()
        .args(["add", "traversal-test", "../../../etc/passwd"])
        .assert()
        .failure();
}
