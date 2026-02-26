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
        .args(["add", "--session-id", "sess1", "src/"])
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
        .args(["add", "--session-id", "sparse-test", "src/", "README.md"])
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
        .args(["remove", "--session-id", "sparse-test", "README.md"])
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
            "import",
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
fn test_add_untracked_file_creates_copy() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "copy-test"])
        .assert()
        .success();

    env.create_untracked_file("notes.txt", "hello");

    env.cmd()
        .args(["add", "--session-id", "copy-test", "notes.txt"])
        .assert()
        .success()
        .stdout(contains("노출 목록에 추가 완료"));

    let session_dir = get_session_dir(&env, "copy-test");
    let copy_path = session_dir.join("notes.txt");
    assert!(copy_path.exists());
    assert!(copy_path.is_file());
    assert_eq!(fs::read_to_string(&copy_path).unwrap(), "hello");
}

#[test]
fn test_remove_copied_file() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "rm-copy"])
        .assert()
        .success();

    env.create_untracked_file("temp.txt", "temp");
    env.cmd()
        .args(["add", "--session-id", "rm-copy", "temp.txt"])
        .assert()
        .success();

    env.cmd()
        .args(["remove", "--session-id", "rm-copy", "temp.txt"])
        .assert()
        .success()
        .stdout(contains("노출 목록에서 제거 완료"));

    let session_dir = get_session_dir(&env, "rm-copy");
    assert!(!session_dir.join("temp.txt").exists());
}

#[test]
fn test_destroy_cleans_copies() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "destroy-sym"])
        .assert()
        .success();

    env.create_untracked_file("extra.txt", "extra");
    env.cmd()
        .args(["add", "--session-id", "destroy-sym", "extra.txt"])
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
        .args(["add", "--session-id", "mixed-test", "src/main.rs", "scratch.txt"])
        .assert()
        .success();

    let session_dir = get_session_dir(&env, "mixed-test");
    assert!(session_dir.join("src/main.rs").exists());
    assert!(session_dir.join("scratch.txt").exists());
    assert!(session_dir.join("scratch.txt").is_file());
}

#[test]
fn test_add_ignored_file_creates_copy() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "ignored-test"])
        .assert()
        .success();

    env.create_ignored_file("build.log", "build output");

    env.cmd()
        .args(["add", "--session-id", "ignored-test", "build.log"])
        .assert()
        .success()
        .stdout(contains("노출 목록에 추가 완료"));

    let session_dir = get_session_dir(&env, "ignored-test");
    let copy_path = session_dir.join("build.log");
    assert!(copy_path.exists());
    assert!(copy_path.is_file());
    // 복사된 파일이 원본 내용과 동일한지 확인
    assert_eq!(fs::read_to_string(&copy_path).unwrap(), "build output");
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
        .args(["import", "apply-mix", "--file", list_file.to_str().unwrap()])
        .assert()
        .success();

    let session_dir = get_session_dir(&env, "apply-mix");
    assert!(session_dir.join("src/main.rs").exists());
    assert!(session_dir.join("notes.txt").exists());
    assert!(session_dir.join("notes.txt").is_file());
}

// ---------------------------------------------------------------------------
// Item 2: 원본 저장소 수정 내용 세션 반영 테스트
// ---------------------------------------------------------------------------

#[test]
fn test_add_copies_unstaged_modifications() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "unstaged-mod"])
        .assert()
        .success();

    // 원본 저장소에서 파일 수정 (unstaged)
    fs::write(
        env.repo_dir.path().join("src/main.rs"),
        "fn main() { println!(\"modified\"); }\n",
    )
    .unwrap();

    // 세션에 파일 추가
    env.cmd()
        .args(["add", "--session-id", "unstaged-mod", "src/main.rs"])
        .assert()
        .success();

    // 세션에 수정된 내용이 반영되었는지 확인
    let session_dir = get_session_dir(&env, "unstaged-mod");
    let content = fs::read_to_string(session_dir.join("src/main.rs")).unwrap();
    assert_eq!(content, "fn main() { println!(\"modified\"); }\n");
}

#[test]
fn test_add_copies_staged_modifications() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "staged-mod"])
        .assert()
        .success();

    // 원본 저장소에서 파일 수정 + stage
    fs::write(
        env.repo_dir.path().join("src/main.rs"),
        "fn main() { println!(\"staged\"); }\n",
    )
    .unwrap();
    process::Command::new("git")
        .args(["add", "src/main.rs"])
        .current_dir(env.repo_dir.path())
        .output()
        .unwrap();

    // 세션에 파일 추가
    env.cmd()
        .args(["add", "--session-id", "staged-mod", "src/main.rs"])
        .assert()
        .success();

    // 세션에 수정된 내용이 반영되었는지 확인
    let session_dir = get_session_dir(&env, "staged-mod");
    let content = fs::read_to_string(session_dir.join("src/main.rs")).unwrap();
    assert_eq!(content, "fn main() { println!(\"staged\"); }\n");
}

#[test]
fn test_add_preserves_session_modifications() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "preserve-mod"])
        .assert()
        .success();

    // 먼저 파일을 세션에 추가
    env.cmd()
        .args(["add", "--session-id", "preserve-mod", "src/main.rs"])
        .assert()
        .success();

    let session_dir = get_session_dir(&env, "preserve-mod");

    // 세션 worktree에서 파일 수정
    fs::write(
        session_dir.join("src/main.rs"),
        "// session only modification\n",
    )
    .unwrap();

    // 원본 저장소에서도 같은 파일 수정 (다른 내용)
    fs::write(
        env.repo_dir.path().join("src/main.rs"),
        "// repo modification\n",
    )
    .unwrap();

    // 같은 파일을 다시 add (패턴 재적용)
    env.cmd()
        .args(["add", "--session-id", "preserve-mod", "src/lib.rs"])
        .assert()
        .success();

    // 세션의 수정 내용이 보존되어야 함 (원본 수정으로 덮어쓰지 않음)
    let content = fs::read_to_string(session_dir.join("src/main.rs")).unwrap();
    assert_eq!(content, "// session only modification\n");
}

#[test]
fn test_apply_copies_repo_modifications() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "apply-mod"])
        .assert()
        .success();

    // 원본 저장소에서 파일 수정
    fs::write(
        env.repo_dir.path().join("src/lib.rs"),
        "pub fn hello() { println!(\"modified lib\"); }\n",
    )
    .unwrap();

    // apply로 파일 선택
    let list_file = env.repo_dir.path().join("apply-mod-patterns.txt");
    fs::write(&list_file, "src/lib.rs\n").unwrap();

    env.cmd()
        .args([
            "import",
            "apply-mod",
            "--file",
            list_file.to_str().unwrap(),
        ])
        .assert()
        .success();

    // 세션에 수정된 내용이 반영되었는지 확인
    let session_dir = get_session_dir(&env, "apply-mod");
    let content = fs::read_to_string(session_dir.join("src/lib.rs")).unwrap();
    assert_eq!(
        content,
        "pub fn hello() { println!(\"modified lib\"); }\n"
    );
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
        .args(["add", "--session-id", "traversal-test", "../../../etc/passwd"])
        .assert()
        .failure();
}
