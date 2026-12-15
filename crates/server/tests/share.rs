//! Share-link integration tests.
//!
//! DB-gated like the others: skips when `DATABASE_URL` is unset. Creation/revocation are
//! session-gated; fetching is public. Each test uses a fixed marker user and cleans up.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use sqlx::postgres::PgConnectOptions;
use sqlx::PgPool;
use std::str::FromStr;
use tower::ServiceExt;

use sotto_server::auth::session;
use sotto_server::config::DEFAULT_ORGANISATION_DELETION_RETENTION_DAYS;
use sotto_server::db;
use sotto_server::state::AppState;

async fn pool_or_skip() -> Option<PgPool> {
    if std::env::var("SOTTO_RUN_DB_TESTS").as_deref() != Ok("1") {
        eprintln!("skipping share tests: set SOTTO_RUN_DB_TESTS=1");
        return None;
    }
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL for opted-in database tests");
    let options = PgConnectOptions::from_str(&url).expect("parse DATABASE_URL");
    assert!(
        matches!(options.get_host(), "localhost" | "127.0.0.1" | "::1"),
        "refusing share tests against non-local host: {}",
        options.get_host()
    );
    let pool = db::connect(&url).await.expect("connect");
    db::migrate(&pool).await.expect("migrate");
    Some(pool)
}

fn app(pool: PgPool) -> Router {
    app_with_mode(pool, sotto_server::config::DeploymentMode::SelfHosted)
}

fn app_with_mode(pool: PgPool, deployment_mode: sotto_server::config::DeploymentMode) -> Router {
    let state = AppState {
        deployment_mode,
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
        oauth: None,
        oauth_config: None,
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
    Router::new()
        .merge(sotto_server::share::router())
        .with_state(state)
}

async fn fresh_session(pool: &PgPool, user_id: &str, subject: &str) -> String {
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(pool)
        .await
        .expect("pre-clean");
    sqlx::query("INSERT INTO users (id, oauth_provider, oauth_subject) VALUES ($1, 'github', $2)")
        .bind(user_id)
        .bind(subject)
        .execute(pool)
        .await
        .expect("insert user");
    session::issue(pool, user_id).await.expect("issue")
}

fn b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

async fn body_text(resp: axum::response::Response) -> String {
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("body");
    String::from_utf8(bytes.to_vec()).expect("utf8")
}

/// POST /shares with a bearer token; returns (status, body).
async fn create(pool: &PgPool, token: &str, body: String) -> (StatusCode, String) {
    create_with_app(app(pool.clone()), token, body).await
}

async fn create_cloud(pool: &PgPool, token: &str, body: String) -> (StatusCode, String) {
    create_with_app(
        app_with_mode(pool.clone(), sotto_server::config::DeploymentMode::Cloud),
        token,
        body,
    )
    .await
}

async fn create_with_app(router: Router, token: &str, body: String) -> (StatusCode, String) {
    let req = Request::builder()
        .method("POST")
        .uri("/shares")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body))
        .expect("req");
    let resp = router.oneshot(req).await.expect("oneshot");
    let status = resp.status();
    (status, body_text(resp).await)
}

async fn list(pool: &PgPool, token: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .method("GET")
        .uri("/shares")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .expect("req");
    let resp = app(pool.clone()).oneshot(req).await.expect("oneshot");
    let status = resp.status();
    (status, body_text(resp).await)
}

/// GET /shares/:token (public); returns (status, body).
async fn fetch(pool: &PgPool, share_token: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .method("GET")
        .uri(format!("/shares/{share_token}"))
        .body(Body::empty())
        .expect("req");
    let resp = app(pool.clone()).oneshot(req).await.expect("oneshot");
    let status = resp.status();
    (status, body_text(resp).await)
}

/// Extract the `"token"` value from a CreatedShare JSON body (no serde_json dep in tests).
fn token_of(body: &str) -> String {
    let key = "\"token\":\"";
    let start = body.find(key).expect("token field") + key.len();
    let end = body[start..].find('"').expect("token end") + start;
    body[start..end].to_string()
}

fn create_body(blob: &[u8], max_views: i32, ttl: Option<i64>) -> String {
    let ttl = match ttl {
        Some(t) => t.to_string(),
        None => "null".to_string(),
    };
    format!(
        r#"{{"enc_blob":"{}","max_views":{max_views},"ttl_seconds":{ttl}}}"#,
        b64(blob)
    )
}

fn create_body_with_key(blob: &[u8], key: &str) -> String {
    format!(
        r#"{{"enc_blob":"{}","idempotency_key":"{key}"}}"#,
        b64(blob)
    )
}

#[tokio::test]
async fn create_fetch_then_burn() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let session = fresh_session(&pool, "share-burn-u", "share-burn-s").await;

    let (status, body) = create(&pool, &session, create_body(b"ciphertext", 1, Some(3600))).await;
    assert_eq!(status, StatusCode::CREATED);
    let token = token_of(&body);

    // First fetch returns the ciphertext…
    let (status, body) = fetch(&pool, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(&b64(b"ciphertext")));

    // …and the one-time link is now burned.
    assert_eq!(fetch(&pool, &token).await.0, StatusCode::NOT_FOUND);

    sqlx::query("DELETE FROM users WHERE id = 'share-burn-u'")
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn max_views_is_enforced() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let session = fresh_session(&pool, "share-views-u", "share-views-s").await;
    let (_, body) = create(&pool, &session, create_body(b"v", 2, None)).await;
    let token = token_of(&body);

    assert_eq!(fetch(&pool, &token).await.0, StatusCode::OK);
    assert_eq!(fetch(&pool, &token).await.0, StatusCode::OK);
    assert_eq!(fetch(&pool, &token).await.0, StatusCode::NOT_FOUND);

    sqlx::query("DELETE FROM users WHERE id = 'share-views-u'")
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn expired_link_is_not_found() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let session = fresh_session(&pool, "share-exp-u", "share-exp-s").await;
    let (_, body) = create(&pool, &session, create_body(b"v", 5, Some(3600))).await;
    let token = token_of(&body);

    // Force expiry.
    sqlx::query("UPDATE share_links SET expires_at = now() - interval '1 hour' WHERE token = $1")
        .bind(&token)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(fetch(&pool, &token).await.0, StatusCode::NOT_FOUND);

    sqlx::query("DELETE FROM users WHERE id = 'share-exp-u'")
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn revoke_is_owner_only() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let owner = fresh_session(&pool, "share-rev-owner", "share-rev-owner-s").await;
    let intruder = fresh_session(&pool, "share-rev-other", "share-rev-other-s").await;
    let (_, body) = create(&pool, &owner, create_body(b"v", 5, None)).await;
    let token = token_of(&body);

    let del = |session: &str, tok: &str| {
        let req = Request::builder()
            .method("DELETE")
            .uri(format!("/shares/{tok}"))
            .header("authorization", format!("Bearer {session}"))
            .body(Body::empty())
            .expect("req");
        app(pool.clone()).oneshot(req)
    };

    // The intruder can't revoke someone else's link.
    assert_eq!(
        del(&intruder, &token).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    // The owner can, and the link then 404s on fetch.
    assert_eq!(
        del(&owner, &token).await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(fetch(&pool, &token).await.0, StatusCode::NOT_FOUND);

    sqlx::query("DELETE FROM users WHERE id IN ('share-rev-owner', 'share-rev-other')")
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn passphrase_salt_round_trips_and_create_requires_auth() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let session = fresh_session(&pool, "share-salt-u", "share-salt-s").await;

    let body = format!(
        r#"{{"enc_blob":"{}","max_views":1,"passphrase_salt":"{}"}}"#,
        b64(b"ct"),
        b64(b"salt-bytes")
    );
    let (_, created) = create(&pool, &session, body).await;
    let token = token_of(&created);
    let (status, fetched) = fetch(&pool, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert!(fetched.contains(&b64(b"salt-bytes")));

    // Creation without a session is rejected.
    let req = Request::builder()
        .method("POST")
        .uri("/shares")
        .header("content-type", "application/json")
        .body(Body::from(create_body(b"v", 1, None)))
        .expect("req");
    assert_eq!(
        app(pool.clone()).oneshot(req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );

    sqlx::query("DELETE FROM users WHERE id = 'share-salt-u'")
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn free_cloud_links_default_to_one_view_and_seven_days() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let session = fresh_session(&pool, "share-free-defaults-u", "share-free-defaults-s").await;

    let (status, first) = create_cloud(
        &pool,
        &session,
        create_body_with_key(b"free-ciphertext", "free-defaults"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let token = token_of(&first);
    let (expires_at, max_views, share_class): (String, i32, String) = sqlx::query_as(
        "SELECT expires_at::text, max_views, share_class FROM share_links WHERE token = $1",
    )
    .bind(&token)
    .fetch_one(&pool)
    .await
    .expect("free link row");
    assert_eq!(max_views, 1);
    assert_eq!(share_class, "free");
    let within_window: bool = sqlx::query_scalar(
        "SELECT $1::timestamptz BETWEEN now() + interval '6 days 23 hours' \
         AND now() + interval '7 days 1 minute'",
    )
    .bind(expires_at)
    .fetch_one(&pool)
    .await
    .expect("free expiry window");
    assert!(within_window);

    let (status, _) = create_cloud(
        &pool,
        &session,
        create_body(b"incompatible", 2, Some(604_800)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = create_cloud(
        &pool,
        &session,
        r#"{"enc_blob":"aW5jb21wYXRpYmxl","max_views":1,"ttl_seconds":null}"#.into(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A same-key retry is an exact replay and does not consume another slot.
    let (status, replay) = create_cloud(
        &pool,
        &session,
        create_body_with_key(b"free-ciphertext", "free-defaults"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(token_of(&replay), token);
    assert_eq!(fetch(&pool, &token).await.0, StatusCode::OK);
    assert_eq!(fetch(&pool, &token).await.0, StatusCode::NOT_FOUND);

    let other = fresh_session(&pool, "share-free-other-u", "share-free-other-s").await;
    let (status, body) = list(&pool, &other).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains(&token));

    sqlx::query("DELETE FROM users WHERE id = 'share-free-defaults-u'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM users WHERE id = 'share-free-other-u'")
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn free_cloud_allowance_serializes_parallel_creation_and_releases_slots() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let session = fresh_session(&pool, "share-free-race-u", "share-free-race-s").await;
    for (blob, key) in [
        (b"one".as_slice(), "race-one"),
        (b"two".as_slice(), "race-two"),
    ] {
        assert_eq!(
            create_cloud(&pool, &session, create_body_with_key(blob, key))
                .await
                .0,
            StatusCode::CREATED
        );
    }
    let (left, right) = tokio::join!(
        create_cloud(
            &pool,
            &session,
            create_body_with_key(b"three", "race-three")
        ),
        create_cloud(&pool, &session, create_body_with_key(b"four", "race-four"))
    );
    let statuses = [left.0, right.0];
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == StatusCode::CREATED)
            .count(),
        1
    );
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == StatusCode::PAYMENT_REQUIRED)
            .count(),
        1
    );

    let (status, body) = list(&pool, &session).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("active_free_count"));
    assert!(!body.contains(&b64(b"one")));

    // Consuming a one-view link frees one allowance slot.
    let token = sqlx::query_scalar::<_, String>(
        "SELECT token FROM share_links WHERE created_by = 'share-free-race-u' \
         AND view_count = 0 ORDER BY token LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("unconsumed free link");
    assert_eq!(fetch(&pool, &token).await.0, StatusCode::OK);
    assert_eq!(
        create_cloud(
            &pool,
            &session,
            create_body_with_key(b"after-consume", "race-after-consume")
        )
        .await
        .0,
        StatusCode::CREATED
    );

    sqlx::query("DELETE FROM users WHERE id = 'share-free-race-u'")
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn share_creation_rate_limit_returns_retry_information() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let session = fresh_session(&pool, "share-rate-u", "share-rate-s").await;
    for n in 0..10 {
        let (status, body) =
            create(&pool, &session, create_body(&[n as u8], 100, Some(3600))).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    assert_eq!(
        create(&pool, &session, create_body(b"too-many", 100, Some(3600)))
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    sqlx::query("DELETE FROM users WHERE id = 'share-rate-u'")
        .execute(&pool)
        .await
        .unwrap();
}
