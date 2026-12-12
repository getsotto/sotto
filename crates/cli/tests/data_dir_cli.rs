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

/// Runs from a fresh directory that is not a Sotto project, so a hidden project requirement
/// cannot be satisfied by wherever the test harness happens to run.
fn run_with_data_dir(data_dir: &Path, args: &[&str]) -> Output {
    let cwd = tempfile::tempdir().unwrap();
    sotto()
        .current_dir(cwd.path())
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

#[cfg(unix)]
#[test]
fn prints_non_utf8_override_bytes_unchanged() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let parent = tempfile::tempdir().unwrap();
    let mut bytes = parent.path().as_os_str().as_bytes().to_vec();
    bytes.extend_from_slice(b"/caf\xe9");
    let data_dir = OsStr::from_bytes(&bytes);

    let out = run_with_data_dir(Path::new(data_dir), &["data-dir"]);

    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let mut expected = bytes;
    expected.push(b'\n');
    assert_eq!(out.stdout, expected);
}

#[test]
fn matches_the_library_resolver() {
    // Inherit this process's environment so the binary and the in-process resolver see the same
    // inputs, whether or not `SOTTO_DATA_DIR` is set.
    let cwd = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .current_dir(cwd.path())
        .arg("data-dir")
        .output()
        .expect("run sotto");

    match sotto_cli::paths::data_dir() {
        Ok(expected) => {
            assert!(out.status.success(), "stderr: {}", stderr(&out));
            assert_eq!(stdout(&out), format!("{}\n", expected.display()));
        }
        Err(error) => {
            assert!(!out.status.success());
            assert!(out.stdout.is_empty(), "stdout: {}", stdout(&out));
            assert_eq!(stderr(&out), format!("error: {error}\n"));
        }
    }
}

#[test]
fn empty_override_fails_with_a_diagnostic() {
    let cwd = tempfile::tempdir().unwrap();
    let out = sotto()
        .current_dir(cwd.path())
        .arg("data-dir")
        .env("SOTTO_DATA_DIR", "")
        .output()
        .expect("run sotto");

    assert_eq!(out.status.code(), Some(1));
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
