//! Owner-consented inventory of grant metadata for a single environment.

use axum::extract::{FromRequestParts, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{middleware, Extension, Json, Router};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::access_connections::{active_credential, require_same_origin, Issuer};
use crate::access_issuer::AccessIssuer;
use crate::access_metadata::authorised_snapshot;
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
            get(page).post(authorise).put(enable).delete(revoke),
        )
        .route(
            "/orgs/{org_id}/environments/{env_id}/members/{user_id}/grant-inventory-observation",
            get(observe).layer(middleware::map_response(async |mut response: Response| {
                if response.status() == StatusCode::UNAUTHORIZED {
                    response
                        .headers_mut()
                        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
                }
                response
            })),
        )
        .layer(middleware::map_response(async |mut response: Response| {
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }))
}

#[derive(Serialize)]
struct Observation {
    status: &'static str,
    grant_generation: Option<i64>,
    grant_revision: Option<i64>,
}

async fn observe(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path((org_id, env_id, user_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Json<Observation>> {
    let mut tx = authorised_snapshot(&app.pool, &issuer, &org_id, &headers).await?;
    let attempt = active_attempt(&mut tx, &issuer, &org_id)
        .await?
        .ok_or(Error::Unauthorized)?;
    require_environment(&mut tx, &org_id, &env_id).await?;

    let (grant_generation, grant_revision): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT g.grant_generation, g.inventory_revision
         FROM access_grant_inventory_consents i
         LEFT JOIN environment_grants g ON g.env_id = i.environment_id AND g.user_id = $4
         WHERE i.org_id = $1 AND i.environment_id = $2 AND i.active_attempt_id = $3",
    )
    .bind(&org_id)
    .bind(&env_id)
    .bind(&attempt)
    .bind(&user_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| Error::Forbidden("grant inventory consent required".into()))?;

    tx.commit().await?;
    Ok(Json(Observation {
        status: if grant_generation.is_some() {
            "present"
        } else {
            "absent"
        },
        grant_generation,
        grant_revision,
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

const INVENTORY_TOKEN: &str = "x-sotto-inventory-token";

#[derive(Deserialize)]
struct AuthorisationRequest {
    campaign_id: String,
}

#[derive(Serialize)]
struct Authorisation {
    token: String,
}

async fn authorise(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    who: AuthUser,
    Path((org_id, env_id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(input): Json<AuthorisationRequest>,
) -> Result<Json<Authorisation>> {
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

    let campaign = parse_campaign(&input.campaign_id)?;
    let mut random = [0; 32];
    dryoc::rng::copy_randombytes(&mut random);
    let token = URL_SAFE_NO_PAD.encode(random);
    sqlx::query(
        "DELETE FROM access_grant_inventory_authorisations WHERE token_hash IN (
             SELECT token_hash FROM access_grant_inventory_authorisations
             WHERE expires_at <= clock_timestamp()
             ORDER BY expires_at LIMIT 100 FOR UPDATE SKIP LOCKED
         )",
    )
    .execute(&mut *tx)
    .await?;
    let inserted = sqlx::query(
        "INSERT INTO access_grant_inventory_authorisations
             (token_hash, owner_id, campaign_id, consent_id, expires_at)
         SELECT $4, $5, $6::text::uuid, consent_id, clock_timestamp() + interval '10 minutes'
         FROM access_grant_inventory_consents
         WHERE org_id = $1 AND environment_id = $2 AND active_attempt_id = $3",
    )
    .bind(org_id)
    .bind(env_id)
    .bind(attempt)
    .bind(Sha256::digest(token.as_bytes()).to_vec())
    .bind(who.user_id)
    .bind(campaign.to_string())
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(Error::Forbidden("grant inventory consent required".into()));
    }
    tx.commit().await?;
    Ok(Json(Authorisation { token }))
}

fn parse_campaign(value: &str) -> Result<Uuid> {
    Uuid::parse_str(value)
        .map_err(|_| Error::BadRequest("invalid grant inventory campaign UUID".into()))
}

async fn delegated_owner(
    db: &mut PgConnection,
    issuer: &AccessIssuer,
    org_id: &str,
    env_id: &str,
    headers: &HeaderMap,
    query: &PageQuery,
) -> Result<(String, Vec<u8>)> {
    let campaign = query.campaign_id.as_deref().ok_or(Error::Unauthorized)?;
    let campaign = parse_campaign(campaign)?;
    let expected_owner = query
        .expected_owner_id
        .as_deref()
        .ok_or(Error::Unauthorized)?;
    let token = headers
        .get(INVENTORY_TOKEN)
        .and_then(|value| value.to_str().ok())
        .filter(|value| value.len() == 43)
        .ok_or(Error::Unauthorized)?;
    let credential = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or(Error::Unauthorized)?;
    if !active_credential(db, issuer, org_id, credential).await? {
        return Err(Error::Unauthorized);
    }
    let hash = Sha256::digest(token.as_bytes()).to_vec();
    let owner = authorised_owner(db, org_id, env_id, campaign, expected_owner, &hash)
        .await?
        .ok_or(Error::Unauthorized)?;
    Ok((owner, hash))
}

async fn authorised_owner(
    db: &mut PgConnection,
    org_id: &str,
    env_id: &str,
    campaign: Uuid,
    expected_owner: &str,
    hash: &[u8],
) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT a.owner_id FROM access_grant_inventory_authorisations a
         JOIN access_grant_inventory_consents i ON i.consent_id = a.consent_id
         JOIN access_org_connections c ON c.org_id = i.org_id
             AND c.active_attempt_id = i.active_attempt_id
         WHERE a.token_hash = $1 AND a.campaign_id = $2::text::uuid
           AND i.org_id = $3 AND i.environment_id = $4 AND a.owner_id = $5
           AND a.expires_at > clock_timestamp()",
    )
    .bind(hash)
    .bind(campaign.to_string())
    .bind(org_id)
    .bind(env_id)
    .bind(expected_owner)
    .fetch_optional(db)
    .await?)
}

#[derive(Deserialize)]
struct PageQuery {
    campaign_id: Option<String>,
    expected_owner_id: Option<String>,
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
    Path((org_id, env_id)): Path<(String, String)>,
    Query(query): Query<PageQuery>,
    request: Request,
) -> Result<Json<Page>> {
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) || (query.after.is_some() && query.snapshot.is_none()) {
        return Err(Error::BadRequest(
            "invalid grant inventory pagination".into(),
        ));
    }

    let (mut parts, _) = request.into_parts();
    let delegated = parts.headers.contains_key(INVENTORY_TOKEN)
        || query.campaign_id.is_some()
        || query.expected_owner_id.is_some();
    let session_actor = if delegated {
        None
    } else {
        Some(
            AuthUser::from_request_parts(&mut parts, &app)
                .await?
                .user_id,
        )
    };

    let mut tx = app.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *tx)
        .await?;
    let (actor_id, token_hash) = match session_actor {
        Some(actor_id) => (actor_id, None),
        None => {
            let (owner, hash) =
                delegated_owner(&mut tx, &issuer, &org_id, &env_id, &parts.headers, &query).await?;
            (owner, Some(hash))
        }
    };
    let role: Option<String> = sqlx::query_scalar(
        "SELECT m.role FROM organization_memberships m JOIN organizations o ON o.id = m.org_id
         WHERE m.org_id = $1 AND m.user_id = $2 AND o.lifecycle_state <> 'deleted'",
    )
    .bind(&org_id)
    .bind(&actor_id)
    .fetch_optional(&mut *tx)
    .await?;
    let role = role.ok_or_else(|| Error::NotFound("organisation not found".into()))?;
    let required_role = if token_hash.is_some() {
        Role::Owner
    } else {
        Role::Admin
    };
    if !Role::from_db(&role)?.is_at_least(required_role) {
        return Err(Error::Forbidden(
            if token_hash.is_some() {
                "organisation owner required"
            } else {
                "organisation administrator required"
            }
            .into(),
        ));
    }
    require_coverage(
        person_eligibility::load_view_for_policy_in_snapshot(&app, &mut tx, &actor_id, None)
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
               AND authorisation_hash IS NOT DISTINCT FROM $7
               AND expires_at > clock_timestamp()",
            )
            .bind(snapshot.to_string())
            .bind(&org_id)
            .bind(&env_id)
            .bind(&actor_id)
            .bind(&attempt)
            .bind(&consent)
            .bind(&token_hash)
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
                 (snapshot_id, org_id, environment_id, actor_id, active_attempt_id, consent_id, fingerprint, expires_at, authorisation_hash)
             VALUES ($1::text::uuid, $2, $3, $4, $5, $6::text::uuid, $7, transaction_timestamp() + interval '24 hours', $8)",
        )
        .bind(snapshot.to_string())
        .bind(org_id)
        .bind(env_id)
        .bind(actor_id)
        .bind(attempt)
        .bind(consent)
        .bind(fingerprint)
        .bind(&token_hash)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn authorisation_is_bound_to_owner_campaign_consent_and_connection() {
        let Some(pool) = crate::db::local_test_pool().await else {
            return;
        };
        let mut tx = pool.begin().await.unwrap();
        let id = Uuid::new_v4().to_string();
        let campaign = Uuid::new_v4();
        let hash = Sha256::digest(id.as_bytes()).to_vec();
        for statement in [
            "INSERT INTO users (id, oauth_provider, oauth_subject) VALUES ($1, 'github', $1)",
            "INSERT INTO organizations (id, enc_name) VALUES ($1, decode('01', 'hex'))",
            "INSERT INTO projects (id, owner_id, org_id, enc_name)
                 VALUES ($1, $1, $1, decode('01', 'hex'))",
            "INSERT INTO environments (id, project_id, enc_name)
                 VALUES ($1, $1, decode('01', 'hex'))",
            "INSERT INTO access_connection_attempts
                 (id, org_id, owner_id, registration, rotating, expires_at)
                 VALUES ($1, $1, $1, decode('01', 'hex'), false, now() + interval '1 hour')",
            "INSERT INTO access_org_connections
                 (org_id, id, registration, active_attempt_id, credential_hash)
                 VALUES ($1, $1, decode('01', 'hex'), $1, convert_to($1, 'UTF8'))",
            "INSERT INTO access_grant_inventory_consents
                 (org_id, environment_id, active_attempt_id, consent_id)
                 VALUES ($1, $1, $1, $1::text::uuid)",
        ] {
            sqlx::query(statement)
                .bind(&id)
                .execute(&mut *tx)
                .await
                .unwrap();
        }
        let issue = "INSERT INTO access_grant_inventory_authorisations
             (token_hash, owner_id, campaign_id, consent_id, expires_at)
             VALUES ($1, $2, $3::text::uuid, $2::text::uuid, now() + interval '10 minutes')";
        sqlx::query(issue)
            .bind(&hash)
            .bind(&id)
            .bind(campaign.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();

        assert_eq!(
            authorised_owner(&mut tx, &id, &id, campaign, &id, &hash)
                .await
                .unwrap(),
            Some(id.clone())
        );
        for (org, env, campaign, owner, hash) in [
            (
                "different",
                id.as_str(),
                campaign,
                id.as_str(),
                hash.as_slice(),
            ),
            (&id, "different", campaign, &id, &hash),
            (&id, &id, Uuid::new_v4(), &id, &hash),
            (&id, &id, campaign, "different", &hash),
            (&id, &id, campaign, &id, &[0; 32]),
        ] {
            assert!(authorised_owner(&mut tx, org, env, campaign, owner, hash)
                .await
                .unwrap()
                .is_none());
        }

        for statement in [
            "UPDATE access_grant_inventory_authorisations SET expires_at = now() WHERE owner_id = $1",
            "UPDATE access_org_connections SET active_attempt_id = NULL, credential_hash = NULL
                 WHERE org_id = $1",
            "DELETE FROM access_grant_inventory_consents WHERE org_id = $1",
        ] {
            sqlx::query("SAVEPOINT invalidation").execute(&mut *tx).await.unwrap();
            sqlx::query(statement).bind(&id).execute(&mut *tx).await.unwrap();
            assert!(authorised_owner(&mut tx, &id, &id, campaign, &id, &hash)
                .await.unwrap().is_none());
            sqlx::query("ROLLBACK TO SAVEPOINT invalidation").execute(&mut *tx).await.unwrap();
        }
        tx.rollback().await.unwrap();
    }
}
