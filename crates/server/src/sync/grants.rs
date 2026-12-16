//! Per-member environment vault-key grants - the crypto capability to *decrypt* a shared
//! environment (PR3a's access only gates seeing the ciphertext).
//!
//! A grant is the env vault key sealed to a member's public key: server-opaque bytes the recipient
//! opens with their private key. Sharing (`POST .../grants`) is an admin+/owner action, restricted
//! to org environments and to members of that org. A member fetches their own grant with
//! `GET .../grant`; not having one is a `404` even when they can otherwise reach the environment.
//!
//! `POST .../rotate` re-keys an environment: the client generates a new vault key, rewraps every
//! secret's data key under it, and re-grants the remaining members. The server applies the new
//! grants (replacing the old set, so a removed member's grant is dropped) and the rewrapped data
//! keys in one transaction, guarded by optimistic concurrency on the environment revision.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::middleware;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};

use crate::audit;
use crate::auth::AuthUser;
use crate::encoding;
use crate::error::{Error, Result};
use crate::machine::active_token_sql;
use crate::org;
use crate::state::AppState;
use crate::sync::access::env_access;
use crate::sync::grant_deadlines::{lock_environment, require_keyholder, stale_deadline};
use crate::sync::MAX_ENC_KEY;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/environments/{env_id}/grants",
            post(create_grant).get(list_grant_holders),
        )
        .route("/environments/{env_id}/grant", get(get_grant))
        .route(
            "/environments/{env_id}/grant-status",
            get(get_grant_status).layer(middleware::map_response(|mut response: Response| async {
                response.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("no-store"),
                );
                response
            })),
        )
        .route("/environments/{env_id}/rotate", post(rotate))
}

#[derive(Deserialize)]
struct CreateGrant {
    /// The org member the vault key is sealed to.
    user_id: String,
    /// The vault key sealed to that member's public key.
    enc_vault_key: String,
}

#[derive(Serialize)]
struct GrantView {
    enc_vault_key: String,
}

#[derive(Serialize)]
struct GrantStatus {
    user_id: String,
    org_id: String,
    project_id: String,
    environment_id: String,
    grant_present: bool,
}

/// Report the authenticated member's own grant status without reading the sealed key.
async fn get_grant_status(
    State(state): State<AppState>,
    user: AuthUser,
    Path(env_id): Path<String>,
) -> Result<Json<GrantStatus>> {
    let (project_id, access) = env_access(&state, &env_id, &user.user_id).await?;
    let not_found = || Error::NotFound("environment not found".into());
    let org_id = access.org_id().ok_or_else(not_found)?;

    // Recheck the authorised scope and current membership in the same snapshot as the grant.
    let (enabled, grant_present): (bool, bool) = sqlx::query_as(
        "SELECT o.agent_delegations_enabled, EXISTS (
             SELECT 1 FROM environment_grants g WHERE g.env_id = e.id AND g.user_id = m.user_id
         )
         FROM environments e
         JOIN projects p ON p.id = e.project_id
         JOIN organizations o ON o.id = p.org_id
         JOIN organization_memberships m ON m.org_id = p.org_id AND m.user_id = $4
         WHERE e.id = $1 AND p.id = $2 AND p.org_id = $3",
    )
    .bind(&env_id)
    .bind(&project_id)
    .bind(org_id)
    .bind(&user.user_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(not_found)?;

    // A pause blocks both creation and dispatch on existing brokers. Reporting
    // a missing grant here would permanently revoke a still-valid delegation.
    if !enabled {
        return Err(Error::Forbidden(
            "organisation has paused broker delegations".into(),
        ));
    }

    Ok(Json(GrantStatus {
        user_id: user.user_id,
        org_id: org_id.to_owned(),
        project_id,
        environment_id: env_id,
        grant_present,
    }))
}

#[derive(Serialize)]
struct GrantHolder {
    user_id: String,
}

/// `GET /environments/{env_id}/grants` - the user ids currently granted this environment (admin+),
/// so a rotation knows who to re-grant.
async fn list_grant_holders(
    State(state): State<AppState>,
    user: AuthUser,
    Path(env_id): Path<String>,
) -> Result<Json<Vec<GrantHolder>>> {
    let (_project_id, access) = env_access(&state, &env_id, &user.user_id).await?;
    if !access.can_manage_structure() {
        return Err(Error::Forbidden(
            "must be an admin or owner to list grant holders".into(),
        ));
    }
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT user_id FROM environment_grants WHERE env_id = $1 ORDER BY user_id",
    )
    .bind(&env_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|user_id| GrantHolder { user_id })
            .collect(),
    ))
}

/// `POST /environments/{env_id}/grants` - share an environment by storing a grant for a member.
/// Admin+/owner only; the environment must belong to an organisation and the target must be a
/// member of it. Idempotent: re-granting (e.g. after a key rotation) overwrites the stored grant.
async fn create_grant(
    State(state): State<AppState>,
    user: AuthUser,
    Path(env_id): Path<String>,
    Json(body): Json<CreateGrant>,
) -> Result<StatusCode> {
    let enc_vault_key = encoding::decode(&body.enc_vault_key, "enc_vault_key", MAX_ENC_KEY)?;

    let (_project_id, access) = env_access(&state, &env_id, &user.user_id).await?;
    access.require_manage_structure("must be an admin or owner to share an environment")?;

    // Sharing is an org operation: the env must be org-owned, and the recipient a member of that org
    // (a grant to someone who can't reach the env would be dead weight).
    let org_id: Option<String> = sqlx::query_scalar(
        "SELECT p.org_id FROM environments e JOIN projects p ON e.project_id = p.id WHERE e.id = $1",
    )
    .bind(&env_id)
    .fetch_one(&state.pool)
    .await?;
    let org_id = org_id.ok_or_else(|| {
        Error::BadRequest("environment is not in an organisation; nothing to share".into())
    })?;
    // Grant and its audit event commit together, so a failed audit can't leave an un-logged share.
    let mut tx = state.pool.begin().await?;
    access
        .require_manage_structure_tx(&mut tx, "must be an admin or owner to share an environment")
        .await?;
    lock_environment(&mut tx, &env_id).await?;
    if !org::member_exists(&mut *tx, &org_id, &body.user_id).await? {
        return Err(Error::BadRequest(
            "target user is not a member of this organisation".into(),
        ));
    }
    sqlx::query(
        "INSERT INTO environment_grants (env_id, user_id, enc_vault_key, granted_by) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (env_id, user_id) \
         DO UPDATE SET enc_vault_key = EXCLUDED.enc_vault_key, granted_by = EXCLUDED.granted_by",
    )
    .bind(&env_id)
    .bind(&body.user_id)
    .bind(&enc_vault_key)
    .bind(&user.user_id)
    .execute(&mut *tx)
    .await?;
    audit::record_tx(
        &mut tx,
        &org_id,
        &user.user_id,
        "env.shared",
        audit::Context {
            target: Some(&body.user_id),
            env_id: Some(&env_id),
            ..Default::default()
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::OK)
}

/// `GET /environments/{env_id}/grant` - the caller's own vault-key grant for the environment. `404`
/// if the caller has no grant, even when org access otherwise lets them see the ciphertext.
async fn get_grant(
    State(state): State<AppState>,
    user: AuthUser,
    Path(env_id): Path<String>,
) -> Result<Json<GrantView>> {
    env_access(&state, &env_id, &user.user_id).await?;

    let enc_vault_key: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT enc_vault_key FROM environment_grants WHERE env_id = $1 AND user_id = $2",
    )
    .bind(&env_id)
    .bind(&user.user_id)
    .fetch_optional(&state.pool)
    .await?;
    let enc_vault_key =
        enc_vault_key.ok_or_else(|| Error::NotFound("no grant for this environment".into()))?;

    Ok(Json(GrantView {
        enc_vault_key: encoding::encode(&enc_vault_key),
    }))
}

#[derive(Deserialize)]
struct RotateRequest {
    /// The env revision the rewrap was computed against; the rotation applies only if it still holds.
    base_revision: i64,
    /// The new grant set (the new vault key sealed to each remaining member). It *replaces* the whole
    /// grant set, so any member not listed here (e.g. one just removed) loses access.
    grants: Vec<GrantEntry>,
    /// Every current secret's data key, rewrapped under the new vault key.
    data_keys: Vec<DataKeyEntry>,
    /// The new vault key re-sealed to every *active* machine token's public key. Must cover every
    /// active token in the env (revoke a token first to drop it), so rotation never strands CI, and
    /// may also cover one that expired after the client listed it; nothing else is accepted.
    #[serde(default)]
    machine_grants: Vec<MachineGrantEntry>,
    /// Every retained history version's data key, rewrapped under the new vault key. Must cover
    /// exactly the env's `secret_versions` rows, so history never silently dies at a rotation.
    #[serde(default)]
    history_keys: Vec<HistoryKeyEntry>,
    /// Current deadline revisions for an assisted removal. Ordinary rotations omit this field.
    deadline_revisions: Option<Vec<DeadlineRevision>>,
}

#[derive(Deserialize)]
struct DeadlineRevision {
    user_id: String,
    grant_generation: i64,
    deadline_revision: i64,
}

#[derive(Deserialize)]
struct HistoryKeyEntry {
    secret_id: String,
    version: i64,
    enc_data_key: String,
}

#[derive(Deserialize)]
struct GrantEntry {
    user_id: String,
    enc_vault_key: String,
}

#[derive(Deserialize)]
struct MachineGrantEntry {
    token_id: String,
    enc_vault_key: String,
}

#[derive(Deserialize)]
struct DataKeyEntry {
    secret_id: String,
    enc_data_key: String,
}

#[derive(Serialize)]
struct RotateResponse {
    revision: i64,
}

/// `POST /environments/{env_id}/rotate` - re-key an environment. Admin+/owner only, org-owned envs
/// only. In one transaction: verify `base_revision`, rewrap every secret's data key, replace the
/// grant set (dropping anyone not re-granted), repoint the inline vault key at the caller's new
/// grant, and bump the revision. Fails closed with 412 if a concurrent write moved the revision, or
/// 400 if the data keys don't cover exactly the env's secrets, the caller omitted their own grant,
/// or the grant set names a non-member, a duplicate user, or a duplicate machine token.
async fn rotate(
    State(state): State<AppState>,
    user: AuthUser,
    Path(env_id): Path<String>,
    Json(req): Json<RotateRequest>,
) -> Result<Json<RotateResponse>> {
    let (_project_id, access) = env_access(&state, &env_id, &user.user_id).await?;
    access.require_manage_structure("must be an admin or owner to rotate an environment")?;

    // Rotation re-grants org members, so the env must be org-owned.
    let org_id: Option<String> = sqlx::query_scalar(
        "SELECT p.org_id FROM environments e JOIN projects p ON e.project_id = p.id WHERE e.id = $1",
    )
    .bind(&env_id)
    .fetch_one(&state.pool)
    .await?;
    let org_id =
        org_id.ok_or_else(|| Error::BadRequest("environment is not in an organisation".into()))?;

    // Every grantee must be a distinct member of that org - the same rule `create_grant` enforces.
    // The membership set is checked again inside the locked transaction below so a concurrent
    // removal cannot make this rotation recreate a former member's grant. The duplicate check
    // remains outside the transaction because a repeated user_id would otherwise trip the
    // environment_grants primary key mid-transaction and surface as a 500 instead of a clean 400.
    let mut seen: HashSet<&str> = HashSet::with_capacity(req.grants.len());
    for g in &req.grants {
        if !seen.insert(g.user_id.as_str()) {
            return Err(Error::BadRequest(
                "duplicate user_id in the rotation grant set".into(),
            ));
        }
    }

    // Decode all blobs up front (bounds-checked), so a bad field fails before we touch anything.
    let mut grants = Vec::with_capacity(req.grants.len());
    for g in &req.grants {
        grants.push((
            g.user_id.clone(),
            encoding::decode(&g.enc_vault_key, "enc_vault_key", MAX_ENC_KEY)?,
        ));
    }
    let mut data_keys = Vec::with_capacity(req.data_keys.len());
    for d in &req.data_keys {
        data_keys.push((
            d.secret_id.clone(),
            encoding::decode(&d.enc_data_key, "enc_data_key", MAX_ENC_KEY)?,
        ));
    }
    // Reject a duplicate token_id up front, as with user grants: the coverage check below dedups
    // via a set, so a repeat would slip through and drive an ambiguous double-UPDATE of one token.
    let mut machine_grants = Vec::with_capacity(req.machine_grants.len());
    let mut seen_tokens: HashSet<&str> = HashSet::with_capacity(req.machine_grants.len());
    for m in &req.machine_grants {
        if !seen_tokens.insert(m.token_id.as_str()) {
            return Err(Error::BadRequest(
                "duplicate token_id in the rotation machine-grant set".into(),
            ));
        }
        machine_grants.push((
            m.token_id.clone(),
            encoding::decode(&m.enc_vault_key, "enc_vault_key", MAX_ENC_KEY)?,
        ));
    }
    // Rewrapped history keys, keyed by (secret_id, version); duplicates rejected like the others.
    let mut history_keys = Vec::with_capacity(req.history_keys.len());
    let mut seen_history: HashSet<(&str, i64)> = HashSet::with_capacity(req.history_keys.len());
    for h in &req.history_keys {
        if !seen_history.insert((h.secret_id.as_str(), h.version)) {
            return Err(Error::BadRequest(
                "duplicate (secret_id, version) in the rotation history set".into(),
            ));
        }
        history_keys.push((
            h.secret_id.clone(),
            h.version,
            encoding::decode(&h.enc_data_key, "enc_data_key", MAX_ENC_KEY)?,
        ));
    }

    // The caller must keep their own grant, or they'd lock themselves out of the env they just rekeyed.
    if !grants.iter().any(|(uid, _)| *uid == user.user_id) {
        return Err(Error::BadRequest(
            "you must include your own grant in the rotation".into(),
        ));
    }

    let mut tx = state.pool.begin().await?;

    access
        .require_manage_structure_tx(
            &mut tx,
            "must be an admin or owner to rotate an environment",
        )
        .await?;

    let member_rows: Vec<String> =
        sqlx::query_scalar("SELECT user_id FROM organization_memberships WHERE org_id = $1")
            .bind(&org_id)
            .fetch_all(&mut *tx)
            .await?;
    let members: HashSet<&str> = member_rows.iter().map(String::as_str).collect();
    for (user_id, _) in &grants {
        if !members.contains(user_id.as_str()) {
            return Err(Error::BadRequest(
                "a grant recipient is not a member of this organisation".into(),
            ));
        }
    }

    // Lock the environment row so the rotation serialises against concurrent secret writes.
    let current = lock_environment(&mut tx, &env_id).await?;
    if current != req.base_revision {
        return Err(Error::Precondition(
            "base_revision is stale; re-pull and re-rotate".into(),
        ));
    }

    let verified_deadlines = match req.deadline_revisions.as_deref() {
        Some(revisions) => {
            verify_deadline_removals(&mut tx, &env_id, &user.user_id, &seen, revisions).await?
        }
        // Explicit revocation remains available through ordinary rotation, including to older
        // CLI clients. Only guarded assisted removals can confirm a deadline obligation.
        None => HashSet::new(),
    };

    // The rewrapped data keys must cover exactly the env's secrets - none left under the old key, and
    // none for a secret that isn't here (a mismatch means the client rewrapped a stale snapshot).
    verify_covers_all_secrets(&mut tx, &env_id, &data_keys).await?;

    // History must be covered exactly too - a version left under the old key would silently become
    // unreadable, and a row that isn't there means the client rewrapped a stale view.
    let existing_history: Vec<(String, i64)> = sqlx::query_as(
        "SELECT sv.secret_id, sv.version FROM secret_versions sv \
         JOIN secrets s ON sv.secret_id = s.id WHERE s.env_id = $1",
    )
    .bind(&env_id)
    .fetch_all(&mut *tx)
    .await?;
    let existing_set: HashSet<(&str, i64)> = existing_history
        .iter()
        .map(|(id, v)| (id.as_str(), *v))
        .collect();
    let provided_set: HashSet<(&str, i64)> = history_keys
        .iter()
        .map(|(id, v, _)| (id.as_str(), *v))
        .collect();
    if provided_set != existing_set {
        return Err(Error::BadRequest(
            "rotation must rewrap exactly the environment's retained history versions".into(),
        ));
    }
    for (secret_id, version, enc_data_key) in &history_keys {
        sqlx::query(
            "UPDATE secret_versions SET enc_data_key = $3 WHERE secret_id = $1 AND version = $2",
        )
        .bind(secret_id)
        .bind(version)
        .bind(enc_data_key)
        .execute(&mut *tx)
        .await?;
    }

    // Machine grants must cover every *active* token in the env: leaving one out would strand its
    // CI on the old key with no way to notice (revoke a token first to genuinely drop it). They may
    // also cover a token that has since expired: the client built its set from the listing a moment
    // ago, and a token can lapse in between, which must not fail the rotation (a member removal
    // rotates environment after environment). Re-sealing to an expired token is harmless, since it
    // can no longer authenticate. Anything outside the env's unrevoked tokens is still rejected.
    let unrevoked: Vec<(String, bool)> = sqlx::query_as(concat!(
        "SELECT id, ",
        active_token_sql!(),
        " FROM machine_tokens WHERE env_id = $1 AND revoked_at IS NULL",
    ))
    .bind(&env_id)
    .fetch_all(&mut *tx)
    .await?;
    let provided: HashSet<&str> = machine_grants.iter().map(|(id, _)| id.as_str()).collect();
    let covers_active = unrevoked
        .iter()
        .filter(|(_, active)| *active)
        .all(|(id, _)| provided.contains(id.as_str()));
    let allowed: HashSet<&str> = unrevoked.iter().map(|(id, _)| id.as_str()).collect();
    if !covers_active || !provided.is_subset(&allowed) {
        return Err(Error::BadRequest(
            "rotation must re-grant every active machine token in the environment, and no others"
                .into(),
        ));
    }
    for (token_id, enc_vault_key) in &machine_grants {
        sqlx::query("UPDATE machine_tokens SET enc_vault_key = $3 WHERE id = $1 AND env_id = $2")
            .bind(token_id)
            .bind(&env_id)
            .bind(enc_vault_key)
            .execute(&mut *tx)
            .await?;
    }
    for (secret_id, enc_data_key) in &data_keys {
        sqlx::query("UPDATE secrets SET enc_data_key = $3 WHERE id = $1 AND env_id = $2")
            .bind(secret_id)
            .bind(&env_id)
            .bind(enc_data_key)
            .execute(&mut *tx)
            .await?;
    }

    // Update retained grants in place so their generations and obligations survive rotation.
    for (user_id, enc_vault_key) in &grants {
        sqlx::query(
            "INSERT INTO environment_grants (env_id, user_id, enc_vault_key, granted_by) \
             VALUES ($1, $2, $3, $4) \
             ON CONFLICT (env_id, user_id) DO UPDATE SET \
             enc_vault_key = EXCLUDED.enc_vault_key, granted_by = EXCLUDED.granted_by",
        )
        .bind(&env_id)
        .bind(user_id)
        .bind(enc_vault_key)
        .bind(&user.user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            if is_fk_violation(&e) {
                Error::BadRequest("a grant recipient is not a known user".into())
            } else {
                e.into()
            }
        })?;
    }

    let retained: Vec<&str> = grants.iter().map(|(id, _)| id.as_str()).collect();
    let removed: Vec<i64> = sqlx::query_scalar(
        "DELETE FROM environment_grants WHERE env_id = $1 AND NOT (user_id = ANY($2)) \
         RETURNING grant_generation",
    )
    .bind(&env_id)
    .bind(&retained)
    .fetch_all(&mut *tx)
    .await?;
    if !verified_deadlines.is_empty() {
        let confirmed: Vec<i64> = removed
            .into_iter()
            .filter(|generation| verified_deadlines.contains(generation))
            .collect();
        if confirmed.len() != verified_deadlines.len() {
            return Err(stale_deadline());
        }
        let marked = sqlx::query(
            "UPDATE assisted_grant_deadlines SET removal_confirmed_at = statement_timestamp() \
             WHERE env_id = $1 AND grant_generation = ANY($2) AND removal_confirmed_at IS NULL",
        )
        .bind(&env_id)
        .bind(&confirmed)
        .execute(&mut *tx)
        .await?;
        if marked.rows_affected() != confirmed.len() as u64 {
            return Err(stale_deadline());
        }
    }

    let new_revision = current + 1;
    sqlx::query("UPDATE environments SET revision = $2 WHERE id = $1")
        .bind(&env_id)
        .bind(new_revision)
        .execute(&mut *tx)
        .await?;
    let detail = format!(
        "{} member grant(s), {} machine grant(s), {} history version(s)",
        grants.len(),
        machine_grants.len(),
        history_keys.len()
    );
    audit::record_tx(
        &mut tx,
        &org_id,
        &user.user_id,
        "env.rotated",
        audit::Context {
            env_id: Some(&env_id),
            detail: Some(&detail),
            ..Default::default()
        },
    )
    .await?;
    tx.commit().await?;

    Ok(Json(RotateResponse {
        revision: new_revision,
    }))
}

/// Verify the exact set of deadline revisions before replacing any grants.
async fn verify_deadline_removals(
    tx: &mut Transaction<'_, Postgres>,
    env_id: &str,
    actor: &str,
    retained: &HashSet<&str>,
    revisions: &[DeadlineRevision],
) -> Result<HashSet<i64>> {
    if revisions.is_empty() {
        return Err(Error::BadRequest(
            "assisted removal requires a deadline revision".into(),
        ));
    }
    let mut supplied = HashMap::new();
    for entry in revisions {
        if retained.contains(entry.user_id.as_str())
            || supplied.insert(entry.user_id.as_str(), entry).is_some()
        {
            return Err(Error::BadRequest(
                "deadline revisions must identify distinct omitted recipients".into(),
            ));
        }
    }

    let grants: Vec<(String, i64, Option<i64>, bool)> = sqlx::query_as(
        "SELECT g.user_id, g.grant_generation, d.deadline_revision, \
                COALESCE(d.deadline_at <= statement_timestamp(), false) \
         FROM environment_grants g \
         LEFT JOIN assisted_grant_deadlines d \
           ON (d.grant_generation, d.env_id, d.user_id) = (g.grant_generation, g.env_id, g.user_id) \
           AND d.removal_confirmed_at IS NULL \
         WHERE g.env_id = $1 ORDER BY g.user_id FOR UPDATE OF g",
    )
    .bind(env_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut verified = HashSet::new();
    for (id, generation, revision, due) in &grants {
        if retained.contains(id.as_str()) {
            continue;
        }
        if let Some(revision) = revision {
            let Some(entry) = supplied.remove(id.as_str()) else {
                return Err(stale_deadline());
            };
            if entry.grant_generation != *generation || entry.deadline_revision != *revision {
                return Err(stale_deadline());
            }
            if !due {
                return Err(Error::Precondition(
                    "grant deadline has not been reached".into(),
                ));
            }
            verified.insert(*generation);
        } else {
            return Err(Error::Precondition(
                "deadline rotation must retain every grant without a supplied deadline".into(),
            ));
        }
    }
    if !supplied.is_empty() {
        return Err(stale_deadline());
    }
    if !verified.is_empty() {
        require_keyholder(grants.iter().any(|(id, ..)| id == actor))?;
    }
    Ok(verified)
}

/// Verify the provided data keys reference exactly the environment's current secrets (live +
/// tombstoned), so no secret is stranded under the old vault key.
async fn verify_covers_all_secrets(
    tx: &mut Transaction<'_, Postgres>,
    env_id: &str,
    data_keys: &[(String, Vec<u8>)],
) -> Result<()> {
    let existing: Vec<String> = sqlx::query_scalar("SELECT id FROM secrets WHERE env_id = $1")
        .bind(env_id)
        .fetch_all(&mut **tx)
        .await?;
    let existing: HashSet<&str> = existing.iter().map(String::as_str).collect();
    let provided: HashSet<&str> = data_keys.iter().map(|(id, _)| id.as_str()).collect();
    if provided != existing {
        return Err(Error::BadRequest(
            "rotation must rewrap exactly the environment's current secrets".into(),
        ));
    }
    Ok(())
}

fn is_fk_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(db) if db.code().as_deref() == Some("23503"))
}
