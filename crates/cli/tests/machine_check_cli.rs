//! `sotto check --machine` through the real binary, against a mock sync server.
//!
//! Each run points `SOTTO_DATA_DIR` at a directory that must still not exist afterwards, so a
//! comparison that quietly fell back to a local store or saved configuration would be visible.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{channel, Receiver};

use sotto_cli::remote::api::b64encode;
use sotto_cli::remote::machine::assemble_token;
use sotto_core::{vault, wrap};

const MACHINE_SECRET: [u8; 32] = [0x42; 32];
const ENV_ID: &str = "env-1";

/// A secret as the server stores it. `value` is never expected to appear in any output.
struct Row {
    name: &'static str,
    value: &'static [u8],
    deleted: bool,
    /// Replace the encrypted value with bytes that cannot be opened.
    unreadable_value: bool,
}

fn row(name: &'static str) -> Row {
    Row {
        name,
        value: b"stored-value-canary",
        deleted: false,
        unreadable_value: false,
    }
}

struct Fixture {
    token: String,
    /// The `secrets` array of a snapshot.
    secrets: String,
    /// A grant with an expiry three days out.
    grant: String,
}

fn fixture(rows: &[Row]) -> Fixture {
    let keypair = wrap::keypair_from_secret(&MACHINE_SECRET);
    let vault_key = vault::generate_vault_key();
    let grant = vault::grant_vault_key(&keypair.public, &vault_key).unwrap();
    let secrets: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let id = format!("sec-{index}");
            let sealed =
                vault::encrypt_secret(&vault_key, ENV_ID, &id, 1, row.name.as_bytes(), row.value);
            let enc_value = if row.unreadable_value {
                "not base64 at all".to_string()
            } else {
                b64encode(&sealed.enc_value)
            };
            serde_json::json!({
                "id": id,
                "enc_name": b64encode(&sealed.enc_name),
                "enc_value": enc_value,
                "enc_data_key": b64encode(&sealed.enc_data_key),
                "version": 1,
                "deleted": row.deleted,
            })
        })
        .collect();
    Fixture {
        token: assemble_token("smt_api-canary", &MACHINE_SECRET),
        secrets: serde_json::Value::Array(secrets).to_string(),
        grant: serde_json::json!({
            "env_id": ENV_ID,
            "enc_vault_key": b64encode(&grant),
            "name": "smt_api-canary",
            "expires_at": "2027-01-01T00:00:00Z",
            "expires_in_days": 3,
        })
        .to_string(),
    }
}

impl Fixture {
    /// What a current server returns from `/machine/secrets`.
    fn snapshot(&self) -> String {
        format!(
            r#"{{"revision":1,"secrets":{},"grant":{}}}"#,
            self.secrets, self.grant
        )
    }
}

/// Answer one request per response, in order, and report each request head in lowercase.
fn serve(responses: Vec<(&'static str, String)>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (heads, received) = channel();
    std::thread::spawn(move || {
        for (status, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() <= 2 {
                    break;
                }
                head.push_str(&line.to_lowercase());
            }
            heads.send(head).unwrap();
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    (base, received)
}

/// A listener nothing should reach. A connection made by a finished process is still queued.
struct Untouched(TcpListener);

impl Untouched {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        Self(listener)
    }

    fn url(&self) -> String {
        format!("http://{}", self.0.local_addr().unwrap())
    }

    fn assert_untouched(&self) {
        let error = self.0.accept().expect_err("a request reached the server");
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock, "{error}");
    }
}

/// Run `sotto check` in `dir`, which holds no project file, with a clean machine environment.
fn sotto_check(dir: &Path, args: &[&str], env: &[(&str, &str)], stdin: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sotto"));
    command
        .arg("check")
        .args(args)
        .current_dir(dir)
        .env_remove("SOTTO_TOKEN")
        .env_remove("SOTTO_SERVER")
        .env("SOTTO_DATA_DIR", dir.join("data"))
        .env("NO_PROXY", "127.0.0.1")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    // A run refused on its arguments can exit before reading, which breaks the pipe.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    child.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// No token, stored value or template value may reach either stream.
fn assert_no_secrets(output: &Output, token: &str) {
    let (api_token, machine_key) = token.split_once('.').unwrap();
    for stream in [text(&output.stdout), text(&output.stderr)] {
        for secret in [api_token, machine_key, "value-canary", "template-canary"] {
            assert!(!stream.contains(secret), "{secret:?} in {stream:?}");
        }
    }
}

#[test]
fn reports_sorted_unique_missing_names_without_opening_values_or_local_state() {
    let fixture = fixture(&[
        row("PRESENT"),
        row("EXTRA"),
        Row {
            value: &[0xff, 0x00, 0xfe],
            ..row("BINARY")
        },
        Row {
            unreadable_value: true,
            ..row("UNREADABLE")
        },
        Row {
            deleted: true,
            ..row("GONE")
        },
    ]);
    let (server, heads) = serve(vec![("200 OK", fixture.snapshot())]);
    let dir = tempfile::tempdir().unwrap();
    let template = "\u{feff}# template\nZULU=template-canary\nexport ALPHA=\nPRESENT=\nBINARY=\n\
                    UNREADABLE=\nGONE=\nZULU='template-canary'\n";
    fs::write(dir.path().join(".env.example"), template).unwrap();

    let output = sotto_check(
        dir.path(),
        &["--machine", ".env.example", "--json"],
        &[
            ("SOTTO_TOKEN", &fixture.token),
            ("SOTTO_SERVER", &server),
            ("SOTTO_CLIENT_CONTEXT", "1"),
            ("CI", "true"),
            ("CODEX_THREAD_ID", "thread-canary"),
        ],
        "",
    );

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        text(&output.stdout),
        "{\"missing\":[\"ALPHA\",\"GONE\",\"ZULU\"]}\n"
    );
    let stderr = text(&output.stderr);
    assert!(stderr.contains("(3d left)"), "{stderr}");
    assert!(stderr.contains("error: missing required names"), "{stderr}");
    assert_no_secrets(&output, &fixture.token);
    assert!(!dir.path().join("data").exists());

    let requests: Vec<String> = heads.iter().collect();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(requests[0].starts_with("get /machine/secrets "));
    assert!(requests[0].contains("authorization: bearer smt_api-canary"));
    assert!(!requests[0].contains("sotto-client-context"));
    assert!(!requests[0].contains("thread-canary"));
}

#[test]
fn reads_stdin_and_fetches_the_grant_separately_from_an_older_server() {
    let fixture = fixture(&[row("PRESENT")]);
    let (server, heads) = serve(vec![
        (
            "200 OK",
            format!(r#"{{"revision":1,"secrets":{}}}"#, fixture.secrets),
        ),
        ("200 OK", fixture.grant.clone()),
    ]);
    let dir = tempfile::tempdir().unwrap();

    let output = sotto_check(
        dir.path(),
        &["--machine", "--stdin", "--json"],
        &[("SOTTO_TOKEN", &fixture.token), ("SOTTO_SERVER", &server)],
        "PRESENT=template-canary\n",
    );

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(text(&output.stdout), "{\"missing\":[]}\n");
    assert_no_secrets(&output, &fixture.token);
    assert!(!dir.path().join("data").exists());
    let requests: Vec<String> = heads.iter().collect();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(requests[1].starts_with("get /machine/grant "));
}

#[test]
fn incomplete_or_conflicting_input_is_refused_before_anything_is_sent() {
    let fixture = fixture(&[row("PRESENT")]);
    let server = Untouched::new();
    let url = server.url();
    let token = fixture.token.as_str();
    let complete = [("SOTTO_TOKEN", token), ("SOTTO_SERVER", url.as_str())];
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".env.example"), "PRESENT=\n").unwrap();
    fs::write(dir.path().join(".env.broken"), "bad name=template-canary\n").unwrap();

    type Case<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)], &'a str);
    let cases: &[Case] = &[
        (
            &[".env.example", "--env", "prod"],
            &complete,
            "--env cannot be used",
        ),
        (&[".env.example"], &complete[1..], "set SOTTO_TOKEN"),
        (
            &[".env.example"],
            &[("SOTTO_TOKEN", " "), ("SOTTO_SERVER", url.as_str())],
            "set SOTTO_TOKEN",
        ),
        (&[".env.example"], &complete[..1], "set SOTTO_SERVER"),
        (
            &[".env.example"],
            &[("SOTTO_TOKEN", token), ("SOTTO_SERVER", " / ")],
            "set SOTTO_SERVER",
        ),
        (&[".env.broken"], &complete, "malformed dotenv template"),
        (
            &[".env.example"],
            &[
                ("SOTTO_TOKEN", "template-canary"),
                ("SOTTO_SERVER", url.as_str()),
            ],
            "malformed SOTTO_TOKEN",
        ),
    ];
    for (args, env, expected) in cases {
        let mut args = args.to_vec();
        args.extend(["--machine", "--json"]);
        let output = sotto_check(dir.path(), &args, env, "");
        let stderr = text(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
        assert_no_secrets(&output, token);
    }
    server.assert_untouched();
    assert!(!dir.path().join("data").exists());
}

#[test]
fn a_saved_server_is_not_a_fallback() {
    let fixture = fixture(&[row("PRESENT")]);
    let server = Untouched::new();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".env.example"), "PRESENT=\n").unwrap();
    let data = dir.path().join("data");
    fs::create_dir(&data).unwrap();
    fs::write(
        data.join("config.toml"),
        format!("server_url = \"{}\"\n", server.url()),
    )
    .unwrap();

    let output = sotto_check(
        dir.path(),
        &["--machine", ".env.example", "--json"],
        &[("SOTTO_TOKEN", &fixture.token)],
        "",
    );

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(text(&output.stderr).contains("set SOTTO_SERVER"));
    server.assert_untouched();
    assert_eq!(fs::read_dir(&data).unwrap().count(), 1);
}

#[test]
fn a_token_in_the_environment_does_not_change_an_unflagged_check() {
    let fixture = fixture(&[row("PRESENT")]);
    let server = Untouched::new();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".env.example"), "PRESENT=\n").unwrap();

    let output = sotto_check(
        dir.path(),
        &[".env.example", "--json"],
        &[
            ("SOTTO_TOKEN", &fixture.token),
            ("SOTTO_SERVER", &server.url()),
        ],
        "",
    );

    // The local check looks for a project file first, and there is none here.
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(output.stdout.is_empty());
    server.assert_untouched();
}

#[test]
fn a_failed_fetch_or_decryption_produces_no_report() {
    let fixture = fixture(&[row("PRESENT")]);
    // The same ciphertext under another row id fails authentication.
    let tampered = fixture.snapshot().replace("\"sec-0\"", "\"sec-9\"");
    let forged = "smt_api-canary\n::add-mask::forged\r\u{1b}[2K".to_string();
    let cases = [
        (
            "401 Unauthorized",
            String::new(),
            1,
            "SOTTO_TOKEN was rejected",
        ),
        (
            "402 Payment Required",
            forged,
            1,
            "machine access requires an eligible Cloud account",
        ),
        (
            "500 Internal Server Error",
            String::new(),
            5,
            "machine API error",
        ),
        ("200 OK", "<html>".to_string(), 5, "server error"),
        ("200 OK", tampered, 4, "cryptographic operation failed"),
    ];
    let dir = tempfile::tempdir().unwrap();
    for (status, body, code, expected) in cases {
        let (server, _heads) = serve(vec![(status, body)]);
        let output = sotto_check(
            dir.path(),
            &["--machine", "--stdin", "--json"],
            &[("SOTTO_TOKEN", &fixture.token), ("SOTTO_SERVER", &server)],
            "PRESENT=\n",
        );
        let stderr = text(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{status}: {stderr}");
        assert!(output.stdout.is_empty(), "{status}: {output:?}");
        assert!(stderr.contains(expected), "{status}: {stderr}");
        assert_eq!(stderr.trim_end().lines().count(), 1, "{status}: {stderr}");
        assert_no_secrets(&output, &fixture.token);
    }

    // Nothing is listening: bind a port, then release it.
    let closed = Untouched::new().url();
    let output = sotto_check(
        dir.path(),
        &["--machine", "--stdin", "--json"],
        &[("SOTTO_TOKEN", &fixture.token), ("SOTTO_SERVER", &closed)],
        "PRESENT=\n",
    );
    assert_eq!(output.status.code(), Some(5), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(text(&output.stderr).contains("network error"));
    assert!(!dir.path().join("data").exists());
}
