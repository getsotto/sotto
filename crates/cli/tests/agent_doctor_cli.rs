use std::fs;
use std::process::Command;

use tempfile::tempdir;

#[test]
fn doctor_checks_the_project_and_manifest_without_initialising_local_state() {
    let scratch = tempdir().unwrap();
    let root = scratch.path();
    let child = root.join("child");
    let data = root.join("unused-data");
    fs::create_dir(&child).unwrap();

    let doctor = || {
        Command::new(env!("CARGO_BIN_EXE_sotto"))
            .args(["agent", "doctor"])
            .current_dir(&child)
            .env("SOTTO_DATA_DIR", &data)
            .output()
            .unwrap()
    };

    let missing_project = doctor();
    assert!(!missing_project.status.success());
    assert!(missing_project.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing_project.stderr).contains("run `sotto init`"));

    fs::write(
        root.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    let missing_manifest = doctor();
    assert!(!missing_manifest.status.success());
    assert!(missing_manifest.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing_manifest.stderr).contains("create this file"));

    let manifest = root.join("sotto.tasks.toml");
    fs::write(&manifest, "version = malformed-canary").unwrap();
    let invalid_manifest = doctor();
    assert!(!invalid_manifest.status.success());
    assert!(invalid_manifest.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&invalid_manifest.stderr);
    assert!(stderr.contains("invalid sotto.tasks.toml"), "{stderr}");
    assert!(!stderr.contains("canary"), "{stderr}");

    fs::write(
        &manifest,
        "version = 1\n[[task]]\nname = \"test\"\ndescription = \"Example task\"\nexecutable = \"./no-such-executable\"\nenvironments = [\"dev\"]\n",
    )
    .unwrap();
    let valid = doctor();
    assert!(valid.status.success(), "{:?}", valid.stderr);
    assert!(valid.stderr.is_empty());
    assert!(String::from_utf8_lossy(&valid.stdout)
        .contains("Valid project configuration and task manifest"));
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
    assert_eq!(fs::read_dir(&child).unwrap().count(), 0);
}
