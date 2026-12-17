//! Operator-issued internal coverage grants through the real router and a disposable local
//! Postgres. Gated by `SOTTO_RUN_DB_TESTS=1` like the other database tests.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use sotto_server::auth::session;
use sotto_server::cloud_coverage::ConfirmedPaidInterval;
use sotto_server::cloud_coverage_store::{publish, CoverageProjection, UnavailableReason};
use sotto_server::config::{DeploymentMode, DEFAULT_ORGANISATION_DELETION_RETENTION_DAYS};
use sotto_server::db;
use sotto_server::person_eligibility::{load_view_for_policy_write, EligibilityState};
use sotto_server::state::AppState;
use sqlx::postgres::PgConnectOptions;
use sqlx::PgPool;
use std::str::FromStr;
use std::time::Duration;
use tower::ServiceExt;

const OPERATOR_TOKEN: &str = "internal-coverage-operator-token-for-tests";

async fn pool_or_skip() -> Option<PgPool> {
    if std::env::var("SOTTO_RUN_DB_TESTS").as_deref() != Ok("1") {
        eprintln!("skipping: SOTTO_RUN_DB_TESTS=1 not set");
        return None;
    }
    let database_url =
        std::env::var("DATABASE_URL").expect("DATABASE_URL for opted-in database tests");
    let options = PgConnectOptions::from_str(&database_url).expect("parse DATABASE_URL");
    assert!(
        matches!(options.get_host(), "localhost" | "127.0.0.1" | "::1"),
        "refusing to run destructive DB tests against non-local host: {}",
        options.get_host()
    );
    let pool = db::connect(&database_url).await.expect("connect");
    db::migrate(&pool).await.expect("migrate");
    Some(pool)
}

fn app(pool: PgPool, operator_token: Option<&str>) -> axum::Router {
    sotto_server::app(app_state(pool, operator_token))
}

fn app_state(pool: PgPool, operator_token: Option<&str>) -> AppState {
    AppState {
        pool,
        deployment_mode: DeploymentMode::Cloud,
        oauth: None,
        oauth_config: None,
        billing: None,
        telemetry_ingest: false,
        contact_verification: None,
        cloud_notice_dispatch_enabled: false,
        resend_webhook_secret: None,
        organisation_deletion_enabled: false,
        organisation_deletion_retention_days: DEFAULT_ORGANISATION_DELETION_RETENTION_DAYS,
        organisation_deletion_metrics_token: None,
        cloud_operations_metrics_token: None,
        cloud_coverage_repair_token: None,
        internal_coverage_operator_token: operator_token.map(str::to_owned),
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
    }
}

async fn send(
    router: axum::Router,
    method: &str,
    uri: &str,
    bearer: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(bearer) = bearer {
        request = request.header("authorization", format!("Bearer {bearer}"));
    }
    let body = match body {
        Some(body) => {
            request = request.header("content-type", "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    let response = router
        .oneshot(request.body(body).expect("request"))
        .await
        .expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn create_user(pool: &PgPool, label: &str) -> (String, String) {
    let user_id = format!("{label}-{}", uuid::Uuid::new_v4());
    sqlx::query("INSERT INTO users (id, oauth_provider, oauth_subject) VALUES ($1, 'github', $1)")
        .bind(&user_id)
        .execute(pool)
        .await
        .expect("insert user");
    let token = session::issue(pool, &user_id).await.expect("issue session");
    (user_id, token)
}

async fn eligibility(pool: &PgPool, session_token: &str) -> Value {
    let (status, view) = send(
        app(pool.clone(), None),
        "GET",
        "/account/eligibility",
        Some(session_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "eligibility response: {view}");
    view
}

async fn grant(pool: &PgPool, grant_id: &str, user_id: &str, days: i32) -> (StatusCode, Value) {
    send(
        app(pool.clone(), Some(OPERATOR_TOKEN)),
        "POST",
        "/ops/cloud/internal-coverage-grants",
        Some(OPERATOR_TOKEN),
        Some(json!({
            "grant_id": grant_id,
            "beneficiary_id": user_id,
            "duration_days": days,
            "reason": "Access pilot walkthrough",
            "operator": "release owner",
        })),
    )
    .await
}

async fn revoke(pool: &PgPool, grant_id: &str, reason: &str) -> (StatusCode, Value) {
    send(
        app(pool.clone(), Some(OPERATOR_TOKEN)),
        "POST",
        &format!("/ops/cloud/internal-coverage-grants/{grant_id}/revoke"),
        Some(OPERATOR_TOKEN),
        Some(json!({ "reason": reason, "operator": "release owner" })),
    )
    .await
}

// A restored database has no knowledge of revocations made after its snapshot.
// Use a transaction-local copy so the recovery check sees only this test's inventory.
async fn restored_grant(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, user_id: &str, days: i32) {
    sqlx::raw_sql(
        "CREATE TEMP TABLE cloud_internal_coverage_grants
             (LIKE public.cloud_internal_coverage_grants INCLUDING ALL) ON COMMIT DROP;
         CREATE TEMP TABLE internal_coverage_receipts (receipt jsonb NOT NULL) ON COMMIT DROP;",
    )
    .execute(&mut **tx)
    .await
    .unwrap();
    // Revoked 35 days ago. The real export window ended five days ago.
    sqlx::query(
        "INSERT INTO cloud_internal_coverage_grants
             (grant_id, beneficiary_id, starts_at, ends_at, duration_days, reason, granted_by)
         SELECT 'restored', $1, at, at + make_interval(hours => $2 * 24), $2, 'pilot', 'owner'
         FROM (SELECT now() - interval '60 days' AS at) AS original",
    )
    .bind(user_id)
    .bind(days)
    .execute(&mut **tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO internal_coverage_receipts
         SELECT jsonb_build_object(
            'grant_id', grant_id, 'beneficiary_id', beneficiary_id,
            'starts_at', floor(extract(epoch FROM starts_at))::bigint,
            'ends_at', floor(extract(epoch FROM ends_at))::bigint,
            'duration_days', duration_days, 'reason', reason, 'granted_by', granted_by,
            'revoked_at', floor(extract(epoch FROM now() - interval '35 days'))::bigint,
            'revoked_by', 'owner', 'revoke_reason', 'finished')
         FROM cloud_internal_coverage_grants",
    )
    .execute(&mut **tx)
    .await
    .unwrap();
}

const RECONCILE: &str = include_str!("../../../scripts/reconcile-internal-coverage.sql");

#[tokio::test]
async fn restore_preserves_the_original_export_cutoff_before_and_after_grant_expiry() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, _) = create_user(&pool, "restored-coverage").await;
    let state = app_state(pool.clone(), None);
    for (days, stale) in [
        (45, EligibilityState::ExportOnly),
        (90, EligibilityState::Paid),
    ] {
        let mut tx = pool.begin().await.unwrap();
        restored_grant(&mut tx, &user_id, days).await;
        let before = load_view_for_policy_write(&state, &mut tx, &user_id)
            .await
            .unwrap();
        assert_eq!(before.state, stale);
        for _ in 0..2 {
            sqlx::raw_sql(RECONCILE).execute(&mut *tx).await.unwrap();
            let after = load_view_for_policy_write(&state, &mut tx, &user_id)
                .await
                .unwrap();
            assert_eq!(
                after.state,
                EligibilityState::Expired,
                "grant length {days}"
            );
        }
        tx.rollback().await.unwrap();
    }
}

#[tokio::test]
async fn restore_accepts_real_creation_and_revocation_receipts_without_extending_coverage() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, _) = create_user(&pool, "restore-receipts").await;
    let grant_id = format!("grant-{}", uuid::Uuid::new_v4());
    let (status, issued) = grant(&pool, &grant_id, &user_id, 30).await;
    assert_eq!(status, StatusCode::CREATED);
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql(
        "CREATE TEMP TABLE internal_coverage_receipts (receipt jsonb NOT NULL) ON COMMIT DROP;
         CREATE TEMP TABLE cloud_internal_coverage_grants ON COMMIT DROP AS
         SELECT * FROM public.cloud_internal_coverage_grants WHERE false;",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO cloud_internal_coverage_grants SELECT * FROM public.cloud_internal_coverage_grants WHERE grant_id = $1")
        .bind(&grant_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let (status, revoked) = revoke(&pool, &grant_id, "finished").await;
    assert_eq!(status, StatusCode::OK);
    for receipt in [issued, revoked] {
        sqlx::query("TRUNCATE internal_coverage_receipts")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO internal_coverage_receipts VALUES ($1)")
            .bind(&receipt)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::raw_sql(RECONCILE).execute(&mut *tx).await.unwrap();
        let recovered: Option<i64> = sqlx::query_scalar(
            "SELECT floor(extract(epoch FROM revoked_at))::bigint FROM cloud_internal_coverage_grants",
        ).fetch_one(&mut *tx).await.unwrap();
        assert_eq!(recovered, receipt["revoked_at"].as_i64());
    }
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn restore_rejects_incomplete_or_conflicting_grant_receipts() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    for damage in [
        "DELETE FROM internal_coverage_receipts",
        "DELETE FROM cloud_internal_coverage_grants",
        "INSERT INTO internal_coverage_receipts SELECT * FROM internal_coverage_receipts",
        "UPDATE internal_coverage_receipts SET receipt = receipt - 'revoked_at'",
        "UPDATE internal_coverage_receipts SET receipt = receipt || '{\"beneficiary_id\":\"other\"}'",
        "UPDATE cloud_internal_coverage_grants SET revoked_at = now(), revoked_by = 'owner', revoke_reason = 'different'",
    ] {
        let mut tx = pool.begin().await.unwrap();
        restored_grant(&mut tx, "historical", 45).await;
        sqlx::query(damage).execute(&mut *tx).await.unwrap();
        let err = sqlx::raw_sql(RECONCILE).execute(&mut *tx).await.expect_err(damage);
        assert!(err.to_string().contains("coverage receipt"), "{err}");
        tx.rollback().await.unwrap();
    }
}

#[tokio::test]
async fn grant_routes_require_their_own_configured_token() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let uri = "/ops/cloud/internal-coverage-grants?beneficiary_id=anyone";
    let (unmounted, _) = send(
        app(pool.clone(), None),
        "GET",
        uri,
        Some(OPERATOR_TOKEN),
        None,
    )
    .await;
    assert_eq!(unmounted, StatusCode::NOT_FOUND);
    let configured = app(pool.clone(), Some(OPERATOR_TOKEN));
    let (missing, _) = send(configured.clone(), "GET", uri, None, None).await;
    assert_eq!(missing, StatusCode::UNAUTHORIZED);
    let (wrong, _) = send(
        configured.clone(),
        "GET",
        uri,
        Some("not-the-operator-token"),
        None,
    )
    .await;
    assert_eq!(wrong, StatusCode::UNAUTHORIZED);
    let (allowed, body) = send(configured, "GET", uri, Some(OPERATOR_TOKEN), None).await;
    assert_eq!(allowed, StatusCode::OK);
    assert_eq!(body["grants"], json!([]));
}

#[tokio::test]
async fn a_grant_makes_a_free_account_paid_and_revocation_starts_its_export_window() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, session_token) = create_user(&pool, "internal-grant").await;
    assert_eq!(eligibility(&pool, &session_token).await["state"], "free");

    let grant_id = format!("grant-{}", uuid::Uuid::new_v4());
    let (created, first) = grant(&pool, &grant_id, &user_id, 30).await;
    assert_eq!(created, StatusCode::CREATED, "{first}");
    assert_eq!(
        first["ends_at"].as_i64().unwrap() - first["starts_at"].as_i64().unwrap(),
        30 * 86_400
    );

    let paid = eligibility(&pool, &session_token).await;
    assert_eq!(paid["state"], "paid");
    assert_eq!(paid["paid_through_epoch"], first["ends_at"]);
    assert_eq!(paid["payer"], Value::Null);

    // A retried request returns the original grant, including its fixed start time.
    let (replayed, replay) = grant(&pool, &grant_id, &user_id, 30).await;
    assert_eq!(replayed, StatusCode::OK);
    assert_eq!(replay, first);
    let (conflict, _) = grant(&pool, &grant_id, &user_id, 31).await;
    assert_eq!(conflict, StatusCode::CONFLICT);
    // Reusing the grant_id for an unknown account is still a conflict with the original grant.
    let (reused, _) = grant(&pool, &grant_id, "no-such-user", 30).await;
    assert_eq!(reused, StatusCode::CONFLICT);

    let (revoked_status, revoked) = revoke(&pool, &grant_id, "walkthrough finished").await;
    assert_eq!(revoked_status, StatusCode::OK);
    assert!(revoked["revoked_at"].as_i64().is_some());
    let (again_status, again) = revoke(&pool, &grant_id, "second attempt").await;
    assert_eq!(again_status, StatusCode::OK);
    assert_eq!(
        again, revoked,
        "a repeated revocation keeps the original record"
    );

    // Even a grant revoked within a second of starting leaves the account in its export window
    // once its minimum one second of paid time has passed.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    assert_eq!(
        eligibility(&pool, &session_token).await["state"],
        "export_only"
    );
}

#[tokio::test]
async fn grants_reject_unknown_accounts_and_out_of_range_durations() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (unknown, _) = grant(
        &pool,
        &format!("grant-{}", uuid::Uuid::new_v4()),
        "no-such-user",
        30,
    )
    .await;
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    let (user_id, _) = create_user(&pool, "internal-grant-range").await;
    for days in [0, 91] {
        let (status, _) = grant(
            &pool,
            &format!("grant-{}", uuid::Uuid::new_v4()),
            &user_id,
            days,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "duration {days}");
    }
}

#[tokio::test]
async fn a_grant_extends_lapsed_provider_coverage() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, session_token) = create_user(&pool, "internal-grant-lapsed").await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let mut tx = pool.begin().await.unwrap();
    publish(
        &mut tx,
        &user_id,
        None,
        "lapsed-provider-coverage",
        "test evidence",
        &CoverageProjection::Complete {
            paid_intervals: vec![ConfirmedPaidInterval {
                coverage_id: "provider-interval".into(),
                source_id: "provider-source".into(),
                starts_at: now - 90 * 86_400,
                paid_until: now - 60 * 86_400,
                failed_renewal_id: None,
            }],
        },
    )
    .await
    .expect("publish lapsed provider coverage");
    tx.commit().await.unwrap();
    assert_eq!(eligibility(&pool, &session_token).await["state"], "expired");

    let (created, _) = grant(
        &pool,
        &format!("grant-{}", uuid::Uuid::new_v4()),
        &user_id,
        7,
    )
    .await;
    assert_eq!(created, StatusCode::CREATED);
    assert_eq!(eligibility(&pool, &session_token).await["state"], "paid");
}

#[tokio::test]
async fn unavailable_provider_coverage_is_not_overridden_by_a_grant() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, session_token) = create_user(&pool, "internal-grant-unavailable").await;
    let mut tx = pool.begin().await.unwrap();
    publish(
        &mut tx,
        &user_id,
        None,
        "unavailable-provider-coverage",
        "test evidence",
        &CoverageProjection::Unavailable {
            reason: UnavailableReason::NeedsReconciliation,
        },
    )
    .await
    .expect("publish unavailable provider coverage");
    tx.commit().await.unwrap();

    let (created, _) = grant(
        &pool,
        &format!("grant-{}", uuid::Uuid::new_v4()),
        &user_id,
        30,
    )
    .await;
    assert_eq!(created, StatusCode::CREATED);
    assert_eq!(
        eligibility(&pool, &session_token).await["state"],
        "unavailable"
    );
}

#[tokio::test]
async fn revocation_waits_for_an_owner_write_the_grant_allowed() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, _) = create_user(&pool, "internal-grant-policy-write").await;
    let grant_id = format!("grant-{}", uuid::Uuid::new_v4());
    let (created, _) = grant(&pool, &grant_id, &user_id, 30).await;
    assert_eq!(created, StatusCode::CREATED);

    let state = app_state(pool.clone(), None);
    let mut owner_write = pool.begin().await.unwrap();
    let view = load_view_for_policy_write(&state, &mut owner_write, &user_id)
        .await
        .expect("load the owner write decision");
    assert_eq!(view.state, EligibilityState::Paid);
    let holder_pid = backend_pid(&mut owner_write).await;

    let revoke_pool = pool.clone();
    let revoke_grant_id = grant_id.clone();
    let revocation = tokio::spawn(async move {
        revoke(&revoke_pool, &revoke_grant_id, "walkthrough finished").await
    });
    wait_until_blocked_by(&pool, holder_pid).await;
    assert!(
        !revocation.is_finished(),
        "revocation must wait for the owner write that the grant allowed"
    );
    owner_write.commit().await.unwrap();
    let (status, revoked) = revocation.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    assert!(revoked["revoked_at"].as_i64().is_some());
}

#[tokio::test]
async fn a_grant_revoked_in_the_second_it_began_still_opens_an_export_window() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, session_token) = create_user(&pool, "internal-grant-instant").await;
    sqlx::query(
        "INSERT INTO cloud_internal_coverage_grants \
         (grant_id, beneficiary_id, starts_at, ends_at, duration_days, reason, granted_by, \
          revoked_at, revoked_by, revoke_reason) \
         SELECT $1, $2, instant, instant + make_interval(hours => 720), 30, 'test', 'test', \
                instant, 'test', 'issued by mistake' \
         FROM (SELECT date_trunc('second', now()) - interval '2 seconds' AS instant) AS boundary",
    )
    .bind(format!("grant-{}", uuid::Uuid::new_v4()))
    .bind(&user_id)
    .execute(&pool)
    .await
    .expect("insert a grant revoked as it began");
    assert_eq!(
        eligibility(&pool, &session_token).await["state"],
        "export_only"
    );
}

#[tokio::test]
async fn a_deleted_account_keeps_its_grant_id_reserved() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (deleted_user, _) = create_user(&pool, "internal-grant-deleted").await;
    let (other_user, _) = create_user(&pool, "internal-grant-successor").await;
    let grant_id = format!("grant-{}", uuid::Uuid::new_v4());
    let (created, _) = grant(&pool, &grant_id, &deleted_user, 30).await;
    assert_eq!(created, StatusCode::CREATED);
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(&deleted_user)
        .execute(&pool)
        .await
        .expect("remove sessions");
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(&deleted_user)
        .execute(&pool)
        .await
        .expect("delete account");

    let (reused, _) = grant(&pool, &grant_id, &other_user, 30).await;
    assert_eq!(reused, StatusCode::CONFLICT);
}

async fn database_epoch(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(pool)
        .await
        .expect("read database time")
}

async fn backend_pid(connection: &mut sqlx::PgConnection) -> i32 {
    sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(connection)
        .await
        .expect("read backend pid")
}

/// Wait until PostgreSQL reports a session blocked by the holder, so a race test knows the
/// request really reached the lock before the holder releases it. A pending task would not show
/// that. The extra second makes the timestamp tests tell a lock-time clock from a start-time one.
async fn wait_until_blocked_by(pool: &PgPool, holder_pid: i32) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let blocked: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid))",
        )
        .bind(holder_pid)
        .fetch_one(pool)
        .await
        .expect("inspect lock waits");
        if blocked > 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no session ever waited for the lock"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    tokio::time::sleep(Duration::from_millis(1_100)).await;
}

#[tokio::test]
async fn a_grant_starts_when_it_gets_the_account_lock_not_when_it_was_requested() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, _) = create_user(&pool, "internal-grant-start-lock").await;
    let mut retention = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
        .bind(&user_id)
        .fetch_one(&mut *retention)
        .await
        .expect("hold the account row as retention does");
    let holder_pid = backend_pid(&mut retention).await;
    let request_pool = pool.clone();
    let request_user = user_id.clone();
    let creation = tokio::spawn(async move {
        grant(
            &request_pool,
            &format!("grant-{}", uuid::Uuid::new_v4()),
            &request_user,
            30,
        )
        .await
    });
    wait_until_blocked_by(&pool, holder_pid).await;
    assert!(
        !creation.is_finished(),
        "creation must wait for the account lock"
    );
    let released_at = database_epoch(&pool).await;
    retention.commit().await.unwrap();
    let (status, created) = creation.await.unwrap();
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert!(
        created["starts_at"].as_i64().unwrap() >= released_at,
        "the grant must start after the lock was released: {created}"
    );
}

#[tokio::test]
async fn a_revocation_is_recorded_after_it_gets_the_grant_lock() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, _) = create_user(&pool, "internal-grant-revoke-lock").await;
    let grant_id = format!("grant-{}", uuid::Uuid::new_v4());
    let (created, _) = grant(&pool, &grant_id, &user_id, 30).await;
    assert_eq!(created, StatusCode::CREATED);
    let mut owner_write = pool.begin().await.unwrap();
    sqlx::query(
        "SELECT grant_id FROM cloud_internal_coverage_grants WHERE grant_id = $1 FOR SHARE",
    )
    .bind(&grant_id)
    .fetch_one(&mut *owner_write)
    .await
    .expect("hold the grant as an owner write does");
    let holder_pid = backend_pid(&mut owner_write).await;
    let revoke_pool = pool.clone();
    let revoke_id = grant_id.clone();
    let revocation =
        tokio::spawn(async move { revoke(&revoke_pool, &revoke_id, "finished").await });
    wait_until_blocked_by(&pool, holder_pid).await;
    assert!(
        !revocation.is_finished(),
        "revocation must wait for the owner write"
    );
    let released_at = database_epoch(&pool).await;
    owner_write.commit().await.unwrap();
    let (status, revoked) = revocation.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    assert!(
        revoked["revoked_at"].as_i64().unwrap() >= released_at,
        "the revocation must be recorded after the write committed: {revoked}"
    );
}

#[tokio::test]
async fn listing_shows_unrevoked_grants_first_and_flags_truncation() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, _) = create_user(&pool, "internal-grant-list").await;
    sqlx::query(
        "INSERT INTO cloud_internal_coverage_grants \
         (grant_id, beneficiary_id, starts_at, ends_at, duration_days, reason, granted_by, \
          revoked_at, revoked_by, revoke_reason) \
         SELECT 'revoked-' || $1 || '-' || n, $1, at, at + make_interval(hours => 24), 1, 'r', 'o', \
                at + interval '1 second', 'o', 'r' \
         FROM (SELECT n, now() - make_interval(hours => n) AS at \
               FROM generate_series(1, 101) AS n) AS spread",
    )
    .bind(&user_id)
    .execute(&pool)
    .await
    .expect("insert revoked grants");
    let active_id = format!("grant-{}", uuid::Uuid::new_v4());
    sqlx::query(
        "INSERT INTO cloud_internal_coverage_grants \
         (grant_id, beneficiary_id, starts_at, ends_at, duration_days, reason, granted_by) \
         SELECT $1, $2, at, at + make_interval(hours => 24), 1, 'r', 'o' \
         FROM (SELECT now() - interval '20 hours' AS at) AS recent",
    )
    .bind(&active_id)
    .bind(&user_id)
    .execute(&pool)
    .await
    .expect("insert an active grant");
    let (status, body) = send(
        app(pool.clone(), Some(OPERATOR_TOKEN)),
        "GET",
        &format!("/ops/cloud/internal-coverage-grants?beneficiary_id={user_id}"),
        Some(OPERATOR_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["grants"][0]["grant_id"], active_id);
    assert_eq!(body["grants"].as_array().unwrap().len(), 100);
    assert_eq!(body["truncated"], true);

    // Revoked grants are hidden when only active ones are wanted, and the cap no longer applies.
    let (status, active) = send(
        app(pool.clone(), Some(OPERATOR_TOKEN)),
        "GET",
        &format!("/ops/cloud/internal-coverage-grants?beneficiary_id={user_id}&active=true"),
        Some(OPERATOR_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(active["grants"].as_array().unwrap().len(), 1);
    assert_eq!(active["truncated"], false);
    // Without a beneficiary it lists active grants for every account.
    let (status, everyone) = send(
        app(pool.clone(), Some(OPERATOR_TOKEN)),
        "GET",
        "/ops/cloud/internal-coverage-grants?active=true",
        Some(OPERATOR_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(everyone["grants"]
        .as_array()
        .unwrap()
        .iter()
        .all(|grant| grant["revoked_at"].is_null()));
    let (status, _) = send(
        app(pool.clone(), Some(OPERATOR_TOKEN)),
        "GET",
        "/ops/cloud/internal-coverage-grants",
        Some(OPERATOR_TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn grant_length_does_not_depend_on_the_session_time_zone() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, _) = create_user(&pool, "internal-grant-zone").await;
    let mut tx = pool.begin().await.unwrap();
    // A grant that spans the autumn clock change in New York, written from a UTC session.
    sqlx::query("SET LOCAL TIME ZONE 'UTC'")
        .execute(&mut *tx)
        .await
        .unwrap();
    let grant_id = format!("grant-{}", uuid::Uuid::new_v4());
    sqlx::query(
        "INSERT INTO cloud_internal_coverage_grants \
         (grant_id, beneficiary_id, starts_at, ends_at, duration_days, reason, granted_by) \
         VALUES ($1, $2, '2026-10-20 12:00+00', '2026-10-20 12:00+00'::timestamptz \
                 + make_interval(hours => 720), 30, 'r', 'o')",
    )
    .bind(&grant_id)
    .bind(&user_id)
    .execute(&mut *tx)
    .await
    .expect("insert a grant from a UTC session");
    sqlx::query("SET LOCAL TIME ZONE 'America/New_York'")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE cloud_internal_coverage_grants \
         SET revoked_at = '2026-10-25 12:00+00', revoked_by = 'o', revoke_reason = 'r' \
         WHERE grant_id = $1",
    )
    .bind(&grant_id)
    .execute(&mut *tx)
    .await
    .expect("revoke from a New York session");
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn grant_changes_wait_for_a_running_notice_reconciliation() {
    let Some(pool) = pool_or_skip().await else {
        return;
    };
    let (user_id, _) = create_user(&pool, "internal-grant-notice-lock").await;
    let mut reconciliation = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("cloud-export-notice:{user_id}"))
        .execute(&mut *reconciliation)
        .await
        .expect("hold the reconciliation lock");
    let holder_pid = backend_pid(&mut reconciliation).await;
    let request_pool = pool.clone();
    let request_user = user_id.clone();
    let creation = tokio::spawn(async move {
        grant(
            &request_pool,
            &format!("grant-{}", uuid::Uuid::new_v4()),
            &request_user,
            30,
        )
        .await
    });
    wait_until_blocked_by(&pool, holder_pid).await;
    assert!(
        !creation.is_finished(),
        "a new grant must wait for a reconciliation that checked the old grants"
    );
    // While it waits it must not hold the account row. Retention waits for that row while
    // reconciliation waits on retention, so holding it here could close a lock cycle.
    let mut retention = pool.begin().await.unwrap();
    sqlx::query("SET LOCAL lock_timeout = '500ms'")
        .execute(&mut *retention)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
        .bind(&user_id)
        .fetch_one(&mut *retention)
        .await
        .expect("a waiting grant creation must not hold the account row");
    retention.rollback().await.unwrap();
    reconciliation.commit().await.unwrap();
    let (status, _) = creation.await.unwrap();
    assert_eq!(status, StatusCode::CREATED);
}
