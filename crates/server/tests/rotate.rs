//! Environment key-rotation endpoint (M5 PR4a).
//!
//! Rotation replaces an env's grant set (dropping a removed member) and rewraps every secret's data
//! key, in one transaction guarded by optimistic concurrency on the revision. The server treats the
//! crypto as opaque bytes - these tests exercise the DB mechanics (grant swap, data-key update,
//! revision bump, auth, coverage, atomicity); the crypto itself is covered in `sotto-core`.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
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

async fn ensure_user(pool: &PgPool, user_id: &str, subject: &str) {
    sqlx::query(
        "INSERT INTO users (id, oauth_provider, oauth_subject) VALUES ($1, 'github', $2) \
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(user_id)
    .bind(subject)
    .execute(pool)
    .await
    .expect("ensure user");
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
    let resp = app(pool.clone()).oneshot(req).await.expect("oneshot");
    let status = resp.status();
    (status, body_text(resp).await)
}

async fn post(pool: &PgPool, token: &str, uri: &str, body: String) -> (StatusCode, String) {
    request(pool, "POST", uri, token, Some(body)).await
}

async fn get(pool: &PgPool, token: &str, uri: &str) -> (StatusCode, String) {
    request(pool, "GET", uri, token, None).await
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
        b64(b"old-grant"),
    )
}

fn set_body(base: i64, secret_id: &str, version: i64) -> String {
    format!(
        r#"{{"base_revision":{base},"changes":[{{"id":"{secret_id}","op":"set","version":{version},"enc_name":"{}","enc_value":"{}","enc_data_key":"{}"}}]}}"#,
        b64(b"name"),
        b64(b"value"),
        b64(b"old-dk"),
    )
}

fn grant_body(user_id: &str, key: &[u8]) -> String {
    format!(
        r#"{{"user_id":"{user_id}","enc_vault_key":"{}"}}"#,
        b64(key)
    )
}

fn rotate_body(base: i64, grants: &[(&str, &[u8])], data_keys: &[(&str, &[u8])]) -> String {
    let grants = grants
        .iter()
        .map(|(u, k)| format!(r#"{{"user_id":"{u}","enc_vault_key":"{}"}}"#, b64(k)))
        .collect::<Vec<_>>()
        .join(",");
    let dks = data_keys
        .iter()
        .map(|(s, k)| format!(r#"{{"secret_id":"{s}","enc_data_key":"{}"}}"#, b64(k)))
        .collect::<Vec<_>>()
        .join(",");
    // Every test secret is set exactly once (version 1), so its single history row is covered by
    // a rewrapped key at version 1 - rotation requires exact history coverage.
    let hist = data_keys
        .iter()
        .map(|(s, k)| {
            format!(
                r#"{{"secret_id":"{s}","version":1,"enc_data_key":"{}"}}"#,
                b64(&[k, &b"-hist"[..]].concat())
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"base_revision":{base},"grants":[{grants}],"data_keys":[{dks}],"history_keys":[{hist}]}}"#
    )
}

/// Owner creates org `o`, an org project `p` with env `e`, adds `member` (a member) and grants them
/// the env; writes secret(s) `secrets`. Returns the env revision after the writes.
async fn seed(
    pool: &PgPool,
    owner: &str,
    o: &str,
    p: &str,
    e: &str,
    member_id: &str,
    secrets: &[&str],
) -> i64 {
    post(pool, owner, "/orgs", org_body(o)).await;
    post(
        pool,
        owner,
        &format!("/orgs/{o}/members"),
        member_body(member_id, "member"),
    )
    .await;
    post(pool, owner, "/projects", org_project_body(p, o)).await;
    post(
        pool,
        owner,
        &format!("/projects/{p}/environments"),
        env_body(e),
    )
    .await;
    // Grant the member the env, so rotation has someone to drop.
    post(
        pool,
        owner,
        &format!("/environments/{e}/grants"),
        grant_body(member_id, b"member-grant"),
    )
    .await;
    let secrets_uri = format!("/environments/{e}/secrets");
    let mut rev = 0;
    for (i, s) in secrets.iter().enumerate() {
        let (status, _) = post(pool, owner, &secrets_uri, set_body(i as i64, s, 1)).await;
        assert_eq!(status, StatusCode::OK, "seed secret write");
        rev = i as i64 + 1;
    }
    rev
}

#[tokio::test]
async fn rotate_swaps_grants_and_rewraps_data_keys() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let (o, p, e, s1) = ("rot-ok-o", "rot-ok-p", "rot-ok-e", "rot-ok-s1");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "rot-ok-owner", "rot-ok-owner-s").await;
    let member = fresh_session(&pool, "rot-ok-member", "rot-ok-member-s").await;
    let rev = seed(&pool, &owner, o, p, e, "rot-ok-member", &[s1]).await;

    // Rotate: re-grant only the owner (dropping the member) and rewrap s1's data key.
    let (status, _) = post(
        &pool,
        &owner,
        &format!("/environments/{e}/rotate"),
        rotate_body(rev, &[("rot-ok-owner", b"new-grant")], &[(s1, b"new-dk")]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The owner's grant is the new vault key; the member's grant is gone.
    let (status, body) = get(&pool, &owner, &format!("/environments/{e}/grant")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(&b64(b"new-grant")));
    assert_eq!(
        get(&pool, &member, &format!("/environments/{e}/grant"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // The secret's data key was rewrapped; its value is untouched; the revision advanced.
    let (_, snap) = get(&pool, &owner, &format!("/environments/{e}/secrets")).await;
    assert!(snap.contains(&b64(b"new-dk")));
    assert!(!snap.contains(&b64(b"old-dk")));
    assert!(snap.contains(&b64(b"value")));
    assert!(snap.contains(&format!("\"revision\":{}", rev + 1)));
}

#[tokio::test]
async fn rotate_requires_admin() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e, s1) = ("rot-adm-o", "rot-adm-p", "rot-adm-e", "rot-adm-s1");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "rot-adm-owner", "rot-adm-owner-s").await;
    let member = fresh_session(&pool, "rot-adm-member", "rot-adm-member-s").await;
    let rev = seed(&pool, &owner, o, p, e, "rot-adm-member", &[s1]).await;

    // A plain member (even one with a grant) cannot rotate.
    assert_eq!(
        post(
            &pool,
            &member,
            &format!("/environments/{e}/rotate"),
            rotate_body(rev, &[("rot-adm-member", b"k")], &[(s1, b"dk")]),
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn rotate_stale_base_revision_conflicts() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e, s1) = ("rot-stale-o", "rot-stale-p", "rot-stale-e", "rot-stale-s1");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "rot-stale-owner", "rot-stale-owner-s").await;
    ensure_user(&pool, "rot-stale-member", "rot-stale-member-s").await;
    let rev = seed(&pool, &owner, o, p, e, "rot-stale-member", &[s1]).await;

    // A rotation at the wrong base revision is rejected.
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/rotate"),
            rotate_body(rev - 1, &[("rot-stale-owner", b"k")], &[(s1, b"dk")]),
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
}

#[tokio::test]
async fn rotate_must_cover_all_secrets_and_is_atomic() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("rot-cov-o", "rot-cov-p", "rot-cov-e");
    let (s1, s2) = ("rot-cov-s1", "rot-cov-s2");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "rot-cov-owner", "rot-cov-owner-s").await;
    let member = fresh_session(&pool, "rot-cov-member", "rot-cov-member-s").await;
    let rev = seed(&pool, &owner, o, p, e, "rot-cov-member", &[s1, s2]).await;

    // Rewrapping only one of the two secrets is rejected…
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/rotate"),
            rotate_body(rev, &[("rot-cov-owner", b"new-grant")], &[(s1, b"new-dk")]),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    // …and nothing was applied: revision, data keys, and the member's grant are all unchanged.
    let (_, snap) = get(&pool, &owner, &format!("/environments/{e}/secrets")).await;
    assert!(snap.contains(&format!("\"revision\":{rev}")));
    assert!(snap.contains(&b64(b"old-dk")));
    assert!(!snap.contains(&b64(b"new-dk")));
    assert_eq!(
        get(&pool, &member, &format!("/environments/{e}/grant"))
            .await
            .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn rotate_requires_the_callers_own_grant() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e, s1) = ("rot-self-o", "rot-self-p", "rot-self-e", "rot-self-s1");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "rot-self-owner", "rot-self-owner-s").await;
    ensure_user(&pool, "rot-self-member", "rot-self-member-s").await;
    let rev = seed(&pool, &owner, o, p, e, "rot-self-member", &[s1]).await;

    // Omitting the caller's own grant would lock them out - rejected.
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/rotate"),
            rotate_body(rev, &[("rot-self-member", b"k")], &[(s1, b"dk")]),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn rotate_rewraps_history_and_rejects_missing_coverage() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e, s1) = ("rot-hist-o", "rot-hist-p", "rot-hist-e", "rot-hist-s1");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "rot-hist-owner", "rot-hist-owner-s").await;
    ensure_user(&pool, "rot-hist-member", "rot-hist-member-s").await;
    let rev = seed(&pool, &owner, o, p, e, "rot-hist-member", &[s1]).await;

    // The history endpoint lists the retained version with its original key.
    let (status, body) = get(&pool, &owner, &format!("/environments/{e}/history")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(s1) && body.contains("\"version\":1"));
    assert!(body.contains(&b64(b"old-dk")));

    // A rotation that omits history coverage is rejected, and nothing changed.
    let no_history = format!(
        r#"{{"base_revision":{rev},"grants":[{{"user_id":"rot-hist-owner","enc_vault_key":"{}"}}],"data_keys":[{{"secret_id":"{s1}","enc_data_key":"{}"}}]}}"#,
        b64(b"new-grant"),
        b64(b"new-dk"),
    );
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/rotate"),
            no_history
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (_, body) = get(&pool, &owner, &format!("/environments/{e}/history")).await;
    assert!(
        body.contains(&b64(b"old-dk")),
        "history untouched after rejection"
    );

    // A covered rotation rewraps the history row.
    let (status, _) = post(
        &pool,
        &owner,
        &format!("/environments/{e}/rotate"),
        rotate_body(rev, &[("rot-hist-owner", b"new-grant")], &[(s1, b"new-dk")]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = get(&pool, &owner, &format!("/environments/{e}/history")).await;
    assert!(body.contains(&b64(&[&b"new-dk"[..], &b"-hist"[..]].concat())));
    assert!(!body.contains(&b64(b"old-dk")));
}

#[tokio::test]
async fn rotate_personal_env_is_rejected() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (p, e, s1) = ("rot-pers-p", "rot-pers-e", "rot-pers-s1");
    let owner = fresh_session(&pool, "rot-pers-owner", "rot-pers-owner-s").await;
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
        set_body(0, s1, 1),
    )
    .await;

    // A personal environment has no org to re-grant within.
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/rotate"),
            rotate_body(1, &[("rot-pers-owner", b"k")], &[(s1, b"dk")]),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn rotate_rejects_a_grant_to_a_non_member() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e, s1) = ("rot-nm-o", "rot-nm-p", "rot-nm-e", "rot-nm-s1");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "rot-nm-owner", "rot-nm-owner-s").await;
    let rev = seed(&pool, &owner, o, p, e, "rot-nm-member", &[s1]).await;
    // A user who exists but was never added to the org.
    ensure_user(&pool, "rot-nm-stranger", "rot-nm-stranger-s").await;

    // The rotation is otherwise valid - own grant present, all secrets covered - but names a
    // non-member, so it is rejected rather than handing the env to someone outside the org.
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/rotate"),
            rotate_body(
                rev,
                &[("rot-nm-owner", b"new-grant"), ("rot-nm-stranger", b"k")],
                &[(s1, b"new-dk")],
            ),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn rotate_rejects_duplicate_grantees() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e, s1) = ("rot-dup-o", "rot-dup-p", "rot-dup-e", "rot-dup-s1");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "rot-dup-owner", "rot-dup-owner-s").await;
    let rev = seed(&pool, &owner, o, p, e, "rot-dup-member", &[s1]).await;

    // The same user listed twice would trip the environment_grants primary key mid-transaction; it
    // must fail as a clean 400, not a 500.
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/rotate"),
            rotate_body(
                rev,
                &[("rot-dup-owner", b"g1"), ("rot-dup-owner", b"g2")],
                &[(s1, b"new-dk")],
            ),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn assisted_removal_checks_deadline_and_generation_through_cancel_and_rotation() {
    use serde_json::{json, Value};

    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let (org, project, env) = ("deadline-o", "deadline-p", "deadline-e");
    let (owner_id, member_id, admin_id) = ("deadline-owner", "deadline-member", "deadline-admin");
    reset_orgs(&pool, &[org]).await;
    let owner = fresh_session(&pool, owner_id, owner_id).await;
    let member = fresh_session(&pool, member_id, member_id).await;
    let admin = fresh_session(&pool, admin_id, admin_id).await;
    let revision = seed(&pool, &owner, org, project, env, member_id, &[]).await;
    let root = format!("/environments/{env}");
    let list = format!("{root}/grant-deadlines");
    let update = format!("{list}/{member_id}");
    let rotate = format!("{root}/rotate");
    let end = "2000-01-01T00:00:00Z";
    let future = "2099-01-01T00:00:00Z";

    let (status, body) = get(&pool, &owner, &list).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let initial: Value = serde_json::from_str(&body).unwrap();
    let items = initial["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let initial_member = &items[0];
    assert_eq!(initial_member["user_id"], member_id);
    assert_eq!(initial_member["status"], "permanent");
    assert_eq!(initial_member["deadline_at"], Value::Null);
    assert_eq!(initial_member["deadline_revision"], Value::Null);
    let generation = initial_member["grant_generation"].as_i64().unwrap();
    let owner_generation = &items[1]["grant_generation"];

    let put = |token, generation, revision, deadline| {
        request(
            &pool,
            "PUT",
            &update,
            token,
            Some(
                json!({
                    "grant_generation": generation,
                    "deadline_revision": revision,
                    "deadline_at": deadline
                })
                .to_string(),
            ),
        )
    };
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/orgs/{org}/members"),
            member_body(admin_id, "admin")
        )
        .await
        .0,
        StatusCode::CREATED
    );
    for token in [&member, &admin] {
        assert_eq!(get(&pool, token, &list).await.0, StatusCode::FORBIDDEN);
        assert_eq!(
            put(token, generation, None, Some(end)).await.0,
            StatusCode::FORBIDDEN
        );
    }

    assert_eq!(
        put(&owner, generation, None, Some("9999-12-31T23:59:59-01:00"))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        put(&owner, generation, None, Some("0001-01-01T00:00:00+01:00"))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (status, body) = put(&owner, generation, None, Some(future)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let scheduled: Value = serde_json::from_str(&body).unwrap();
    let revision_before_race = scheduled["deadline_revision"].as_i64().unwrap();
    let (a, b) = tokio::join!(
        put(&owner, generation, Some(revision_before_race), Some(future)),
        put(&owner, generation, Some(revision_before_race), Some(future)),
    );
    let success = match (a.0, b.0) {
        (StatusCode::OK, StatusCode::PRECONDITION_FAILED) => a.1,
        (StatusCode::PRECONDITION_FAILED, StatusCode::OK) => b.1,
        _ => panic!("expected exactly one concurrent renewal to succeed: {a:?}, {b:?}"),
    };
    let scheduled: Value = serde_json::from_str(&success).unwrap();
    assert_eq!(scheduled["status"], "scheduled");
    let first = scheduled["deadline_revision"].as_i64().unwrap();

    let retained = [
        (owner_id, &b"new-owner"[..]),
        (member_id, &b"new-member"[..]),
    ];
    let (status, body) = post(
        &pool,
        &owner,
        &rotate,
        rotate_body(revision, &retained, &[]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let revision = revision + 1;
    let (_, body) = get(&pool, &owner, &list).await;
    let items: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(items["items"][0], scheduled);
    assert_eq!(&items["items"][1]["grant_generation"], owner_generation);

    let drop_member = |deadline_revision| {
        let mut body: Value =
            serde_json::from_str(&rotate_body(revision, &retained[..1], &[])).unwrap();
        body["deadline_revisions"] = json!([{
            "user_id": member_id,
            "grant_generation": generation,
            "deadline_revision": deadline_revision,
        }]);
        body.to_string()
    };
    assert_eq!(
        post(&pool, &owner, &rotate, drop_member(first)).await.0,
        StatusCode::PRECONDITION_FAILED
    );
    let (status, body) = put(&owner, generation, Some(first), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cancelled: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(cancelled["status"], "permanent");
    assert_eq!(cancelled["deadline_at"], Value::Null);
    let cancelled_revision = cancelled["deadline_revision"].as_i64().unwrap();
    assert!(cancelled_revision > first);
    assert_eq!(
        put(&owner, generation, None, Some(end)).await.0,
        StatusCode::PRECONDITION_FAILED
    );
    let (status, body) = put(&owner, generation, Some(cancelled_revision), Some(end)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let overdue: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(overdue["status"], "overdue");
    let latest = overdue["deadline_revision"].as_i64().unwrap();
    assert!(latest > cancelled_revision);
    assert_eq!(
        post(&pool, &owner, &rotate, drop_member(first)).await.0,
        StatusCode::PRECONDITION_FAILED
    );
    let mut empty_confirmation: Value =
        serde_json::from_str(&rotate_body(revision, &retained[..1], &[])).unwrap();
    empty_confirmation["deadline_revisions"] = json!([]);
    assert_eq!(
        post(&pool, &owner, &rotate, empty_confirmation.to_string())
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    // A grant added after preparation must survive the deadline rotation.
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("{root}/grants"),
            grant_body(admin_id, b"admin")
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        post(&pool, &owner, &rotate, drop_member(latest)).await.0,
        StatusCode::PRECONDITION_FAILED
    );
    let mut body: Value = serde_json::from_str(&drop_member(latest)).unwrap();
    body["grants"].as_array_mut().unwrap().push(json!({
        "user_id": admin_id,
        "enc_vault_key": b64(b"new-admin")
    }));
    let (status, body) = post(&pool, &owner, &rotate, body.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let confirmed: bool = sqlx::query_scalar(
        "SELECT removal_confirmed_at IS NOT NULL FROM assisted_grant_deadlines WHERE grant_generation = $1",
    )
    .bind(generation)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(confirmed);

    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("{root}/grants"),
            grant_body(member_id, b"reissued")
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, body) = get(&pool, &owner, &list).await;
    let items: Value = serde_json::from_str(&body).unwrap();
    let member_grant = &items["items"][1];
    assert_eq!(member_grant["user_id"], member_id);
    assert_eq!(member_grant["status"], "permanent");
    assert_eq!(member_grant["deadline_revision"], Value::Null);
    assert_ne!(member_grant["grant_generation"], generation);
    assert_eq!(
        put(&owner, generation, Some(latest), Some(future)).await.0,
        StatusCode::PRECONDITION_FAILED
    );

    let reissued = member_grant["grant_generation"].as_i64().unwrap();
    assert_eq!(
        put(&owner, reissued, None, Some(future)).await.0,
        StatusCode::OK
    );
    let (_, body) = get(&pool, &owner, &format!("{root}/secrets")).await;
    let snapshot: Value = serde_json::from_str(&body).unwrap();
    // Existing CLI member removal rotates without an assisted deadline revision.
    let (status, body) = post(
        &pool,
        &owner,
        &rotate,
        rotate_body(
            snapshot["revision"].as_i64().unwrap(),
            &[(owner_id, b"owner-final"), (admin_id, b"admin-final")],
            &[],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = request(
        &pool,
        "DELETE",
        &format!("/orgs/{org}/members/{member_id}"),
        &owner,
        None,
    )
    .await;
    assert!(status.is_success(), "{body}");
    let confirmed: bool = sqlx::query_scalar(
        "SELECT removal_confirmed_at IS NOT NULL FROM assisted_grant_deadlines WHERE grant_generation = $1",
    )
    .bind(reissued)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!confirmed);
}
