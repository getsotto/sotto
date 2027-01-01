//! Native X11 handoff smoke test. The production CLI is never configured with test overrides.

#[cfg(target_os = "linux")]
use sotto_cli::error;

// Compile the actual clipboard module into this test executable so current_exe() still
// selects a trusted helper. Only this harness can call the shorter-expiry entry point.
// The ordinary CLI wrappers and unit tests in the shared module are not used here.
#[cfg(target_os = "linux")]
#[allow(dead_code, unused_imports)]
#[path = "../src/clipboard.rs"]
mod clipboard;

#[cfg(target_os = "linux")]
mod smoke {
    use super::clipboard;
    use arboard::{Clipboard, Error};
    use ring::rand::{SecureRandom, SystemRandom};
    use std::env;
    use std::fmt::Write as _;
    use std::io::{BufRead, BufReader, Write};
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    const SENTINEL: &str = "sotto-x11-smoke-sentinel";
    const REPLACEMENT: &str = "sotto-x11-smoke-replacement";
    const EXPIRY: Duration = Duration::from_secs(2);
    const OPT_IN: &str = "SOTTO_RUN_CLIPBOARD_X11";
    const TEST_DISPLAY: &str = "SOTTO_X11_SMOKE_DISPLAY";
    const TEST_AUTHORITY: &str = "SOTTO_X11_SMOKE_AUTHORITY";

    // Each process is reaped on success or assertion failure. On timeout, Drop kills it.
    struct Process(Child);

    impl Drop for Process {
        fn drop(&mut self) {
            if !matches!(self.0.try_wait(), Ok(Some(_))) {
                let _ = self.0.kill();
            }
            let _ = self.0.wait();
        }
    }

    impl Process {
        fn wait_success(&mut self) {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(status) = self.0.try_wait().expect("poll child process") {
                    assert!(status.success(), "child process exited with {status}");
                    return;
                }
                assert!(Instant::now() < deadline, "child process did not exit");
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    fn add_cookie(authority: &Path, display: &str, cookie: &str) {
        // Pass the cookie on stdin rather than exposing it in the process argument list.
        std::fs::File::create(authority).expect("create private Xauthority file");
        let mut child = Process(
            Command::new("xauth")
                .args(["-q", "-f"])
                .arg(authority)
                .stdin(Stdio::piped())
                .spawn()
                .expect("start xauth (install the xauth package)"),
        );
        writeln!(
            child.0.stdin.take().expect("xauth stdin"),
            "add {display} MIT-MAGIC-COOKIE-1 {cookie}"
        )
        .expect("write Xauthority entry");
        child.wait_success();
    }

    fn isolated_display(directory: &Path) -> Process {
        let mut bytes = [0u8; 16];
        SystemRandom::new()
            .fill(&mut bytes)
            .expect("generate X11 authentication cookie");
        let mut cookie = String::new();
        for byte in bytes {
            write!(cookie, "{byte:02x}").expect("encode cookie");
        }
        let server_auth = directory.join("server-auth");
        // Xvfb reads the cookie from its -auth file; the server selects a free display later.
        // The placeholder display number is only in this private file, never our DISPLAY.
        add_cookie(&server_auth, ":0", &cookie);

        // Let Xvfb atomically choose an unused display rather than probing fixed numbers.
        // Do not disable access control or enable TCP connections.
        let mut server = Process(
            Command::new("Xvfb")
                .args([
                    "-displayfd",
                    "1",
                    "-screen",
                    "0",
                    "1024x768x24",
                    "-nolisten",
                    "tcp",
                    "-auth",
                ])
                .arg(&server_auth)
                .stdout(Stdio::piped())
                .spawn()
                .expect("start Xvfb (install the xvfb package)"),
        );
        let output = server.0.stdout.take().expect("Xvfb display pipe");
        let (tx, rx) = mpsc::channel();
        let reader = thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(output).read_line(&mut line).map(|_| line);
            let _ = tx.send(result);
        });
        let result = rx.recv_timeout(Duration::from_secs(10));
        if result.is_err() {
            drop(server); // Close the display pipe before joining the reader.
            reader.join().expect("join Xvfb display reader");
            panic!("Xvfb did not allocate a display in time");
        }
        reader.join().expect("join Xvfb display reader");
        let display_number: u16 = result
            .unwrap()
            .expect("read allocated Xvfb display")
            .trim()
            .parse()
            .expect("numeric Xvfb display number");
        assert!(server.0.try_wait().expect("poll Xvfb").is_none());
        let display = format!(":{display_number}");
        let client_auth = directory.join("client-auth");
        add_cookie(&client_auth, &display, &cookie);

        // This harness is single-threaded here (the pipe reader has been joined), and
        // neither arboard nor any helper has started. Do not use the inherited desktop.
        env::set_var("DISPLAY", &display);
        env::set_var("XAUTHORITY", &client_auth);
        env::set_var("XDG_RUNTIME_DIR", directory);
        env::remove_var("WAYLAND_DISPLAY");
        env::remove_var("WAYLAND_SOCKET");
        // These values are set only in this test process, after isolation is established.
        env::set_var(TEST_DISPLAY, display);
        env::set_var(TEST_AUTHORITY, client_auth);
        server
    }

    pub fn run() {
        if env::var(OPT_IN).as_deref() != Ok("1") {
            println!("X11 clipboard smoke test skipped; run scripts/clipboard-x11-smoke");
            return;
        }
        if env::args().nth(1).as_deref() == Some("__clipboard-helper") {
            // Never dispatch directly to a user's inherited desktop from the test helper.
            assert!(env::var_os(TEST_DISPLAY).is_some());
            assert_eq!(env::var_os("DISPLAY"), env::var_os(TEST_DISPLAY));
            assert!(env::var_os(TEST_AUTHORITY).is_some());
            assert_eq!(env::var_os("XAUTHORITY"), env::var_os(TEST_AUTHORITY));
            clipboard::run_helper_with_expiry(EXPIRY).expect("run test clipboard helper");
            return;
        }

        let directory = tempfile::tempdir().expect("create private Xvfb directory");
        let _server = isolated_display(directory.path());
        let mut native = Clipboard::new().expect("open disposable X11 clipboard");
        // The same copy path as the CLI validates READY within its bounded timeout.
        let mut replaced = Process(clipboard::copy_with_child(SENTINEL).expect("helper READY"));
        assert_eq!(native.get_text().expect("read sentinel"), SENTINEL);
        assert!(replaced.0.try_wait().expect("poll helper").is_none());
        native
            .set_text(REPLACEMENT)
            .expect("replace clipboard value");
        replaced.wait_success();
        assert_eq!(native.get_text().expect("read replacement"), REPLACEMENT);

        let mut unchanged = Process(clipboard::copy_with_child(SENTINEL).expect("helper READY"));
        assert_eq!(native.get_text().expect("read sentinel"), SENTINEL);
        assert!(unchanged.0.try_wait().expect("poll helper").is_none());
        unchanged.wait_success();
        match native.get_text() {
            Err(Error::ContentNotAvailable) => (),
            Ok(text) => assert!(text.is_empty(), "expired text remained on clipboard"),
            Err(error) => panic!("read expired clipboard: {error}"),
        }
        println!("X11 clipboard smoke test passed (READY, exact text, replacement, expiry)");
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    smoke::run();
    #[cfg(not(target_os = "linux"))]
    println!("X11 clipboard smoke test skipped; requires Linux");
}
