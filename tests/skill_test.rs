//! sparsehive skill 문서에 기술된 워크플로우가 실제 CLI 동작과 일치하는지 검증한다.
//!
//! skill 문서(skills/sparsehive.md)에서 안내하는 모든 명령 패턴을
//! 실제로 실행하여 JSON 파싱 가능성, 필드 존재, 에러 코드를 확인한다.

use assert_cmd::Command;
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

        process::Command::new("git")
            .args(["init"])
            .current_dir(repo_dir.path())
            .output()
            .unwrap();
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

    fn session_dir(&self, session_id: &str) -> std::path::PathBuf {
        let output = self
            .cmd()
            .args(["info", session_id, "--json"])
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        std::path::PathBuf::from(json["session_dir"].as_str().unwrap())
    }

    /// 세션 디렉터리를 cwd로 사용하는 커맨드
    fn cmd_in_session(&self, session_id: &str) -> Command {
        let session_dir = self.session_dir(session_id);
        let mut cmd = Command::cargo_bin("sparsehive").unwrap();
        cmd.current_dir(session_dir);
        cmd.env("XDG_DATA_HOME", self.data_dir.path());
        cmd
    }
}

// ---------------------------------------------------------------------------
// Skill: start — create --json 응답 스키마 검증
// ---------------------------------------------------------------------------

#[test]
fn skill_start_create_json() {
    let env = TestEnv::new();
    let output = env
        .cmd()
        .args(["create", "--name", "sk-start", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["session_id"].is_string());
    assert!(json["session_dir"].is_string());
    assert_eq!(json["session_id"].as_str().unwrap(), "sk-start");
}

#[test]
fn skill_start_create_with_files_json() {
    let env = TestEnv::new();
    let output = env
        .cmd()
        .args([
            "create",
            "--name",
            "sk-files",
            "--files",
            "src/main.rs,README.md",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["session_id"].as_str().unwrap(), "sk-files");

    // --files로 추가된 파일이 실제로 세션에 존재하는지 확인
    let session_dir = env.session_dir("sk-files");
    assert!(session_dir.join("src/main.rs").exists());
    assert!(session_dir.join("README.md").exists());
}

// ---------------------------------------------------------------------------
// Skill: add / remove — JSON 응답 + 세션 디렉터리 자동 인식
// ---------------------------------------------------------------------------

#[test]
fn skill_add_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-add"])
        .assert()
        .success();

    let output = env
        .cmd()
        .args(["add", "--session-id", "sk-add", "src/", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["added"].is_array());
    let added = json["added"].as_array().unwrap();
    assert!(added.iter().any(|v| v.as_str() == Some("src/")));
}

#[test]
fn skill_add_auto_detect_session() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-auto"])
        .assert()
        .success();

    // 세션 디렉터리 안에서 --session-id 없이 add
    let output = env
        .cmd_in_session("sk-auto")
        .args(["add", "src/main.rs", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["added"].is_array());
}

#[test]
fn skill_remove_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-rm"])
        .assert()
        .success();
    env.cmd()
        .args(["add", "--session-id", "sk-rm", "src/", "README.md", "--json"])
        .assert()
        .success();

    let output = env
        .cmd_in_session("sk-rm")
        .args(["remove", "README.md", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["removed"].is_array());
}

// ---------------------------------------------------------------------------
// Skill: status — JSON 응답 필드 검증
// ---------------------------------------------------------------------------

#[test]
fn skill_status_json_fields() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-status"])
        .assert()
        .success();
    env.cmd()
        .args(["add", "--session-id", "sk-status", "src/", "--json"])
        .assert()
        .success();

    let output = env
        .cmd_in_session("sk-status")
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    // skill 문서에 명시된 필드 전부 존재하는지 확인
    assert!(json["session_id"].is_string());
    assert!(json["status"].is_string());
    assert!(json["files_exposed"].is_number());
    assert!(json["copies"].is_number());
    assert!(!json["uncommitted_changes"].is_null());
    assert!(json["ahead_of_base"].is_number());
    assert!(json["behind_base"].is_number());
    assert!(json["session_dir"].is_string());
}

// ---------------------------------------------------------------------------
// Skill: list / info / diff — JSON 파싱 가능 확인
// ---------------------------------------------------------------------------

#[test]
fn skill_list_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-list"])
        .assert()
        .success();

    let output = env.cmd().args(["list", "--json"]).output().unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json.is_array());
    let arr = json.as_array().unwrap();
    assert!(!arr.is_empty());
    assert!(arr[0]["session_id"].is_string());
}

#[test]
fn skill_info_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-info"])
        .assert()
        .success();

    let output = env
        .cmd_in_session("sk-info")
        .args(["info", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["session_id"].as_str().unwrap(), "sk-info");
}

#[test]
fn skill_diff_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-diff"])
        .assert()
        .success();

    let output = env
        .cmd_in_session("sk-diff")
        .args(["diff", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["session_id"].is_string());
}

// ---------------------------------------------------------------------------
// Skill: export / import — 라운드트립 검증
// ---------------------------------------------------------------------------

#[test]
fn skill_export_import_roundtrip() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-export"])
        .assert()
        .success();
    env.cmd()
        .args(["add", "--session-id", "sk-export", "src/", "README.md", "--json"])
        .assert()
        .success();

    // export
    let output = env
        .cmd_in_session("sk-export")
        .args(["export", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["patterns"].is_array());

    // export 결과를 파일로 저장 후 새 세션에 import
    let patterns: Vec<&str> = json["patterns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let pattern_file = env.repo_dir.path().join("exported.txt");
    fs::write(&pattern_file, patterns.join("\n")).unwrap();

    env.cmd()
        .args(["create", "--name", "sk-import"])
        .assert()
        .success();

    let output = env
        .cmd()
        .args([
            "import",
            "sk-import",
            "--file",
            pattern_file.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["total"].is_number());
}

// ---------------------------------------------------------------------------
// Skill: end — destroy / close JSON 검증
// ---------------------------------------------------------------------------

#[test]
fn skill_end_destroy_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-destroy"])
        .assert()
        .success();

    let output = env
        .cmd()
        .args(["destroy", "sk-destroy", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["session_id"].as_str().unwrap(), "sk-destroy");
    assert_eq!(json["destroyed"].as_bool().unwrap(), true);
}

#[test]
fn skill_end_close_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-close"])
        .assert()
        .success();

    let output = env
        .cmd()
        .args(["close", "sk-close", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["session_id"].as_str().unwrap(), "sk-close");
    assert_eq!(json["status"].as_str().unwrap(), "closed");
}

// ---------------------------------------------------------------------------
// Skill: sync / update --yes --json
// ---------------------------------------------------------------------------

#[test]
fn skill_sync_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-sync"])
        .assert()
        .success();
    env.cmd()
        .args(["add", "--session-id", "sk-sync", "src/main.rs", "--json"])
        .assert()
        .success();

    let session_dir = env.session_dir("sk-sync");

    // 세션에서 파일 수정 + 커밋
    fs::write(
        session_dir.join("src/main.rs"),
        "fn main() { println!(\"synced\"); }\n",
    )
    .unwrap();
    process::Command::new("git")
        .args(["add", "src/main.rs"])
        .current_dir(&session_dir)
        .output()
        .unwrap();
    process::Command::new("git")
        .args(["commit", "-m", "session change"])
        .current_dir(&session_dir)
        .output()
        .unwrap();

    // skill 문서대로: sync --strategy merge --yes --json
    let output = env
        .cmd_in_session("sk-sync")
        .args(["sync", "--strategy", "merge", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["result"].is_string());
    assert!(json["strategy"].is_string());
}

#[test]
fn skill_update_json() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-update"])
        .assert()
        .success();
    env.cmd()
        .args(["add", "--session-id", "sk-update", "src/main.rs", "--json"])
        .assert()
        .success();

    // 원본에서 새 커밋 생성 (세션보다 ahead)
    fs::write(
        env.repo_dir.path().join("src/main.rs"),
        "fn main() { println!(\"updated\"); }\n",
    )
    .unwrap();
    process::Command::new("git")
        .args(["add", "src/main.rs"])
        .current_dir(env.repo_dir.path())
        .output()
        .unwrap();
    process::Command::new("git")
        .args(["commit", "-m", "repo update"])
        .current_dir(env.repo_dir.path())
        .output()
        .unwrap();

    // skill 문서대로: update --strategy merge --yes --json
    let output = env
        .cmd_in_session("sk-update")
        .args(["update", "--strategy", "merge", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["result"].is_string());
    assert!(json["strategy"].is_string());
}

// ---------------------------------------------------------------------------
// Skill: workflow — 전체 라이프사이클 E2E
// ---------------------------------------------------------------------------

#[test]
fn skill_workflow_full_lifecycle() {
    let env = TestEnv::new();

    // 1. create --json
    let output = env
        .cmd()
        .args(["create", "--name", "sk-e2e", "--files", "src/main.rs", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let session_dir_str = json["session_dir"].as_str().unwrap();
    let session_dir = std::path::PathBuf::from(session_dir_str);

    // 2. 세션 디렉터리에서 파일 존재 확인
    assert!(session_dir.join("src/main.rs").exists());

    // 3. 세션 디렉터리에서 status --json
    let output = env
        .cmd_in_session("sk-e2e")
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(status["session_id"].as_str().unwrap(), "sk-e2e");
    assert_eq!(status["status"].as_str().unwrap(), "active");

    // 4. 파일 수정 + 커밋
    fs::write(
        session_dir.join("src/main.rs"),
        "fn main() { println!(\"e2e\"); }\n",
    )
    .unwrap();
    process::Command::new("git")
        .args(["add", "src/main.rs"])
        .current_dir(&session_dir)
        .output()
        .unwrap();
    process::Command::new("git")
        .args(["commit", "-m", "e2e change"])
        .current_dir(&session_dir)
        .output()
        .unwrap();

    // 5. sync --yes --json
    let output = env
        .cmd_in_session("sk-e2e")
        .args(["sync", "--strategy", "merge", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());

    // 6. destroy --json
    let output = env
        .cmd()
        .args(["destroy", "sk-e2e", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["destroyed"].as_bool().unwrap(), true);

    // 7. 삭제 후 info 실패
    env.cmd().args(["info", "sk-e2e"]).assert().failure();
}

// ---------------------------------------------------------------------------
// Skill: 에러 코드 검증
// ---------------------------------------------------------------------------

#[test]
fn skill_error_session_not_found() {
    let env = TestEnv::new();
    env.cmd()
        .args(["create", "--name", "sk-err"])
        .assert()
        .success();

    let output = env
        .cmd()
        .args(["info", "nonexistent", "--json"])
        .output()
        .unwrap();
    // exit code 4 = SessionNotFound
    assert!(!output.status.success());
}

#[test]
fn skill_error_session_id_leading_dash() {
    let env = TestEnv::new();
    let output = env
        .cmd()
        .args(["create", "--name", "-evil"])
        .output()
        .unwrap();
    assert!(!output.status.success());
}

// ---------------------------------------------------------------------------
// Skill 문서 자체 검증
// ---------------------------------------------------------------------------

#[test]
fn skill_file_has_valid_frontmatter() {
    let content = fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/sparsehive.md"),
    )
    .unwrap();

    // YAML frontmatter 존재 확인
    assert!(content.starts_with("---\n"));
    let end = content[4..].find("\n---\n").expect("frontmatter 종료 마커 없음");
    let frontmatter = &content[4..4 + end];

    // 필수 필드 존재 확인
    assert!(frontmatter.contains("name:"));
    assert!(frontmatter.contains("description:"));
    assert!(frontmatter.contains("triggers:"));
}

#[test]
fn skill_file_documents_all_json_commands() {
    let content = fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/sparsehive.md"),
    )
    .unwrap();

    // skill 문서가 모든 주요 명령의 --json 사용법을 포함하는지 확인
    let expected_commands = [
        "create",
        "list --json",
        "info --json",
        "status --json",
        "add",
        "remove",
        "import",
        "export --json",
        "sync",
        "update",
        "destroy --json",
        "close --json",
        "diff --json",
    ];
    for cmd in &expected_commands {
        assert!(
            content.contains(cmd),
            "skill 문서에 '{}' 명령이 누락됨",
            cmd
        );
    }
}
