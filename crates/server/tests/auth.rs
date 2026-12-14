//! OAuth login + session integration tests.
//!
//! DB-gated like `tests/db.rs`: each test skips when `DATABASE_URL` is unset, and otherwise runs
//! against the CI Postgres service (or a local `docker compose up`). A mock [`OAuthProvider`]
//! stands in for GitHub, so no network is involved. Tests use fixed marker ids and clean up
//! before and after themselves so reruns are idempotent.

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use sqlx::PgPool;
use std::sync::Arc;
use tower::ServiceExt;

use sotto_server::auth::{self, session, Identity, OAuthProvider};
use sotto_server::config::{OAuthConfig, DEFAULT_ORGANISATION_DELETION_RETENTION_DAYS};
use sotto_server::db;
use sotto_server::error::Result;
use sotto_server::state::AppState;

/// Provider stub that returns a fixed identity regardless of the code.
struct MockOAuth {
    identity: Identity,
}

#[async_trait]
impl OAuthProvider for MockOAuth {
    async fn exchange_code(&self, _code: &str) -> Result<Identity> {
        Ok(self.identity.clone())
    }
}

async fn pool_or_skip() -> Option<PgPool> {
    let url = std::env::var("DATABASE_URL").ok()?;
    let pool = db::connect(&url).await.expect("connect");
    db::migrate(&pool).await.expect("migrate");
    Some(pool)
}

fn app(pool: PgPool, identity: Identity) -> Router {
    let state = AppState {
        deployment_mode: sotto_server::config::DeploymentMode::SelfHosted,
        telemetry_ingest: false,
        contact_verification: None,
        cloud_notice_dispatch_enabled: false,
        resend_webhook_secret: None,
        cloud_action_enforcement_enabled: false,
        cloud_coverage_authority_enforcement_enabled: false,
        cloud_coverage_authority_shadow_enabled: false,
        machine_eligibility_enforcement_enabled: false,
        billing_transfers_enabled: false,
        billing_transfer_execution_enabled: false,
        billing_transfer_setup_enabled: false,
        cloud_retention_dry_run_enabled: false,
        cloud_shared_retention_dry_run_enabled: false,
        cloud_retention_operator_token: None,
        cloud_retention_purge_enabled: false,
        cloud_retention_destructive_token: None,
        cloud_retention_evidence_hmac_key: None,
        cloud_retention_build_sha: None,
        pool,
        oauth: Some(Arc::new(MockOAuth { identity }) as Arc<dyn OAuthProvider>),
        oauth_config: Some(OAuthConfig {
            github_client_id: "test-client-id".into(),
            github_client_secret: "test-secret".into(),
            public_base_url: "http://localhost:8080".into(),
            web_origin: Some("https://app.sotto.test".into()),
        }),
        billing: None,
        organisation_deletion_enabled: false,
        organisation_deletion_retention_days: DEFAULT_ORGANISATION_DELETION_RETENTION_DAYS,
        organisation_deletion_metrics_token: None,
        cloud_operations_metrics_token: None,
        cloud_coverage_repair_token: None,
        internal_coverage_operator_token: None,
        provider_refresh_ingest_enabled: false,
        provider_refresh_worker_enabled: false,
        provider_refresh_reconciliation_enabled: false,
        provider_authority_revalidation_enabled: false,
        cloud_sales_enabled: false,
        founding_schedule_worker_enabled: false,
        founding_price_notices_enabled: false,
        billing_recovery_worker_enabled: false,
        sponsored_billing_recovery_worker_enabled: false,
        organisation_deletion_operator_token: None,
        billing_transfer_operator_token: None,
    };
    Router::new().merge(auth::router()).with_state(state)
}

fn identity(subject: &str, email: Option<&str>) -> Identity {
    Identity {
        provider: "github".into(),
        subject: subject.into(),
        email: email.map(Into::into),
    }
}

fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .body(Body::empty())
        .expect("request")
}

fn post_json(uri: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("request")
}

async fn body_text(resp: axum::response::Response) -> String {
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("body");
    String::from_utf8(bytes.to_vec()).expect("utf8")
}

#[tokio::test]
async fn login_redirects_to_github_and_records_state() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let cli_state = "test-login-cli-state";
    sqlx::query("DELETE FROM oauth_logins WHERE cli_state = $1")
        .bind(cli_state)
        .execute(&pool)
        .await
        .expect("pre-clean");

    let app = app(pool.clone(), identity("1", None));
    let resp = app
        .oneshot(get(&format!(
            "/auth/github/login?redirect_uri=http://127.0.0.1:51999/cb&state={cli_state}"
        )))
        .await
        .expect("oneshot");

    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let location = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .expect("location header");
    assert!(location.starts_with("https://github.com/login/oauth/authorize"));
    assert!(location.contains("client_id=test-client-id"));
    assert!(location.contains("state="));

    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_logins WHERE cli_state = $1")
        .bind(cli_state)
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(count, 1);

    sqlx::query("DELETE FROM oauth_logins WHERE cli_state = $1")
        .bind(cli_state)
        .execute(&pool)
        .await
        .expect("clean");
}

#[tokio::test]
async fn login_rejects_non_loopback_redirect() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let app = app(pool, identity("1", None));
    let resp = app
        .oneshot(get(
            "/auth/github/login?redirect_uri=https://evil.example.com/cb&state=x",
        ))
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn callback_upserts_user_and_mints_session() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let subject = "test-mock-subject";
    let state = "test-cb-state";
    // Idempotent start.
    sqlx::query("DELETE FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1")
        .bind(subject)
        .execute(&pool)
        .await
        .expect("pre-clean user");
    sqlx::query("DELETE FROM oauth_logins WHERE state = $1")
        .bind(state)
        .execute(&pool)
        .await
        .expect("pre-clean login");
    sqlx::query(
        "INSERT INTO oauth_logins (state, cli_redirect_uri, cli_state) VALUES ($1, $2, $3)",
    )
    .bind(state)
    .bind("http://127.0.0.1:52001/cb")
    .bind("cb-cli")
    .execute(&pool)
    .await
    .expect("seed login");

    let app = app(pool.clone(), identity(subject, Some("u@example.com")));
    let resp = app
        .oneshot(get(&format!(
            "/auth/github/callback?code=any-code&state={state}"
        )))
        .await
        .expect("oneshot");

    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let location = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .expect("location header")
        .to_string();
    assert!(location.starts_with("http://127.0.0.1:52001/cb?"));
    assert!(location.contains("session=st_"));
    assert!(location.contains("state=cb-cli"));

    let user_id: String = sqlx::query_scalar(
        "SELECT id FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1",
    )
    .bind(subject)
    .fetch_one(&pool)
    .await
    .expect("user exists");
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE user_id = $1")
        .bind(&user_id)
        .fetch_one(&pool)
        .await
        .expect("session count");
    assert_eq!(sessions, 1);
    // The seed carries no mode, so this is the legacy branch: session minted eagerly and marked.
    let legacy: bool = sqlx::query_scalar("SELECT via_legacy_cli FROM sessions WHERE user_id = $1")
        .bind(&user_id)
        .fetch_one(&pool)
        .await
        .expect("legacy flag");
    assert!(legacy, "untagged logins take the legacy branch");

    // The login state is single-use: it was consumed by the callback.
    let leftover: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_logins WHERE state = $1")
        .bind(state)
        .fetch_one(&pool)
        .await
        .expect("leftover count");
    assert_eq!(leftover, 0);

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(&user_id)
        .execute(&pool)
        .await
        .expect("clean");
}

#[tokio::test]
async fn me_requires_a_valid_session() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let user_id = "test-me-user";
    let subject = "test-me-subject";
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .expect("pre-clean");
    sqlx::query(
        "INSERT INTO users (id, oauth_provider, oauth_subject, email) VALUES ($1, 'github', $2, NULL)",
    )
    .bind(user_id)
    .bind(subject)
    .execute(&pool)
    .await
    .expect("insert user");

    let token = session::issue(&pool, user_id).await.expect("issue");

    // Valid bearer token → 200 with the user id.
    let authed = Request::builder()
        .uri("/auth/me")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .expect("req");
    let resp = app(pool.clone(), identity("x", None))
        .oneshot(authed)
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(body_text(resp)
        .await
        .contains(&format!("\"user_id\":\"{user_id}\"")));

    // Missing token → 401.
    let resp = app(pool.clone(), identity("x", None))
        .oneshot(get("/auth/me"))
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Bogus token → 401.
    let bogus = Request::builder()
        .uri("/auth/me")
        .header("authorization", "Bearer st_deadbeef")
        .body(Body::empty())
        .expect("req");
    let resp = app(pool.clone(), identity("x", None))
        .oneshot(bogus)
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .expect("clean");
}

#[tokio::test]
async fn me_accepts_a_session_cookie_and_logout_revokes_it() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let user_id = "test-cookie-user";
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .expect("pre-clean");
    sqlx::query("INSERT INTO users (id, oauth_provider, oauth_subject) VALUES ($1, 'github', $2)")
        .bind(user_id)
        .bind("test-cookie-subject")
        .execute(&pool)
        .await
        .expect("insert user");
    let token = session::issue(&pool, user_id).await.expect("issue");

    // The web transport: a session cookie authenticates just like a bearer token.
    let cookie_req = Request::builder()
        .uri("/auth/me")
        .header("cookie", format!("sotto_session={token}"))
        .body(Body::empty())
        .expect("req");
    let resp = app(pool.clone(), identity("x", None))
        .oneshot(cookie_req)
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::OK);

    // Logout revokes the session and clears the cookie.
    let logout = Request::builder()
        .method("POST")
        .uri("/auth/logout")
        .header("cookie", format!("sotto_session={token}"))
        .body(Body::empty())
        .expect("req");
    let resp = app(pool.clone(), identity("x", None))
        .oneshot(logout)
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let set_cookie = resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .expect("set-cookie");
    assert!(set_cookie.contains("sotto_session=") && set_cookie.contains("Max-Age=0"));

    // The revoked cookie no longer authenticates.
    let after = Request::builder()
        .uri("/auth/me")
        .header("cookie", format!("sotto_session={token}"))
        .body(Body::empty())
        .expect("req");
    let resp = app(pool.clone(), identity("x", None))
        .oneshot(after)
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await
        .expect("clean");
}

#[tokio::test]
async fn web_callback_sets_a_cookie_and_omits_the_token_from_the_url() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let subject = "test-web-cb-subject";
    let state = "test-web-cb-state";
    sqlx::query("DELETE FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1")
        .bind(subject)
        .execute(&pool)
        .await
        .expect("pre-clean user");
    sqlx::query("DELETE FROM oauth_logins WHERE state = $1")
        .bind(state)
        .execute(&pool)
        .await
        .expect("pre-clean login");
    // A web login: the redirect matches the configured web origin.
    sqlx::query(
        "INSERT INTO oauth_logins (state, cli_redirect_uri, cli_state) VALUES ($1, $2, $3)",
    )
    .bind(state)
    .bind("https://app.sotto.test/auth/callback")
    .bind("web-cli-state")
    .execute(&pool)
    .await
    .expect("seed login");

    let resp = app(pool.clone(), identity(subject, Some("u@example.com")))
        .oneshot(get(&format!(
            "/auth/github/callback?code=any&state={state}"
        )))
        .await
        .expect("oneshot");

    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let set_cookie = resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .expect("set-cookie");
    assert!(set_cookie.contains("sotto_session=st_"));
    assert!(set_cookie.contains("HttpOnly") && set_cookie.contains("Secure"));
    let location = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .expect("location");
    assert!(location.starts_with("https://app.sotto.test/auth/callback?"));
    assert!(location.contains("state=web-cli-state"));
    // The session token must NOT be in the redirect URL for the web flow.
    assert!(!location.contains("session="));

    sqlx::query("DELETE FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1")
        .bind(subject)
        .execute(&pool)
        .await
        .expect("clean");
}

#[tokio::test]
async fn login_records_code_mode_and_rejects_unknown_modes() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let cli_state = "test-mode-cli-state";
    sqlx::query("DELETE FROM oauth_logins WHERE cli_state = $1")
        .bind(cli_state)
        .execute(&pool)
        .await
        .expect("pre-clean");

    let resp = app(pool.clone(), identity("1", None))
        .oneshot(get(&format!(
            "/auth/github/login?redirect_uri=http://127.0.0.1:51998/cb&state={cli_state}&mode=code"
        )))
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let wants_code: bool =
        sqlx::query_scalar("SELECT wants_code FROM oauth_logins WHERE cli_state = $1")
            .bind(cli_state)
            .fetch_one(&pool)
            .await
            .expect("wants_code");
    assert!(wants_code, "mode=code is recorded on the login row");

    // An unknown mode fails closed rather than silently taking a branch.
    let resp = app(pool.clone(), identity("1", None))
        .oneshot(get(
            "/auth/github/login?redirect_uri=http://127.0.0.1:51998/cb&state=x&mode=weird",
        ))
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    sqlx::query("DELETE FROM oauth_logins WHERE cli_state = $1")
        .bind(cli_state)
        .execute(&pool)
        .await
        .expect("clean");
}

#[tokio::test]
async fn callback_with_code_mode_returns_a_code_not_a_session() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let subject = "test-code-subject";
    let state = "test-code-state";
    sqlx::query("DELETE FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1")
        .bind(subject)
        .execute(&pool)
        .await
        .expect("pre-clean user");
    sqlx::query("DELETE FROM oauth_logins WHERE state = $1")
        .bind(state)
        .execute(&pool)
        .await
        .expect("pre-clean login");
    sqlx::query(
        "INSERT INTO oauth_logins (state, cli_redirect_uri, cli_state, wants_code) \
         VALUES ($1, $2, $3, TRUE)",
    )
    .bind(state)
    .bind("http://127.0.0.1:52002/cb")
    .bind("cb-code-cli")
    .execute(&pool)
    .await
    .expect("seed login");

    let app = app(pool.clone(), identity(subject, None));
    let resp = app
        .oneshot(get(&format!(
            "/auth/github/callback?code=any-code&state={state}"
        )))
        .await
        .expect("oneshot");

    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let location = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .expect("location header")
        .to_string();
    assert!(location.starts_with("http://127.0.0.1:52002/cb?"));
    assert!(location.contains("code=sc_"), "code branch: {location}");
    assert!(location.contains("state=cb-code-cli"));
    // The session token must appear in NEITHER the headers NOR the body: that is the finding.
    assert!(
        !location.contains("st_"),
        "no token in Location: {location}"
    );
    assert!(
        !body_text(resp).await.contains("st_"),
        "no token in the callback body"
    );

    let user_id: String = sqlx::query_scalar(
        "SELECT id FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1",
    )
    .bind(subject)
    .fetch_one(&pool)
    .await
    .expect("user exists");
    // Lazy issuance: the callback mints the code row, not a session.
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions WHERE user_id = $1")
        .bind(&user_id)
        .fetch_one(&pool)
        .await
        .expect("session count");
    assert_eq!(sessions, 0, "no session until exchange");
    let codes: i64 = sqlx::query_scalar("SELECT count(*) FROM cli_login_codes WHERE user_id = $1")
        .bind(&user_id)
        .fetch_one(&pool)
        .await
        .expect("code count");
    assert_eq!(codes, 1);

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(&user_id)
        .execute(&pool)
        .await
        .expect("clean");
}

/// Run the login→callback pair through the public endpoints and return the loopback
/// `Location` carrying the code, so the mode plumbing is exercised, not bypassed.
async fn callback_location(pool: &PgPool, subject: &str, cli_state: &str, port: u16) -> String {
    let resp = app(pool.clone(), identity(subject, None))
        .oneshot(get(&format!(
            "/auth/github/login?redirect_uri=http://127.0.0.1:{port}/cb&state={cli_state}&mode=code"
        )))
        .await
        .expect("login");
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let server_state: String = sqlx::query_scalar(
        "SELECT state FROM oauth_logins WHERE cli_state = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(cli_state)
    .fetch_one(pool)
    .await
    .expect("login row");
    let resp = app(pool.clone(), identity(subject, None))
        .oneshot(get(&format!(
            "/auth/github/callback?code=any-code&state={server_state}"
        )))
        .await
        .expect("callback");
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    resp.headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .expect("location header")
        .to_string()
}

fn code_from_location(location: &str) -> &str {
    let after = location.split("code=").nth(1).expect("code param");
    after.split('&').next().expect("code value")
}

#[tokio::test]
async fn exchange_swaps_a_live_code_for_a_session_exactly_once() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let subject = "test-exchange-subject";
    sqlx::query("DELETE FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1")
        .bind(subject)
        .execute(&pool)
        .await
        .expect("pre-clean user");
    sqlx::query("DELETE FROM oauth_logins WHERE cli_state = $1")
        .bind("ex-cli-a")
        .execute(&pool)
        .await
        .expect("pre-clean login");

    // A wrong state fails without consuming the code.
    let location_a = callback_location(&pool, subject, "ex-cli-a", 52003).await;
    let code_a = code_from_location(&location_a).to_string();
    let resp = app(pool.clone(), identity(subject, None))
        .oneshot(post_json(
            "/auth/github/exchange",
            &format!(r#"{{"code":"{code_a}","state":"wrong-state"}}"#),
        ))
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    // The untouched code still exchanges: session minted, usable, not legacy-marked.
    let resp = app(pool.clone(), identity(subject, None))
        .oneshot(post_json(
            "/auth/github/exchange",
            &format!(r#"{{"code":"{code_a}","state":"ex-cli-a"}}"#),
        ))
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::OK);
    let body = body_text(resp).await;
    assert!(body.contains("\"token\":\"st_"), "token in body: {body}");
    let token = body
        .split("\"token\":\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("token value")
        .to_string();
    let authed = Request::builder()
        .uri("/auth/me")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .expect("req");
    let resp = app(pool.clone(), identity(subject, None))
        .oneshot(authed)
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::OK);
    let user_id: String = sqlx::query_scalar(
        "SELECT id FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1",
    )
    .bind(subject)
    .fetch_one(&pool)
    .await
    .expect("user exists");
    let legacy: bool = sqlx::query_scalar("SELECT via_legacy_cli FROM sessions WHERE user_id = $1")
        .bind(&user_id)
        .fetch_one(&pool)
        .await
        .expect("legacy flag");
    assert!(!legacy, "exchanged sessions are not legacy-marked");

    // Single-use: the same code is dead now, and so is a code that never existed.
    for (code, st) in [(code_a.as_str(), "ex-cli-a"), ("sc_nope", "ex-cli-a")] {
        let resp = app(pool.clone(), identity(subject, None))
            .oneshot(post_json(
                "/auth/github/exchange",
                &format!(r#"{{"code":"{code}","state":"{st}"}}"#),
            ))
            .await
            .expect("oneshot");
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(&user_id)
        .execute(&pool)
        .await
        .expect("clean");
}

#[tokio::test]
async fn exchange_rejects_an_expired_code() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let subject = "test-expired-subject";
    sqlx::query("DELETE FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1")
        .bind(subject)
        .execute(&pool)
        .await
        .expect("pre-clean user");
    sqlx::query("DELETE FROM oauth_logins WHERE cli_state = $1")
        .bind("ex-cli-c")
        .execute(&pool)
        .await
        .expect("pre-clean login");

    let location = callback_location(&pool, subject, "ex-cli-c", 52004).await;
    let code = code_from_location(&location).to_string();
    sqlx::query(
        "UPDATE cli_login_codes SET expires_at = now() - interval '1 second' WHERE cli_state = $1",
    )
    .bind("ex-cli-c")
    .execute(&pool)
    .await
    .expect("expire the code");
    let resp = app(pool.clone(), identity(subject, None))
        .oneshot(post_json(
            "/auth/github/exchange",
            &format!(r#"{{"code":"{code}","state":"ex-cli-c"}}"#),
        ))
        .await
        .expect("oneshot");
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    sqlx::query("DELETE FROM users WHERE oauth_provider = 'github' AND oauth_subject = $1")
        .bind(subject)
        .execute(&pool)
        .await
        .expect("clean");
}
