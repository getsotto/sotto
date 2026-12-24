use std::fs;
use std::process::{Command, Output};

use tempfile::tempdir;

fn task(name: &str, args: &str, approval: &str) -> String {
    format!(
        r#"
[[task]]
name = "{name}"
description = "Synthetic task for manifest comparison"
executable = "synthetic-task-executable"
args = [{args}]
environments = ["dev"]

[task.permissions]
secrets = ["SYNTHETIC_SECRET_NAME"]
approval = "{approval}"
"#
    )
}

fn task_diff(before: Option<&str>, after: Option<&str>) -> Output {
    let temp = tempdir().unwrap();
    let data = temp.path().join("sotto-data");
    let home = temp.path().join("home");
    fs::create_dir(&home).unwrap();
    for (name, contents) in [("before.toml", before), ("after.toml", after)] {
        if let Some(contents) = contents {
            fs::write(temp.path().join(name), contents).unwrap();
        }
    }

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "diff", "before.toml", "after.toml"])
        .current_dir(temp.path())
        .env_clear()
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("APPDATA", &home)
        .env("LOCALAPPDATA", &home)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(!data.exists(), "task diff created Sotto state");
    assert!(
        fs::read_dir(home).unwrap().next().is_none(),
        "task diff wrote to the isolated home"
    );
    assert!(
        !temp.path().join("task-executed").exists(),
        "task diff executed a declared task"
    );
    for (name, contents) in [("before.toml", before), ("after.toml", after)] {
        let path = temp.path().join(name);
        if let Some(contents) = contents {
            assert_eq!(fs::read_to_string(path).unwrap(), contents);
        } else {
            assert!(!path.exists());
        }
    }
    output
}

fn assert_diff(before: &str, after: &str, expected: &[&str]) {
    let output = task_diff(Some(before), Some(after));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().collect::<Vec<_>>(), expected);
}

#[test]
fn task_diff_reports_sorted_names_and_field_paths_without_values() {
    let ordered_args = r#""synthetic-first", "synthetic-second""#;
    let swapped_args = r#""synthetic-second", "synthetic-first""#;
    let before = format!(
        "version = 2\n{}{}{}{}{}",
        task("result", "", "once"),
        task("removed", "", "once"),
        task("combined", ordered_args, "persistent"),
        task("approval", "", "persistent"),
        task("args", ordered_args, "once"),
    );
    let after = format!(
        "version = 2\n{}{}{}{}{}\n[task.result]\nformat = 'test-summary'\n",
        task("combined", swapped_args, "once"),
        task("args", swapped_args, "once"),
        task("approval", "", "once"),
        task("added", "", "once"),
        task("result", "", "once"),
    );

    assert_diff(
        &before,
        &after,
        &[
            "added: added",
            "changed: approval (permissions.approval)",
            "changed: args (args)",
            "changed: combined (args, permissions.approval)",
            "removed: removed",
            "changed: result (result.format)",
        ],
    );
}

#[test]
fn task_diff_ignores_reordered_declarations_and_comments() {
    let build = task("build", r#""synthetic-argument""#, "once");
    let review = task("review", "", "persistent");
    let before = format!("version = 2\n# Original manifest\n{build}{review}");
    let after = format!("version = 2\n# Review first\n{review}# Build next\n{build}");

    assert_diff(&before, &after, &["No task changes."]);
}

#[test]
fn task_diff_rejects_invalid_input_on_either_side_without_stdout() {
    let declaration = task("review", "", "once");
    let valid = format!("version = 2\n{declaration}");
    let duplicate = format!("{valid}{declaration}");

    for invalid in [None, Some("version = ["), Some(duplicate.as_str())] {
        for (before, after, offending_file) in [
            (invalid, Some(valid.as_str()), "before.toml"),
            (Some(valid.as_str()), invalid, "after.toml"),
        ] {
            let output = task_diff(before, after);
            assert!(!output.status.success(), "{offending_file}");
            assert!(output.stdout.is_empty(), "{offending_file}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains(offending_file), "{stderr}");
        }
    }
}

#[cfg(unix)]
#[test]
fn task_diff_does_not_execute_declared_tasks() {
    let before = r#"version = 1

[[task]]
name = "marker"
description = "Write a marker if launched"
executable = "/bin/sh"
args = ["-c", ": > task-executed"]
environments = ["dev"]
"#;
    let after = before.replace("Write a marker if launched", "Use a different description");

    assert_diff(before, &after, &["changed: marker (description)"]);
}
