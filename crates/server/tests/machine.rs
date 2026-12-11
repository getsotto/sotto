//! Machine-token endpoints (M5 PR5a): per-environment CI / service access.
//!
//! A machine token authenticates a tiny read-only surface (`/machine/grant`, `/machine/secrets`)
//! scoped to one environment. Management is admin+/owner; revocation kills access immediately; and
//! rotation must re-seal every active token's grant or it is rejected. DB-gated like the other
//! server tests; ids are test-scoped so parallel runs don't collide.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

use sotto_server::auth::session;
use sotto_server::config::DEFAULT_ORGANISATION_DELETION_RETENTION_DAYS;
use sotto_server::db;
use sotto_server::state::AppState;

async fn pool_or_skip() -> Option<PgPool> {
    let url = std::env::var("DATABASE_URL").ok()?;
    let pool = db::connect(&url).await.expect("connect");
    db::migrate(&pool).await.expect("migrate");
    Some(pool)
}

fn app(pool: PgPool) -> Router {
    app_with_policy(
        pool,
        sotto_server::config::DeploymentMode::SelfHosted,
        false,
    )
}

fn app_with_policy(
    pool: PgPool,
    deployment_mode: sotto_server::config::DeploymentMode,
    machine_eligibility_enforcement_enabled: bool,
) -> Router {
    let state = AppState {
        deployment_mode,
        telemetry_ingest: false,
        contact_verification: None,
        cloud_notice_dispatch_enabled: false,
        resend_webhook_secret: None,
        cloud_action_enforcement_enabled: false,
        cloud_coverage_authority_enforcement_enabled: false,
        cloud_coverage_authority_shadow_enabled: false,
        machine_eligibility_enforcement_enabled,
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
        .merge(sotto_server::org::router())
        .merge(sotto_server::machine::router())
        .merge(sotto_server::sync::router())
        .with_state(state)
}

async fn reset_orgs(pool: &PgPool, orgs: &[&str]) {
    for org in orgs {
        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(org)
            .execute(pool)
            .await
            .expect("reset org");
    }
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

async fn body_text(resp: axum::response::Response) -> String {
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .expect("body");
    String::from_utf8(bytes.to_vec()).expect("utf8")
}

async fn request(
    pool: &PgPool,
    method: &str,
    uri: &str,
    token: &str,
    body: Option<String>,
) -> (StatusCode, String) {
    request_with_router(app(pool.clone()), method, uri, token, body).await
}

async fn request_with_router(
    router: Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Option<String>,
) -> (StatusCode, String) {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    let req = match body {
        Some(b) => builder
            .header("content-type", "application/json")
            .body(Body::from(b))
            .expect("req"),
        None => builder.body(Body::empty()).expect("req"),
    };
    let resp = router.oneshot(req).await.expect("oneshot");
    let status = resp.status();
    (status, body_text(resp).await)
}

async fn post(pool: &PgPool, token: &str, uri: &str, body: String) -> (StatusCode, String) {
    request(pool, "POST", uri, token, Some(body)).await
}

async fn get(pool: &PgPool, token: &str, uri: &str) -> (StatusCode, String) {
    request(pool, "GET", uri, token, None).await
}

async fn delete(pool: &PgPool, token: &str, uri: &str) -> (StatusCode, String) {
    request(pool, "DELETE", uri, token, None).await
}

fn b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

fn org_body(id: &str) -> String {
    format!(
        r#"{{"id":"{id}","enc_name":"{}","enc_org_key":"{}"}}"#,
        b64(b"org"),
        b64(b"sealed-org-key"),
    )
}

fn member_body(user_id: &str, role: &str) -> String {
    format!(r#"{{"user_id":"{user_id}","role":"{role}"}}"#)
}

fn org_project_body(id: &str, org_id: &str) -> String {
    format!(
        r#"{{"id":"{id}","enc_name":"{}","org_id":"{org_id}"}}"#,
        b64(b"project")
    )
}

fn project_body(id: &str) -> String {
    format!(r#"{{"id":"{id}","enc_name":"{}"}}"#, b64(b"project"))
}

fn env_body(id: &str) -> String {
    format!(
        r#"{{"id":"{id}","enc_name":"{}","enc_vault_key":"{}"}}"#,
        b64(b"env"),
        b64(b"owner-grant"),
    )
}

fn set_body(base: i64, secret_id: &str) -> String {
    format!(
        r#"{{"base_revision":{base},"changes":[{{"id":"{secret_id}","op":"set","version":1,"enc_name":"{}","enc_value":"{}","enc_data_key":"{}"}}]}}"#,
        b64(b"name"),
        b64(b"value"),
        b64(b"old-dk"),
    )
}

fn token_body(name: &str, machine_grant: &[u8]) -> String {
    format!(
        r#"{{"name":"{name}","public_key":"{}","enc_vault_key":"{}"}}"#,
        b64(&[0xAB; 32]),
        b64(machine_grant),
    )
}

/// Create a machine token on `env` as `admin_token`; returns `(token_id, raw_api_token)`.
async fn create_token(
    pool: &PgPool,
    admin_token: &str,
    env: &str,
    machine_grant: &[u8],
) -> (String, String) {
    let (status, body) = post(
        pool,
        admin_token,
        &format!("/environments/{env}/tokens"),
        token_body("ci", machine_grant),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "create token: {body}");
    let v: Value = serde_json::from_str(&body).expect("json");
    (
        v["token_id"].as_str().expect("token_id").to_string(),
        v["token"].as_str().expect("token").to_string(),
    )
}

/// Owner + org + org project + env with one secret; returns the owner's session.
async fn seed_org_env(pool: &PgPool, o: &str, p: &str, e: &str, owner_id: &str) -> String {
    reset_orgs(pool, &[o]).await;
    let owner = fresh_session(pool, owner_id, &format!("{owner_id}-s")).await;
    post(pool, &owner, "/orgs", org_body(o)).await;
    post(pool, &owner, "/projects", org_project_body(p, o)).await;
    post(
        pool,
        &owner,
        &format!("/projects/{p}/environments"),
        env_body(e),
    )
    .await;
    post(
        pool,
        &owner,
        &format!("/environments/{e}/secrets"),
        set_body(0, &format!("{e}-s1")),
    )
    .await;
    owner
}

#[tokio::test]
async fn machine_reads_its_grant_and_secrets() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let (o, p, e) = ("mt-read-o", "mt-read-p", "mt-read-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-read-owner").await;
    let (token_id, api_token) = create_token(&pool, &owner, e, b"machine-grant").await;

    // The machine fetches its grant and the env snapshot with only its token.
    let (status, body) = get(&pool, &api_token, "/machine/grant").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(e), "grant response names the env");
    assert!(body.contains(&b64(b"machine-grant")));

    let grant: Value = serde_json::from_str(&body).unwrap();

    let (status, body) = get(&pool, &api_token, "/machine/secrets").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(&format!("{e}-s1")));
    assert!(body.contains(&b64(b"value")));
    // The snapshot carries the same grant, so a current client needs no second request.
    let snapshot: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(snapshot["grant"], grant);
    assert_eq!(snapshot["grant"]["env_id"], e);

    // The token shows in the active listing (with its public key), visible to the admin.
    let (status, body) = get(&pool, &owner, &format!("/environments/{e}/tokens")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(&token_id));
    assert!(body.contains(&b64(&[0xAB; 32])));
    assert!(body.contains("beneficiary_id"));
    assert!(body.contains("mt-read-owner"));
    assert!(body.contains("\"beneficiary_status\":\"verified\""));
}

/// Backends waiting on a lock on `secrets` while running the machine snapshot's secrets query.
async fn snapshot_readers_waiting_on_secrets(pool: &PgPool) -> Vec<i32> {
    sqlx::query_scalar(
        "SELECT a.pid FROM pg_stat_activity a JOIN pg_locks l ON l.pid = a.pid \
         WHERE NOT l.granted AND l.relation = 'secrets'::regclass \
           AND a.query LIKE 'SELECT id, enc_name, enc_value, enc_data_key, version%'",
    )
    .fetch_all(pool)
    .await
    .expect("read lock waiters")
}

/// A rotation that commits between the snapshot's grant read and its secrets read must not tear
/// the response: the vault key and the data keys have to come from the same generation.
///
/// The handler has no seam to pause at, so the database provides one. This test takes an
/// exclusive lock on `secrets`, which parks the handler at its secrets query with the grant
/// already read, then rewrites the grant and the data key the way a rotation does and commits.
/// At read committed the handler would wake up to the new data key beside the old grant.
#[tokio::test]
async fn a_rotation_mid_snapshot_does_not_tear_the_grant_from_the_data_keys() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let (o, p, e) = ("mt-tear-o", "mt-tear-p", "mt-tear-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-tear-owner").await;
    let (token_id, api_token) = create_token(&pool, &owner, e, b"grant-before").await;

    let mut rotation = pool.begin().await.expect("begin");
    sqlx::query("LOCK TABLE secrets IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *rotation)
        .await
        .expect("lock secrets");
    // Other tests share this database and may already be parked on the same lock; only a new
    // waiter can be this test's request.
    let already_waiting = snapshot_readers_waiting_on_secrets(&pool).await;

    let reader = tokio::spawn({
        let (pool, api_token) = (pool.clone(), api_token.clone());
        async move { get(&pool, &api_token, "/machine/secrets").await }
    });
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            let waiting = snapshot_readers_waiting_on_secrets(&pool).await;
            if waiting.iter().any(|pid| !already_waiting.contains(pid)) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the snapshot request never reached its secrets query");

    sqlx::query("UPDATE machine_tokens SET enc_vault_key = $2 WHERE id = $1")
        .bind(&token_id)
        .bind(b"grant-after".as_slice())
        .execute(&mut *rotation)
        .await
        .expect("re-seal the grant");
    sqlx::query("UPDATE secrets SET enc_data_key = $2 WHERE env_id = $1")
        .bind(e)
        .bind(b"new-dk".as_slice())
        .execute(&mut *rotation)
        .await
        .expect("re-wrap the data key");
    rotation.commit().await.expect("commit");

    let (status, body) = reader.await.expect("join");
    assert_eq!(status, StatusCode::OK, "{body}");
    let snapshot: Value = serde_json::from_str(&body).unwrap();
    let grant = snapshot["grant"]["enc_vault_key"].as_str().unwrap();
    let data_key = snapshot["secrets"][0]["enc_data_key"].as_str().unwrap();
    let generation = (grant == b64(b"grant-after"), data_key == b64(b"new-dk"));
    assert_eq!(
        generation.0, generation.1,
        "torn snapshot: grant {grant}, data key {data_key}"
    );

    // The next request sees the rotation whole.
    let (_, body) = get(&pool, &api_token, "/machine/secrets").await;
    assert!(body.contains(&b64(b"grant-after")) && body.contains(&b64(b"new-dk")));
}

#[tokio::test]
async fn hosted_machine_policy_rejects_an_ineligible_beneficiary() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let (o, p, e) = ("mt-policy-o", "mt-policy-p", "mt-policy-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-policy-owner").await;
    let (_token_id, api_token) = create_token(&pool, &owner, e, b"machine-grant").await;

    let (status, body) = request_with_router(
        app_with_policy(
            pool.clone(),
            sotto_server::config::DeploymentMode::Cloud,
            true,
        ),
        "GET",
        "/machine/grant",
        &api_token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED);
    assert!(body.contains("machine access requires an eligible Cloud account"));

    let (status, body) = request_with_router(
        app_with_policy(
            pool.clone(),
            sotto_server::config::DeploymentMode::Cloud,
            true,
        ),
        "POST",
        &format!("/environments/{e}/tokens"),
        &owner,
        Some(token_body("blocked", b"machine-grant")),
    )
    .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED);
    assert!(body.contains("machine access requires an eligible Cloud account"));

    let (status, _) = get(&pool, &api_token, "/machine/grant").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "self-hosted machine access remains local"
    );
}

#[tokio::test]
async fn token_management_requires_admin() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-adm-o", "mt-adm-p", "mt-adm-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-adm-owner").await;
    let member = fresh_session(&pool, "mt-adm-member", "mt-adm-member-s").await;
    post(
        &pool,
        &owner,
        &format!("/orgs/{o}/members"),
        member_body("mt-adm-member", "member"),
    )
    .await;

    let tokens_uri = format!("/environments/{e}/tokens");
    assert_eq!(
        post(&pool, &member, &tokens_uri, token_body("ci", b"g"))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        get(&pool, &member, &tokens_uri).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        delete(&pool, &member, &format!("{tokens_uri}/whatever"))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn revoked_token_loses_access_immediately() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-rev-o", "mt-rev-p", "mt-rev-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-rev-owner").await;
    let (token_id, api_token) = create_token(&pool, &owner, e, b"g").await;
    assert_eq!(
        get(&pool, &api_token, "/machine/grant").await.0,
        StatusCode::OK
    );

    let revoke_uri = format!("/environments/{e}/tokens/{token_id}");
    assert_eq!(
        delete(&pool, &owner, &revoke_uri).await.0,
        StatusCode::NO_CONTENT
    );
    // Dead immediately, gone from the active listing, and double-revoke is 404.
    assert_eq!(
        get(&pool, &api_token, "/machine/grant").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(&pool, &api_token, "/machine/secrets").await.0,
        StatusCode::UNAUTHORIZED
    );
    let (_, body) = get(&pool, &owner, &format!("/environments/{e}/tokens")).await;
    assert!(!body.contains(&token_id));
    assert_eq!(
        delete(&pool, &owner, &revoke_uri).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn token_namespaces_do_not_cross() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-ns-o", "mt-ns-p", "mt-ns-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-ns-owner").await;
    let (_token_id, api_token) = create_token(&pool, &owner, e, b"g").await;

    // A machine token is not a session: the general API rejects it.
    assert_eq!(
        get(&pool, &api_token, "/projects").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(&pool, &api_token, &format!("/environments/{e}/secrets"))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    // And a user session is not a machine token.
    assert_eq!(
        get(&pool, &owner, "/machine/grant").await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn rotation_must_regrant_active_tokens() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-rot-o", "mt-rot-p", "mt-rot-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-rot-owner").await;
    let (token_id, api_token) = create_token(&pool, &owner, e, b"machine-old").await;
    let rotate_uri = format!("/environments/{e}/rotate");
    let s1 = format!("{e}-s1");

    // Omitting the machine grant is rejected, and nothing changed.
    let without = format!(
        r#"{{"base_revision":1,"grants":[{{"user_id":"mt-rot-owner","enc_vault_key":"{}"}}],"data_keys":[{{"secret_id":"{s1}","enc_data_key":"{}"}}],"history_keys":[{{"secret_id":"{s1}","version":1,"enc_data_key":"{}"}}]}}"#,
        b64(b"owner-new"),
        b64(b"new-dk"),
        b64(b"new-dk-hist"),
    );
    assert_eq!(
        post(&pool, &owner, &rotate_uri, without).await.0,
        StatusCode::BAD_REQUEST
    );
    let (_, body) = get(&pool, &api_token, "/machine/grant").await;
    assert!(
        body.contains(&b64(b"machine-old")),
        "grant untouched after rejected rotation"
    );

    // Including it succeeds, and the machine immediately sees its re-sealed grant.
    let with = format!(
        r#"{{"base_revision":1,"grants":[{{"user_id":"mt-rot-owner","enc_vault_key":"{}"}}],"data_keys":[{{"secret_id":"{s1}","enc_data_key":"{}"}}],"history_keys":[{{"secret_id":"{s1}","version":1,"enc_data_key":"{}"}}],"machine_grants":[{{"token_id":"{token_id}","enc_vault_key":"{}"}}]}}"#,
        b64(b"owner-new"),
        b64(b"new-dk"),
        b64(b"new-dk-hist"),
        b64(b"machine-new"),
    );
    assert_eq!(
        post(&pool, &owner, &rotate_uri, with).await.0,
        StatusCode::OK
    );
    let (_, body) = get(&pool, &api_token, "/machine/grant").await;
    assert!(body.contains(&b64(b"machine-new")));

    // After revoking the token, a rotation with no machine grants is accepted again.
    delete(
        &pool,
        &owner,
        &format!("/environments/{e}/tokens/{token_id}"),
    )
    .await;
    let after_revoke = format!(
        r#"{{"base_revision":2,"grants":[{{"user_id":"mt-rot-owner","enc_vault_key":"{}"}}],"data_keys":[{{"secret_id":"{s1}","enc_data_key":"{}"}}],"history_keys":[{{"secret_id":"{s1}","version":1,"enc_data_key":"{}"}}]}}"#,
        b64(b"owner-newer"),
        b64(b"newer-dk"),
        b64(b"newer-dk-hist"),
    );
    assert_eq!(
        post(&pool, &owner, &rotate_uri, after_revoke).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn rotation_rejects_duplicate_machine_tokens() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-dup-o", "mt-dup-p", "mt-dup-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-dup-owner").await;
    let (token_id, _api_token) = create_token(&pool, &owner, e, b"machine-old").await;
    let s1 = format!("{e}-s1");

    // Listing the one active token twice would dedup to a valid coverage set but drive an ambiguous
    // double-UPDATE; it must be rejected as malformed input, like a duplicate user grant.
    let dup = format!(
        r#"{{"base_revision":1,"grants":[{{"user_id":"mt-dup-owner","enc_vault_key":"{}"}}],"data_keys":[{{"secret_id":"{s1}","enc_data_key":"{}"}}],"history_keys":[{{"secret_id":"{s1}","version":1,"enc_data_key":"{}"}}],"machine_grants":[{{"token_id":"{token_id}","enc_vault_key":"{}"}},{{"token_id":"{token_id}","enc_vault_key":"{}"}}]}}"#,
        b64(b"owner-new"),
        b64(b"new-dk"),
        b64(b"new-dk-hist"),
        b64(b"machine-a"),
        b64(b"machine-b"),
    );
    assert_eq!(
        post(&pool, &owner, &format!("/environments/{e}/rotate"), dup)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    // The rejected rotation changed nothing: the machine still holds its original grant.
    let (_, body) = get(&pool, &owner, &format!("/environments/{e}/tokens")).await;
    assert!(
        body.contains(&token_id),
        "token still active after rejection"
    );
}

#[tokio::test]
async fn personal_project_tokens_work() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (p, e) = ("mt-pers-p", "mt-pers-e");
    let owner = fresh_session(&pool, "mt-pers-owner", "mt-pers-owner-s").await;
    post(&pool, &owner, "/projects", project_body(p)).await;
    post(
        &pool,
        &owner,
        &format!("/projects/{p}/environments"),
        env_body(e),
    )
    .await;
    post(
        &pool,
        &owner,
        &format!("/environments/{e}/secrets"),
        set_body(0, "mt-pers-s1"),
    )
    .await;

    // Solo-dev CI: a personal env takes machine tokens too.
    let (_token_id, api_token) = create_token(&pool, &owner, e, b"g").await;
    let (status, body) = get(&pool, &api_token, "/machine/secrets").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("mt-pers-s1"));
}

#[tokio::test]
async fn token_listing_reports_creators_and_filters_by_them() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-cb-o", "mt-cb-p", "mt-cb-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-cb-owner").await;
    let admin = fresh_session(&pool, "mt-cb-admin", "mt-cb-admin-s").await;
    post(
        &pool,
        &owner,
        &format!("/orgs/{o}/members"),
        member_body("mt-cb-admin", "admin"),
    )
    .await;

    let (owner_token, _) = create_token(&pool, &owner, e, b"g").await;
    let (admin_token, _) = create_token(&pool, &admin, e, b"g").await;

    // Every row carries its creator, so the current state is remediable by hand.
    let (status, body) = get(&pool, &owner, &format!("/environments/{e}/tokens")).await;
    assert_eq!(status, StatusCode::OK);
    let tokens: Value = serde_json::from_str(&body).expect("tokens json");
    let by_id = |id: &str| {
        tokens
            .as_array()
            .expect("token array")
            .iter()
            .find(|t| t["token_id"].as_str() == Some(id))
            .unwrap_or_else(|| panic!("token {id} listed: {body}"))
            .clone()
    };
    assert_eq!(
        by_id(&owner_token)["created_by"].as_str(),
        Some("mt-cb-owner")
    );
    assert_eq!(
        by_id(&admin_token)["created_by"].as_str(),
        Some("mt-cb-admin")
    );

    // `?created_by=` narrows to one creator's tokens (member-removal review).
    let (status, body) = get(
        &pool,
        &owner,
        &format!("/environments/{e}/tokens?created_by=mt-cb-admin"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tokens: Value = serde_json::from_str(&body).expect("filtered json");
    let ids: Vec<&str> = tokens
        .as_array()
        .expect("token array")
        .iter()
        .map(|t| t["token_id"].as_str().expect("token_id"))
        .collect();
    assert_eq!(ids, vec![admin_token.as_str()]);
}

/// Move a token's end date into the past. `created_at` moves too, so the row still satisfies the
/// `expires_at > created_at` constraint: this simulates a token that lived its life, not one that
/// was born expired.
async fn expire(pool: &PgPool, token_id: &str) {
    sqlx::query(
        "UPDATE machine_tokens \
         SET created_at = now() - interval '2 days', expires_at = now() - interval '1 second' \
         WHERE id = $1",
    )
    .bind(token_id)
    .execute(pool)
    .await
    .expect("expire token");
}

/// The listed tokens on `env`, as JSON objects.
async fn listed(pool: &PgPool, session: &str, uri: &str) -> Vec<Value> {
    let (status, body) = get(pool, session, uri).await;
    assert_eq!(status, StatusCode::OK, "list tokens: {body}");
    serde_json::from_str::<Value>(&body)
        .expect("tokens json")
        .as_array()
        .expect("token array")
        .clone()
}

#[tokio::test]
async fn expired_token_is_rejected() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-exp-o", "mt-exp-p", "mt-exp-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-exp-owner").await;
    let (token_id, api_token) = create_token(&pool, &owner, e, b"g").await;
    assert_eq!(
        get(&pool, &api_token, "/machine/secrets").await.0,
        StatusCode::OK
    );

    expire(&pool, &token_id).await;
    // Indistinguishable from a revoked or unknown token: no oracle about why it failed.
    for path in ["/machine/grant", "/machine/secrets"] {
        let (status, body) = get(&pool, &api_token, path).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {body}");
    }
}

#[tokio::test]
async fn expired_token_leaves_listing() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-expl-o", "mt-expl-p", "mt-expl-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-expl-owner").await;
    let (live, _) = create_token(&pool, &owner, e, b"g").await;
    let (lapsed, _) = create_token(&pool, &owner, e, b"g").await;
    expire(&pool, &lapsed).await;

    // Rotation clients re-seal exactly this listing, so it must hold only tokens that can still
    // authenticate, with or without the creator filter.
    for uri in [
        format!("/environments/{e}/tokens"),
        format!("/environments/{e}/tokens?created_by=mt-expl-owner"),
    ] {
        let ids: Vec<String> = listed(&pool, &owner, &uri)
            .await
            .iter()
            .map(|t| t["token_id"].as_str().expect("token_id").to_string())
            .collect();
        assert_eq!(ids, vec![live.clone()], "{uri}");
    }
}

#[tokio::test]
async fn creation_defaults_to_ninety_days() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-def-o", "mt-def-p", "mt-def-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-def-owner").await;
    let (token_id, _) = create_token(&pool, &owner, e, b"g").await;

    let tokens = listed(&pool, &owner, &format!("/environments/{e}/tokens")).await;
    let token = &tokens[0];
    assert_eq!(token["token_id"].as_str(), Some(token_id.as_str()));
    // Whole days left, rounded down: 89 a moment after creation, never more than 90.
    let days = token["expires_in_days"].as_i64().expect("expires_in_days");
    assert!((89..=90).contains(&days), "expires_in_days = {days}");

    // The listed timestamp is the stored one, in the audit log's UTC format.
    let stored: String = sqlx::query_scalar(
        "SELECT to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
         FROM machine_tokens WHERE id = $1",
    )
    .bind(&token_id)
    .fetch_one(&pool)
    .await
    .expect("stored expiry");
    assert_eq!(token["expires_at"].as_str(), Some(stored.as_str()));
    let exact: bool = sqlx::query_scalar(
        "SELECT expires_at - created_at = interval '90 days' FROM machine_tokens WHERE id = $1",
    )
    .bind(&token_id)
    .fetch_one(&pool)
    .await
    .expect("lifetime");
    assert!(exact, "default lifetime is exactly 90 days from creation");
}

fn token_body_with_lifetime(days: &str) -> String {
    format!(
        r#"{{"name":"ci","public_key":"{}","enc_vault_key":"{}","expires_in_days":{days}}}"#,
        b64(&[0xAB; 32]),
        b64(b"g"),
    )
}

#[tokio::test]
async fn creation_accepts_custom_lifetime_and_rejects_out_of_range() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-life-o", "mt-life-p", "mt-life-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-life-owner").await;
    let tokens_uri = format!("/environments/{e}/tokens");

    // Both ends of the range are accepted, and the response carries the stored end date so the
    // creator sees it next to the one-time token.
    for days in [1, 365] {
        let (status, body) = post(
            &pool,
            &owner,
            &tokens_uri,
            token_body_with_lifetime(&days.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{days} days: {body}");
        let created: Value = serde_json::from_str(&body).expect("json");
        let token_id = created["token_id"].as_str().expect("token_id");
        let (exact, stored): (bool, String) = sqlx::query_as(
            "SELECT expires_at - created_at = make_interval(days => $2), \
                    to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
             FROM machine_tokens WHERE id = $1",
        )
        .bind(token_id)
        .bind(days)
        .fetch_one(&pool)
        .await
        .expect("stored expiry");
        assert!(exact, "{days}-day lifetime stored exactly");
        assert_eq!(created["expires_at"].as_str(), Some(stored.as_str()));
    }

    // Outside 1-365 is refused before anything is written.
    for days in ["0", "366", "-1"] {
        let (status, body) = post(&pool, &owner, &tokens_uri, token_body_with_lifetime(days)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{days} days: {body}");
        assert!(body.contains("between 1 and 365"), "{body}");
    }
    assert_eq!(listed(&pool, &owner, &tokens_uri).await.len(), 2);
}

/// A rotation body for a seeded env (one secret, one version) that re-grants the owner and
/// re-seals the given machine tokens.
fn rotate_body(base: i64, owner_id: &str, secret_id: &str, machine_tokens: &[&str]) -> String {
    let machine_grants: Vec<String> = machine_tokens
        .iter()
        .map(|id| {
            format!(
                r#"{{"token_id":"{id}","enc_vault_key":"{}"}}"#,
                b64(b"machine-new")
            )
        })
        .collect();
    format!(
        r#"{{"base_revision":{base},"grants":[{{"user_id":"{owner_id}","enc_vault_key":"{}"}}],"data_keys":[{{"secret_id":"{secret_id}","enc_data_key":"{}"}}],"history_keys":[{{"secret_id":"{secret_id}","version":1,"enc_data_key":"{}"}}],"machine_grants":[{}]}}"#,
        b64(b"owner-new"),
        b64(b"new-dk"),
        b64(b"new-dk-hist"),
        machine_grants.join(","),
    )
}

#[tokio::test]
async fn rotation_requires_active_tokens_and_tolerates_expired_ones() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-rotx-o", "mt-rotx-p", "mt-rotx-e");
    let owner_id = "mt-rotx-owner";
    let owner = seed_org_env(&pool, o, p, e, owner_id).await;
    let (live, _) = create_token(&pool, &owner, e, b"g").await;
    let (lapsed, _) = create_token(&pool, &owner, e, b"g").await;
    let (revoked, _) = create_token(&pool, &owner, e, b"g").await;
    delete(
        &pool,
        &owner,
        &format!("/environments/{e}/tokens/{revoked}"),
    )
    .await;
    expire(&pool, &lapsed).await;
    // A live token in another environment of the same owner.
    let other_e = "mt-rotx-e2";
    post(
        &pool,
        &owner,
        &format!("/projects/{p}/environments"),
        env_body(other_e),
    )
    .await;
    let (foreign, _) = create_token(&pool, &owner, other_e, b"g").await;

    let rotate_uri = format!("/environments/{e}/rotate");
    let s1 = format!("{e}-s1");
    let rotate = |base: i64, tokens: &[&str]| rotate_body(base, owner_id, &s1, tokens);

    // Every active token must be covered; an expired one need not be.
    assert_eq!(
        post(&pool, &owner, &rotate_uri, rotate(1, &[])).await.0,
        StatusCode::BAD_REQUEST
    );
    let (status, body) = post(&pool, &owner, &rotate_uri, rotate(1, &[&live])).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "expired token may be omitted: {body}"
    );

    // A token that expired after the client listed it may still be covered: the listing and the
    // rotation read the clock at different moments, and failing here would abort a member removal
    // part-way through its environments.
    let (status, body) = post(&pool, &owner, &rotate_uri, rotate(2, &[&live, &lapsed])).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "expired token may be covered: {body}"
    );

    // Anything else is still rejected: a revoked token, or another environment's token.
    for extra in [&revoked, &foreign] {
        let (status, body) = post(&pool, &owner, &rotate_uri, rotate(3, &[&live, extra])).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{extra}: {body}");
    }
}

async fn revoked_at(pool: &PgPool, token_id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT revoked_at::text FROM machine_tokens WHERE id = $1")
        .bind(token_id)
        .fetch_one(pool)
        .await
        .expect("read token")
}

#[tokio::test]
async fn admin_can_revoke_an_expired_token() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-revx-o", "mt-revx-p", "mt-revx-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-revx-owner").await;
    let (token_id, _) = create_token(&pool, &owner, e, b"g").await;
    expire(&pool, &token_id).await;

    // An expired token is dead but still real: tombstoning it is a deliberate act, not a 404.
    let revoke_uri = format!("/environments/{e}/tokens/{token_id}");
    assert_eq!(
        delete(&pool, &owner, &revoke_uri).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(revoked_at(&pool, &token_id).await.is_some());
    assert_eq!(
        delete(&pool, &owner, &revoke_uri).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn member_removal_revokes_their_expired_tokens_too() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-rmx-o", "mt-rmx-p", "mt-rmx-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-rmx-owner").await;
    let admin = fresh_session(&pool, "mt-rmx-admin", "mt-rmx-admin-s").await;
    post(
        &pool,
        &owner,
        &format!("/orgs/{o}/members"),
        member_body("mt-rmx-admin", "admin"),
    )
    .await;
    let (token_id, _) = create_token(&pool, &admin, e, b"g").await;
    expire(&pool, &token_id).await;

    // "A removed member's tokens are revoked" holds without exceptions: an expired token is
    // tombstoned as well, whatever expiry does in future.
    let (status, body) = delete(&pool, &owner, &format!("/orgs/{o}/members/mt-rmx-admin")).await;
    assert_eq!(status, StatusCode::OK, "remove member: {body}");
    assert!(
        body.contains(&token_id),
        "removal reports the token: {body}"
    );
    assert!(revoked_at(&pool, &token_id).await.is_some());
}

#[tokio::test]
async fn grant_reports_the_tokens_expiry() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("mt-gx-o", "mt-gx-p", "mt-gx-e");
    let owner = seed_org_env(&pool, o, p, e, "mt-gx-owner").await;
    let (status, body) = post(
        &pool,
        &owner,
        &format!("/environments/{e}/tokens"),
        token_body_with_lifetime("10"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let created: Value = serde_json::from_str(&body).expect("json");
    let api_token = created["token"].as_str().expect("token");

    // CI sees which token it is using and how long it has left, by the server's clock, so the
    // CLI can warn in the job log before the token dies.
    let (status, body) = get(&pool, api_token, "/machine/grant").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let grant: Value = serde_json::from_str(&body).expect("grant json");
    assert_eq!(grant["name"].as_str(), Some("ci"));
    assert_eq!(grant["expires_at"], created["expires_at"]);
    assert_eq!(grant["expires_in_days"].as_i64(), Some(9));
}
