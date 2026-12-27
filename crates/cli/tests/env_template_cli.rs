use std::process::Command;

#[test]
fn rejects_an_explicit_empty_prefix_before_opening_the_store() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("sotto-data");

    for args in [&["--prefix", ""][..], &["--prefix="][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
            .current_dir(scratch.path())
            .env("SOTTO_DATA_DIR", &data)
            .env_remove("SOTTO_TOKEN")
            .args(["env", "template"])
            .args(args)
            .output()
            .expect("run sotto env template");

        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("--prefix"),
            "{output:?}"
        );
        assert!(
            !data.exists(),
            "argument parsing created the data directory"
        );
    }
}
