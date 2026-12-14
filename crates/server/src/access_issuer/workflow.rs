//! Human delegation for the first-party Access CLI.

use axum::extract::{OriginalUri, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Extension, Form, Json, Router};

use super::*;

const PREFIX: &str = "/integrations/access/workflow/v1";
const CLI: &str = "sotto-access-cli";
const READ_SCOPE: &str = "workflow:read";
const ACTION_SCOPE: &str = "workflow:act";
const CONSENT_SECONDS: i32 = 300;
const CODE_SECONDS: i32 = 120;
const TOKEN_SECONDS: i32 = 900;

pub(super) fn router(enabled: bool) -> Router<AppState> {
    // Honour sign-out for existing grants even while the operator pauses delegation.
    let mut routes = Router::new().route("/revoke", post(revoke));
    if enabled {
        routes = routes
            .route("/metadata", get(metadata))
            .route("/authorize", get(authorize))
            .route("/consent", post(consent))
            .route("/token", post(exchange))
            .route("/introspect", post(introspect));
    }
    Router::new().nest(PREFIX, routes)
}

async fn metadata(Extension(issuer): Extension<Arc<AccessIssuer>>) -> Json<Value> {
    let origin = issuer.origin.as_str().trim_end_matches('/');
    let mut metadata = json!({
        "version": 1,
        "issuer": issuer.issuer.as_str(),
        "audience": issuer.client_id,
        "access_origin": issuer.callback.origin().ascii_serialization(),
        "client_id": CLI,
        "scope": READ_SCOPE,
        "authorization_endpoint": format!("{origin}{PREFIX}/authorize"),
        "token_endpoint": format!("{origin}{PREFIX}/token"),
        "revocation_endpoint": format!("{origin}{PREFIX}/revoke"),
        "introspection_endpoint": format!("{origin}{PREFIX}/introspect")
    });
    if issuer.workflow_action_delegation {
        metadata["action_scope"] = json!(ACTION_SCOPE);
    }
    Json(metadata)
}

fn secret() -> String {
    let mut bytes = [0; 32];
    dryoc::rng::copy_randombytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn valid_secret(value: &str) -> bool {
    value.len() == 43
        && URL_SAFE_NO_PAD
            .decode(value)
            .is_ok_and(|bytes| bytes.len() == 32)
}

fn callback(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    let port = url.port()?;
    (port > 0 && value == format!("http://127.0.0.1:{port}/access/callback")).then_some(url)
}

fn browser_response(body: impl IntoResponse) -> Response {
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        body,
    )
        .into_response()
}

fn browser_session(mut headers: HeaderMap) -> Option<Vec<u8>> {
    headers.remove(header::AUTHORIZATION);
    crate::auth::session::token_from_headers(&headers).map(|token| hash_token(&token))
}

#[derive(Deserialize)]
struct Authorisation {
    client_id: String,
    redirect_uri: String,
    response_type: String,
    scope: String,
    state: String,
    code_challenge: String,
    code_challenge_method: String,
}

async fn authorize(
    State(app): State<AppState>,
    Extension(issuer): Extension<Arc<AccessIssuer>>,
    Query(request): Query<Authorisation>,
    headers: HeaderMap,
) -> Result<Response> {
    if request.client_id != CLI
        || request.response_type != "code"
        || !(request.scope == READ_SCOPE
            || (issuer.workflow_action_delegation && request.scope == ACTION_SCOPE))
        || request.code_challenge_method != "S256"
        || !valid_secret(&request.code_challenge)
        || !valid_secret(&request.state)
        || callback(&request.redirect_uri).is_none()
    {
        return Err(Error::BadRequest(
            "invalid Access workflow authorisation".into(),
        ));
    }
    let consent = secret();
    let inserted = sqlx::query(
        "INSERT INTO access_workflow_delegations
         (secret_hash, session_hash, registration, phase, callback, challenge, client_state, expires_at, scope)
         SELECT $1, token_hash, $2, 'consent', $3, $4, $5, now() + $6::integer * interval '1 second', $8
         FROM sessions WHERE token_hash = $7 AND expires_at > now() FOR KEY SHARE",
    )
    .bind(hash_token(&consent))
    .bind(&issuer.registration)
    .bind(&request.redirect_uri)
    .bind(&request.code_challenge)
    .bind(&request.state)
    .bind(CONSENT_SECONDS)
    .bind(browser_session(headers))
    .bind(&request.scope)
    .execute(&app.pool)
    .await?;
    if inserted.rows_affected() == 0 {
        let mut resume = issuer
            .origin
            .join(&format!("{PREFIX}/authorize"))
            .expect("fixed path");
        resume
            .query_pairs_mut()
            .append_pair("client_id", CLI)
            .append_pair("redirect_uri", &request.redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", &request.scope)
            .append_pair("code_challenge", &request.code_challenge)
            .append_pair("code_challenge_method", "S256");
        let mut login = issuer
            .origin
            .join("/auth/github/login")
            .expect("fixed path");
        login
            .query_pairs_mut()
            .append_pair("redirect_uri", resume.as_str())
            .append_pair("state", &request.state);
        return Ok(browser_response(Redirect::to(login.as_str())));
    }
    sqlx::query("DELETE FROM access_workflow_delegations WHERE expires_at <= now()")
        .execute(&app.pool)
        .await?;
    let (permission, allow_label) = if request.scope == ACTION_SCOPE {
        (
            "Allow the CLI to take workflow actions in Sotto Access on your behalf, subject to your account’s permissions.",
            "Allow workflow actions",
        )
    } else {
        (
            "Allow the CLI to read workflow records that your signed-in account can view in Sotto Access.",
            "Allow workflow reads",
        )
    };
    // Only the newly minted base64url nonce and fixed scope copy are rendered into the form.
    let mut response = browser_response(Html(format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Authorise Sotto Access CLI</title></head><body><main>\
         <h1>Authorise Sotto Access CLI</h1><p>{permission} This permission lasts up to 15 minutes.</p>\
         <form method=\"post\" action=\"{PREFIX}/consent\"><input type=\"hidden\" name=\"nonce\" value=\"{consent}\">\
         <button name=\"decision\" value=\"allow\">{allow_label}</button>\
         <button name=\"decision\" value=\"cancel\">Cancel</button></form></main></body></html>"
    )));
    // A native form POST needs the browser to send its same-origin Origin header.
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    Ok(response)
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Allow,
    Cancel,
}

#[derive(Deserialize)]
struct Consent {
    nonce: String,
    decision: Decision,
}

async fn consent(
    State(app): State<AppState>,
    Extension(issuer): Extension<Arc<AccessIssuer>>,
    headers: HeaderMap,
    Form(request): Form<Consent>,
) -> Result<Response> {
    if !valid_secret(&request.nonce)
        || headers
            .get(header::ORIGIN)
            .and_then(|origin| origin.to_str().ok())
            != Some(issuer.origin.as_str().trim_end_matches('/'))
    {
        return Err(Error::Unauthorized);
    }
    let code = secret();
    let allow = matches!(request.decision, Decision::Allow);
    let mut tx = app.pool.begin().await?;
    let session_hash = browser_session(headers).ok_or(Error::Unauthorized)?;
    // Acquire the session first, matching logout's parent-before-child lock order.
    sqlx::query_scalar::<_, bool>(
        "SELECT true FROM sessions WHERE token_hash = $1 AND expires_at > now() FOR KEY SHARE",
    )
    .bind(&session_hash)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::Unauthorized)?;
    let nonce_hash = hash_token(&request.nonce);
    sqlx::query_scalar::<_, bool>(
        "SELECT true FROM access_workflow_delegations
         WHERE secret_hash = $1 AND session_hash = $2 AND registration = $3 AND phase = 'consent'
           AND scope IN ($4, $5)
         FOR UPDATE",
    )
    .bind(&nonce_hash)
    .bind(&session_hash)
    .bind(&issuer.registration)
    .bind(READ_SCOPE)
    .bind(issuer.workflow_action_delegation.then_some(ACTION_SCOPE))
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::Unauthorized)?;

    // Both rows are locked. A request that waited past either deadline cannot mint a code.
    let Some((redirect, state, challenge, scope)) =
        sqlx::query_as::<_, (String, String, String, String)>(
            "DELETE FROM access_workflow_delegations d USING sessions s
         WHERE d.secret_hash = $1 AND s.token_hash = d.session_hash
           AND d.expires_at > statement_timestamp() AND s.expires_at > statement_timestamp()
         RETURNING d.callback, d.client_state, d.challenge, d.scope",
        )
        .bind(nonce_hash)
        .fetch_optional(&mut *tx)
        .await?
    else {
        return Err(Error::Unauthorized);
    };
    if allow {
        sqlx::query(
            "INSERT INTO access_workflow_delegations
             (secret_hash, session_hash, registration, phase, callback, challenge, expires_at, scope)
             VALUES ($1, $2, $3, 'code', $4, $5, statement_timestamp() + $6::integer * interval '1 second', $7)",
        )
        .bind(hash_token(&code))
        .bind(session_hash)
        .bind(&issuer.registration)
        .bind(&redirect)
        .bind(challenge)
        .bind(CODE_SECONDS)
        .bind(&scope)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let mut target = callback(&redirect).ok_or(Error::Unauthorized)?;
    if allow {
        target.query_pairs_mut().append_pair("code", &code);
    } else {
        target
            .query_pairs_mut()
            .append_pair("error", "access_denied");
    }
    target.query_pairs_mut().append_pair("state", &state);
    Ok(browser_response(Redirect::to(target.as_str())))
}

#[derive(Deserialize)]
struct Exchange {
    client_id: String,
    grant_type: String,
    redirect_uri: String,
    code: String,
    code_verifier: String,
}

async fn exchange(
    State(app): State<AppState>,
    Extension(issuer): Extension<Arc<AccessIssuer>>,
    Form(request): Form<Exchange>,
) -> Result<Response> {
    if request.client_id != CLI
        || request.grant_type != "authorization_code"
        || callback(&request.redirect_uri).is_none()
        || !valid_secret(&request.code)
        || !valid_secret(&request.code_verifier)
    {
        return Ok(invalid_grant());
    }
    let mut tx = app.pool.begin().await?;
    let code_hash = hash_token(&request.code);
    let Some(scope) = sqlx::query_scalar::<_, String>(
        "SELECT scope FROM access_workflow_delegations
         WHERE secret_hash = $1 AND registration = $2 AND phase = 'code' AND callback = $3 AND challenge = $4
           AND scope IN ($5, $6)
         FOR UPDATE",
    )
    .bind(&code_hash)
    .bind(&issuer.registration)
    .bind(&request.redirect_uri)
    .bind(URL_SAFE_NO_PAD.encode(Sha256::digest(request.code_verifier.as_bytes())))
    .bind(READ_SCOPE)
    .bind(issuer.workflow_action_delegation.then_some(ACTION_SCOPE))
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(invalid_grant());
    };

    // Take the clock reading after the row lock. Leave the code unchanged if either
    // deadline passed or the session cannot provide a full advertised second of authority.
    let token = secret();
    let grant = sqlx::query_as::<_, (String, i64)>(
        "WITH eligible AS (
            SELECT d.secret_hash, s.user_id, date_trunc('second', LEAST(
                s.expires_at, statement_timestamp() + $2::integer * interval '1 second'
            )) AS deadline
            FROM access_workflow_delegations d JOIN sessions s ON s.token_hash = d.session_hash
            WHERE d.secret_hash = $3 AND d.expires_at > statement_timestamp()
         )
         UPDATE access_workflow_delegations d SET phase = 'token', secret_hash = $1,
              callback = NULL, challenge = NULL, expires_at = e.deadline
         FROM eligible e WHERE d.secret_hash = e.secret_hash
           AND e.deadline >= statement_timestamp() + interval '1 second'
         RETURNING e.user_id, floor(extract(epoch FROM d.expires_at - statement_timestamp()))::bigint",
    )
    .bind(hash_token(&token))
    .bind(TOKEN_SECONDS)
    .bind(code_hash)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((subject, expires_in)) = grant else {
        return Ok(invalid_grant());
    };
    tx.commit().await?;
    Ok(oauth_response(
        StatusCode::OK,
        json!({
            "access_token": token, "token_type": "Bearer", "scope": scope, "expires_in": expires_in,
            "access_origin": issuer.callback.origin().ascii_serialization(), "sub": subject
        }),
    ))
}

fn invalid_grant() -> Response {
    oauth_response(StatusCode::BAD_REQUEST, json!({"error":"invalid_grant"}))
}

#[derive(Deserialize)]
struct PresentedToken {
    token: String,
}

async fn introspect(
    State(app): State<AppState>,
    Extension(issuer): Extension<Arc<AccessIssuer>>,
    OriginalUri(target): OriginalUri,
    request: Request,
) -> Result<Response> {
    let key = issuer.deployment_proof_key();
    let (proof, bytes) = crate::access_proof::verify(&key, request, target, true).await?;
    crate::access_proof::consume(&app.pool, &key, proof).await?;
    let request: PresentedToken = serde_json::from_slice(&bytes)
        .map_err(|_| Error::BadRequest("invalid workflow token request".into()))?;
    let delegation = sqlx::query_as::<_, (String, i64, String)>(
        "SELECT s.user_id, floor(extract(epoch FROM d.expires_at))::bigint, d.scope
         FROM access_workflow_delegations d JOIN sessions s ON s.token_hash = d.session_hash
         WHERE d.secret_hash = $1 AND d.registration = $2 AND d.phase = 'token'
           AND d.scope IN ($3, $4)
           AND date_trunc('second', d.expires_at) > statement_timestamp()
           AND s.expires_at > statement_timestamp()",
    )
    .bind(hash_token(&request.token))
    .bind(&issuer.registration)
    .bind(READ_SCOPE)
    .bind(issuer.workflow_action_delegation.then_some(ACTION_SCOPE))
    .fetch_optional(&app.pool)
    .await?;
    let body = match delegation {
        Some((user, expires, scope)) => json!({
            "active": true, "iss": issuer.issuer.as_str(), "sub": user, "aud": issuer.client_id,
            "client_id": CLI, "scope": scope, "version": 1, "exp": expires
        }),
        None => json!({"active": false}),
    };
    Ok(oauth_response(StatusCode::OK, body))
}

async fn revoke(
    State(app): State<AppState>,
    Form(request): Form<PresentedToken>,
) -> Result<Response> {
    // Possession can withdraw the exact grant even after the deployment registration changes.
    sqlx::query(
        "DELETE FROM access_workflow_delegations WHERE secret_hash = $1 AND phase = 'token'",
    )
    .bind(hash_token(&request.token))
    .execute(&app.pool)
    .await?;
    Ok(browser_response(StatusCode::OK))
}
