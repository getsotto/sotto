//! Access workflows without unlocking the vault or storing credentials.

mod actions;
mod delegate;

use std::io::Read;
use std::time::Duration;

use clap::{Args, Subcommand};
use reqwest::{blocking::Client, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sotto_cli::error::{Error, Result};
use sotto_cli::remote::{config, workflow_auth::WorkflowIssuer};
use uuid::Uuid;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_RESPONSE_BYTES: u64 = 256 * 1024;
const MAX_CURSOR_LENGTH: usize = 1024;

#[derive(Args)]
pub(super) struct AccessArgs {
    /// Sotto issuer origin. Defaults to the configured sync server.
    #[arg(long)]
    server: Option<String>,
    /// Exact Sotto organisation ID.
    #[arg(long, value_parser = organisation_id)]
    org: String,
    /// Print structured output to stdout.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: AccessCommand,
}

#[derive(Subcommand)]
enum AccessCommand {
    /// List requestable environments.
    Environments {
        /// Continue from the previous page's cursor.
        #[arg(long, value_parser = cursor)]
        cursor: Option<String>,
    },
    /// List your open requests.
    MyRequests {
        /// Show completed requests instead.
        #[arg(long)]
        completed: bool,
        /// Continue from the previous page's cursor.
        #[arg(long, value_parser = cursor)]
        cursor: Option<String>,
    },
    /// List requests awaiting review.
    Reviews {
        /// Show approvals still awaiting a Sotto grant.
        #[arg(long)]
        awaiting_grant: bool,
        /// Continue from the previous page's cursor.
        #[arg(long, value_parser = cursor)]
        cursor: Option<String>,
    },
    /// Delegate part of an existing local broker grant after a fulfilled Access request.
    Delegate(delegate::DelegateArgs),
    /// Show a single request's status and direct link.
    Show { id: Uuid },
    #[command(flatten)]
    Action(actions::Action),
}

fn organisation_id(value: &str) -> std::result::Result<String, String> {
    identifier(value, "organisation")
}

fn identifier(value: &str, kind: &str) -> std::result::Result<String, String> {
    if !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        Ok(value.to_owned())
    } else {
        Err(format!("enter the exact {kind} ID"))
    }
}

fn cursor(value: &str) -> std::result::Result<String, String> {
    if !value.is_empty()
        && value.len() <= MAX_CURSOR_LENGTH
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    {
        Ok(value.to_owned())
    } else {
        Err("copy the cursor from the previous Access page".into())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    items: Vec<T>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    next_cursor: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Environment {
    id: String,
    label: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct OwnRequest {
    id: Uuid,
    label: String,
    environment: String,
    state: String,
    submitted_at: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    id: Uuid,
    label: String,
    requester: String,
    submitted_at: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    approved_at: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReviewPage {
    #[serde(flatten)]
    page: Page<Review>,
    review_allowed: bool,
}

#[derive(Deserialize)]
struct History {
    id: Uuid,
    organisation: String,
    environment: String,
    label: String,
    state: String,
}

#[derive(Serialize)]
struct RequestStatus {
    id: Uuid,
    organisation: String,
    environment: String,
    label: String,
    state: String,
    link: String,
}

fn client_builder() -> reqwest::blocking::ClientBuilder {
    let builder = Client::builder();
    #[cfg(target_os = "linux")]
    let builder = builder.use_rustls_tls();
    builder
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
}

fn client() -> Result<Client> {
    client_builder()
        .build()
        .map_err(|_| Error::Network("could not create the Access client".into()))
}

fn endpoint(origin: &Url, path: &str) -> Url {
    origin
        .join(path)
        .expect("fixed path and validated identifiers")
}

fn read<T: DeserializeOwned>(http: &Client, url: Url, token: &str, browser: &Url) -> Result<T> {
    read_with_timeout(http, url, token, browser, REQUEST_TIMEOUT)
}

fn read_with_timeout<T: DeserializeOwned>(
    http: &Client,
    url: Url,
    token: &str,
    browser: &Url,
    timeout: Duration,
) -> Result<T> {
    let response = http
        .get(url)
        .bearer_auth(token)
        .header("Accept", "application/json")
        .timeout(timeout)
        .send()
        .map_err(|_| Error::Network("could not reach Sotto Access".into()))?;
    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err(Error::Unavailable(
            "Access authorisation expired or was rejected; rerun the command to authorise again"
                .into(),
        ));
    }
    if status == StatusCode::FORBIDDEN {
        return Err(Error::Forbidden(
            "your current organisation access does not permit this workflow read".into(),
        ));
    }
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err(Error::RateLimited("try the Access read again later".into()));
    }
    if status.is_server_error() {
        return Err(Error::Unavailable(format!(
            "Sotto Access is temporarily unavailable; try again or open {browser}"
        )));
    }
    if status == StatusCode::BAD_REQUEST {
        return Err(Error::Input(
            "Access rejected the request or cursor; restart from the first page".into(),
        ));
    }
    let mut body = Vec::new();
    response
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|_| Error::Network("could not read the Access response".into()))?;
    if body.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(Error::Unavailable(
            "Access returned an oversized response".into(),
        ));
    }
    if status == StatusCode::NOT_FOUND {
        #[derive(Deserialize)]
        struct ApiError {
            error: String,
        }
        if serde_json::from_slice::<ApiError>(&body).is_ok_and(|error| error.error == "not_found") {
            return Err(Error::NotFound(
                "request is missing or unavailable to this account".into(),
            ));
        }
        return Err(Error::Unavailable(format!(
            "workflow API v1 is unavailable; open {browser}"
        )));
    }
    if status != StatusCode::OK {
        return Err(Error::Unavailable(format!(
            "unexpected Access response; open {browser}"
        )));
    }
    serde_json::from_slice(&body).map_err(|_| {
        Error::Unavailable(format!(
            "incompatible Access workflow response; open {browser}"
        ))
    })
}

/// Two environments can share a label, so the plain status names the environment ID too.
fn status_text(status: &RequestStatus) -> String {
    format!(
        "{}  {}  {}\n{}",
        terminal(&status.state),
        terminal(&status.label),
        terminal(&status.environment),
        status.link
    )
}

fn terminal(value: &str) -> String {
    value
        .chars()
        .flat_map(|ch| {
            if ch.is_control() {
                ch.escape_default().collect::<Vec<_>>()
            } else {
                vec![ch]
            }
        })
        .collect()
}

fn json(value: &impl Serialize) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string(value)
            .map_err(|_| Error::Io("could not encode Access output".into()))?
    );
    Ok(())
}

fn show_page<T: Serialize>(page: Page<T>, structured: bool, render: impl Fn(&T)) -> Result<()> {
    if structured {
        return json(&page);
    }
    print_page(&page, render);
    Ok(())
}

fn print_page<T>(page: &Page<T>, render: impl Fn(&T)) {
    if page.items.is_empty() {
        println!("No items on this page.");
    }
    page.items.iter().for_each(render);
    if let Some(next) = &page.next_cursor {
        println!("Next cursor: {}", terminal(next));
    }
}

fn list_url(
    origin: &Url,
    scope: &str,
    route: &str,
    state: Option<&str>,
    cursor: Option<&str>,
) -> Url {
    let mut url = endpoint(origin, &format!("{scope}/{route}"));
    if let Some(state) = state {
        url.query_pairs_mut().append_pair("state", state);
    }
    if let Some(cursor) = cursor {
        url.query_pairs_mut().append_pair("cursor", cursor);
    }
    url
}

pub(super) fn run(args: &AccessArgs) -> Result<()> {
    if matches!(
        args.command,
        AccessCommand::Action(_) | AccessCommand::Delegate(_)
    ) {
        actions::require_terminal()?;
    }
    let server = match config::server_url_override(args.server.as_deref()) {
        Some(server) => server,
        None => config::server_url(None, &sotto_cli::paths::config_path()?)?,
    };
    let issuer = WorkflowIssuer::discover(&server)?;
    let origin = issuer.access_origin();
    let browser = endpoint(origin, &format!("/orgs/{}/environments", args.org));
    let http = client()?;
    if let AccessCommand::Action(action) = &args.command {
        let preview = issuer.authorize_action_preview()?;
        return actions::run(
            action, &http, origin, &args.org, &browser, preview, args.json,
        );
    }
    if let AccessCommand::Delegate(options) = &args.command {
        let (token, subject) = issuer.authorize_member()?;
        let context = actions::ReadContext {
            http: &http,
            origin,
            browser: &browser,
            org: &args.org,
            token: &token,
        };
        return delegate::run(options, &context, args.json, server, subject);
    }
    let token = issuer.authorize()?;
    let scope = format!("/api/workflow/v1/orgs/{}", args.org);
    match &args.command {
        AccessCommand::Action(_) => unreachable!("actions use subject-bound read previews"),
        AccessCommand::Environments { cursor } => {
            let url = list_url(origin, &scope, "environments", None, cursor.as_deref());
            let page: Page<Environment> = read(&http, url, &token, &browser)?;
            show_page(page, args.json, |item| {
                println!("{}  {}", terminal(&item.id), terminal(&item.label))
            })
        }
        AccessCommand::MyRequests { completed, cursor } => {
            let state = if *completed { "completed" } else { "open" };
            let url = list_url(
                origin,
                &scope,
                "my-requests",
                Some(state),
                cursor.as_deref(),
            );
            let page: Page<OwnRequest> = read(&http, url, &token, &browser)?;
            show_page(page, args.json, |item| {
                println!(
                    "{}  {}  {}",
                    item.id,
                    terminal(&item.state),
                    terminal(&item.label)
                )
            })
        }
        AccessCommand::Reviews {
            awaiting_grant,
            cursor,
        } => {
            let state = if *awaiting_grant {
                "awaiting-grant"
            } else {
                "pending"
            };
            let url = list_url(origin, &scope, "reviews", Some(state), cursor.as_deref());
            let page: ReviewPage = read(&http, url, &token, &browser)?;
            if args.json {
                return json(&page);
            }
            if !page.review_allowed {
                println!("Your account can view this queue. Review actions are unavailable.");
            }
            print_page(&page.page, |item| {
                println!(
                    "{}  {}  {}",
                    item.id,
                    terminal(&item.requester),
                    terminal(&item.label)
                )
            });
            Ok(())
        }
        AccessCommand::Delegate(_) => unreachable!("delegation uses a subject-bound read"),
        AccessCommand::Show { id } => {
            let url = endpoint(origin, &format!("/api/workflow/v1/requests/{id}"));
            let history: History = read(&http, url, &token, &browser)?;
            if history.organisation != args.org || history.id != *id {
                return Err(Error::NotFound(
                    "request is unavailable in the selected organisation".into(),
                ));
            }
            let status = RequestStatus {
                id: history.id,
                organisation: history.organisation,
                environment: history.environment,
                label: history.label,
                state: history.state,
                link: endpoint(origin, &format!("/requests/{id}")).to_string(),
            };
            if args.json {
                return json(&status);
            }
            println!("{}", status_text(&status));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    fn fixture(status: &str, body: &str) -> (Url, std::thread::JoinHandle<()>) {
        response_fixture(status, &[body], Duration::ZERO)
    }

    fn response_fixture(
        status: &str,
        chunks: &[&str],
        delay: Duration,
    ) -> (Url, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let status = status.to_owned();
        let chunks: Vec<_> = chunks.iter().map(|chunk| chunk.to_string()).collect();
        let length: usize = chunks.iter().map(String::len).sum();
        let thread = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                socket.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            assert!(String::from_utf8_lossy(&request)
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture"));
            write!(socket, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n").unwrap();
            for chunk in chunks {
                std::thread::sleep(delay);
                if socket.write_all(chunk.as_bytes()).is_err() {
                    break;
                }
            }
        });
        (origin, thread)
    }

    #[test]
    fn reads_empty_pages_and_reports_expired_or_unsupported_authority() {
        let http = Client::builder().no_proxy().build().unwrap();
        let (origin, fixture) = fixture(
            "200 OK",
            r#"{"items":[],"nextCursor":null,"additive":true}"#,
        );
        let page: Page<OwnRequest> = read(&http, origin.clone(), "fixture", &origin).unwrap();
        assert!(page.items.is_empty() && page.next_cursor.is_none());
        fixture.join().unwrap();

        for (status, payload, expected) in [
            (
                "401 Unauthorized",
                r#"{"error":"invalid_token","secret":"private text"}"#,
                "authorisation expired",
            ),
            (
                "404 Not Found",
                r#"{"error":"unsupported_version"}"#,
                "workflow API v1",
            ),
            (
                "503 Service Unavailable",
                r#"{"error":"unavailable"}"#,
                "temporarily unavailable",
            ),
        ] {
            let (origin, thread) = self::fixture(status, payload);
            let error = read::<Page<OwnRequest>>(&http, origin.clone(), "fixture", &origin)
                .err()
                .expect("expected an incompatible response");
            assert!(error.to_string().contains(expected));
            assert!(!error.to_string().contains("private text"));
            thread.join().unwrap();
        }
    }

    #[test]
    fn rejects_bad_input_without_reading_a_stalled_body() {
        let timeout = Duration::from_millis(400);
        let (origin, server) =
            response_fixture("400 Bad Request", &["body"], Duration::from_millis(650));
        let http = Client::builder().no_proxy().build().unwrap();
        let result = read_with_timeout::<serde_json::Value>(
            &http,
            origin.clone(),
            "fixture",
            &origin,
            timeout,
        );
        server.join().unwrap();
        assert!(matches!(result, Err(Error::Input(_))), "{result:?}");
    }

    #[test]
    fn access_deadline_covers_a_trickling_response_body() {
        let timeout = Duration::from_millis(400);
        let (origin, server) =
            response_fixture("200 OK", &["n", "u", "l", "l"], Duration::from_millis(160));
        let http = Client::builder()
            .no_proxy()
            .timeout(timeout)
            .build()
            .unwrap();
        let result = read_with_timeout::<serde_json::Value>(
            &http,
            origin.clone(),
            "fixture",
            &origin,
            timeout,
        );
        server.join().unwrap();
        assert!(
            matches!(result, Err(Error::Network(ref message)) if message.contains("could not read")),
            "{result:?}"
        );
    }

    #[test]
    fn list_responses_require_nullable_v1_fields() {
        assert!(serde_json::from_str::<Page<Environment>>(r#"{"items":[]}"#).is_err());
        assert!(
            serde_json::from_str::<Page<Environment>>(r#"{"items":[],"nextCursor":null}"#)
                .unwrap()
                .next_cursor
                .is_none()
        );
        let mut item = serde_json::json!({
            "id": Uuid::nil(), "label": "Development", "requester": "user",
            "submittedAt": "2026-12-14T20:00:00Z"
        });
        assert!(serde_json::from_value::<Review>(item.clone()).is_err());
        item["approvedAt"] = serde_json::Value::Null;
        assert!(serde_json::from_value::<Review>(item)
            .unwrap()
            .approved_at
            .is_none());
    }

    #[test]
    fn status_projection_excludes_private_history_and_uses_the_registered_browser_origin() {
        let origin = Url::parse("https://access.example.test").unwrap();
        let id = Uuid::nil();
        let history: History = serde_json::from_value(serde_json::json!({
            "id": id, "organisation": "team", "environment": "dev", "label": "Development",
            "state": "Pending", "reason": "private text", "events": [{"declineNote":"private note"}]
        }))
        .unwrap();
        let output = serde_json::to_value(RequestStatus {
            id: history.id,
            organisation: history.organisation,
            environment: history.environment,
            label: history.label,
            state: history.state,
            link: endpoint(&origin, &format!("/requests/{id}")).to_string(),
        })
        .unwrap();
        assert_eq!(
            output["link"],
            format!("https://access.example.test/requests/{id}")
        );
        assert!(!output.to_string().contains("private"));
        assert_eq!(terminal("line\n\u{1b}"), "line\\n\\u{1b}");
    }

    #[test]
    fn plain_status_names_the_environment_of_a_shared_label() {
        let origin = Url::parse("https://access.example.test").unwrap();
        let id = Uuid::nil();
        let status = |environment: &str| RequestStatus {
            id,
            organisation: "team-a".into(),
            environment: environment.into(),
            label: "Development".into(),
            state: "Pending".into(),
            link: endpoint(&origin, &format!("/requests/{id}")).to_string(),
        };
        let link = format!("https://access.example.test/requests/{id}");

        assert_eq!(
            status_text(&status("env-a")),
            format!("Pending  Development  env-a\n{link}")
        );
        assert_eq!(
            status_text(&status("env-b")),
            format!("Pending  Development  env-b\n{link}")
        );
        assert_eq!(
            status_text(&status("env\u{1b}")),
            format!("Pending  Development  env\\u{{1b}}\n{link}")
        );
    }
}
