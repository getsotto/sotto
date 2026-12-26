use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn write_project(path: &Path, environment: &str) {
    fs::create_dir_all(path).unwrap();
    fs::write(
        path.join("sotto.toml"),
        format!(
            "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"{environment}\"\n"
        ),
    )
    .unwrap();
}

fn current(cwd: &Path, data_dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sotto"))
        .current_dir(cwd)
        .env("SOTTO_DATA_DIR", data_dir)
        .args(["env", "current"])
        .args(args)
        .output()
        .unwrap()
}

fn assert_current(output: Output, expected: &[u8]) {
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, expected);
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn prints_the_nearest_projects_effective_environment_without_creating_state() {
    let temp = tempfile::tempdir().unwrap();
    let outer = temp.path().join("outer");
    let inner = outer.join("inner");
    let cwd = inner.join("src");
    let data = temp.path().join("data");

    write_project(&outer, "production");
    write_project(&inner, "dev");
    fs::create_dir(&cwd).unwrap();

    let config_path = inner.join("sotto.toml");
    let original_config = fs::read(&config_path).unwrap();
    assert_current(current(&cwd, &data, &[]), b"dev\n");
    assert_current(current(&cwd, &data, &["--env", "staging"]), b"staging\n");
    assert_eq!(fs::read(&config_path).unwrap(), original_config);
    assert_current(current(&cwd, &data, &[]), b"dev\n");
    assert!(!data.exists());
}

#[test]
fn prints_the_environment_when_the_store_cannot_be_opened() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("data");
    write_project(&project, "dev");

    fs::create_dir(&data).unwrap();
    let store = data.join("store.db");
    fs::create_dir(&store).unwrap();

    assert_current(current(&project, &data, &[]), b"dev\n");
    assert_eq!(fs::read_dir(&data).unwrap().count(), 1);
    assert!(store.is_dir());
}

#[test]
fn prints_a_newline_for_an_empty_environment() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("data");
    write_project(temp.path(), "");

    assert_current(current(temp.path(), &data, &[]), b"\n");
    assert!(!data.exists());
}

#[test]
fn requires_a_project_even_with_an_environment_override() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("data");

    for args in [&[][..], &["--env", "staging"]] {
        let output = current(temp.path(), &data, args);
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("no sotto.toml found"),
            "{output:?}"
        );
    }
    assert!(!data.exists());
}
