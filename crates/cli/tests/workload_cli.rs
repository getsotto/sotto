use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tempfile::{tempdir, TempDir};

const PROJECT_ID: &str = "11111111-1111-1111-1111-111111111111";
const REPOSITORY_ID: &str = "42";
const OWNER_ID: &str = "23";
const WORKFLOW_REF: &str = "owner/repo/.github/workflows/eval.yml@refs/heads/main";
const AUDIENCE: &str = "sotto:ci:evaluation";

fn project_fixture() -> (TempDir, PathBuf, PathBuf) {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("sotto.toml"),
        format!("project_id = \"{PROJECT_ID}\"\nproject = \"workload fixture\"\nenvironment = \"dev\"\n"),
    )
    .unwrap();
    std::fs::create_dir_all(&data).unwrap();
    (temp, project, data)
}

fn verify(project: &Path, data: &Path, workflow_ref: &str, input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args([
            "workload",
            "verify",
            "--repository-id",
            REPOSITORY_ID,
            "--owner-id",
            OWNER_ID,
            "--workflow-ref",
            workflow_ref,
            "--audience",
            AUDIENCE,
        ])
        .current_dir(project)
        .env("SOTTO_DATA_DIR", data)
        .env("CI", "true")
        .env_remove("SOTTO_TOKEN")
        .env_remove("SOTTO_PASSWORD")
        .env_remove("SOTTO_SECRET_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Err(error) = child.stdin.take().unwrap().write_all(input) {
        // An invalid policy can close the pipe before reading the assertion.
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }
    child.wait_with_output().unwrap()
}

fn assert_rejected(output: Output, input: &[u8]) {
    assert!(
        !output.status.success(),
        "invalid workload input was accepted"
    );
    assert!(
        output.stdout.is_empty(),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        !output
            .stderr
            .windows(input.len())
            .any(|window| window == input),
        "stdin token was echoed to stderr"
    );
}

#[test]
fn verify_rejects_invalid_and_oversized_stdin_without_echoing_it() {
    let (_temp, project, data) = project_fixture();
    // Compact JWT-shaped synthetic bytes; deliberately not a real or signed token.
    let compact_jwt = b"eyJhbGciOiJub25lIn0.eyJzdWIiOiJzeW50aGV0aWMifQ.c3ludGhldGlj\n";
    assert_rejected(
        verify(&project, &data, WORKFLOW_REF, compact_jwt),
        compact_jwt,
    );

    assert!(
        std::fs::read_dir(&data).unwrap().next().is_none(),
        "unverified input opened the approval database"
    );
    let invalid = b"not-a-jwt\n";
    assert_rejected(verify(&project, &data, WORKFLOW_REF, invalid), invalid);

    let oversized = vec![b'x'; 16_385];
    assert_rejected(
        verify(&project, &data, WORKFLOW_REF, &oversized),
        &oversized,
    );
}

#[test]
fn verify_rejects_tag_workflow_policy_without_token_output() {
    let (_temp, project, data) = project_fixture();
    let tag_ref = "owner/repo/.github/workflows/eval.yml@refs/tags/v1.0.0";
    let compact_jwt = b"eyJhbGciOiJub25lIn0.eyJzdWIiOiJzeW50aGV0aWMifQ.c3ludGhldGlj\n";
    assert_rejected(verify(&project, &data, tag_ref, compact_jwt), compact_jwt);
}
