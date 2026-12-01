//! Owner-managed Access connections and staged organisation credentials.

use std::sync::Arc;

use axum::extract::{OriginalUri, Path, Request, State};
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::access_issuer::AccessIssuer;
use crate::access_proof;
use crate::auth::{session::hash_token, AuthUser};
use crate::error::{Error, Result};
use crate::org::{self, OrgAccess, Role};
use crate::state::AppState;

const ATTEMPT_SECONDS: i32 = 600;
const PREFIX: &str = "/integrations/access/v1";
const NO_STORE: [(header::HeaderName, &str); 1] = [(header::CACHE_CONTROL, "no-store")];

type Tx<'a> = Transaction<'a, Postgres>;
type JsonResponse<T> = ([(header::HeaderName, &'static str); 1], Json<T>);
pub(crate) type Issuer = Extension<Arc<AccessIssuer>>;

pub(crate) fn router(cloud_pilot: bool) -> Router<AppState> {
    let mut routes = Router::new()
        .route("/orgs/{org_id}/connection", get(status).delete(disconnect))
        .route("/orgs/{org_id}/connection/enable", post(enable))
        .route("/orgs/{org_id}/connection/rotate", post(rotate))
        .route("/connection-attempts/redeem", post(redeem))
        .route("/connection-attempts/{attempt_id}/verify", post(verify))
        .route("/connection-attempts/{attempt_id}/confirm", post(confirm));
    if cloud_pilot {
        routes = routes.route("/orgs/{org_id}/entry", get(pilot_entry));
    }
    Router::new().nest(
        PREFIX,
        routes
            .merge(crate::access_metadata::routes(cloud_pilot))
            .merge(crate::access_status::routes()),
    )
}

#[derive(sqlx::FromRow)]
struct Attempt {
    id: String,
    org_id: String,
    owner_id: String,
    rotating: bool,
    code_hash: Option<Vec<u8>>,
    staged_hash: Option<Vec<u8>>,
    verified: bool,
    live: bool,
    outcome: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Connection {
    id: String,
    registration: Vec<u8>,
    active_attempt_id: Option<String>,
}

#[derive(Serialize)]
struct Handoff {
    attempt_id: String,
    handoff_url: String,
    expires_in: i32,
}

#[derive(Serialize)]
struct Staged {
    attempt_id: String,
    org_id: String,
    credential: String,
    expires_in: i32,
}

#[derive(Serialize)]
struct Receipt {
    attempt_id: String,
    connection_id: String,
}

#[derive(Serialize)]
struct Status {
    connection: &'static str,
    pending: Option<Pending>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pilot_admitted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_url: Option<String>,
}

#[derive(Serialize)]
struct Pending {
    attempt_id: String,
    kind: &'static str,
    state: &'static str,
}

fn secret(prefix: &str) -> String {
    let mut raw = [0u8; 32];
    dryoc::rng::copy_randombytes(&mut raw);
    format!("{prefix}{}", URL_SAFE_NO_PAD.encode(raw))
}

fn invalid_attempt() -> Error {
    Error::AccessAttempt("access_attempt_unavailable")
}

// Keep recent terminal outcomes without retaining any code or credential hashes.
async fn end_attempts(
    tx: &mut Tx<'_>,
    org_id: &str,
    except: Option<&str>,
    outcome: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE access_connection_attempts SET code_hash = NULL, staged_hash = NULL,
                 outcome = CASE WHEN (code_hash IS NOT NULL OR staged_hash IS NOT NULL)
                                   AND expires_at <= clock_timestamp() THEN 'expired' ELSE $3 END,
                 ended_at = clock_timestamp()
                 WHERE org_id = $1 AND outcome IS NULL AND id IS DISTINCT FROM $2",
    )
    .bind(org_id)
    .bind(except)
    .bind(outcome)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl Attempt {
    fn require_live(&self) -> Result<()> {
        match self.outcome.as_deref() {
            Some("superseded") => Err(Error::AccessAttempt("access_attempt_superseded")),
            Some("revoked") => Err(Error::AccessAttempt("access_attempt_revoked")),
            Some("expired") => Err(Error::AccessAttempt("access_attempt_expired")),
            None if self.live => Ok(()),
            None => Err(Error::AccessAttempt("access_attempt_expired")),
            _ => Err(invalid_attempt()),
        }
    }
}

async fn owner(tx: &mut Tx<'_>, org_id: &str, user: &str) -> Result<OrgAccess> {
    let access = org::access_for_update(tx, org_id, user).await?;
    if access.role() != Role::Owner {
        return Err(Error::Forbidden("organisation owner required".into()));
    }
    Ok(access)
}

async fn connection(tx: &mut Tx<'_>, org_id: &str) -> Result<Option<Connection>> {
    Ok(sqlx::query_as(
        "SELECT id, registration, active_attempt_id FROM access_org_connections WHERE org_id = $1",
    )
    .bind(org_id)
    .fetch_optional(&mut **tx)
    .await?)
}

fn require_pilot_admission(issuer: &AccessIssuer, org_id: &str) -> Result<()> {
    if issuer.pilot_admission(org_id) == Some(false) {
        return Err(Error::Forbidden(
            "organisation is outside the Cloud Access pilot".into(),
        ));
    }
    Ok(())
}

async fn require_pilot_owner_eligibility(
    app: &AppState,
    issuer: &AccessIssuer,
    org_id: &str,
    user_id: &str,
) -> Result<()> {
    let member = org::access(&app.pool, org_id, user_id).await?;
    if member.role() != Role::Owner {
        return Err(Error::Forbidden("organisation owner required".into()));
    }
    member.require_write()?;
    require_pilot_admission(issuer, org_id)?;
    // Eligibility uses the pool. Finish that read before locking the organisation.
    let view = crate::person_eligibility::load_view_for_policy(app, user_id).await?;
    if view.state == crate::person_eligibility::EligibilityState::Unavailable {
        return Err(Error::NotConfigured(
            "Cloud eligibility is unavailable".into(),
        ));
    }
    use crate::cloud_action_policy::{decide, ActionClass, ShadowDecision};
    if decide(ActionClass::OrganisationWrite, view.state) != ShadowDecision::Allowed {
        return Err(Error::CloudEligibility(
            "Cloud collaboration eligibility is required".into(),
        ));
    }
    Ok(())
}

async fn begin(
    app: AppState,
    issuer: Arc<AccessIssuer>,
    who: AuthUser,
    org_id: String,
    rotating: bool,
) -> Result<JsonResponse<Handoff>> {
    if issuer.cloud_pilot() {
        require_pilot_owner_eligibility(&app, &issuer, &org_id, &who.user_id).await?;
    }
    let mut tx = app.pool.begin().await?;
    owner(&mut tx, &org_id, &who.user_id)
        .await?
        .require_write()?;
    let current = connection(&mut tx, &org_id).await?;
    let current_attempt = current
        .as_ref()
        .and_then(|row| row.active_attempt_id.as_deref());
    let active = current_attempt.is_some();
    if active != rotating {
        return Err(Error::Conflict(if active {
            "Access is already connected; rotate or disconnect it".into()
        } else {
            "Access is disconnected; enable it first".into()
        }));
    }
    sqlx::query(
        "DELETE FROM access_connection_attempts WHERE org_id = $1
                 AND ended_at < clock_timestamp() - interval '24 hours'",
    )
    .bind(&org_id)
    .execute(&mut *tx)
    .await?;
    end_attempts(&mut tx, &org_id, current_attempt, "superseded").await?;
    let id = Uuid::new_v4().to_string();
    let code = secret("sacode_");
    sqlx::query("INSERT INTO access_connection_attempts
                 (id, org_id, owner_id, registration, rotating, code_hash, expires_at)
                 VALUES ($1, $2, $3, $4, $5, $6, clock_timestamp() + $7::integer * interval '1 second')")
        .bind(&id)
        .bind(&org_id)
        .bind(&who.user_id)
        .bind(issuer.connection_registration())
        .bind(rotating)
        .bind(hash_token(&code))
        .bind(ATTEMPT_SECONDS)
        .execute(&mut *tx)
        .await?;
    let mut handoff_url = issuer
        .setup_callback()
        .cloned()
        .ok_or_else(|| Error::NotConfigured("Access setup callback missing".into()))?;
    // A fragment keeps the handoff code out of HTTP requests and referrers. Access posts it back
    // to its own backend before redeeming it over the signed channel.
    handoff_url.set_fragment(Some(&format!("code={code}")));
    tx.commit().await?;
    Ok((
        NO_STORE,
        Json(Handoff {
            attempt_id: id,
            handoff_url: handoff_url.to_string(),
            expires_in: ATTEMPT_SECONDS,
        }),
    ))
}

async fn enable(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    who: AuthUser,
    Path(org_id): Path<String>,
    headers: HeaderMap,
) -> Result<JsonResponse<Handoff>> {
    require_same_origin(&issuer, &headers)?;
    begin(app, issuer, who, org_id, false).await
}

async fn rotate(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    who: AuthUser,
    Path(org_id): Path<String>,
    headers: HeaderMap,
) -> Result<JsonResponse<Handoff>> {
    require_same_origin(&issuer, &headers)?;
    begin(app, issuer, who, org_id, true).await
}

async fn status(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    who: AuthUser,
    Path(org_id): Path<String>,
) -> Result<JsonResponse<Status>> {
    let mut tx = app.pool.begin().await?;
    let access = owner(&mut tx, &org_id, &who.user_id).await?;
    let current = connection(&mut tx, &org_id).await?;
    let registration = issuer.connection_registration();
    let state = match current.as_ref() {
        Some(row) if row.active_attempt_id.is_some() && row.registration == registration => {
            "active"
        }
        Some(row) if row.active_attempt_id.is_some() => "registration_changed",
        _ => "disconnected",
    };
    let pending: Option<(String, bool, bool, bool, bool)> = sqlx::query_as(
        "SELECT id, rotating, staged_hash IS NOT NULL, verified, expires_at > clock_timestamp()
         FROM access_connection_attempts WHERE org_id = $1 AND registration = $2
         AND (code_hash IS NOT NULL OR staged_hash IS NOT NULL)",
    )
    .bind(&org_id)
    .bind(&registration)
    .fetch_optional(&mut *tx)
    .await?;
    let pending = pending.map(|(id, rotating, staged, verified, live)| Pending {
        attempt_id: id,
        kind: if rotating { "rotate" } else { "enable" },
        state: if !live {
            "expired"
        } else if verified {
            "verified"
        } else if staged {
            "staged"
        } else {
            "issued"
        },
    });
    let pilot_admitted = issuer.pilot_admission(&org_id);
    let launch_url = (pilot_admitted == Some(true)
        && state == "active"
        && access.lifecycle() == org::LifecycleState::Active)
        .then(|| issuer.entry_url(&org_id).to_string());
    tx.commit().await?;
    Ok((
        NO_STORE,
        Json(Status {
            connection: state,
            pending,
            pilot_admitted,
            launch_url,
        }),
    ))
}

#[derive(Serialize)]
struct PilotEntry {
    launch_url: String,
}

async fn pilot_entry(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    who: AuthUser,
    Path(org_id): Path<String>,
) -> impl IntoResponse {
    let result = async {
        if issuer.pilot_admission(&org_id) != Some(true) {
            return Err(Error::NotFound("Access entry unavailable".into()));
        }
        let can_open: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM access_org_connections c
             JOIN organizations o ON o.id = c.org_id
             JOIN organization_memberships m ON m.org_id = o.id
             WHERE c.org_id = $1 AND c.registration = $2 AND c.active_attempt_id IS NOT NULL
             AND o.lifecycle_state = 'active' AND m.user_id = $3)",
        )
        .bind(&org_id)
        .bind(issuer.connection_registration())
        .bind(&who.user_id)
        .fetch_one(&app.pool)
        .await?;
        if !can_open {
            return Err(Error::NotFound("Access entry unavailable".into()));
        }
        Ok(Json(PilotEntry {
            launch_url: issuer.entry_url(&org_id).to_string(),
        }))
    }
    .await;
    (NO_STORE, result)
}

async fn disconnect(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    who: AuthUser,
    Path(org_id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    require_same_origin(&issuer, &headers)?;
    let mut tx = app.pool.begin().await?;
    // Owners can still revoke during an in-progress organisation deletion.
    owner(&mut tx, &org_id, &who.user_id).await?;
    sqlx::query("UPDATE access_org_connections SET active_attempt_id = NULL, credential_hash = NULL,
                 updated_at = clock_timestamp() WHERE org_id = $1 AND active_attempt_id IS NOT NULL")
        .bind(&org_id).execute(&mut *tx).await?;
    end_attempts(&mut tx, &org_id, None, "revoked").await?;
    sqlx::query(
        "UPDATE access_prior_links SET outcome = 'disconnected', updated_at = clock_timestamp()
                 WHERE org_id = $1 AND outcome = 'active'",
    )
    .bind(&org_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

fn require_same_origin(issuer: &AccessIssuer, headers: &HeaderMap) -> Result<()> {
    // Reject browser requests from another origin, even if a same-site cookie was sent.
    // CLI clients do not send Origin and must still authenticate as an owner.
    if headers
        .get(header::ORIGIN)
        .is_some_and(|origin| origin.to_str().ok() != Some(issuer.deployment_proof_key().origin))
    {
        return Err(Error::Forbidden(
            "Access owner changes require the Sotto origin".into(),
        ));
    }
    Ok(())
}

async fn signed_body<T: serde::de::DeserializeOwned>(
    app: &AppState,
    issuer: &AccessIssuer,
    request: Request,
    target: Uri,
) -> Result<T> {
    let key = issuer.deployment_proof_key();
    let (proof, body) = access_proof::verify(&key, request, target, true).await?;
    access_proof::consume(&app.pool, &key, proof).await?;
    serde_json::from_slice(&body)
        .map_err(|_| Error::BadRequest("invalid Access request body".into()))
}

async fn locked_attempt(tx: &mut Tx<'_>, registration: &[u8], attempt_id: &str) -> Result<Attempt> {
    let org_id: String = sqlx::query_scalar(
        "SELECT org_id FROM access_connection_attempts WHERE id = $1 AND registration = $2",
    )
    .bind(attempt_id)
    .bind(registration)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(invalid_attempt)?;
    sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
        .bind(org_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(invalid_attempt)?;
    // A disconnect or restart of setup may have ended this attempt while we waited for the org lock.
    sqlx::query_as(
        "SELECT id, org_id, owner_id, rotating, code_hash, staged_hash, verified,
                    expires_at > clock_timestamp() AS live, outcome
                    FROM access_connection_attempts WHERE id = $1 AND registration = $2",
    )
    .bind(attempt_id)
    .bind(registration)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(invalid_attempt)
}

async fn require_attempt_owner(
    tx: &mut Tx<'_>,
    issuer: &AccessIssuer,
    attempt: &Attempt,
) -> Result<()> {
    require_pilot_admission(issuer, &attempt.org_id)?;
    owner(tx, &attempt.org_id, &attempt.owner_id)
        .await?
        .require_write()
}

#[derive(Deserialize)]
struct Redeem {
    code: String,
}

async fn redeem(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    OriginalUri(target): OriginalUri,
    request: Request,
) -> Result<JsonResponse<Staged>> {
    let input: Redeem = signed_body(&app, &issuer, request, target).await?;
    let registration = issuer.connection_registration();
    let code_hash = hash_token(&input.code);
    let mut tx = app.pool.begin().await?;
    let id: String = sqlx::query_scalar(
        "SELECT id FROM access_connection_attempts WHERE code_hash = $1 AND registration = $2",
    )
    .bind(&code_hash)
    .bind(&registration)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(invalid_attempt)?;
    let attempt = locked_attempt(&mut tx, &registration, &id).await?;
    attempt.require_live()?;
    if attempt.code_hash.as_ref() != Some(&code_hash) {
        return Err(invalid_attempt());
    }
    require_attempt_owner(&mut tx, &issuer, &attempt).await?;
    let credential = secret("sac_");
    sqlx::query(
        "UPDATE access_connection_attempts SET code_hash = NULL, staged_hash = $2,
                 expires_at = clock_timestamp() + $3::integer * interval '1 second' WHERE id = $1",
    )
    .bind(&attempt.id)
    .bind(hash_token(&credential))
    .bind(ATTEMPT_SECONDS)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        NO_STORE,
        Json(Staged {
            attempt_id: attempt.id,
            org_id: attempt.org_id,
            credential,
            expires_in: ATTEMPT_SECONDS,
        }),
    ))
}

async fn verify(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path(id): Path<String>,
    OriginalUri(target): OriginalUri,
    request: Request,
) -> Result<StatusCode> {
    let input: CredentialProof = signed_body(&app, &issuer, request, target).await?;
    let hash = hash_token(&input.credential);
    let mut tx = app.pool.begin().await?;
    let attempt = locked_attempt(&mut tx, &issuer.connection_registration(), &id).await?;
    attempt.require_live()?;
    if attempt.staged_hash.as_ref() != Some(&hash) {
        return Err(Error::Unauthorized);
    }
    require_attempt_owner(&mut tx, &issuer, &attempt).await?;
    sqlx::query("UPDATE access_connection_attempts SET verified = TRUE WHERE id = $1")
        .bind(&attempt.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Validate an organisation's active metadata credential on the caller's database connection.
/// The caller supplies the organisation from the resource being read, never from the credential.
pub async fn active_credential(
    connection: &mut PgConnection,
    issuer: &AccessIssuer,
    org_id: &str,
    credential: &str,
) -> Result<bool> {
    if issuer.pilot_admission(org_id) == Some(false) {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM access_org_connections c JOIN organizations o ON o.id = c.org_id
         WHERE c.org_id = $1 AND c.registration = $2 AND c.credential_hash = $3
         AND c.active_attempt_id IS NOT NULL AND o.lifecycle_state = 'active')")
        .bind(org_id)
        .bind(issuer.connection_registration())
        .bind(hash_token(credential))
        .fetch_one(connection)
        .await?)
}

#[derive(Deserialize)]
struct CredentialProof {
    credential: String,
}

async fn confirm(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path(id): Path<String>,
    OriginalUri(target): OriginalUri,
    request: Request,
) -> Result<JsonResponse<Receipt>> {
    let input: CredentialProof = signed_body(&app, &issuer, request, target).await?;
    let registration = issuer.connection_registration();
    let hash = hash_token(&input.credential);
    // A replay of an already active receipt only needs the active credential. Completing
    // a staged opt-in still requires current owner eligibility, outside the locked transaction.
    let mut eligible_to_activate = !issuer.cloud_pilot();
    if issuer.cloud_pilot() {
        let staged: Option<(String, String)> = sqlx::query_as(
            "SELECT org_id, owner_id FROM access_connection_attempts
             WHERE id = $1 AND registration = $2 AND staged_hash = $3 AND verified
             AND expires_at > clock_timestamp()",
        )
        .bind(&id)
        .bind(&registration)
        .bind(&hash)
        .fetch_optional(&app.pool)
        .await?;
        if let Some((org_id, owner_id)) = staged {
            require_pilot_owner_eligibility(&app, &issuer, &org_id, &owner_id).await?;
            eligible_to_activate = true;
        }
    }
    let mut tx = app.pool.begin().await?;
    let attempt = locked_attempt(&mut tx, &registration, &id).await?;
    let current = connection(&mut tx, &attempt.org_id).await?;
    if let Some(row) = current
        .as_ref()
        .filter(|row| row.active_attempt_id.as_deref() == Some(&id))
    {
        if !active_credential(&mut tx, &issuer, &attempt.org_id, &input.credential).await? {
            return Err(Error::Unauthorized);
        }
        tx.commit().await?;
        return Ok((
            NO_STORE,
            Json(Receipt {
                attempt_id: id,
                connection_id: row.id.clone(),
            }),
        ));
    }
    attempt.require_live()?;
    if !attempt.verified {
        return Err(invalid_attempt());
    }
    if attempt.staged_hash.as_ref() != Some(&hash) {
        return Err(Error::Unauthorized);
    }
    if !eligible_to_activate {
        return Err(invalid_attempt());
    }
    require_attempt_owner(&mut tx, &issuer, &attempt).await?;
    let active = current.filter(|row| row.active_attempt_id.is_some());
    let connection_id = match (attempt.rotating, active) {
        (true, Some(row)) => row.id,
        (false, None) => Uuid::new_v4().to_string(),
        _ => return Err(invalid_attempt()),
    };
    sqlx::query("INSERT INTO access_org_connections (org_id, id, registration, active_attempt_id, credential_hash)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (org_id) DO UPDATE SET id = EXCLUDED.id, registration = EXCLUDED.registration,
                 active_attempt_id = EXCLUDED.active_attempt_id, credential_hash = EXCLUDED.credential_hash,
                 updated_at = clock_timestamp()")
        .bind(&attempt.org_id)
        .bind(&connection_id)
        .bind(&registration)
        .bind(&id)
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE access_connection_attempts SET staged_hash = NULL WHERE id = $1")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    end_attempts(&mut tx, &attempt.org_id, Some(&id), "superseded").await?;
    sqlx::query(
        "UPDATE access_prior_links SET outcome = 'superseded', updated_at = clock_timestamp()
                 WHERE org_id = $1 AND registration <> $2 AND outcome = 'active'",
    )
    .bind(&attempt.org_id)
    .bind(&registration)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO access_prior_links (org_id, registration, outcome) VALUES ($1, $2, 'active')
                 ON CONFLICT (org_id, registration) DO UPDATE
                 SET outcome = 'active', updated_at = clock_timestamp()",
    )
    .bind(&attempt.org_id)
    .bind(&registration)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        NO_STORE,
        Json(Receipt {
            attempt_id: id,
            connection_id,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn waiting_attempt_observes_the_committed_revocation() {
        let Some(pool) = crate::db::local_test_pool().await else {
            return;
        };
        let org_id = Uuid::new_v4().to_string();
        let attempt_id = Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO organizations(id, enc_name) VALUES ($1, decode('00', 'hex'))")
            .bind(&org_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO access_connection_attempts
                     (id, org_id, owner_id, registration, rotating, code_hash, expires_at)
                     VALUES ($1, $2, 'fixture', decode('01','hex'), false, decode('02','hex'),
                             clock_timestamp() + interval '1 hour')",
        )
        .bind(&attempt_id)
        .bind(&org_id)
        .execute(&pool)
        .await
        .unwrap();

        let mut revoker = pool.begin().await.unwrap();
        let revoker_pid: i32 = sqlx::query_scalar(
            "SELECT pg_backend_pid() FROM organizations WHERE id = $1 FOR UPDATE",
        )
        .bind(&org_id)
        .fetch_one(&mut *revoker)
        .await
        .unwrap();

        let mut reader = pool.begin().await.unwrap();
        let reader_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *reader)
            .await
            .unwrap();
        let waiting = tokio::spawn(async move {
            let attempt = locked_attempt(&mut reader, &[1], &attempt_id)
                .await
                .unwrap();
            let reason = attempt.require_live().unwrap_err().code();
            reader.commit().await.unwrap();
            reason
        });

        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let blocked: bool = sqlx::query_scalar("SELECT $1 = ANY(pg_blocking_pids($2))")
                    .bind(revoker_pid)
                    .bind(reader_pid)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                if blocked {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the attempt waits on the organisation lock");
        end_attempts(&mut revoker, &org_id, None, "revoked")
            .await
            .unwrap();
        revoker.commit().await.unwrap();
        assert_eq!(waiting.await.unwrap(), "access_attempt_revoked");
        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(&org_id)
            .execute(&pool)
            .await
            .unwrap();
    }
}
