//! Owner-consented inventory of grant metadata for a single environment.

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{middleware, Extension, Json, Router};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::access_connections::{require_same_origin, Issuer};
use crate::access_issuer::AccessIssuer;
use crate::auth::AuthUser;
use crate::cloud_action_policy::{decide, ActionClass, ShadowDecision};
use crate::error::{Error, Result};
use crate::org::{self, Role};
use crate::person_eligibility::{self, EligibilityState};
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/orgs/{org_id}/environments/{env_id}/grant-inventory",
            get(page).put(enable).delete(revoke),
        )
        .layer(middleware::map_response(async |mut response: Response| {
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }))
}

async fn require_environment(db: &mut PgConnection, org_id: &str, env_id: &str) -> Result<()> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM environments e JOIN projects p ON p.id = e.project_id
                        WHERE p.org_id = $1 AND e.id = $2)",
    )
    .bind(org_id)
    .bind(env_id)
    .fetch_one(db)
    .await?;
    if !exists {
        return Err(Error::NotFound("environment not found".into()));
    }
    Ok(())
}

async fn active_attempt(
    db: &mut PgConnection,
    issuer: &AccessIssuer,
    org_id: &str,
) -> Result<Option<String>> {
    if issuer.pilot_admission(org_id) != Some(true) {
        return Err(Error::Forbidden(
            "organisation is outside the Cloud Access pilot".into(),
        ));
    }
    Ok(sqlx::query_scalar(
        "SELECT c.active_attempt_id FROM access_org_connections c
         JOIN organizations o ON o.id = c.org_id
         WHERE c.org_id = $1 AND c.registration = $2 AND c.active_attempt_id IS NOT NULL
           AND c.credential_hash IS NOT NULL AND o.lifecycle_state = 'active'",
    )
    .bind(org_id)
    .bind(issuer.connection_registration())
    .fetch_optional(db)
    .await?)
}

fn require_coverage(state: EligibilityState) -> Result<()> {
    if state == EligibilityState::Unavailable {
        return Err(Error::NotConfigured(
            "Cloud eligibility is unavailable".into(),
        ));
    }
    if decide(ActionClass::AccessCatalogueManage, state) != ShadowDecision::Allowed {
        return Err(Error::CloudEligibility(
            "Cloud collaboration eligibility is required".into(),
        ));
    }
    Ok(())
}

async fn require_owner(
    tx: &mut Transaction<'_, Postgres>,
    org_id: &str,
    actor_id: &str,
) -> Result<()> {
    if org::access_for_update(tx, org_id, actor_id).await?.role() != Role::Owner {
        return Err(Error::Forbidden("organisation owner required".into()));
    }
    Ok(())
}

async fn enable(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    who: AuthUser,
    Path((org_id, env_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    require_same_origin(&issuer, &headers)?;
    let mut tx = app.pool.begin().await?;
    require_owner(&mut tx, &org_id, &who.user_id).await?;
    require_environment(&mut tx, &org_id, &env_id).await?;
    let attempt = active_attempt(&mut tx, &issuer, &org_id)
        .await?
        .ok_or_else(|| Error::Conflict("active Access connection required".into()))?;
    require_coverage(
        person_eligibility::load_view_for_policy_write(&app, &mut tx, &who.user_id)
            .await?
            .state,
    )?;
    // Replace stale consent so its associated snapshot metadata is removed by cascade.
    sqlx::query(
        "DELETE FROM access_grant_inventory_consents
         WHERE org_id = $1 AND environment_id = $2 AND active_attempt_id <> $3",
    )
    .bind(&org_id)
    .bind(&env_id)
    .bind(&attempt)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO access_grant_inventory_consents
             (org_id, environment_id, active_attempt_id, consent_id)
         VALUES ($1, $2, $3, $4::text::uuid)
         ON CONFLICT (org_id, environment_id) DO NOTHING",
    )
    .bind(&org_id)
    .bind(&env_id)
    .bind(attempt)
    .bind(Uuid::new_v4().to_string())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    who: AuthUser,
    Path((org_id, env_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    require_same_origin(&issuer, &headers)?;
    let mut tx = app.pool.begin().await?;
    require_owner(&mut tx, &org_id, &who.user_id).await?;
    require_environment(&mut tx, &org_id, &env_id).await?;
    sqlx::query(
        "DELETE FROM access_grant_inventory_consents WHERE org_id = $1 AND environment_id = $2",
    )
    .bind(org_id)
    .bind(env_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct PageQuery {
    limit: Option<usize>,
    snapshot: Option<String>,
    after: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
struct Grant {
    environment_id: String,
    recipient_id: String,
    grant_generation: i64,
    grant_revision: i64,
}

#[derive(Serialize)]
struct Page {
    snapshot: String,
    items: Vec<Grant>,
    next: Option<String>,
}

fn stale() -> Error {
    Error::Conflict("grant inventory snapshot is stale".into())
}

fn cursor(snapshot: Uuid, recipient_id: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(snapshot.as_bytes());
    hash.update(recipient_id.as_bytes());
    URL_SAFE_NO_PAD.encode(hash.finalize())
}

async fn scan(
    db: &mut PgConnection,
    env_id: &str,
    snapshot: Uuid,
    after: Option<&str>,
    limit: usize,
) -> Result<(Vec<Grant>, Vec<u8>, bool, bool)> {
    const MAX_GRANTS: i64 = 10_000;
    let rows = sqlx::query_as::<_, Grant>(
        "SELECT env_id AS environment_id, user_id AS recipient_id, grant_generation,
                inventory_revision AS grant_revision
         FROM environment_grants WHERE env_id = $1 ORDER BY user_id LIMIT $2",
    )
    .bind(env_id)
    .bind(MAX_GRANTS + 1)
    .fetch_all(db)
    .await?;
    if rows.len() > MAX_GRANTS as usize {
        return Err(Error::Conflict(
            "grant inventory exceeds 10000 grants".into(),
        ));
    }
    let mut fingerprint = Sha256::new();
    let mut grants = Vec::with_capacity(limit);
    let mut found = after.is_none();
    let mut more = false;
    for grant in rows {
        fingerprint.update((grant.recipient_id.len() as u64).to_be_bytes());
        fingerprint.update(grant.recipient_id.as_bytes());
        fingerprint.update(grant.grant_generation.to_be_bytes());
        fingerprint.update(grant.grant_revision.to_be_bytes());
        if found {
            if grants.len() < limit {
                grants.push(grant);
            } else {
                more = true;
            }
        } else {
            found = after == Some(cursor(snapshot, &grant.recipient_id).as_str());
        }
    }
    Ok((grants, fingerprint.finalize().to_vec(), found, more))
}

async fn page(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    who: AuthUser,
    Path((org_id, env_id)): Path<(String, String)>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Page>> {
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) || (query.after.is_some() && query.snapshot.is_none()) {
        return Err(Error::BadRequest(
            "invalid grant inventory pagination".into(),
        ));
    }

    let mut tx = app.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await?;
    let role: Option<String> = sqlx::query_scalar(
        "SELECT m.role FROM organization_memberships m JOIN organizations o ON o.id = m.org_id
         WHERE m.org_id = $1 AND m.user_id = $2 AND o.lifecycle_state <> 'deleted'",
    )
    .bind(&org_id)
    .bind(&who.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let role = role.ok_or_else(|| Error::NotFound("organisation not found".into()))?;
    if !Role::from_db(&role)?.is_at_least(Role::Admin) {
        return Err(Error::Forbidden(
            "organisation administrator required".into(),
        ));
    }
    require_coverage(
        person_eligibility::load_view_for_policy_in_snapshot(&app, &mut tx, &who.user_id, None)
            .await?
            .state,
    )?;
    require_environment(&mut tx, &org_id, &env_id).await?;
    let attempt = active_attempt(&mut tx, &issuer, &org_id)
        .await?
        .ok_or_else(|| {
            if query.snapshot.is_some() {
                stale()
            } else {
                Error::Conflict("active Access connection required".into())
            }
        })?;
    let consent: String = sqlx::query_scalar(
        "SELECT consent_id::text FROM access_grant_inventory_consents
         WHERE org_id = $1 AND environment_id = $2 AND active_attempt_id = $3",
    )
    .bind(&org_id)
    .bind(&env_id)
    .bind(&attempt)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| {
        if query.snapshot.is_some() {
            stale()
        } else {
            Error::Forbidden("grant inventory consent required".into())
        }
    })?;

    let snapshot = match query.snapshot.as_deref() {
        Some(id) => Uuid::parse_str(id)
            .map_err(|_| Error::BadRequest("invalid grant inventory snapshot".into()))?,
        None => Uuid::new_v4(),
    };
    let expected: Option<Vec<u8>> = if query.snapshot.is_some() {
        Some(
            sqlx::query_scalar(
                "SELECT fingerprint FROM access_grant_inventory_snapshots
             WHERE snapshot_id = $1::text::uuid AND org_id = $2 AND environment_id = $3
               AND actor_id = $4 AND active_attempt_id = $5 AND consent_id = $6::text::uuid
               AND expires_at > clock_timestamp()",
            )
            .bind(snapshot.to_string())
            .bind(&org_id)
            .bind(&env_id)
            .bind(&who.user_id)
            .bind(&attempt)
            .bind(&consent)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(stale)?,
        )
    } else {
        None
    };
    let (grants, fingerprint, found, more) =
        scan(&mut tx, &env_id, snapshot, query.after.as_deref(), limit).await?;
    if let Some(expected) = expected {
        if expected != fingerprint {
            return Err(stale());
        }
    } else if more {
        sqlx::query(
            "DELETE FROM access_grant_inventory_snapshots WHERE snapshot_id IN (
                 SELECT snapshot_id FROM access_grant_inventory_snapshots
                 WHERE expires_at <= transaction_timestamp()
                 ORDER BY expires_at LIMIT 100 FOR UPDATE SKIP LOCKED
             )",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO access_grant_inventory_snapshots
                 (snapshot_id, org_id, environment_id, actor_id, active_attempt_id, consent_id, fingerprint, expires_at)
             VALUES ($1::text::uuid, $2, $3, $4, $5, $6::text::uuid, $7, transaction_timestamp() + interval '24 hours')",
        )
        .bind(snapshot.to_string())
        .bind(org_id)
        .bind(env_id)
        .bind(who.user_id)
        .bind(attempt)
        .bind(consent)
        .bind(fingerprint)
        .execute(&mut *tx)
        .await?;
    }
    if !found {
        return Err(Error::BadRequest("invalid grant inventory cursor".into()));
    }
    let next_after = grants
        .last()
        .filter(|_| more)
        .map(|grant| cursor(snapshot, &grant.recipient_id));
    tx.commit().await?;
    Ok(Json(Page {
        snapshot: snapshot.to_string(),
        items: grants,
        next: next_after,
    }))
}
