//! Environment vault-key grants + invite-by-email (M5 PR3b).
//!
//! A member with org access still cannot decrypt an environment until they are granted its vault
//! key; sharing is admin+/owner and org-scoped. Invites resolve an existing user by email and add
//! them as a member. DB-gated; ids/emails are test-scoped for parallel runs.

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

/// Insert a plain user (an invite/grant target that never acts), optionally with an email.
async fn ensure_user(pool: &PgPool, user_id: &str, subject: &str, email: Option<&str>) {
    sqlx::query(
        "INSERT INTO users (id, oauth_provider, oauth_subject, email) VALUES ($1, 'github', $2, $3) \
         ON CONFLICT (id) DO UPDATE SET email = EXCLUDED.email",
    )
    .bind(user_id)
    .bind(subject)
    .bind(email)
    .execute(pool)
    .await
    .expect("ensure user");
}

/// Set a user's public key to 32 bytes of `byte` (a stand-in for a real X25519 key).
async fn set_public_key(pool: &PgPool, user_id: &str, byte: u8) {
    sqlx::query("UPDATE users SET public_key = $2 WHERE id = $1")
        .bind(user_id)
        .bind(vec![byte; 32])
        .execute(pool)
        .await
        .expect("set public_key");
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

fn env_body(id: &str, vault_key: &[u8]) -> String {
    format!(
        r#"{{"id":"{id}","enc_name":"{}","enc_vault_key":"{}"}}"#,
        b64(b"env"),
        b64(vault_key),
    )
}

fn grant_body(user_id: &str, enc_vault_key: &[u8]) -> String {
    format!(
        r#"{{"user_id":"{user_id}","enc_vault_key":"{}"}}"#,
        b64(enc_vault_key)
    )
}

#[tokio::test]
async fn creator_has_a_grant_others_do_not_until_shared() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let (o, p, e) = ("gr-share-o", "gr-share-p", "gr-share-e");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "gr-share-owner", "gr-share-owner-s").await;
    let member = fresh_session(&pool, "gr-share-member", "gr-share-member-s").await;
    post(&pool, &owner, "/orgs", org_body(o)).await;
    post(
        &pool,
        &owner,
        &format!("/orgs/{o}/members"),
        member_body("gr-share-member", "member"),
    )
    .await;
    post(&pool, &owner, "/projects", org_project_body(p, o)).await;
    post(
        &pool,
        &owner,
        &format!("/projects/{p}/environments"),
        env_body(e, b"owner-grant"),
    )
    .await;

    let grant_uri = format!("/environments/{e}/grant");
    // The creator's grant was recorded at env creation.
    let (status, body) = get(&pool, &owner, &grant_uri).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(&b64(b"owner-grant")));

    // The member has access (PR3a) but no grant yet - cannot decrypt.
    assert_eq!(
        get(&pool, &member, &grant_uri).await.0,
        StatusCode::NOT_FOUND
    );

    // Owner shares the env with the member; now they have a grant.
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/grants"),
            grant_body("gr-share-member", b"member-grant")
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, body) = get(&pool, &member, &grant_uri).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(&b64(b"member-grant")));
}

#[tokio::test]
async fn only_admins_can_share() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("gr-adm-o", "gr-adm-p", "gr-adm-e");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "gr-adm-owner", "gr-adm-owner-s").await;
    let admin = fresh_session(&pool, "gr-adm-admin", "gr-adm-admin-s").await;
    let member = fresh_session(&pool, "gr-adm-member", "gr-adm-member-s").await;
    post(&pool, &owner, "/orgs", org_body(o)).await;
    post(
        &pool,
        &owner,
        &format!("/orgs/{o}/members"),
        member_body("gr-adm-admin", "admin"),
    )
    .await;
    post(
        &pool,
        &owner,
        &format!("/orgs/{o}/members"),
        member_body("gr-adm-member", "member"),
    )
    .await;
    post(&pool, &owner, "/projects", org_project_body(p, o)).await;
    post(
        &pool,
        &owner,
        &format!("/projects/{p}/environments"),
        env_body(e, b"k"),
    )
    .await;
    let grants_uri = format!("/environments/{e}/grants");

    // A plain member cannot share; an admin can.
    assert_eq!(
        post(
            &pool,
            &member,
            &grants_uri,
            grant_body("gr-adm-member", b"g")
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(
            &pool,
            &admin,
            &grants_uri,
            grant_body("gr-adm-member", b"g")
        )
        .await
        .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn cannot_grant_to_a_non_member() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (o, p, e) = ("gr-nonmem-o", "gr-nonmem-p", "gr-nonmem-e");
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "gr-nonmem-owner", "gr-nonmem-owner-s").await;
    post(&pool, &owner, "/orgs", org_body(o)).await;
    post(&pool, &owner, "/projects", org_project_body(p, o)).await;
    post(
        &pool,
        &owner,
        &format!("/projects/{p}/environments"),
        env_body(e, b"k"),
    )
    .await;

    // The target is not a member of the org: bad request, not a silent dead grant.
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/grants"),
            grant_body("gr-nonmem-stranger", b"g")
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn cannot_share_a_personal_environment() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (p, e) = ("gr-pers-p", "gr-pers-e");
    let owner = fresh_session(&pool, "gr-pers-owner", "gr-pers-owner-s").await;
    post(&pool, &owner, "/projects", project_body(p)).await;
    post(
        &pool,
        &owner,
        &format!("/projects/{p}/environments"),
        env_body(e, b"k"),
    )
    .await;

    // A personal environment has no org to share within.
    assert_eq!(
        post(
            &pool,
            &owner,
            &format!("/environments/{e}/grants"),
            grant_body("gr-pers-owner", b"g")
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn members_listing_exposes_public_keys() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let o = "gr-keys-o";
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "gr-keys-owner", "gr-keys-owner-s").await;
    ensure_user(&pool, "gr-keys-member", "gr-keys-member-s", None).await;
    set_public_key(&pool, "gr-keys-owner", 0xAA).await;
    set_public_key(&pool, "gr-keys-member", 0xBB).await;
    post(&pool, &owner, "/orgs", org_body(o)).await;
    post(
        &pool,
        &owner,
        &format!("/orgs/{o}/members"),
        member_body("gr-keys-member", "member"),
    )
    .await;

    let (status, body) = get(&pool, &owner, &format!("/orgs/{o}/members")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains(&b64(&[0xAAu8; 32])),
        "owner public key should be listed"
    );
    assert!(
        body.contains(&b64(&[0xBBu8; 32])),
        "member public key should be listed"
    );
}

#[tokio::test]
async fn invite_by_email_adds_member() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let o = "gr-inv-o";
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "gr-inv-owner", "gr-inv-owner-s").await;
    ensure_user(
        &pool,
        "gr-inv-target",
        "gr-inv-target-s",
        Some("gr-inv-target@example.test"),
    )
    .await;
    set_public_key(&pool, "gr-inv-target", 0xCC).await;
    post(&pool, &owner, "/orgs", org_body(o)).await;
    let invites_uri = format!("/orgs/{o}/invites");

    // Invite the existing user by email: added as a member, pubkey returned for immediate granting.
    let (status, body) = post(
        &pool,
        &owner,
        &invites_uri,
        r#"{"email":"gr-inv-target@example.test"}"#.into(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("gr-inv-target"));
    assert!(body.contains(&b64(&[0xCCu8; 32])));

    let (_, members) = get(&pool, &owner, &format!("/orgs/{o}/members")).await;
    assert!(members.contains("gr-inv-target"));

    // Re-inviting the same user conflicts; an unknown email is 404.
    assert_eq!(
        post(
            &pool,
            &owner,
            &invites_uri,
            r#"{"email":"gr-inv-target@example.test"}"#.into()
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        post(
            &pool,
            &owner,
            &invites_uri,
            r#"{"email":"nobody@example.test"}"#.into()
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn invite_requires_admin() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let o = "gr-invadm-o";
    reset_orgs(&pool, &[o]).await;
    let owner = fresh_session(&pool, "gr-invadm-owner", "gr-invadm-owner-s").await;
    let member = fresh_session(&pool, "gr-invadm-member", "gr-invadm-member-s").await;
    post(&pool, &owner, "/orgs", org_body(o)).await;
    post(
        &pool,
        &owner,
        &format!("/orgs/{o}/members"),
        member_body("gr-invadm-member", "member"),
    )
    .await;

    assert_eq!(
        post(
            &pool,
            &member,
            &format!("/orgs/{o}/invites"),
            r#"{"email":"whoever@example.test"}"#.into()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn grant_status_tracks_only_the_authenticated_current_member() {
    let Some(pool) = pool_or_skip().await else {
        eprintln!("skipping: DATABASE_URL not set");
        return;
    };
    let (org, project, env) = ("gr-status-o", "gr-status-p", "gr-status-e");
    let (owner_id, member_id) = ("gr-status-owner", "gr-status-member");
    reset_orgs(&pool, &[org]).await;
    let owner = fresh_session(&pool, owner_id, owner_id).await;
    let member = fresh_session(&pool, member_id, member_id).await;

    for (uri, body) in [
        ("/orgs".into(), org_body(org)),
        (
            format!("/orgs/{org}/members"),
            member_body(member_id, "member"),
        ),
        ("/projects".into(), org_project_body(project, org)),
        (
            format!("/projects/{project}/environments"),
            env_body(env, b"owner-key"),
        ),
        (
            format!("/environments/{env}/grants"),
            grant_body(member_id, b"member-key"),
        ),
    ] {
        let (status, body) = post(&pool, &owner, &uri, body).await;
        assert!(status.is_success(), "{uri}: {status} {body}");
    }

    let uri = format!("/environments/{env}/grant-status?user_id={owner_id}");
    let status_response = || async {
        app(pool.clone())
            .oneshot(
                Request::get(&uri)
                    .header("authorization", format!("Bearer {member}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    };
    let assert_status = |expected| async move {
        let response = status_response().await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let body: serde_json::Value = serde_json::from_str(&body_text(response).await).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "user_id": member_id,
                "org_id": org,
                "project_id": project,
                "environment_id": env,
                "grant_present": expected,
            }),
        );
    };
    assert_status(true).await;

    let policy = format!("/orgs/{org}/agent-policy");
    for (revision, enabled) in [(0, false), (1, true)] {
        let update = serde_json::json!({"revision": revision, "delegations_enabled": enabled});
        let (status, body) = request(&pool, "PUT", &policy, &owner, Some(update.to_string())).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        if !enabled {
            let response = status_response().await;
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert_eq!(get(&pool, &owner, &uri).await.0, StatusCode::FORBIDDEN);
            let grant = format!("/environments/{env}/grant");
            assert_eq!(get(&pool, &member, &grant).await.0, StatusCode::OK);
        }
    }
    assert_status(true).await;

    sqlx::query("DELETE FROM environment_grants WHERE env_id = $1 AND user_id = $2")
        .bind(env)
        .bind(member_id)
        .execute(&pool)
        .await
        .unwrap();
    // The owner's grant still exists, even with their ID supplied in the query string.
    assert_status(false).await;

    let (status, body) = post(
        &pool,
        &owner,
        &format!("/environments/{env}/grants"),
        grant_body(member_id, b"stale-member-key"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Leave the grant behind to verify that membership is independently required.
    sqlx::query("DELETE FROM organization_memberships WHERE org_id = $1 AND user_id = $2")
        .bind(org)
        .bind(member_id)
        .execute(&pool)
        .await
        .unwrap();
    let denied = status_response().await;
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);
    assert_eq!(denied.headers()["cache-control"], "no-store");

    let personal_project = "gr-status-personal";
    let personal_env = "gr-status-personal-env";
    for (uri, body) in [
        ("/projects".into(), project_body(personal_project)),
        (
            format!("/projects/{personal_project}/environments"),
            env_body(personal_env, b"personal-key"),
        ),
    ] {
        let (status, body) = post(&pool, &owner, &uri, body).await;
        assert!(status.is_success(), "{uri}: {status} {body}");
    }
    for env in ["gr-status-missing", personal_env] {
        assert_eq!(
            get(&pool, &owner, &format!("/environments/{env}/grant-status"))
                .await
                .0,
            StatusCode::NOT_FOUND,
        );
    }
    assert_eq!(
        get(&pool, "invalid", &uri).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn organisation_agent_policy_controls() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let org = "gr-policy-org";
    let second_org = "gr-policy-second";
    let owner_id = "gr-policy-owner";
    let admin_id = "gr-policy-admin";
    let member_id = "gr-policy-member";
    reset_orgs(&pool, &[org, second_org]).await;
    let owner = fresh_session(&pool, owner_id, "gr-policy-owner-s").await;
    let admin = fresh_session(&pool, admin_id, "gr-policy-admin-s").await;
    let member = fresh_session(&pool, member_id, "gr-policy-member-s").await;
    let outsider = fresh_session(&pool, "gr-policy-outsider", "gr-policy-outsider-s").await;
    for id in [org, second_org] {
        let (status, body) = post(&pool, &owner, "/orgs", org_body(id)).await;
        assert!(status.is_success(), "{id}: {status} {body}");
    }
    for (id, role) in [(admin_id, "admin"), (member_id, "member")] {
        let (status, body) = post(
            &pool,
            &owner,
            &format!("/orgs/{org}/members"),
            member_body(id, role),
        )
        .await;
        assert!(status.is_success(), "{id}: {status} {body}");
    }

    let uri = format!("/orgs/{org}/agent-policy");
    let policy = |delegations_enabled, revision: i64| serde_json::json!({ "delegations_enabled": delegations_enabled, "revision": revision });
    let assert_policy = |(status, body): (StatusCode, String), expected| {
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).expect("policy response"),
            expected
        );
    };
    assert_policy(get(&pool, &member, &uri).await, policy(true, 0));
    assert_eq!(get(&pool, &outsider, &uri).await.0, StatusCode::NOT_FOUND);

    let put =
        |token, body: serde_json::Value| request(&pool, "PUT", &uri, token, Some(body.to_string()));
    assert_eq!(
        put(&member, policy(false, 0)).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, body) = put(
        &owner,
        serde_json::json!({ "delegations_enabled": false, "revision": 0, "extra": true }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    assert_policy(put(&admin, policy(false, 0)).await, policy(false, 1));
    assert_eq!(put(&owner, policy(true, 0)).await.0, StatusCode::CONFLICT);
    assert_policy(get(&pool, &member, &uri).await, policy(false, 1));
    assert_policy(put(&owner, policy(true, 1)).await, policy(true, 2));
    assert_policy(get(&pool, &member, &uri).await, policy(true, 2));
    assert_policy(
        get(&pool, &owner, &format!("/orgs/{second_org}/agent-policy")).await,
        policy(true, 0),
    );

    let mut actors: Vec<String> = sqlx::query_scalar(
        "SELECT actor FROM audit_events WHERE org_id = $1 AND action = 'org.agent_policy_changed'",
    )
    .bind(org)
    .fetch_all(&pool)
    .await
    .expect("policy audit events");
    actors.sort();
    assert_eq!(actors, [admin_id, owner_id]);
}
