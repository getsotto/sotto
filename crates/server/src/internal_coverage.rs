//! Operator-issued Cloud coverage for internal test accounts.
//!
//! A grant gives one account Paid coverage for at most 90 days. Grants live beside the provider
//! projection and are merged into person eligibility when it is read, so they can only extend
//! coverage. They never enter the Stripe collector, billing records or provider authority.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::header::CACHE_CONTROL;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgRow;
use sqlx::{Postgres, Row, Transaction};

use crate::cloud_coverage::ConfirmedPaidInterval;
use crate::error::{Error, Result};
use crate::org_deletion_metrics::{bearer_token, token_matches};
use crate::state::AppState;

/// Longest single grant. Operators issue a new grant to extend a test account deliberately.
pub const MAX_GRANT_DAYS: i32 = 90;
/// Shared provenance for every internal fact; each grant keeps its own coverage identity.
const SOURCE_ID: &str = "internal-coverage-grant";
const MAX_LISTED_GRANTS: i64 = 100;
const GRANT_COLUMNS: &str = "grant_id, beneficiary_id, \
     floor(extract(epoch FROM starts_at))::bigint AS starts_at, \
     floor(extract(epoch FROM ends_at))::bigint AS ends_at, duration_days, reason, granted_by, \
     floor(extract(epoch FROM revoked_at))::bigint AS revoked_at, revoked_by, revoke_reason";

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/ops/cloud/internal-coverage-grants",
            get(list_grants).post(create_grant),
        )
        .route(
            "/ops/cloud/internal-coverage-grants/{grant_id}/revoke",
            post(revoke_grant),
        )
}

/// Paid intervals contributed by an account's grants. A revoked grant ends when it was revoked.
/// Every grant contributes at least one second, so a grant revoked in the second it began still
/// opens an export window and cannot restore an earlier expiry episode.
pub(crate) async fn paid_intervals<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    beneficiary_id: &str,
) -> sqlx::Result<Vec<ConfirmedPaidInterval>> {
    load_intervals(executor, beneficiary_id, "").await
}

/// Read and lock an account's grants in one statement, so a decision built from them uses only
/// rows that cannot be revoked until the caller's transaction ends.
pub(crate) async fn lock_paid_intervals<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    beneficiary_id: &str,
) -> sqlx::Result<Vec<ConfirmedPaidInterval>> {
    load_intervals(executor, beneficiary_id, " FOR SHARE").await
}

/// SQL expressions for a grant's whole-second paid interval. Eligibility and the email workers
/// build their checks from the same expressions, so they agree on when a grant counts. A revoked
/// grant ends when it was revoked, and every grant counts for at least one second. The prefix is
/// empty or a table alias ending in a dot.
pub(crate) fn interval_sql(prefix: &str) -> (String, String) {
    let starts_at = format!("floor(extract(epoch FROM {prefix}starts_at))");
    let paid_until = format!(
        "GREATEST(floor(extract(epoch FROM LEAST({prefix}ends_at, \
                COALESCE({prefix}revoked_at, {prefix}ends_at)))), {starts_at} + 1)"
    );
    (starts_at, paid_until)
}

async fn load_intervals<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    beneficiary_id: &str,
    row_lock: &str,
) -> sqlx::Result<Vec<ConfirmedPaidInterval>> {
    let (starts_at, paid_until) = interval_sql("");
    let rows = sqlx::query(&format!(
        "SELECT grant_id, ({starts_at})::bigint AS starts_at, ({paid_until})::bigint AS paid_until \
         FROM cloud_internal_coverage_grants WHERE beneficiary_id = $1 \
         ORDER BY cloud_internal_coverage_grants.starts_at, grant_id{row_lock}"
    ))
    .bind(beneficiary_id)
    .fetch_all(executor)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(ConfirmedPaidInterval {
                coverage_id: format!("internal:{}", row.try_get::<String, _>("grant_id")?),
                source_id: SOURCE_ID.into(),
                starts_at: row.try_get("starts_at")?,
                paid_until: row.try_get("paid_until")?,
                failed_renewal_id: None,
            })
        })
        .collect()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateGrantRequest {
    /// Caller-chosen identity so a retried request cannot issue a second grant.
    grant_id: String,
    beneficiary_id: String,
    duration_days: i32,
    reason: String,
    operator: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RevokeGrantRequest {
    reason: String,
    operator: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListGrantsQuery {
    /// Limit the list to one account. Required unless `active` is set.
    beneficiary_id: Option<String>,
    /// Only grants that are unrevoked and have not yet ended, for every account when
    /// `beneficiary_id` is omitted. Revoking what it returns shrinks the list, so an operator
    /// can reach every outstanding grant before disabling the credential.
    #[serde(default)]
    active: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct GrantView {
    grant_id: String,
    beneficiary_id: String,
    starts_at: i64,
    ends_at: i64,
    duration_days: i32,
    reason: String,
    granted_by: String,
    revoked_at: Option<i64>,
    revoked_by: Option<String>,
    revoke_reason: Option<String>,
}

async fn create_grant(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: std::result::Result<Json<CreateGrantRequest>, JsonRejection>,
) -> Result<Response> {
    require_operator(&state, &headers)?;
    let Json(request) = body.map_err(|_| Error::BadRequest("invalid coverage grant".into()))?;
    validate_grant_id(&request.grant_id)?;
    validate_beneficiary(&request.beneficiary_id)?;
    if !(1..=MAX_GRANT_DAYS).contains(&request.duration_days) {
        return Err(Error::BadRequest(format!(
            "duration_days must be between 1 and {MAX_GRANT_DAYS}"
        )));
    }
    validate_text(&request.reason, 500, "reason")?;
    validate_text(&request.operator, 80, "operator")?;

    let mut tx = state.pool.begin().await?;
    // Resolve an existing grant_id first, so every reuse returns the original grant or 409 even
    // when the new request names a different or deleted account.
    let (status, grant) = match load_grant(&mut tx, &request.grant_id).await? {
        Some(existing) => (StatusCode::OK, existing),
        None => insert_grant(&mut tx, &request).await?,
    };
    // A replay must describe the same grant. Its start time was fixed by the first call.
    if status == StatusCode::OK
        && (grant.beneficiary_id != request.beneficiary_id
            || grant.duration_days != request.duration_days
            || grant.reason != request.reason
            || grant.granted_by != request.operator)
    {
        return Err(Error::Conflict(
            "grant_id is already used for a different coverage grant".into(),
        ));
    }
    tx.commit().await?;
    no_store(status, Json(grant))
}

/// Insert a new grant, or return the row a concurrent request inserted under the same grant_id.
async fn insert_grant(
    tx: &mut Transaction<'_, Postgres>,
    request: &CreateGrantRequest,
) -> Result<(StatusCode, GrantView)> {
    // Take the notice lock before the account lock. Reconciliation holds the notice lock while it
    // waits on notice rows that retention holds, and retention waits for the account row, so the
    // reverse order here could close a lock cycle.
    lock_export_notices(tx, &request.beneficiary_id).await?;
    // Retention holds the account row FOR UPDATE through its final coverage check. Locking it
    // here means a new grant cannot appear between that check and a purge.
    let beneficiary: Option<String> =
        sqlx::query_scalar("SELECT id FROM users WHERE id = $1 FOR KEY SHARE")
            .bind(&request.beneficiary_id)
            .fetch_optional(&mut **tx)
            .await?;
    if beneficiary.is_none() {
        return Err(Error::NotFound("beneficiary account not found".into()));
    }
    // The grant starts when the beneficiary lock is held. now() is the transaction start and
    // would shorten the grant by however long retention made this request wait. Whole hours keep
    // the length independent of the session time zone.
    let inserted = sqlx::query(&format!(
        "INSERT INTO cloud_internal_coverage_grants \
             (grant_id, beneficiary_id, starts_at, ends_at, duration_days, reason, granted_by) \
         SELECT $1, $2, moment.at, moment.at + make_interval(hours => $3 * 24), $3, $4, $5 \
         FROM (SELECT clock_timestamp() AS at) AS moment \
         ON CONFLICT (grant_id) DO NOTHING RETURNING {GRANT_COLUMNS}"
    ))
    .bind(&request.grant_id)
    .bind(&request.beneficiary_id)
    .bind(request.duration_days)
    .bind(&request.reason)
    .bind(&request.operator)
    .fetch_optional(&mut **tx)
    .await?;
    match inserted {
        Some(row) => Ok((StatusCode::CREATED, grant_view(&row)?)),
        None => load_grant(tx, &request.grant_id)
            .await?
            .map(|existing| (StatusCode::OK, existing))
            .ok_or_else(|| Error::Conflict("coverage grant changed; retry".into())),
    }
}

async fn revoke_grant(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(grant_id): Path<String>,
    body: std::result::Result<Json<RevokeGrantRequest>, JsonRejection>,
) -> Result<Response> {
    require_operator(&state, &headers)?;
    let Json(request) = body.map_err(|_| Error::BadRequest("invalid revocation".into()))?;
    validate_grant_id(&grant_id)?;
    validate_text(&request.reason, 500, "reason")?;
    validate_text(&request.operator, 80, "operator")?;

    let mut tx = state.pool.begin().await?;
    // An Access owner write can hold this row FOR SHARE. Wait for it first, then record the
    // revocation time, so the export window cannot start before a write the grant allowed.
    let beneficiary_id = sqlx::query_scalar::<_, String>(
        "SELECT beneficiary_id FROM cloud_internal_coverage_grants WHERE grant_id = $1",
    )
    .bind(&grant_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(beneficiary_id) = beneficiary_id else {
        return Err(Error::NotFound("coverage grant not found".into()));
    };
    // The beneficiary never changes, so read it first, take the notice lock, and only then lock
    // the grant row. This keeps one lock order across create and revoke.
    lock_export_notices(&mut tx, &beneficiary_id).await?;
    sqlx::query(
        "SELECT grant_id FROM cloud_internal_coverage_grants WHERE grant_id = $1 FOR UPDATE",
    )
    .bind(&grant_id)
    .execute(&mut *tx)
    .await?;
    // Revoking an already revoked grant returns the original revocation unchanged.
    let revoked = sqlx::query(&format!(
        "UPDATE cloud_internal_coverage_grants \
         SET revoked_at = GREATEST(clock_timestamp(), starts_at), revoked_by = $2, \
             revoke_reason = $3 \
         WHERE grant_id = $1 AND revoked_at IS NULL RETURNING {GRANT_COLUMNS}"
    ))
    .bind(&grant_id)
    .bind(&request.operator)
    .bind(&request.reason)
    .fetch_optional(&mut *tx)
    .await?;
    let grant = match revoked {
        Some(row) => grant_view(&row)?,
        None => load_grant(&mut tx, &grant_id)
            .await?
            .ok_or_else(|| Error::NotFound("coverage grant not found".into()))?,
    };
    tx.commit().await?;
    no_store(StatusCode::OK, Json(grant))
}

async fn list_grants(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: std::result::Result<Query<ListGrantsQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Response> {
    require_operator(&state, &headers)?;
    let Query(query) = query.map_err(|_| Error::BadRequest("invalid grant list request".into()))?;
    match query.beneficiary_id.as_deref() {
        Some(beneficiary_id) => validate_beneficiary(beneficiary_id)?,
        None if query.active => {}
        None => {
            return Err(Error::BadRequest(
                "beneficiary_id is required unless active=true".into(),
            ))
        }
    }
    let rows = sqlx::query(&format!(
        "SELECT {GRANT_COLUMNS} FROM cloud_internal_coverage_grants \
         WHERE ($1::text IS NULL OR beneficiary_id = $1) \
           AND (NOT $2 OR (revoked_at IS NULL AND ends_at > clock_timestamp())) \
         ORDER BY (revoked_at IS NULL AND ends_at > clock_timestamp()) DESC, \
                  starts_at DESC, grant_id LIMIT $3"
    ))
    .bind(&query.beneficiary_id)
    .bind(query.active)
    .bind(MAX_LISTED_GRANTS + 1)
    .fetch_all(&state.pool)
    .await?;
    // Active grants come first, so an operator sees the grants that still matter. Anything beyond
    // the cap is flagged, and listing with active=true shrinks as grants are revoked.
    let truncated = rows.len() as i64 > MAX_LISTED_GRANTS;
    let grants = rows
        .iter()
        .take(MAX_LISTED_GRANTS as usize)
        .map(grant_view)
        .collect::<Result<Vec<_>>>()?;
    no_store(
        StatusCode::OK,
        Json(serde_json::json!({ "grants": grants, "truncated": truncated })),
    )
}

/// Take the lock that export notice reconciliation holds until it commits. A grant change then
/// waits for a reconciliation that already checked the old grants, and the next reconciliation
/// sees the change.
async fn lock_export_notices(tx: &mut Transaction<'_, Postgres>, user_id: &str) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(crate::notifications::export_notice_lock_key(user_id))
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn load_grant(
    tx: &mut Transaction<'_, Postgres>,
    grant_id: &str,
) -> Result<Option<GrantView>> {
    let row = sqlx::query(&format!(
        "SELECT {GRANT_COLUMNS} FROM cloud_internal_coverage_grants WHERE grant_id = $1"
    ))
    .bind(grant_id)
    .fetch_optional(&mut **tx)
    .await?;
    row.as_ref().map(grant_view).transpose()
}

fn grant_view(row: &PgRow) -> Result<GrantView> {
    Ok(GrantView {
        grant_id: row.try_get("grant_id")?,
        beneficiary_id: row.try_get("beneficiary_id")?,
        starts_at: row.try_get("starts_at")?,
        ends_at: row.try_get("ends_at")?,
        duration_days: row.try_get("duration_days")?,
        reason: row.try_get("reason")?,
        granted_by: row.try_get("granted_by")?,
        revoked_at: row.try_get("revoked_at")?,
        revoked_by: row.try_get("revoked_by")?,
        revoke_reason: row.try_get("revoke_reason")?,
    })
}

fn require_operator(state: &AppState, headers: &HeaderMap) -> Result<()> {
    let expected = state
        .internal_coverage_operator_token
        .as_deref()
        .ok_or_else(|| Error::NotConfigured("internal coverage grants are disabled".into()))?;
    let provided = bearer_token(headers).ok_or(Error::Unauthorized)?;
    if !token_matches(expected, provided) {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

fn validate_grant_id(grant_id: &str) -> Result<()> {
    let valid = (1..=128).contains(&grant_id.len())
        && grant_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid {
        return Err(Error::BadRequest(
            "grant_id must be 1 to 128 letters, digits, hyphens or underscores".into(),
        ));
    }
    Ok(())
}

fn validate_beneficiary(beneficiary_id: &str) -> Result<()> {
    validate_text(beneficiary_id, 128, "beneficiary_id")
}

fn validate_text(value: &str, max_len: usize, field: &str) -> Result<()> {
    if value.trim().is_empty() || value.len() > max_len || value.chars().any(char::is_control) {
        return Err(Error::BadRequest(format!("{field} is invalid")));
    }
    Ok(())
}

fn no_store(status: StatusCode, body: impl IntoResponse) -> Result<Response> {
    let mut response = (status, body).into_response();
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_ids_accept_only_bounded_url_safe_identifiers() {
        assert!(validate_grant_id("pilot-requester_2026-12-11").is_ok());
        assert!(validate_grant_id("").is_err());
        assert!(validate_grant_id("has space").is_err());
        assert!(validate_grant_id("../escape").is_err());
        assert!(validate_grant_id(&"a".repeat(129)).is_err());
    }

    #[test]
    fn free_text_rejects_blank_oversized_and_control_characters() {
        assert!(validate_text("Access pilot walkthrough", 500, "reason").is_ok());
        assert!(validate_text("   ", 500, "reason").is_err());
        assert!(validate_text(&"x".repeat(81), 80, "operator").is_err());
        assert!(validate_text("line\nbreak", 500, "reason").is_err());
    }
}
