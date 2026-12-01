//! Behavioural tests for `sotto data-dir`, run through the real binary.
//!
//! The command only resolves a path, so it must work before anything exists on disk: no project,
//! no store and no data directory.

use std::path::Path;
use std::process::{Command, Output};

fn sotto() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sotto"));
    cmd.env_remove("SOTTO_DATA_DIR")
        .env_remove("SOTTO_THEME")
        .env_remove("SOTTO_TOKEN")
        .env_remove("NO_COLOR")
        .env_remove("CI");
    cmd
}

fn run_with_data_dir(data_dir: &Path, args: &[&str]) -> Output {
    sotto()
        .args(args)
        .env("SOTTO_DATA_DIR", data_dir)
        .output()
        .expect("run sotto")
}

fn stdout(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout).unwrap()
}

fn stderr(output: &Output) -> &str {
    std::str::from_utf8(&output.stderr).unwrap()
}

#[test]
fn prints_the_override_on_its_own_line_without_creating_it() {
    let parent = tempfile::tempdir().unwrap();
    let data_dir = parent.path().join("dir with spaces").join("sotto data");

    let out = run_with_data_dir(&data_dir, &["data-dir"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), format!("{}\n", data_dir.display()));
    assert!(out.stderr.is_empty(), "stderr: {}", stderr(&out));
    assert!(
        !data_dir.exists(),
        "looking up the data directory must not create it"
    );
    assert!(
        !parent.path().join("dir with spaces").exists(),
        "looking up the data directory must not create its parents"
    );
}

#[test]
fn matches_the_library_resolver() {
    // Inherit this process's environment so the binary and the in-process resolver see the same
    // inputs, whether or not `SOTTO_DATA_DIR` is set.
    let out = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .arg("data-dir")
        .output()
        .expect("run sotto");

    match sotto_cli::paths::data_dir() {
        Ok(expected) => {
            assert!(out.status.success(), "stderr: {}", stderr(&out));
            assert_eq!(stdout(&out), format!("{}\n", expected.display()));
        }
        Err(_) => assert!(!out.status.success()),
    }
}

#[test]
fn empty_override_fails_with_a_diagnostic() {
    let out = sotto()
        .arg("data-dir")
        .env("SOTTO_DATA_DIR", "")
        .output()
        .expect("run sotto");

    assert!(!out.status.success());
    assert!(out.stdout.is_empty(), "stdout: {}", stdout(&out));
    assert!(
        stderr(&out).contains("SOTTO_DATA_DIR is set but empty"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn help_describes_the_directory() {
    let parent = tempfile::tempdir().unwrap();
    let out = run_with_data_dir(parent.path(), &["data-dir", "--help"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("global config, themes and the local store"),
        "stdout: {}",
        stdout(&out)
    );
}
