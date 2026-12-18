use super::*;

const PERMISSIONS: &str =
    "secrets = [\"SELECTED\"]\ninherit_environment = false\nephemeral_home = true";
const RECORD_PATHS: &str = r#"
    set -eu
    test "$SELECTED" = fixture
    for dir in "$HOME" "$TMPDIR" "$XDG_CONFIG_HOME"; do
        test -n "$dir" && test -d "$dir" && test ! -e "$dir/state" || exit 1
        printf 'state\n' > "$dir/state"
    done
    printf '%s\n' "$HOME" "$TMPDIR" "$XDG_CONFIG_HOME" > "paths-$$"
    /bin/mv "paths-$$" "ready-$$"
"#;

fn recorded_paths(root: &Path) -> Vec<Vec<std::path::PathBuf>> {
    std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("ready-"))
        .map(|entry| {
            std::fs::read_to_string(entry.path())
                .unwrap()
                .lines()
                .map(std::path::PathBuf::from)
                .collect()
        })
        .collect()
}

fn assert_cleaned(paths: &[std::path::PathBuf]) {
    assert_eq!(paths.len(), 3);
    for path in paths {
        assert!(path.is_absolute(), "{path:?}");
        assert!(!path.exists(), "{path:?} survived task completion");
    }
}

#[tokio::test]
async fn ephemeral_paths_are_cleaned_after_exit_and_timeout() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (store, keychain, config, approvals) = fixture(root.path(), data.path());
    let app = App::new(&store, &keychain);
    app.set(&config, "SELECTED", b"fixture").unwrap();

    for (command, status) in [
        ("exit 0", TaskRunStatus::Completed),
        ("exit 7", TaskRunStatus::Failed),
        ("exec /bin/sleep 30", TaskRunStatus::TimedOut),
    ] {
        let script = format!("{RECORD_PATHS}\n{command}");
        write_task(root.path(), &script, Some(3));
        let manifest = root.path().join("sotto.tasks.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        let scoped = text.replacen("version = 1", "version = 2", 1);
        std::fs::write(
            manifest,
            format!("{scoped}\n[task.permissions]\n{PERMISSIONS}\n"),
        )
        .unwrap();
        approve(root.path(), &config, &approvals);
        let (_cancel, rx) = watch::channel(false);
        let result = run_approved_task(&app, &approvals, root.path(), "verify", "dev", rx)
            .unwrap()
            .await
            .unwrap();
        assert_eq!(result.status, status);
        if command == "exit 7" {
            assert_eq!(result.exit_code, Some(7));
        }
        let paths = recorded_paths(root.path());
        assert_eq!(paths.len(), 1);
        assert_cleaned(&paths[0]);
        for entry in std::fs::read_dir(root.path()).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name().to_string_lossy().starts_with("ready-") {
                std::fs::remove_file(entry.path()).unwrap();
            }
        }
    }
}

#[tokio::test]
async fn concurrent_ephemeral_tasks_have_distinct_homes_and_clean_up_on_cancellation() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let (store, keychain, config, approvals) = fixture(root.path(), data.path());
    let app = App::new(&store, &keychain);
    app.set(&config, "SELECTED", b"fixture").unwrap();
    let script = format!("{RECORD_PATHS}\nexec /bin/sleep 30");
    write_scoped_task(root.path(), &script, PERMISSIONS);
    approve(root.path(), &config, &approvals);

    let (cancel, rx) = watch::channel(false);
    let first =
        run_approved_task(&app, &approvals, root.path(), "verify", "dev", rx.clone()).unwrap();
    let second = run_approved_task(&app, &approvals, root.path(), "verify", "dev", rx).unwrap();
    let observe_and_cancel = async {
        let ready = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let paths = recorded_paths(root.path());
                if paths.len() == 2 {
                    break paths;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        let paths = ready.expect("both tasks should publish their paths before cancellation");
        assert_ne!(paths[0][0], paths[1][0]);
        for path in paths.iter().flatten() {
            assert!(path.join("state").is_file(), "{path:?}");
        }
        cancel.send(true).unwrap();
        paths
    };

    let (first, second, paths) = tokio::join!(first, second, observe_and_cancel);
    assert_eq!(first.unwrap().status, TaskRunStatus::Cancelled);
    assert_eq!(second.unwrap().status, TaskRunStatus::Cancelled);
    for run in &paths {
        assert_cleaned(run);
    }
}
