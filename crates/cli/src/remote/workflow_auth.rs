//! Browser consent for one in-memory Access workflow bearer.

use std::{io::Read, net::TcpListener, time::Duration};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use reqwest::{blocking::Client, redirect::Policy, Url};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sotto_core::random;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::error::{Error, Result};

const PREFIX: &str = "/integrations/access/workflow/v1";
const ISSUER_PATH: &str = "/integrations/access/oidc";
const CLIENT_ID: &str = "sotto-access-cli";
const SCOPE: &str = "workflow:read";
const ACTION_SCOPE: &str = "workflow:act";
const CALLBACK_PATH: &str = "/access/callback";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE_BYTES: u64 = 16 * 1024;

pub struct WorkflowIssuer {
    http: Client,
    access_origin: Url,
    authorisation_endpoint: Url,
    token_endpoint: Url,
    actions_supported: bool,
}

#[derive(Deserialize)]
struct Metadata {
    version: u64,
    issuer: String,
    client_id: String,
    scope: String,
    action_scope: Option<String>,
    access_origin: String,
    authorization_endpoint: String,
    token_endpoint: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    access_origin: String,
    token_type: String,
    scope: String,
    expires_in: u64,
    sub: Option<String>,
}

struct WorkflowGrant {
    token: Zeroizing<String>,
    subject: Option<String>,
}

impl WorkflowGrant {
    fn into_subject_bound(self) -> Result<(Zeroizing<String>, String)> {
        let subject = self.subject.filter(|subject| !subject.trim().is_empty())
            .ok_or_else(|| Error::Unavailable(
                "The issuer did not identify the consenting account. Continue in Access in your browser.".into(),
            ))?;
        Ok((self.token, subject))
    }

    fn into_matching_token(self, preview_subject: &str) -> Result<Zeroizing<String>> {
        let (token, subject) = self.into_subject_bound()?;
        if subject != preview_subject {
            return Err(Error::Input(
                "The action was authorised by a different Sotto account. Start again and use the same account for both browser consents.".into(),
            ));
        }
        Ok(token)
    }
}

/// A read grant used to inspect an action target before confirming the action.
pub struct WorkflowActionPreview<'a> {
    issuer: &'a WorkflowIssuer,
    token: Zeroizing<String>,
    subject: String,
}

impl WorkflowActionPreview<'_> {
    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn authorize_action(self) -> Result<Zeroizing<String>> {
        let Self {
            issuer,
            token,
            subject,
        } = self;
        drop(token);
        issuer
            .authorize_scope(ACTION_SCOPE)?
            .into_matching_token(&subject)
    }
}

impl WorkflowIssuer {
    pub fn discover(server: &str) -> Result<Self> {
        let origin = https_origin(server)
            .ok_or_else(|| Error::Input("workflow access requires an HTTPS Sotto origin".into()))?;
        let http = workflow_client()?;
        let metadata: Metadata = request_json(
            http.get(endpoint(&origin, &format!("{PREFIX}/metadata"))),
            "workflow issuer discovery",
            REQUEST_TIMEOUT,
        )?;
        let actions_supported = advertises_actions(&metadata);
        let (access_origin, authorisation_endpoint, token_endpoint) =
            validate_metadata(&origin, metadata)?;
        Ok(Self {
            http,
            access_origin,
            authorisation_endpoint,
            token_endpoint,
            actions_supported,
        })
    }

    pub fn access_origin(&self) -> &Url {
        &self.access_origin
    }

    pub fn require_actions(&self) -> Result<()> {
        if self.actions_supported {
            Ok(())
        } else {
            Err(Error::Unavailable(
                "this Sotto issuer does not offer Access workflow actions; continue in Access in your browser".into(),
            ))
        }
    }

    pub fn authorize(&self) -> Result<Zeroizing<String>> {
        Ok(self.authorize_scope(SCOPE)?.token)
    }

    pub fn authorize_member(&self) -> Result<(Zeroizing<String>, String)> {
        self.authorize_scope(SCOPE)?.into_subject_bound()
    }

    pub fn authorize_action_preview(&self) -> Result<WorkflowActionPreview<'_>> {
        self.require_actions()?;
        let (token, subject) = self.authorize_scope(SCOPE)?.into_subject_bound()?;
        Ok(WorkflowActionPreview {
            issuer: self,
            token,
            subject,
        })
    }

    fn authorize_scope(&self, scope: &str) -> Result<WorkflowGrant> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| Error::Io(e.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|e| Error::Io(e.to_string()))?
            .port();
        let redirect = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
        let state = Zeroizing::new(URL_SAFE_NO_PAD.encode(random::bytes::<32>()));
        let verifier = Zeroizing::new(URL_SAFE_NO_PAD.encode(random::bytes::<32>()));
        let url = authorisation_url(
            &self.authorisation_endpoint,
            &redirect,
            &state,
            &verifier,
            scope,
        );

        let code = super::auth::browser_callback(&listener, &url, |target| {
            parse_callback(target, &state)
        })?;
        let response: TokenResponse = request_json(
            self.http.post(self.token_endpoint.clone()).form(&[
                ("client_id", CLIENT_ID),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect.as_str()),
                ("code", code.as_str()),
                ("code_verifier", verifier.as_str()),
            ]),
            "workflow token exchange",
            REQUEST_TIMEOUT,
        )?;
        validate_token(response, &self.access_origin, scope)
    }
}

fn workflow_client() -> Result<Client> {
    super::http::client_builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| Error::Network("could not initialise the workflow client".into()))
}

pub(crate) fn https_origin(value: &str) -> Option<Url> {
    let authority = value.strip_prefix("https://")?;
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    if authority.contains(['/', '\\', '@', '?', '#'])
        || authority
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let url = Url::parse(value).ok()?;
    url.host().is_some().then_some(url)
}

fn endpoint(origin: &Url, path: &str) -> Url {
    let mut url = origin.clone();
    url.set_path(path);
    url
}

fn validate_metadata(origin: &Url, metadata: Metadata) -> Result<(Url, Url, Url)> {
    let authorisation = endpoint(origin, &format!("{PREFIX}/authorize"));
    let token = endpoint(origin, &format!("{PREFIX}/token"));
    if metadata.version != 1
        || metadata.client_id != CLIENT_ID
        || metadata.scope != SCOPE
        || metadata.issuer != endpoint(origin, ISSUER_PATH).as_str()
        || metadata.authorization_endpoint != authorisation.as_str()
        || metadata.token_endpoint != token.as_str()
    {
        return Err(Error::Server("invalid workflow issuer metadata".into()));
    }
    let access = https_origin(&metadata.access_origin)
        .ok_or_else(|| Error::Server("invalid workflow Access origin".into()))?;
    Ok((access, authorisation, token))
}

fn advertises_actions(metadata: &Metadata) -> bool {
    metadata.action_scope.as_deref() == Some(ACTION_SCOPE)
}

fn authorisation_url(
    endpoint: &Url,
    redirect: &str,
    state: &str,
    verifier: &str,
    scope: &str,
) -> Url {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = endpoint.clone();
    url.query_pairs_mut()
        .append_pair("client_id", CLIENT_ID)
        .append_pair("response_type", "code")
        .append_pair("scope", scope)
        .append_pair("redirect_uri", redirect)
        .append_pair("state", state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    url
}

fn parse_callback(target: &str, expected_state: &str) -> Result<Option<Zeroizing<String>>> {
    if !target
        .strip_prefix(CALLBACK_PATH)
        .is_some_and(|suffix| suffix.starts_with('?'))
        || target.contains('#')
    {
        return Ok(None);
    }
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
        return Ok(None);
    };
    let (mut code, mut state, mut error) = (None, None, None);
    for (name, value) in url.query_pairs() {
        let field = match name.as_ref() {
            "code" => &mut code,
            "state" => &mut state,
            "error" => &mut error,
            _ => return Ok(None),
        };
        if field.replace(Zeroizing::new(value.into_owned())).is_some() {
            return Ok(None);
        }
    }
    if !state.is_some_and(|state| bool::from(state.as_bytes().ct_eq(expected_state.as_bytes()))) {
        return Ok(None);
    }
    match (code, error) {
        (Some(code), None) if valid_secret(&code) => Ok(Some(code)),
        (None, Some(error)) if error.as_str() == "access_denied" => {
            Err(Error::Input("workflow authorisation cancelled".into()))
        }
        _ => Ok(None),
    }
}

fn valid_secret(secret: &str) -> bool {
    secret.len() == 43
        && URL_SAFE_NO_PAD
            .decode_slice(secret, &mut Zeroizing::new([0; 33])[..])
            .is_ok_and(|length| length == 32)
}

fn validate_token(
    response: TokenResponse,
    access_origin: &Url,
    scope: &str,
) -> Result<WorkflowGrant> {
    let token = Zeroizing::new(response.access_token);
    if https_origin(&response.access_origin).as_ref() != Some(access_origin) {
        return Err(Error::Server(
            "workflow token response does not match the discovered Access origin".into(),
        ));
    }
    if response.token_type != "Bearer"
        || response.scope != scope
        || !(1..=900).contains(&response.expires_in)
        || !valid_secret(&token)
    {
        return Err(Error::Server("invalid workflow token response".into()));
    }
    Ok(WorkflowGrant {
        token,
        subject: response.sub,
    })
}

fn request_json<T: serde::de::DeserializeOwned>(
    request: reqwest::blocking::RequestBuilder,
    action: &str,
    timeout: Duration,
) -> Result<T> {
    let response = request
        .timeout(timeout)
        .send()
        .map_err(|_| Error::Network(format!("{action} failed")))?;
    let status = response.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(Error::RateLimited(format!("try {action} again later")));
    }
    if status != reqwest::StatusCode::OK {
        return Err(Error::Server(format!(
            "{action} failed (HTTP {})",
            status.as_u16()
        )));
    }

    let mut body = Zeroizing::new(Vec::new());
    response
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|_| Error::Network(format!("{action} response could not be read")))?;
    if body.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(Error::Server(format!("{action} response is too large")));
    }
    serde_json::from_slice(&body).map_err(|_| Error::Server(format!("invalid {action} response")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOTTO: &str = "https://sotto.example:8443";
    const ACCESS: &str = "https://access.example";
    const CODE: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn metadata() -> Metadata {
        Metadata {
            version: 1,
            issuer: format!("{SOTTO}{ISSUER_PATH}"),
            client_id: CLIENT_ID.into(),
            scope: SCOPE.into(),
            action_scope: None,
            access_origin: ACCESS.into(),
            authorization_endpoint: format!("{SOTTO}{PREFIX}/authorize"),
            token_endpoint: format!("{SOTTO}{PREFIX}/token"),
        }
    }

    #[test]
    fn pins_issuer_and_endpoints_and_requires_exact_contract() {
        let origin = https_origin(SOTTO).unwrap();
        let (access, authorisation, token) = validate_metadata(&origin, metadata()).unwrap();
        assert_eq!(access.as_str(), format!("{ACCESS}/"));
        assert_eq!(authorisation.as_str(), format!("{SOTTO}{PREFIX}/authorize"));
        assert_eq!(token.as_str(), format!("{SOTTO}{PREFIX}/token"));

        let invalid: [fn(&mut Metadata); 8] = [
            |m| m.version = 2,
            |m| m.client_id = "another-client".into(),
            |m| m.scope = "workflow:read workflow:write".into(),
            |m| m.issuer = format!("{ACCESS}{ISSUER_PATH}"),
            |m| m.authorization_endpoint = format!("{SOTTO}{PREFIX}/authorize?other=1"),
            |m| m.token_endpoint = format!("{ACCESS}{PREFIX}/token"),
            |m| m.token_endpoint = format!("{SOTTO}{PREFIX}/other"),
            |m| m.access_origin = format!("{ACCESS}/private"),
        ];
        for mutate in invalid {
            let mut metadata = metadata();
            mutate(&mut metadata);
            assert!(validate_metadata(&origin, metadata).is_err());
        }
    }

    #[test]
    fn rejects_non_origin_urls() {
        for invalid in [
            "http://access.example",
            "https://user@access.example",
            "https://@access.example",
            "https://access.example/?state=private",
            "https://access.example/#fragment",
            "https://access.example/private/..",
            "https://access.example\\hidden",
            "https:///access.example",
        ] {
            assert!(https_origin(invalid).is_none());
        }
        assert!(https_origin("https://access.example:8443/").is_some());
    }

    #[test]
    fn authorisation_uses_s256_and_the_exact_loopback_redirect() {
        let redirect = "http://127.0.0.1:49152/access/callback";
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let url = authorisation_url(
            &Url::parse(&metadata().authorization_endpoint).unwrap(),
            redirect,
            "state",
            verifier,
            SCOPE,
        );
        let parameters: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
        assert_eq!(parameters["client_id"], CLIENT_ID);
        assert_eq!(parameters["response_type"], "code");
        assert_eq!(parameters["scope"], SCOPE);
        assert_eq!(parameters["redirect_uri"], redirect);
        assert_eq!(parameters["state"], "state");
        assert_eq!(parameters["code_challenge_method"], "S256");
        assert_eq!(
            parameters["code_challenge"],
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert!(!url.as_str().contains(verifier));
    }

    #[test]
    fn only_a_matching_unambiguous_callback_can_complete_or_cancel_consent() {
        let valid = format!("{CALLBACK_PATH}?code={CODE}&state=correct");
        assert_eq!(
            parse_callback(&valid, "correct").unwrap().unwrap().as_str(),
            CODE
        );
        let cancellation = parse_callback(
            "/access/callback?error=access_denied&state=correct",
            "correct",
        );
        assert!(matches!(cancellation, Err(Error::Input(_))));
        for invalid in [
            valid.replace("correct", "wrong"),
            valid.replace(CALLBACK_PATH, "/"),
            valid.replace(CALLBACK_PATH, "/access/./callback"),
            format!("{valid}&state=correct"),
            format!("{valid}&code={CODE}"),
            format!("{valid}&error=access_denied"),
            format!("{valid}#fragment"),
            "/access/callback?error=access_denied&state=wrong".into(),
            "/access/callback?code=invalid&state=correct".into(),
        ] {
            assert!(parse_callback(&invalid, "correct").unwrap().is_none());
        }
    }

    fn serve_response(
        headers: &'static str,
        chunks: &'static [&'static [u8]],
        delay: Duration,
    ) -> (Url, std::thread::JoinHandle<()>) {
        use std::io::{BufRead, BufReader, Write};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&socket);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            socket.write_all(headers.as_bytes()).unwrap();
            for chunk in chunks {
                std::thread::sleep(delay);
                if socket.write_all(chunk).is_err() {
                    break;
                }
            }
        });
        (Url::parse(&format!("http://{address}")).unwrap(), server)
    }

    fn issuer_fixture_client() -> Client {
        Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .build()
            .unwrap()
    }

    #[test]
    fn workflow_http_rejects_redirects_without_echoing_response_text() {
        let (url, server) = serve_response(
            "HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nContent-Length: 12\r\nConnection: close\r\n\r\n",
            &[b"private-text"],
            Duration::ZERO,
        );
        let client = issuer_fixture_client();
        let error = request_json::<Metadata>(
            client.get(url),
            "workflow issuer discovery",
            REQUEST_TIMEOUT,
        )
        .err()
        .expect("redirect rejected");
        server.join().unwrap();
        assert!(matches!(error, Error::Server(ref detail) if detail.ends_with("(HTTP 302)")));
        assert!(!error.to_string().contains("private-text"));
    }

    #[test]
    fn issuer_rate_limit_uses_exit_status_seven_without_echoing_response_text() {
        let (url, server) = serve_response(
            "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 12\r\nConnection: close\r\n\r\n",
            &[b"private-text"],
            Duration::ZERO,
        );
        let error = request_json::<TokenResponse>(
            issuer_fixture_client().post(url),
            "workflow token exchange",
            REQUEST_TIMEOUT,
        )
        .err()
        .expect("rate limit rejected");
        server.join().unwrap();
        assert_eq!(error.exit_code(), 7);
        assert!(matches!(error, Error::RateLimited(_)));
        assert!(!error.to_string().contains("private-text"));
    }

    #[test]
    fn issuer_deadline_covers_a_trickling_response_body() {
        let timeout = Duration::from_millis(400);
        let (url, server) = serve_response(
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n",
            &[b"n", b"u", b"l", b"l"],
            Duration::from_millis(160),
        );
        let http = Client::builder()
            .no_proxy()
            .timeout(timeout)
            .build()
            .unwrap();
        let result =
            request_json::<serde_json::Value>(http.get(url), "workflow issuer discovery", timeout);
        server.join().unwrap();
        assert!(
            matches!(result, Err(Error::Network(ref message)) if message.contains("response could not be read")),
            "{result:?}"
        );
    }

    #[test]
    fn token_exchange_requires_the_discovered_access_origin() {
        let discovered = https_origin(ACCESS).unwrap();
        let token = |origin: &str| {
            serde_json::json!({
                "access_token": CODE, "token_type": "Bearer", "scope": SCOPE,
                "expires_in": 900, "access_origin": origin
            })
        };
        let response = serde_json::from_value(token(ACCESS)).unwrap();
        assert_eq!(
            validate_token(response, &discovered, SCOPE)
                .unwrap()
                .token
                .as_str(),
            CODE
        );
        for other in [
            "https://new-access.example",
            "https://access.example:8443",
            "https://access.example/private",
        ] {
            let response = serde_json::from_value(token(other)).unwrap();
            let error = validate_token(response, &discovered, SCOPE)
                .err()
                .expect("invalid grant")
                .to_string();
            assert!(error.contains("does not match the discovered Access origin"));
            assert!(!error.contains(other) && !error.contains(CODE));
        }
        let mut missing = token(ACCESS);
        missing.as_object_mut().unwrap().remove("access_origin");
        assert!(serde_json::from_value::<TokenResponse>(missing).is_err());
    }

    #[test]
    fn action_authority_must_be_advertised_requested_and_returned_exactly() {
        let mut metadata = metadata();
        assert!(!advertises_actions(&metadata));
        metadata.action_scope = Some("workflow:read workflow:act".into());
        assert!(!advertises_actions(&metadata));
        metadata.action_scope = Some(ACTION_SCOPE.into());
        assert!(advertises_actions(&metadata));
        let origin = https_origin(ACCESS).unwrap();
        let endpoint = Url::parse(&metadata.authorization_endpoint).unwrap();
        let url = authorisation_url(&endpoint, "callback", "state", "verifier", ACTION_SCOPE);
        assert!(url
            .query_pairs()
            .any(|(key, value)| key == "scope" && value == ACTION_SCOPE));
        let token = |scope: &str| TokenResponse {
            access_token: CODE.into(),
            access_origin: ACCESS.into(),
            token_type: "Bearer".into(),
            scope: scope.into(),
            expires_in: 900,
            sub: None,
        };
        assert!(validate_token(token(ACTION_SCOPE), &origin, ACTION_SCOPE).is_ok());
        assert!(validate_token(token(SCOPE), &origin, ACTION_SCOPE).is_err());
        assert!(validate_token(token(ACTION_SCOPE), &origin, SCOPE).is_err());
    }

    #[test]
    fn action_preview_requires_a_subject_but_an_older_read_issuer_still_works() {
        let origin = https_origin(ACCESS).unwrap();
        let response = serde_json::json!({
            "access_token": CODE, "token_type": "Bearer", "scope": SCOPE,
            "expires_in": 900, "access_origin": ACCESS
        });
        let legacy = validate_token(
            serde_json::from_value(response.clone()).unwrap(),
            &origin,
            SCOPE,
        )
        .unwrap();
        assert_eq!(legacy.token.as_str(), CODE);
        for subject in [None, Some(""), Some(" ")] {
            let mut response: TokenResponse = serde_json::from_value(response.clone()).unwrap();
            response.sub = subject.map(str::to_owned);
            let grant = validate_token(response, &origin, SCOPE).unwrap();
            let Err(error) = grant.into_subject_bound() else {
                panic!("expected missing subject to be rejected");
            };
            let error = error.to_string();
            assert!(error.contains("did not identify the consenting account"));
            assert!(!error.contains(CODE));
        }
    }

    #[test]
    fn separate_action_consent_requires_the_same_subject_as_the_read_preview() {
        let origin = https_origin(ACCESS).unwrap();
        let grant = |scope: &str, subject: Option<&str>| {
            validate_token(
                serde_json::from_value(serde_json::json!({
                    "access_token": CODE, "token_type": "Bearer", "scope": scope,
                    "expires_in": 900, "access_origin": ACCESS, "sub": subject
                }))
                .unwrap(),
                &origin,
                scope,
            )
            .unwrap()
        };
        let (_, subject) = grant(SCOPE, Some("private-read-account"))
            .into_subject_bound()
            .unwrap();
        let Err(error) =
            grant(ACTION_SCOPE, Some("private-action-account")).into_matching_token(&subject)
        else {
            panic!("expected different subjects to be rejected");
        };
        let error = error.to_string();
        assert!(error.contains("different Sotto account"));
        assert!(!error.contains(&subject) && !error.contains("private-action-account"));
        assert!(!error.contains(CODE));
        assert!(grant(ACTION_SCOPE, None)
            .into_matching_token(&subject)
            .is_err());
        assert_eq!(
            grant(ACTION_SCOPE, Some(&subject))
                .into_matching_token(&subject)
                .unwrap()
                .as_str(),
            CODE,
        );
    }

    #[test]
    fn validates_bearer_response_without_echoing_received_values() {
        let origin = https_origin(ACCESS).unwrap();
        let response = |token: &str, scope: &str, expires_in| TokenResponse {
            access_token: token.into(),
            access_origin: ACCESS.into(),
            token_type: "Bearer".into(),
            scope: scope.into(),
            expires_in,
            sub: None,
        };
        assert_eq!(
            validate_token(response(CODE, SCOPE, 900), &origin, SCOPE)
                .unwrap()
                .token
                .as_str(),
            CODE
        );
        for invalid in [
            response("private-token", SCOPE, 900),
            response(CODE, "private-scope", 900),
            response(CODE, SCOPE, 0),
            response(CODE, SCOPE, 901),
        ] {
            let error = validate_token(invalid, &origin, SCOPE)
                .err()
                .expect("invalid grant")
                .to_string();
            assert!(!error.contains("private") && !error.contains(CODE));
        }
    }
}
