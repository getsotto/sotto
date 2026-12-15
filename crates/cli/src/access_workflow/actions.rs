use std::collections::HashSet;
use std::io::Read;

use clap::Subcommand;
use inquire::validator::Validation;
use inquire::{Confirm, InquireError, Text};
use reqwest::{blocking::Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sotto_cli::error::{Error, Result};
use sotto_cli::prompts;
use sotto_cli::remote::workflow_auth::WorkflowActionPreview;
use uuid::Uuid;

use super::{
    client_builder, cursor, endpoint, identifier, list_url, read, terminal, Environment, History,
    OwnRequest, Page, MAX_RESPONSE_BYTES, REQUEST_TIMEOUT,
};

const CHECK_ACCESS: &str =
    "Check My requests or the request history in Access before trying again.";
const MAX_ACTION_TEXT: usize = 500;

#[derive(Subcommand)]
pub(super) enum Action {
    /// Request access to an environment by its exact ID.
    Request {
        #[arg(value_parser = environment_id)]
        environment_id: String,
    },
    /// Withdraw one of your open requests.
    Withdraw { id: Uuid },
    /// Approve a pending request. A key holder grants access separately.
    Approve { id: Uuid },
    /// Decline a pending request.
    Decline { id: Uuid },
}

fn environment_id(value: &str) -> std::result::Result<String, String> {
    identifier(value, "environment")
}

pub(super) fn require_terminal() -> Result<()> {
    if prompts::can_prompt() {
        Ok(())
    } else {
        Err(Error::Input(
            "Access actions require an interactive terminal".into(),
        ))
    }
}

impl Action {
    fn name(&self) -> &'static str {
        match self {
            Self::Request { .. } => "request access",
            Self::Withdraw { .. } => "withdraw",
            Self::Approve { .. } => "approve",
            Self::Decline { .. } => "decline",
        }
    }

    fn accepts(&self, state: &str) -> bool {
        matches!(
            (self, state),
            (Self::Withdraw { .. }, "Pending" | "Approved")
                | (Self::Approve { .. } | Self::Decline { .. }, "Pending")
        )
    }

    fn accepts_receipt(&self, state: &str) -> bool {
        matches!(
            (self, state),
            (Self::Request { .. }, "Pending" | "Approved")
                | (Self::Withdraw { .. }, "Withdrawn")
                | (Self::Approve { .. }, "Approved")
                | (Self::Decline { .. }, "Declined")
        )
    }

    fn optional_text(&self) -> Option<&'static str> {
        match self {
            Self::Request { .. } => Some("Reason for requesting access (optional)"),
            Self::Decline { .. } => Some("Decline note (optional)"),
            _ => None,
        }
    }

    fn inspect(&self, context: &ReadContext<'_>) -> Result<Snapshot> {
        match self {
            Self::Request { environment_id } => {
                let environment = context
                    .find::<Environment>("environments", None, |item| item.id == *environment_id)?
                    .ok_or_else(|| {
                        Error::NotFound(
                            "no requestable environment has that exact ID in this organisation"
                                .into(),
                        )
                    })?;
                if let Some(open) =
                    context.find::<OwnRequest>("my-requests", Some("open"), |item| {
                        item.environment == environment.id
                    })?
                {
                    return Err(Error::Conflict(format!(
                        "Request {} is already {}. Open My requests to check its status.",
                        open.id,
                        terminal(&open.state),
                    )));
                }
                Ok(Snapshot {
                    environment: environment.id,
                    label: environment.label,
                    request: None,
                })
            }
            Self::Withdraw { id } | Self::Approve { id } | Self::Decline { id } => {
                let url = endpoint(context.origin, &format!("/api/workflow/v1/requests/{id}"));
                let history: History = read(context.http, url, context.token, context.browser)?;
                if history.organisation != context.org || history.id != *id {
                    return Err(Error::NotFound(
                        "request is unavailable in the selected organisation".into(),
                    ));
                }
                if !self.accepts(&history.state) {
                    return Err(Error::Conflict(format!(
                        "Cannot {} a request in state {}. {CHECK_ACCESS}",
                        self.name(),
                        terminal(&history.state)
                    )));
                }
                Ok(Snapshot {
                    environment: history.environment,
                    label: history.label,
                    request: Some((history.id, history.state)),
                })
            }
        }
    }
}

pub(super) struct ReadContext<'a> {
    pub(super) http: &'a Client,
    pub(super) origin: &'a Url,
    pub(super) browser: &'a Url,
    pub(super) org: &'a str,
    pub(super) token: &'a str,
}

impl ReadContext<'_> {
    pub(super) fn completed_request(&self, id: Uuid) -> Result<Option<OwnRequest>> {
        self.find::<OwnRequest>("my-requests", Some("completed"), |item| item.id == id)
    }

    fn find<T: serde::de::DeserializeOwned>(
        &self,
        route: &str,
        state: Option<&str>,
        matches: impl Fn(&T) -> bool,
    ) -> Result<Option<T>> {
        let scope = format!("/api/workflow/v1/orgs/{}", self.org);
        let mut next = None;
        let mut visited = HashSet::new();
        loop {
            let url = list_url(self.origin, &scope, route, state, next.as_deref());
            let page: Page<T> = read(self.http, url, self.token, self.browser)?;
            if let Some(item) = page.items.into_iter().find(&matches) {
                return Ok(Some(item));
            }
            let Some(value) = page.next_cursor else {
                return Ok(None);
            };
            if cursor(&value).is_err() || !visited.insert(value.clone()) {
                return Err(Error::Unavailable(
                    "Access returned an invalid continuation cursor".into(),
                ));
            }
            next = Some(value);
        }
    }
}

struct Snapshot {
    environment: String,
    label: String,
    request: Option<(Uuid, String)>,
}

impl Snapshot {
    fn show(&self, org: &str, action: &Action) {
        eprintln!("Organisation: {org}");
        eprintln!(
            "Environment: {} ({})",
            terminal(&self.label),
            terminal(&self.environment)
        );
        if let Some((id, state)) = &self.request {
            eprintln!("Request: {id}\nCurrent state: {}", terminal(state));
        } else {
            eprintln!("Current state: no open request for this environment");
        }
        eprintln!("Action: {}", action.name());
        if matches!(action, Action::Approve { .. }) {
            eprintln!("Approval records a decision. A Sotto key holder grants access separately.");
        }
    }
}

pub(super) fn prompt_result<T>(result: std::result::Result<T, InquireError>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(InquireError::OperationCanceled | InquireError::OperationInterrupted) => Ok(None),
        Err(_) => Err(Error::Input(
            "could not read the Access action prompt".into(),
        )),
    }
}

fn optional_text(label: &str) -> Result<Option<String>> {
    prompt_result(
        Text::new(label)
            .with_validator(|text: &str| {
                Ok(
                    if text.chars().count() <= MAX_ACTION_TEXT
                        && !text.chars().any(char::is_control)
                    {
                        Validation::Valid
                    } else {
                        Validation::Invalid("Use up to 500 characters of plain text.".into())
                    },
                )
            })
            .prompt(),
    )
}

fn after_confirmation<T>(
    confirmed: Option<bool>,
    execute: impl FnOnce() -> Result<T>,
) -> Result<Option<T>> {
    if confirmed == Some(true) {
        execute().map(Some)
    } else {
        Ok(None)
    }
}

pub(super) fn run(
    action: &Action,
    http: &Client,
    origin: &Url,
    org: &str,
    browser: &Url,
    preview: WorkflowActionPreview<'_>,
    structured: bool,
) -> Result<()> {
    let snapshot = action.inspect(&ReadContext {
        http,
        origin,
        browser,
        org,
        token: preview.token(),
    })?;
    snapshot.show(org, action);
    let text = if let Some(label) = action.optional_text() {
        let Some(value) = optional_text(label)? else {
            return Ok(());
        };
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    } else {
        None
    };
    let confirmed = prompt_result(
        Confirm::new("Continue with this action?")
            .with_default(false)
            .prompt(),
    )?;
    if let Some(receipt) = after_confirmation(confirmed, || {
        let http = client_builder()
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| Error::Network("could not create the Access action client".into()))?;
        let token = preview.authorize_action()?;
        let (url, body) = if let Some((id, state)) = &snapshot.request {
            (
                endpoint(origin, &format!("/api/workflow/v1/requests/{id}/actions")),
                json!({"action": action.name(), "expectedState": state, "declineNote": text}),
            )
        } else {
            (
                endpoint(
                    origin,
                    &format!(
                        "/api/workflow/v1/orgs/{org}/environments/{}/requests",
                        snapshot.environment
                    ),
                ),
                json!({"reason": text}),
            )
        };
        let payload = serde_json::to_vec(&body)
            .map_err(|_| Error::Io("could not encode the Access action".into()))?;
        let expected = snapshot.request.as_ref().map(|(id, _)| *id);
        eprintln!(
            "If interrupted, check My requests or the request history in Access before trying again."
        );
        let send = ActionRequest {
            url,
            key: Uuid::new_v4(),
            payload,
            expected,
            action,
        };
        send.execute(&http, &token)
    })? {
        if structured {
            super::json(&receipt)?;
        } else {
            println!("Request {} is {}.", receipt.id, terminal(&receipt.state));
        }
        if matches!(action, Action::Approve { .. }) {
            eprintln!("Approval recorded. A Sotto key holder still needs to grant access.");
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize, Serialize)]
struct Receipt {
    id: Uuid,
    state: String,
}

enum AttemptError {
    Uncertain,
    Rejected(Error),
}

struct ActionRequest<'a> {
    url: Url,
    key: Uuid,
    payload: Vec<u8>,
    expected: Option<Uuid>,
    action: &'a Action,
}

impl ActionRequest<'_> {
    fn execute(&self, http: &Client, token: &str) -> Result<Receipt> {
        let attempt = || self.send_once(http, token);
        match attempt() {
            Ok(receipt) => Ok(receipt),
            Err(AttemptError::Rejected(error)) => Err(error),
            Err(AttemptError::Uncertain) => attempt().map_err(|_| {
                Error::Unavailable(format!(
                    "Could not confirm the workflow action. {CHECK_ACCESS}"
                ))
            }),
        }
    }

    fn send_once(&self, http: &Client, token: &str) -> std::result::Result<Receipt, AttemptError> {
        let response = http
            .post(self.url.clone())
            .bearer_auth(token)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .header("Idempotency-Key", self.key.to_string())
            .timeout(REQUEST_TIMEOUT)
            .body(self.payload.clone())
            .send()
            .map_err(|_| AttemptError::Uncertain)?;
        let status = response.status();
        if status != StatusCode::OK {
            let error = match status {
                StatusCode::BAD_REQUEST => {
                    Error::Input("Access rejected the workflow action".into())
                }
                StatusCode::UNAUTHORIZED => {
                    Error::Unavailable("Access action authorisation expired or was rejected".into())
                }
                StatusCode::FORBIDDEN => Error::Forbidden(
                    "your current organisation access does not permit this workflow action".into(),
                ),
                StatusCode::CONFLICT => Error::Conflict(format!(
                    "The request state or action conflicted with Access. {CHECK_ACCESS}"
                )),
                StatusCode::TOO_MANY_REQUESTS => {
                    Error::RateLimited("try the Access action again later".into())
                }
                StatusCode::NOT_FOUND => {
                    let mut body = Vec::new();
                    let missing = response
                        .take(MAX_RESPONSE_BYTES + 1)
                        .read_to_end(&mut body)
                        .is_ok()
                        && serde_json::from_slice::<Value>(&body)
                            .is_ok_and(|error| error["error"] == "not_found");
                    if missing {
                        Error::NotFound(
                            "request or environment is unavailable to this account".into(),
                        )
                    } else {
                        Error::Unavailable("Access workflow actions are unavailable".into())
                    }
                }
                status if status.is_success() => return Err(AttemptError::Uncertain),
                _ => Error::Unavailable(format!(
                    "Access workflow actions are unavailable. {CHECK_ACCESS}"
                )),
            };
            return Err(AttemptError::Rejected(error));
        }

        let mut body = Vec::new();
        response
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut body)
            .map_err(|_| AttemptError::Uncertain)?;
        if body.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(AttemptError::Uncertain);
        }
        let receipt: Receipt =
            serde_json::from_slice(&body).map_err(|_| AttemptError::Uncertain)?;
        if self.expected.is_some_and(|id| id != receipt.id)
            || !self.action.accepts_receipt(&receipt.state)
        {
            return Err(AttemptError::Uncertain);
        }
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    struct Captured {
        target: String,
        headers: std::collections::BTreeMap<String, String>,
        body: Vec<u8>,
    }

    fn fixture(responses: Vec<Option<(&'static str, String)>>) -> (Url, JoinHandle<Vec<Captured>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let mut captured = Vec::new();
            for reply in responses {
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(
                                Instant::now() < deadline,
                                "expected another fixture request"
                            );
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("fixture accept failed: {error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(&stream);
                let mut target = String::new();
                reader.read_line(&mut target).unwrap();
                let mut headers = std::collections::BTreeMap::new();
                loop {
                    let mut line = String::new();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    let (key, value) = line.split_once(':').unwrap();
                    headers.insert(key.to_ascii_lowercase(), value.trim().to_owned());
                }
                let length = headers
                    .get("content-length")
                    .map_or(0, |value| value.parse().unwrap());
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                captured.push(Captured {
                    target,
                    headers,
                    body,
                });
                if let Some((status, body)) = reply {
                    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                }
            }
            captured
        });
        (origin, server)
    }

    fn http() -> Client {
        client_builder()
            .retry(reqwest::retry::never())
            .no_proxy()
            .build()
            .unwrap()
    }

    fn page(items: Value, next: Option<&str>) -> Option<(&'static str, String)> {
        Some((
            "200 OK",
            json!({"items":items, "nextCursor":next}).to_string(),
        ))
    }

    #[test]
    fn cancellation_does_not_authorise_or_submit() {
        for cancelled in [None, Some(false)] {
            let result = after_confirmation::<()>(cancelled, || {
                panic!("action dispatched after cancellation")
            });
            assert!(result.unwrap().is_none());
        }
    }

    #[test]
    fn delegation_reads_only_personal_completed_requests_across_pages() {
        let id = Uuid::new_v4();
        let (origin, server) = fixture(vec![
            page(json!([]), Some("next-page")),
            page(
                json!([{"id":id,"label":"Dev","environment":"env-id",
                "state":"Fulfilled","submittedAt":"fixture"}]),
                None,
            ),
        ]);
        let item = ReadContext {
            http: &http(),
            origin: &origin,
            browser: &origin,
            org: "team",
            token: "read-fixture",
        }
        .completed_request(id)
        .unwrap()
        .unwrap();
        assert_eq!(item.id, id);
        assert_eq!(item.environment, "env-id");
        let requests = server.join().unwrap();
        assert!(requests.iter().all(|request| request
            .target
            .contains("/api/workflow/v1/orgs/team/my-requests?state=completed")));
        assert!(requests[1].target.contains("cursor=next-page"));
    }

    #[test]
    fn request_uses_exact_environment_id_across_pages_even_with_duplicate_labels() {
        let (origin, server) = fixture(vec![
            page(
                json!([{"id":"env-other","label":"Production"}]),
                Some("next-page"),
            ),
            page(json!([{"id":"env-exact","label":"Production"}]), None),
            page(json!([]), None),
        ]);
        let snapshot = Action::Request {
            environment_id: "env-exact".into(),
        }
        .inspect(&ReadContext {
            http: &http(),
            origin: &origin,
            browser: &origin,
            org: "team",
            token: "read-fixture",
        })
        .unwrap();
        assert_eq!(snapshot.environment, "env-exact");
        assert_eq!(snapshot.label, "Production");
        assert!(snapshot.request.is_none());
        let requests = server.join().unwrap();
        assert!(requests[1].target.contains("environments?cursor=next-page"));
        assert!(requests[2].target.contains("my-requests?state=open"));
        assert!(requests
            .iter()
            .all(|request| request.headers["authorization"] == "Bearer read-fixture"));

        let (origin, server) = fixture(vec![page(
            json!([{"id":"env-a","label":"Production"},{"id":"env-b","label":"Production"}]),
            None,
        )]);
        let result = Action::Request {
            environment_id: "Production".into(),
        }
        .inspect(&ReadContext {
            http: &http(),
            origin: &origin,
            browser: &origin,
            org: "team",
            token: "read-fixture",
        });
        assert!(matches!(result, Err(Error::NotFound(_))));
        server.join().unwrap();
    }

    #[test]
    fn request_decision_checks_returned_id_organisation_and_current_state() {
        let id = Uuid::new_v4();
        let action = Action::Approve { id };
        for (org, returned, state) in [
            ("other", id, "Pending"),
            ("team", Uuid::new_v4(), "Pending"),
            ("team", id, "Approved"),
        ] {
            let (origin, server) = fixture(vec![Some(("200 OK", json!({
                "id": returned, "organisation": org, "environment": "prod", "label": "Production",
                "state": state,
            }).to_string()))]);
            let result = action.inspect(&ReadContext {
                http: &http(),
                origin: &origin,
                browser: &origin,
                org: "team",
                token: "read-fixture",
            });
            if state == "Approved" {
                assert!(matches!(result, Err(Error::Conflict(_))));
            } else {
                assert!(matches!(result, Err(Error::NotFound(_))));
            }
            assert!(server.join().unwrap()[0]
                .target
                .contains(&format!("/requests/{id} ")));
        }
        assert!(Action::Withdraw { id }.accepts("Approved"));
    }

    fn approval<'a>(origin: &Url, action: &'a Action, id: Uuid) -> ActionRequest<'a> {
        ActionRequest {
            url: endpoint(origin, &format!("/api/workflow/v1/requests/{id}/actions")),
            key: Uuid::new_v4(),
            payload: br#"{"action":"approve","expectedState":"Pending"}"#.to_vec(),
            expected: Some(id),
            action,
        }
    }

    #[test]
    fn uncertain_output_retries_once_with_identical_key_payload_and_authority() {
        let id = Uuid::new_v4();
        let action = Action::Approve { id };
        for first in [None, Some(("200 OK", "malformed output".into()))] {
            let (origin, server) = fixture(vec![
                first,
                Some((
                    "200 OK",
                    json!({
                        "id": id, "state": "Approved",
                    })
                    .to_string(),
                )),
            ]);
            let request = approval(&origin, &action, id);
            let receipt = request.execute(&http(), "action-fixture").unwrap();
            assert_eq!(receipt.state, "Approved");
            let sent = server.join().unwrap();
            assert_eq!(sent.len(), 2);
            for attempt in sent {
                assert_eq!(attempt.headers["idempotency-key"], request.key.to_string());
                assert_eq!(attempt.headers["authorization"], "Bearer action-fixture");
                assert_eq!(attempt.body, request.payload);
                assert!(attempt.target.starts_with("POST "));
            }
        }
    }

    #[test]
    fn stale_and_unavailable_responses_are_not_retried() {
        let id = Uuid::new_v4();
        let action = Action::Approve { id };
        for status in ["409 Conflict", "503 Service Unavailable"] {
            let (origin, server) = fixture(vec![Some((status, "private response".into()))]);
            let error = approval(&origin, &action, id)
                .execute(&http(), "action-fixture")
                .unwrap_err();
            if status.starts_with("409") {
                assert!(matches!(error, Error::Conflict(_)));
            } else {
                assert!(error
                    .to_string()
                    .contains("workflow actions are unavailable"));
            }
            assert!(error.to_string().contains(CHECK_ACCESS));
            assert!(!error.to_string().contains("private response"));
            assert_eq!(server.join().unwrap().len(), 1);
        }
    }

    #[test]
    fn after_two_uncertain_attempts_direct_the_user_to_read_before_retrying() {
        let id = Uuid::new_v4();
        let action = Action::Approve { id };
        let (origin, server) = fixture(vec![None, None]);
        let error = approval(&origin, &action, id)
            .execute(&http(), "action-fixture")
            .unwrap_err();
        assert!(error.to_string().contains("Could not confirm"));
        assert!(error.to_string().contains(CHECK_ACCESS));
        assert_eq!(server.join().unwrap().len(), 2);
    }
}
