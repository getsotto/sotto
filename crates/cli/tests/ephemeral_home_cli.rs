use std::{env, fs, path::PathBuf, time::Duration};

use sotto_cli::{
    agent_approvals::{approval_fingerprint, project_root_key, ApprovalStore},
    agent_runner::{run_approved_task, TaskRunStatus},
    agent_tasks::TaskManifest,
    commands::App,
    config::Config,
    keychain::MemoryKeychain,
    session,
    store::Store,
    vault::Vault,
};
use tokio::sync::watch;

const CHILD: &str = "ephemeral_home_child";
const REPORT: &str = "ephemeral-home-report.json";
const VARIABLES: [&str; 12] = [
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "APPDATA",
    "LOCALAPPDATA",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
];

#[test]
#[ignore = "spawned by the approved task"]
fn ephemeral_home_child() {
    if !PathBuf::from("ephemeral-home-fixture").is_file() {
        return;
    }

    let paths = VARIABLES.map(|name| {
        let path = PathBuf::from(env::var_os(name).unwrap_or_else(|| panic!("{name} is missing")));
        assert!(path.is_absolute() && path.is_dir(), "{name}: {path:?}");
        path
    });
    let [home, userprofile, tmpdir, temp, tmp, ..] = &paths;
    assert_eq!(home, userprofile);
    assert_eq!(tmpdir, temp);
    assert_eq!(tmpdir, tmp);

    let directories = paths.map(|path| path.canonicalize().unwrap());
    let cwd = env::current_dir().unwrap().canonicalize().unwrap();
    fs::write(REPORT, serde_json::to_vec(&(cwd, directories)).unwrap()).unwrap();
}

#[tokio::test]
async fn approved_task_gets_a_fresh_ephemeral_home_on_each_run() {
    let project_dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let root = project_dir.path().canonicalize().unwrap();
    let work = root.join("work");
    fs::create_dir(&work).unwrap();
    fs::write(work.join("ephemeral-home-fixture"), "").unwrap();

    let store = Store::open_in_memory().unwrap();
    let keychain = MemoryKeychain::default();
    session::init(
        &store,
        &keychain,
        b"fixture password",
        Duration::from_secs(60),
    )
    .unwrap();
    let master = session::current_master_key(&keychain).unwrap().unwrap();
    let keypair = session::account_keypair(&store, &master).unwrap();
    let project = Vault::create_project(&store, &keypair, "Ephemeral home fixture").unwrap();
    Config {
        project_id: project.id.clone(),
        project: "Ephemeral home fixture".into(),
        environment: "dev".into(),
        org_id: None,
    }
    .save_to(&root)
    .unwrap();

    let executable = env::current_exe().unwrap();
    let executable = toml::Value::String(executable.to_str().unwrap().into());
    fs::write(
        root.join("sotto.tasks.toml"),
        format!(
            r#"version = 2

[[task]]
name = "verify"
description = "Inspect the disposable home"
executable = {executable}
args = ["--exact", "{CHILD}", "--ignored"]
environments = ["dev"]
working_directory = "work"
timeout_seconds = 30

[task.permissions]
secrets = []
inherit_environment = false
ephemeral_home = true
"#
        ),
    )
    .unwrap();

    let approvals = ApprovalStore::open(data.path()).unwrap();
    let manifest = TaskManifest::load_from(&root).unwrap();
    let executable = manifest.tasks()[0].resolve_executable(&root).unwrap();
    let fingerprint =
        approval_fingerprint(&manifest.fingerprint_for("verify").unwrap(), &executable).unwrap();
    approvals
        .approve(
            &project.id,
            &project_root_key(&root),
            "verify",
            "dev",
            &fingerprint,
        )
        .unwrap();

    let app = App::new(&store, &keychain);
    let (_cancel, receiver) = watch::channel(false);
    let report = work.join(REPORT);
    let mut previous_root = None;
    for _ in 0..2 {
        let result = run_approved_task(&app, &approvals, &root, "verify", "dev", receiver.clone())
            .unwrap()
            .await
            .unwrap();
        assert_eq!(result.status, TaskRunStatus::Completed);
        assert_eq!(result.exit_code, Some(0));

        let (cwd, paths): (PathBuf, [PathBuf; VARIABLES.len()]) =
            serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
        fs::remove_file(&report).unwrap();
        assert_eq!(cwd, work.canonicalize().unwrap());

        let disposable_root = paths[0]
            .ancestors()
            .find(|ancestor| paths.iter().all(|path| path.starts_with(ancestor)))
            .unwrap();
        for path in paths.iter().map(PathBuf::as_path).chain([disposable_root]) {
            assert!(
                !path.try_exists().unwrap(),
                "path survived task completion: {path:?}"
            );
        }
        assert_ne!(previous_root.as_deref(), Some(disposable_root));
        previous_root = Some(disposable_root.to_path_buf());
    }
}
