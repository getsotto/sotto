//! Optional, coarse client labels for existing Sotto Cloud vault requests.

use std::ffi::OsString;

use reqwest::blocking::{ClientBuilder, RequestBuilder};
use reqwest::redirect::Policy;

use super::config::DEFAULT_SERVER;
use crate::theme::ci_enabled;

const AGENT_FLAGS: [&str; 4] = [
    "CODEX_THREAD_ID",
    "CLAUDECODE",
    "CURSOR_AGENT",
    "GEMINI_CLI",
];
const HEADER: &str = "sotto-client-context";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ClientContext {
    Unmarked,
    Agent,
    Ci,
}

fn vault_path(path: &str) -> bool {
    path == "/machine/secrets"
        || path
            .strip_prefix("/environments/")
            .and_then(|rest| rest.strip_suffix("/secrets"))
            .is_some_and(|id| {
                !id.is_empty()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            })
}

impl ClientContext {
    pub(super) fn detect(server: &str) -> Self {
        Self::from_env(server, |key| std::env::var_os(key))
    }

    fn from_env(server: &str, read: impl Fn(&str) -> Option<OsString>) -> Self {
        // Do not inspect any agent or CI flags until the user opts in on the hosted origin.
        if server != DEFAULT_SERVER || read("SOTTO_CLIENT_CONTEXT").as_deref() != Some("1".as_ref())
        {
            return Self::Unmarked;
        }
        if read("DO_NOT_TRACK")
            .is_some_and(|v| !matches!(v.to_str().map(str::trim), Some("" | "0")))
            || read("SOTTO_TELEMETRY").is_some_and(|v| {
                v.to_str().is_none_or(|s| {
                    matches!(
                        s.trim().to_ascii_lowercase().as_str(),
                        "0" | "off" | "no" | "false"
                    )
                })
            })
        {
            return Self::Unmarked;
        }
        let enabled = |key: &str| read(key).is_some_and(|v| ci_enabled(v.to_str()));
        if enabled("CI") {
            Self::Ci
        } else if AGENT_FLAGS.into_iter().any(enabled) {
            Self::Agent
        } else {
            Self::Unmarked
        }
    }

    pub(super) fn configure(self, builder: ClientBuilder) -> ClientBuilder {
        if self == Self::Unmarked {
            return builder;
        }
        // reqwest retains custom headers across redirects. Never forward a labelled
        // vault request to a different destination. Other calls keep the default policy.
        builder.redirect(Policy::custom(|attempt| {
            if attempt
                .previous()
                .first()
                .is_some_and(|first| vault_path(first.path()) && first != attempt.url())
            {
                attempt.stop()
            } else {
                Policy::default().redirect(attempt)
            }
        }))
    }

    pub(super) fn apply(self, path: &str, request: RequestBuilder) -> RequestBuilder {
        let label = match self {
            Self::Unmarked => return request,
            Self::Agent => "agent",
            Self::Ci => "ci",
        };
        if vault_path(path) {
            request.header(HEADER, label)
        } else {
            request
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ClientContext::{Agent, Ci, Unmarked};

    fn marked(vars: &[(&str, &str)]) -> ClientContext {
        ClientContext::from_env(DEFAULT_SERVER, |key| {
            if key == "SOTTO_CLIENT_CONTEXT" {
                return Some("1".into());
            }
            vars.iter().find(|(k, _)| *k == key).map(|(_, v)| v.into())
        })
    }

    #[test]
    fn only_an_explicit_cloud_opt_in_can_read_the_flags() {
        for server in [
            "http://getsotto.co.uk",
            "https://getsotto.co.uk.example.org",
            "https://getsotto.co.uk@other.example",
            "https://getsotto.co.uk/other",
            "https://getsotto.co.uk:8443",
            "http://localhost:8080",
        ] {
            assert_eq!(
                ClientContext::from_env(server, |_| panic!("unexpected environment lookup")),
                Unmarked
            );
        }
        for value in [None, Some(""), Some("0"), Some("true"), Some(" 1")] {
            assert_eq!(
                ClientContext::from_env(DEFAULT_SERVER, |key| {
                    assert_eq!(key, "SOTTO_CLIENT_CONTEXT");
                    value.map(OsString::from)
                }),
                Unmarked
            );
        }
    }

    #[test]
    fn privacy_switches_override_both_markers() {
        for (key, value) in [
            ("SOTTO_TELEMETRY", " Off "),
            ("SOTTO_TELEMETRY", "0"),
            ("SOTTO_TELEMETRY", "NO"),
            ("SOTTO_TELEMETRY", "false"),
            ("DO_NOT_TRACK", "1"),
            ("DO_NOT_TRACK", "anything"),
        ] {
            assert_eq!(
                marked(&[(key, value), ("CLAUDECODE", "1"), ("CI", "true")]),
                Unmarked
            );
        }
        assert_eq!(marked(&[("DO_NOT_TRACK", "0"), ("CI", "1")]), Ci);
    }

    #[test]
    fn explicit_flags_only_and_ci_takes_precedence() {
        assert_eq!(
            marked(&[("SOTTO_TOKEN", "test"), ("TERM", "xterm")]),
            Unmarked
        );
        for key in [
            "CODEX_THREAD_ID",
            "CLAUDECODE",
            "CURSOR_AGENT",
            "GEMINI_CLI",
        ] {
            for value in ["", "  ", " 0 ", "False"] {
                assert_eq!(marked(&[(key, value), ("CI", value)]), Unmarked);
            }
            assert_eq!(marked(&[(key, "private"), ("CI", "false")]), Agent);
            assert_eq!(marked(&[(key, "private"), ("CI", "true")]), Ci);
        }
    }

    #[test]
    fn only_fixed_labels_can_reach_vault_routes() {
        let client = super::super::http::client_builder().build().unwrap();
        for (context, expected) in [
            (
                marked(&[("CODEX_THREAD_ID", "private\r\nother: do-not-send")]),
                Some("agent"),
            ),
            (marked(&[("CI", "private")]), Some("ci")),
            (Unmarked, None),
        ] {
            for path in [
                "/machine/secrets",
                "/environments/env-1/secrets",
                "/machine/grant",
                "/account",
                "/shares",
                "/server/info",
                "/environments/../secrets",
                "/environments/a/b/secrets",
                "/environments/id?url=/secrets",
            ] {
                let request = context
                    .apply(path, client.get(format!("{DEFAULT_SERVER}{path}")))
                    .build()
                    .unwrap();
                let label = request.headers().get(HEADER).map(|v| v.to_str().unwrap());
                let eligible = matches!(path, "/machine/secrets" | "/environments/env-1/secrets");
                assert_eq!(label, if eligible { expected } else { None });
                assert_eq!(request.headers().len(), usize::from(label.is_some()));
            }
        }
    }
}
