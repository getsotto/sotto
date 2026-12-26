//! Behavioural tests for the `theme` commands, run through the real binary.
//!
//! The theme commands touch neither the store nor the keychain, so pointing `SOTTO_DATA_DIR`
//! at a fresh temp dir per test gives full isolation. Output is always piped here, which means
//! styling is off and every assertion reads plain text.

use std::path::Path;
use std::process::{Command, Output};

/// A `sotto` invocation hermetic against the developer's shell: an isolated data dir, with no
/// ambient theme/style/token overrides leaking in.
fn sotto(data_dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sotto"));
    cmd.env("SOTTO_DATA_DIR", data_dir)
        .env_remove("SOTTO_THEME")
        .env_remove("SOTTO_TOKEN")
        .env_remove("NO_COLOR")
        .env_remove("CI");
    cmd
}

fn run(data_dir: &Path, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
    let mut cmd = sotto(data_dir);
    cmd.args(args);
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    cmd.output().expect("run sotto")
}

fn stdout(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout).unwrap()
}

fn stderr(output: &Output) -> &str {
    std::str::from_utf8(&output.stderr).unwrap()
}

#[test]
fn ls_lists_presets_and_marks_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(dir.path(), &["theme", "ls"], &[]);
    assert!(out.status.success(), "stderr: {}", stderr(&out));

    let lines: Vec<&str> = stdout(&out).lines().collect();
    assert_eq!(lines.len(), 5, "expected five presets: {lines:?}");
    // Piped output is unstyled, so the current theme keeps the plain `*` marker.
    assert!(lines[0].starts_with("* nord"), "{:?}", lines[0]);
    for (line, name) in lines[1..]
        .iter()
        .zip(["sordino", "terminal", "monochrome", "tokyo-night"])
    {
        assert!(line.starts_with(&format!("  {name}")), "{line:?}");
    }
    assert!(
        !stdout(&out).contains('\x1b'),
        "piped output must carry no escape codes"
    );

    // --plain changes nothing when output is already piped, but must still work.
    let plain = run(dir.path(), &["--plain", "theme", "ls"], &[]);
    assert!(plain.status.success(), "stderr: {}", stderr(&plain));
    assert_eq!(stdout(&plain), stdout(&out));
}

#[test]
fn bare_theme_lists_like_ls() {
    let dir = tempfile::tempdir().unwrap();
    let bare = run(dir.path(), &["theme"], &[]);
    let ls = run(dir.path(), &["theme", "ls"], &[]);
    assert!(bare.status.success(), "stderr: {}", stderr(&bare));
    assert_eq!(stdout(&bare), stdout(&ls));
}

#[test]
fn set_persists_and_current_reports() {
    let dir = tempfile::tempdir().unwrap();
    let set = run(dir.path(), &["theme", "set", "sordino"], &[]);
    assert!(set.status.success(), "stderr: {}", stderr(&set));
    assert!(
        stderr(&set).contains("theme set to sordino"),
        "stderr: {}",
        stderr(&set)
    );

    let current = run(dir.path(), &["theme", "current"], &[]);
    assert_eq!(stdout(&current), "sordino\n");

    let config = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert!(config.contains("theme = \"sordino\""), "{config}");

    let ls = run(dir.path(), &["theme", "ls"], &[]);
    let marked = stdout(&ls)
        .lines()
        .find(|line| line.starts_with('*'))
        .expect("one marked theme");
    assert!(marked.contains("sordino"), "{marked:?}");
}

#[test]
fn set_rejects_unknown_theme() {
    let dir = tempfile::tempdir().unwrap();
    let set = run(dir.path(), &["theme", "set", "nope"], &[]);
    assert!(!set.status.success());
    assert!(
        stderr(&set).contains("unknown theme `nope`"),
        "stderr: {}",
        stderr(&set)
    );

    // The refusal saves nothing: the default still resolves.
    let current = run(dir.path(), &["theme", "current"], &[]);
    assert_eq!(stdout(&current), "nord\n");
}

#[test]
fn env_beats_saved_and_flag_beats_env() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run(dir.path(), &["theme", "set", "sordino"], &[])
        .status
        .success());

    let out = run(
        dir.path(),
        &["theme", "current"],
        &[("SOTTO_THEME", "tokyo-night")],
    );
    assert_eq!(stdout(&out), "tokyo-night\n");

    let out = run(
        dir.path(),
        &["--theme", "monochrome", "theme", "current"],
        &[("SOTTO_THEME", "tokyo-night")],
    );
    assert_eq!(stdout(&out), "monochrome\n");
}

#[test]
fn unknown_requested_name_warns_and_falls_back() {
    let dir = tempfile::tempdir().unwrap();
    for extra_env in [&[][..], &[("SOTTO_THEME", "bogus")][..]] {
        let args: Vec<&str> = if extra_env.is_empty() {
            vec!["--theme", "bogus", "theme", "current"]
        } else {
            vec!["theme", "current"]
        };
        let out = run(dir.path(), &args, extra_env);
        assert!(out.status.success(), "stderr: {}", stderr(&out));
        assert_eq!(stdout(&out), "nord\n");
        assert!(
            stderr(&out).contains("unknown theme `bogus`"),
            "stderr: {}",
            stderr(&out)
        );
    }
}

#[test]
fn custom_theme_file_is_listed_and_selectable() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("themes")).unwrap();
    // No `name` field: the file stem becomes the theme name.
    std::fs::write(
        dir.path().join("themes/synth.toml"),
        "bg = \"#120024\"\n\
         fg = \"#ffffff\"\n\
         accent = \"#ff007f\"\n\
         success = \"#00ff66\"\n\
         warning = \"#ffaa00\"\n\
         error = \"#ff0033\"\n\
         muted = \"#775588\"\n\
         border = \"#331144\"\n",
    )
    .unwrap();

    let ls = run(dir.path(), &["theme", "ls"], &[]);
    assert!(
        stdout(&ls).lines().any(|line| line.contains("synth")),
        "stdout: {}",
        stdout(&ls)
    );

    let set = run(dir.path(), &["theme", "set", "synth"], &[]);
    assert!(set.status.success(), "stderr: {}", stderr(&set));
    let current = run(dir.path(), &["theme", "current"], &[]);
    assert_eq!(stdout(&current), "synth\n");
}

#[test]
fn custom_theme_name_trims_surrounding_whitespace_and_keeps_inner_spaces() {
    let dir = tempfile::tempdir().unwrap();
    let themes_dir = dir.path().join("themes");
    std::fs::create_dir(&themes_dir).unwrap();
    let palette = "bg = \"#120024\"\n\
                   fg = \"#ffffff\"\n\
                   accent = \"#ff007f\"\n\
                   success = \"#00ff66\"\n\
                   warning = \"#ffaa00\"\n\
                   error = \"#ff0033\"\n\
                   muted = \"#775588\"\n\
                   border = \"#331144\"\n";
    std::fs::write(
        themes_dir.join("ocean.toml"),
        format!("name = \"  ocean  \"\n{palette}"),
    )
    .unwrap();
    std::fs::write(
        themes_dir.join("fallback.toml"),
        format!("name = \"   \"\n{palette}"),
    )
    .unwrap();
    std::fs::write(
        themes_dir.join("ocean-blue.toml"),
        format!("name = \"  Ocean Blue  \"\n{palette}"),
    )
    .unwrap();

    let ls = run(dir.path(), &["theme", "ls"], &[]);
    assert!(ls.status.success(), "stderr: {}", stderr(&ls));
    let ls_out = stdout(&ls);
    assert!(
        ls_out.lines().any(|line| line.starts_with("  ocean ")),
        "stdout: {ls_out}"
    );
    assert!(
        ls_out.lines().any(|line| line.starts_with("  fallback ")),
        "stdout: {ls_out}"
    );
    assert!(
        ls_out.lines().any(|line| line.starts_with("  Ocean Blue ")),
        "stdout: {ls_out}"
    );

    for name in ["ocean", "fallback", "Ocean Blue"] {
        let set = run(dir.path(), &["theme", "set", name], &[]);
        assert!(set.status.success(), "{name}: stderr: {}", stderr(&set));
        let current = run(dir.path(), &["theme", "current"], &[]);
        assert!(
            current.status.success(),
            "{name}: stderr: {}",
            stderr(&current)
        );
        assert_eq!(stdout(&current), format!("{name}\n"));
    }
}

fn assert_read_only_theme_commands_ignore_config(label: &str, bytes: &[u8]) {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("config.toml");
    std::fs::write(&config_path, bytes).unwrap();

    let current = run(dir.path(), &["theme", "current"], &[]);
    assert_eq!(
        current.status.code(),
        Some(0),
        "{label}: {}",
        stderr(&current)
    );
    assert_eq!(stdout(&current), "nord\n", "{label}");
    assert!(
        !dir.path().join("store.db").exists(),
        "{label}: theme current created store.db"
    );

    let list = run(dir.path(), &["theme", "ls"], &[]);
    assert_eq!(list.status.code(), Some(0), "{label}: {}", stderr(&list));
    let marked = stdout(&list)
        .lines()
        .find(|line| line.starts_with('*'))
        .expect("one marked theme");
    assert!(marked.starts_with("* nord"), "{label}: {marked:?}");
    assert!(
        !dir.path().join("store.db").exists(),
        "{label}: theme ls created store.db"
    );

    let explicit = run(
        dir.path(),
        &["--theme", "monochrome", "theme", "current"],
        &[],
    );
    assert_eq!(
        explicit.status.code(),
        Some(0),
        "{label}: {}",
        stderr(&explicit)
    );
    assert_eq!(stdout(&explicit), "monochrome\n", "{label}");
    assert!(
        !dir.path().join("store.db").exists(),
        "{label}: explicit theme current created store.db"
    );

    let environment = run(
        dir.path(),
        &["theme", "current"],
        &[("SOTTO_THEME", "tokyo-night")],
    );
    assert_eq!(
        environment.status.code(),
        Some(0),
        "{label}: {}",
        stderr(&environment)
    );
    assert_eq!(stdout(&environment), "tokyo-night\n", "{label}");
    assert!(
        !dir.path().join("store.db").exists(),
        "{label}: environment theme current created store.db"
    );

    assert_eq!(
        std::fs::read(config_path).unwrap(),
        bytes,
        "{label}: config changed"
    );
}

#[test]
fn read_only_theme_commands_ignore_malformed_global_config() {
    for (label, bytes) in [
        ("malformed TOML", &b"theme = ["[..]),
        ("invalid UTF-8", &b"\xff\xfe"[..]),
    ] {
        assert_read_only_theme_commands_ignore_config(label, bytes);
    }
}

fn palette_with_accent(accent: &str) -> String {
    format!(
        "bg = \"#120024\"\n\
         fg = \"#ffffff\"\n\
         accent = \"{accent}\"\n\
         success = \"#00ff66\"\n\
         warning = \"#ffaa00\"\n\
         error = \"#ff0033\"\n\
         muted = \"#775588\"\n\
         border = \"#331144\"\n"
    )
}

#[test]
fn preview_shows_plain_samples_outside_a_project_without_creating_a_data_dir() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let palette = palette_with_accent("ansi(200)").replace("bg = \"#120024\"\n", "");
    std::fs::write(dir.path().join("dusk.toml"), palette).unwrap();

    let out = sotto(&data)
        .current_dir(dir.path())
        .args(["theme", "preview", "./dusk.toml"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        stdout(&out),
        concat!(
            "fg       #ffffff    Project settings\n",
            "accent   ansi(200)  Active environment\n",
            "success  #00ff66    Changes saved\n",
            "warning  #ffaa00    Unsaved changes\n",
            "error    #ff0033    Connection failed\n",
            "muted    #775588    Last updated\n",
            "border   #331144    +--------------+\n",
        )
    );
    assert!(!data.exists());
}

#[test]
fn preview_uses_the_file_without_changing_the_saved_or_installed_theme() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let config = data.join("config.toml");
    let themes = data.join("themes");
    std::fs::create_dir(&themes).unwrap();
    let saved = themes.join("dusk.toml");
    let installed = palette_with_accent("#abcdef");
    std::fs::write(&saved, &installed).unwrap();
    let settings = "theme = 'dusk'\n";
    std::fs::write(&config, settings).unwrap();
    let path = data.join("dusk.toml");
    std::fs::write(&path, palette_with_accent("#123")).unwrap();

    let out = run(data, &["theme", "preview", path.to_str().unwrap()], &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("accent   #112233"));
    assert!(stdout(&out).contains("bg       #120024"));
    assert!(!stdout(&out).contains('\x1b'));
    assert_eq!(std::fs::read_to_string(config).unwrap(), settings);
    assert_eq!(std::fs::read_to_string(saved).unwrap(), installed);
    assert_eq!(std::fs::read_dir(themes).unwrap().count(), 1);
    assert!(!data.join("store.db").exists());
}

#[test]
fn preview_matches_validate_errors_without_partial_output() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dusk.toml");
    let file = path.to_str().unwrap();
    for invalid in [None, Some("lavendar"), Some("#aé000")] {
        if let Some(colour) = invalid {
            std::fs::write(&path, palette_with_accent(colour)).unwrap();
        }
        let validate = run(dir.path(), &["theme", "validate", file], &[]);
        let preview = run(dir.path(), &["theme", "preview", file], &[]);
        assert_eq!(preview.status.code(), Some(1), "{}", stderr(&preview));
        assert_eq!(stderr(&preview), stderr(&validate));
        assert!(stdout(&preview).is_empty());
    }
}

#[test]
fn validate_accepts_a_theme_file_outside_the_themes_dir() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dusk.toml");
    std::fs::write(&path, palette_with_accent("#ff007f")).unwrap();
    let path_arg = path.to_str().unwrap();

    let out = run(dir.path(), &["theme", "validate", path_arg], &[]);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("dusk.toml is a valid theme (name: dusk)"),
        "stdout: {}",
        stdout(&out)
    );

    // Validation installs nothing: the active theme and the data dir are untouched.
    assert!(!dir.path().join("themes").exists(), "themes dir created");
    assert!(!dir.path().join("store.db").exists(), "store.db created");
    let current = run(dir.path(), &["theme", "current"], &[]);
    assert_eq!(stdout(&current), "nord\n");
}

#[test]
fn validate_names_the_path_and_the_mistyped_colour() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dusk.toml");
    std::fs::write(&path, palette_with_accent("lavendar")).unwrap();
    let path_arg = path.to_str().unwrap();

    let out = run(dir.path(), &["theme", "validate", path_arg], &[]);
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("dusk.toml"), "stderr: {err}");
    assert!(err.contains("accent"), "stderr: {err}");
    assert!(err.contains("lavendar"), "stderr: {err}");
}

#[test]
fn validate_reports_a_file_it_cannot_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.toml");
    let path_arg = path.to_str().unwrap();

    let out = run(dir.path(), &["theme", "validate", path_arg], &[]);
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("missing.toml"), "stderr: {err}");
    assert!(err.contains("cannot read the file"), "stderr: {err}");
}

#[test]
fn theme_set_rejects_malformed_global_config_without_overwriting_it() {
    for (label, bytes, expected_exit) in [
        ("malformed TOML", &b"theme = ["[..], 1),
        ("invalid UTF-8", &b"\xff\xfe"[..], 5),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.toml");
        std::fs::write(&config_path, bytes).unwrap();

        let set = run(dir.path(), &["theme", "set", "sordino"], &[]);
        assert_eq!(
            set.status.code(),
            Some(expected_exit),
            "{label}: {}",
            stderr(&set)
        );
        assert!(
            !stderr(&set).contains("theme set to sordino"),
            "{label}: reported a successful save: {}",
            stderr(&set)
        );
        assert_eq!(
            std::fs::read(config_path).unwrap(),
            bytes,
            "{label}: config changed"
        );
        assert!(
            !dir.path().join("store.db").exists(),
            "{label}: theme set created store.db"
        );
    }
}

#[test]
fn invalid_non_ascii_custom_themes_are_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let themes = dir.path().join("themes");
    std::fs::create_dir(&themes).unwrap();

    let theme = |fg: &str| {
        format!(
            "name = \"probe-{fg}\"\n\
             fg = \"{fg}\"\n\
             accent = \"#ffffff\"\n\
             success = \"#ffffff\"\n\
             warning = \"#ffffff\"\n\
             error = \"#ffffff\"\n\
             muted = \"#ffffff\"\n\
             border = \"#ffffff\"\n"
        )
    };
    std::fs::write(themes.join("short.toml"), theme("#éa")).unwrap();
    std::fs::write(themes.join("long.toml"), theme("#aé000")).unwrap();

    let ls = run(dir.path(), &["theme", "ls"], &[]);

    assert!(ls.status.success(), "stderr: {}", stderr(&ls));
    assert!(
        !stdout(&ls).contains("probe-#éa"),
        "stdout: {}",
        stdout(&ls)
    );
    assert!(
        !stdout(&ls).contains("probe-#aé000"),
        "stdout: {}",
        stdout(&ls)
    );
}
