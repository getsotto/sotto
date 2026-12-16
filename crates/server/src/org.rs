//! Organisations, memberships, and roles - the team-RBAC substrate.
//!
//! Authority lives in `organization_memberships`: a caller's [`Role`] in an org decides what they
//! may do. Managing members needs `admin` or higher; only an `owner` may grant or modify the
//! `owner` role; an org can never be left with zero owners. Organisation deletion is not exposed
//! because it must coordinate billing and preserve audit history. To avoid leaking which orgs
//! exist, a non-member is answered with `404` (not `403`); `403` is reserved for a member who is
//! in the org but lacks the role for the action.
//!
//! This is the authorisation layer. Resource access is resolved from membership in
//! [`crate::sync::access`], and the crypto grants that let members actually *decrypt* live in
//! [`crate::sync::grants`] - cryptography is not access control, so both layers check. `enc_name`
//! here is server-opaque ciphertext, exactly like `projects.enc_name`.

use std::collections::HashSet;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};

use crate::audit;
use crate::auth::AuthUser;
use crate::encoding;
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::sync::{validate_id, MAX_ENC_NAME};

mod agent_policy;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/orgs/{org_id}/agent-policy", agent_policy::routes())
        .route("/orgs", get(list_orgs).post(create_org))
        // TODO: revisit DELETE /orgs/{org_id} with a billing-aware, auditable, recoverable design.
        .route("/orgs/{org_id}/members", get(list_members).post(add_member))
        .route(
            "/orgs/{org_id}/members/{user_id}",
            post(update_member).delete(remove_member),
        )
        .route(
            "/orgs/{org_id}/members/{user_id}/grants",
            get(member_env_grants),
        )
        .route(
            "/orgs/{org_id}/members/{user_id}/org-key",
            post(grant_org_key),
        )
        .route("/orgs/{org_id}/invites", post(invite_member))
}

/// A member's role in an organisation. Ordered `member < admin < owner`; the numeric [`Role::rank`]
/// backs every capability check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Admin,
    Member,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Member => "member",
        }
    }

    /// Parse a role from its stored text. Unknown values mean the DB and this enum disagree - a bug,
    /// not client input (a `CHECK` constraint keeps the column to the three known values).
    pub(crate) fn from_db(s: &str) -> Result<Role> {
        match s {
            "owner" => Ok(Role::Owner),
            "admin" => Ok(Role::Admin),
            "member" => Ok(Role::Member),
            other => Err(Error::Config(format!(
                "unknown membership role in db: {other}"
            ))),
        }
    }

    fn rank(self) -> u8 {
        match self {
            Role::Owner => 2,
            Role::Admin => 1,
            Role::Member => 0,
        }
    }

    /// Whether this role is at least as privileged as `other` (the ordering behind capability
    /// checks, both here and in the sync layer's resource access).
    pub(crate) fn is_at_least(self, other: Role) -> bool {
        self.rank() >= other.rank()
    }

    /// Whether this role may add, update, or remove members (owners and admins may; members may not).
    pub(crate) fn can_manage_members(self) -> bool {
        self.is_at_least(Role::Admin)
    }
}

/// The lifecycle state that governs ordinary organisation access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LifecycleState {
    Active,
    Deleting,
    Deleted,
}

impl LifecycleState {
    /// Parse a lifecycle state from its stored text. Unknown values fail closed because they mean
    /// the application and database schema disagree about whether access is safe.
    pub(crate) fn from_db(s: &str) -> Result<Self> {
        match s {
            "active" => Ok(Self::Active),
            "deleting" => Ok(Self::Deleting),
            "deleted" => Ok(Self::Deleted),
            other => Err(Error::Config(format!(
                "unknown organisation lifecycle state in db: {other}"
            ))),
        }
    }

    /// Require an organisation to accept a user-scoped write.
    pub(crate) fn require_write(self) -> Result<()> {
        match self {
            Self::Active => Ok(()),
            // Members need a retryable conflict while retention is active; a deleted tombstone is
            // deliberately hidden behind the same not-found response as any missing organisation.
            Self::Deleting => Err(Error::Conflict(
                "organisation deletion is in progress".into(),
            )),
            Self::Deleted => Err(Error::NotFound("organisation not found".into())),
        }
    }
}

/// A caller's role together with the lifecycle state of the organisation they reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrgAccess {
    role: Role,
    lifecycle: LifecycleState,
}

impl OrgAccess {
    pub(crate) fn role(self) -> Role {
        self.role
    }

    pub(crate) fn lifecycle(self) -> LifecycleState {
        self.lifecycle
    }

    /// Reject a user-scoped organisation write while retaining reads during deletion.
    pub(crate) fn require_write(self) -> Result<()> {
        self.lifecycle.require_write()
    }
}

/// Check whether `target` is still a member using the caller's transaction snapshot.
pub(crate) async fn member_exists<'e, E>(exec: E, org_id: &str, target: &str) -> Result<bool>
where
    E: sqlx::PgExecutor<'e>,
{
    let exists: Option<i32> = sqlx::query_scalar(
        "SELECT 1 FROM organization_memberships WHERE org_id = $1 AND user_id = $2",
    )
    .bind(org_id)
    .bind(target)
    .fetch_optional(exec)
    .await?;
    Ok(exists.is_some())
}

/// Resolve a caller's membership and lifecycle state. A missing membership, missing organisation,
/// and deleted organisation all return the same `404` to avoid leaking organisation existence.
pub(crate) async fn access(pool: &sqlx::PgPool, org_id: &str, user_id: &str) -> Result<OrgAccess> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT m.role, o.lifecycle_state \
         FROM organizations o JOIN organization_memberships m ON m.org_id = o.id \
         WHERE o.id = $1 AND m.user_id = $2",
    )
    .bind(org_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    access_from_row(row)
}

/// Resolve and lock an organisation before a user-scoped write. The lock closes the gap between
/// an initial authorisation check and the mutation transaction.
pub(crate) async fn access_for_update(
    tx: &mut Transaction<'_, Postgres>,
    org_id: &str,
    user_id: &str,
) -> Result<OrgAccess> {
    // Lock the organisation in its own statement before reading membership.  A joined
    // `SELECT ... FOR UPDATE OF o` can take its membership snapshot before waiting for this row;
    // after the wait it may therefore return a membership that was removed by the transaction
    // that released the lock.  The second statement gets a fresh Read Committed snapshot while
    // the organisation lock is held, so every writer observes the same current authority.  The
    // share lock also prevents a membership row from changing between this validation and the
    // mutation for any writer that does not take the organisation lock first.
    let lifecycle: Option<String> =
        sqlx::query_scalar("SELECT lifecycle_state FROM organizations WHERE id = $1 FOR UPDATE")
            .bind(org_id)
            .fetch_optional(&mut **tx)
            .await?;
    let Some(lifecycle) = lifecycle else {
        return Err(Error::NotFound("organisation not found".into()));
    };
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM organization_memberships \
         WHERE org_id = $1 AND user_id = $2 FOR SHARE",
    )
    .bind(org_id)
    .bind(user_id)
    .fetch_optional(&mut **tx)
    .await?;
    access_from_row(role.map(|role| (role, lifecycle)))
}

fn access_from_row(row: Option<(String, String)>) -> Result<OrgAccess> {
    let (role, lifecycle) = row.ok_or_else(|| Error::NotFound("organisation not found".into()))?;
    let lifecycle = LifecycleState::from_db(&lifecycle)?;
    if lifecycle == LifecycleState::Deleted {
        return Err(Error::NotFound("organisation not found".into()));
    }
    Ok(OrgAccess {
        role: Role::from_db(&role)?,
        lifecycle,
    })
}

// --- request/response shapes -------------------------------------------------------------------

#[derive(Deserialize)]
struct CreateOrg {
    id: String,
    /// The org name, encrypted under the org key (client-generated).
    enc_name: String,
    /// The org key sealed to the creator's public key - their own copy, stored on their membership.
    enc_org_key: String,
}

#[derive(Serialize)]
struct OrgView {
    id: String,
    enc_name: String,
    /// The caller's own role in this org.
    role: Role,
    /// The org key sealed to the caller (base64), or `null` if they haven't been granted it -
    /// without it, clients show record ids instead of names.
    enc_org_key: Option<String>,
}

#[derive(Deserialize)]
struct GrantOrgKey {
    /// The org key sealed to the target member's public key.
    enc_org_key: String,
}

#[derive(Deserialize)]
struct AddMember {
    user_id: String,
    role: Role,
}

#[derive(Deserialize)]
struct UpdateMember {
    role: Role,
    expected_role: Option<Role>,
}

#[derive(Serialize)]
struct MemberView {
    user_id: String,
    role: Role,
    /// The member's X25519 public key (base64), or `null` if they haven't set up their account yet.
    /// Sharing an environment seals its vault key to this.
    public_key: Option<String>,
}

#[derive(Deserialize)]
struct Invite {
    email: String,
}

#[derive(Serialize)]
struct InviteResult {
    /// The resolved user's id, now a `member` of the org.
    user_id: String,
    /// Their public key (base64) if set - lets the inviter seal env grants immediately.
    public_key: Option<String>,
}

/// The current role of `target` in `org_id`, or `404` if they are not a member. Generic over the
/// executor so it reads either from the pool or from within a transaction holding the owner lock.
async fn member_role<'e, E>(exec: E, org_id: &str, target: &str) -> Result<Role>
where
    E: sqlx::PgExecutor<'e>,
{
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM organization_memberships WHERE org_id = $1 AND user_id = $2",
    )
    .bind(org_id)
    .bind(target)
    .fetch_optional(exec)
    .await?;
    match role {
        Some(r) => Role::from_db(&r),
        None => Err(Error::NotFound("member not found".into())),
    }
}

/// Lock every owner row of `org_id` for the rest of `tx`, returning how many there are. Holding
/// these row locks serialises concurrent demotions and removals: without it two owners can each
/// observe "more than one owner", both proceed, and leave the org with zero owners.
async fn lock_owner_count(tx: &mut Transaction<'_, Postgres>, org_id: &str) -> Result<usize> {
    let owners: Vec<String> = sqlx::query_scalar(
        "SELECT user_id FROM organization_memberships \
         WHERE org_id = $1 AND role = 'owner' FOR UPDATE",
    )
    .bind(org_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(owners.len())
}

// --- handlers ----------------------------------------------------------------------------------

/// `POST /orgs` - create an org; the creator becomes its first `owner`. Idempotent: re-creating one
/// the caller already owns returns 200; an id already in use by another org returns 409.
async fn create_org(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateOrg>,
) -> Result<StatusCode> {
    validate_id(&body.id, "id")?;
    let enc_name = encoding::decode(&body.enc_name, "enc_name", MAX_ENC_NAME)?;
    let enc_org_key = encoding::decode(&body.enc_org_key, "enc_org_key", MAX_ENC_NAME)?;

    // Org row and the creator's owner membership (carrying their sealed org key) must land
    // together, or not at all.
    let created = {
        let mut tx = state.pool.begin().await?;
        let created: Option<String> = sqlx::query_scalar(
            "INSERT INTO organizations (id, enc_name, created_by, trial_ends_at) \
             VALUES ($1, $2, $3, now() + interval '14 days') \
             ON CONFLICT (id) DO NOTHING RETURNING id",
        )
        .bind(&body.id)
        .bind(&enc_name)
        .bind(&user.user_id)
        .fetch_optional(&mut *tx)
        .await?;

        if created.is_some() {
            sqlx::query(
                "INSERT INTO organization_memberships (org_id, user_id, role, enc_org_key) \
                 VALUES ($1, $2, 'owner', $3)",
            )
            .bind(&body.id)
            .bind(&user.user_id)
            .bind(&enc_org_key)
            .execute(&mut *tx)
            .await?;
            audit::record_tx(
                &mut tx,
                &body.id,
                &user.user_id,
                "org.created",
                audit::Context::default(),
            )
            .await?;
            tx.commit().await?;
            true
        } else {
            // Leave the existing org untouched; the tx rolls back on drop.
            false
        }
    };

    if created {
        return Ok(StatusCode::CREATED);
    }

    // The id is taken: succeed idempotently only if the caller already owns that org.
    let existing: Option<String> = sqlx::query_scalar(
        "SELECT role FROM organization_memberships WHERE org_id = $1 AND user_id = $2",
    )
    .bind(&body.id)
    .bind(&user.user_id)
    .fetch_optional(&state.pool)
    .await?;
    match existing.as_deref() {
        Some("owner") => Ok(StatusCode::OK),
        _ => Err(Error::Conflict("organisation id already in use".into())),
    }
}

/// Org listing row: `(id, enc_name, role, enc_org_key)`.
type OrgRow = (String, Vec<u8>, String, Option<Vec<u8>>);

/// `GET /orgs` - the orgs the caller belongs to, each with the caller's own role and (when granted)
/// their sealed copy of the org key.
async fn list_orgs(State(state): State<AppState>, user: AuthUser) -> Result<Json<Vec<OrgView>>> {
    let rows: Vec<OrgRow> = sqlx::query_as(
        "SELECT o.id, o.enc_name, m.role, m.enc_org_key \
         FROM organizations o JOIN organization_memberships m ON o.id = m.org_id \
         WHERE m.user_id = $1 AND o.lifecycle_state <> 'deleted' ORDER BY o.id",
    )
    .bind(&user.user_id)
    .fetch_all(&state.pool)
    .await?;

    let orgs = rows
        .into_iter()
        .map(|(id, enc_name, role, enc_org_key)| {
            Ok(OrgView {
                id,
                enc_name: encoding::encode(&enc_name),
                role: Role::from_db(&role)?,
                enc_org_key: enc_org_key.as_deref().map(encoding::encode),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Json(orgs))
}

/// `POST /orgs/{org_id}/members/{user_id}/org-key` - store (or replace) a member's sealed copy of
/// the org key (admin+). Invites and env-sharing upsert this so members can read display names;
/// it also re-grants a member whose account reset NULLed their copy.
async fn grant_org_key(
    State(state): State<AppState>,
    user: AuthUser,
    Path((org_id, target)): Path<(String, String)>,
    Json(body): Json<GrantOrgKey>,
) -> Result<StatusCode> {
    let mut tx = state.pool.begin().await?;
    let caller = access_for_update(&mut tx, &org_id, &user.user_id).await?;
    caller.require_write()?;
    let caller = caller.role();
    if !caller.can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to grant the org key".into(),
        ));
    }
    let enc_org_key = encoding::decode(&body.enc_org_key, "enc_org_key", MAX_ENC_NAME)?;
    // Grant and its audit event commit together, so a failed audit can't leave an un-logged change.
    let updated = sqlx::query(
        "UPDATE organization_memberships SET enc_org_key = $3 WHERE org_id = $1 AND user_id = $2",
    )
    .bind(&org_id)
    .bind(&target)
    .bind(&enc_org_key)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(Error::NotFound("member not found".into()));
    }
    audit::record_tx(
        &mut tx,
        &org_id,
        &user.user_id,
        "member.org_key_granted",
        audit::Context {
            target: Some(&target),
            ..Default::default()
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::OK)
}

/// `GET /orgs/{org_id}/members` - list members (any member of the org may).
async fn list_members(
    State(state): State<AppState>,
    user: AuthUser,
    Path(org_id): Path<String>,
) -> Result<Json<Vec<MemberView>>> {
    access(&state.pool, &org_id, &user.user_id).await?;

    let rows: Vec<(String, String, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT m.user_id, m.role, u.public_key \
         FROM organization_memberships m JOIN users u ON m.user_id = u.id \
         WHERE m.org_id = $1 ORDER BY m.user_id",
    )
    .bind(&org_id)
    .fetch_all(&state.pool)
    .await?;

    let members = rows
        .into_iter()
        .map(|(user_id, role, public_key)| {
            Ok(MemberView {
                user_id,
                role: Role::from_db(&role)?,
                public_key: public_key.as_deref().map(encoding::encode),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Json(members))
}

/// Delete a user's grants across an org's environments, joining through projects so their
/// personal environments are untouched. Returns the rows removed.
async fn delete_org_grants(
    tx: &mut Transaction<'_, Postgres>,
    org_id: &str,
    user_id: &str,
) -> Result<u64> {
    let deleted = sqlx::query(
        "DELETE FROM environment_grants eg \
         USING environments e, projects p \
         WHERE eg.env_id = e.id AND e.project_id = p.id AND p.org_id = $1 AND eg.user_id = $2",
    )
    .bind(org_id)
    .bind(user_id)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    Ok(deleted)
}

/// `POST /orgs/{org_id}/members` - add an existing user (admin+). Granting `owner` requires the
/// caller to be an owner. 409 if already a member; 404 if the user does not exist.
async fn add_member(
    State(state): State<AppState>,
    user: AuthUser,
    Path(org_id): Path<String>,
    Json(body): Json<AddMember>,
) -> Result<StatusCode> {
    let caller = access(&state.pool, &org_id, &user.user_id).await?;
    caller.require_write()?;
    let caller = caller.role();
    if !caller.can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to add members".into(),
        ));
    }
    if body.role == Role::Owner && caller != Role::Owner {
        return Err(Error::Forbidden(
            "only an owner can grant the owner role".into(),
        ));
    }

    // Insert, quota check, and audit all commit together. The quota check locks the org row, so it
    // and the insert are atomic against concurrent adds; a failed audit can't leave an un-logged
    // member either.
    let mut tx = state.pool.begin().await?;
    // Recheck under the organisation lock: the initial role lookup may become stale while this
    // request waits, so the current role must authorise the mutation too.
    let locked = access_for_update(&mut tx, &org_id, &user.user_id).await?;
    locked.require_write()?;
    let caller = locked.role();
    if !caller.can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to add members".into(),
        ));
    }
    if body.role == Role::Owner && caller != Role::Owner {
        return Err(Error::Forbidden(
            "only an owner can grant the owner role".into(),
        ));
    }
    crate::entitlements::check_can_add_member(&mut tx, state.deployment_mode, &org_id).await?;
    let inserted: std::result::Result<Option<String>, sqlx::Error> = sqlx::query_scalar(
        "INSERT INTO organization_memberships (org_id, user_id, role) VALUES ($1, $2, $3) \
         ON CONFLICT (org_id, user_id) DO NOTHING RETURNING user_id",
    )
    .bind(&org_id)
    .bind(&body.user_id)
    .bind(body.role.as_str())
    .fetch_optional(&mut *tx)
    .await;

    match inserted {
        Ok(Some(_)) => {
            // A removal from before the revocation fix could leave this user's grant rows
            // behind; without this delete, re-adding them would silently restore their old
            // vault key. A rejoin starts grantless - only an explicit re-share restores access.
            delete_org_grants(&mut tx, &org_id, &body.user_id).await?;
            audit::record_tx(
                &mut tx,
                &org_id,
                &user.user_id,
                "member.added",
                audit::Context {
                    target: Some(&body.user_id),
                    detail: Some(body.role.as_str()),
                    ..Default::default()
                },
            )
            .await?;
            tx.commit().await?;
            Ok(StatusCode::CREATED)
        }
        // No row inserted, no error: the (org, user) pair already existed.
        Ok(None) => Err(Error::Conflict(
            "user is already a member; use update to change their role".into(),
        )),
        // The user_id has no matching users row.
        Err(e) if is_user_fk_violation(&e) => Err(Error::NotFound("user not found".into())),
        Err(e) => Err(e.into()),
    }
}

/// `POST /orgs/{org_id}/invites` - invite an existing Sotto user by email (admin+). The email must
/// resolve to exactly one existing user, who is added as a `member`; returns their id + public key
/// so the inviter can seal env grants right away. 404 if no such user, 409 if ambiguous or already a
/// member. (Existing-users-only: there is no pending-invite/onboarding flow yet.)
async fn invite_member(
    State(state): State<AppState>,
    user: AuthUser,
    Path(org_id): Path<String>,
    Json(body): Json<Invite>,
) -> Result<Json<InviteResult>> {
    let caller = access(&state.pool, &org_id, &user.user_id).await?;
    caller.require_write()?;
    let caller = caller.role();
    if !caller.can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to invite members".into(),
        ));
    }
    // Resolve the email to exactly one existing user (email is not unique in the schema, so guard
    // against the ambiguous case rather than silently picking one).
    let matches: Vec<(String, Option<Vec<u8>>)> =
        sqlx::query_as("SELECT id, public_key FROM users WHERE email = $1")
            .bind(&body.email)
            .fetch_all(&state.pool)
            .await?;
    let (target_id, public_key) = match matches.as_slice() {
        [] => return Err(Error::NotFound("no Sotto user with that email".into())),
        [only] => only.clone(),
        _ => return Err(Error::Conflict("multiple users share that email".into())),
    };

    // Insert, quota check, and audit all commit together. The quota check locks the org row, so it
    // and the insert are atomic against concurrent invites; a failed audit can't leave an un-logged
    // member either.
    let mut tx = state.pool.begin().await?;
    // Recheck under the organisation lock: the initial role lookup may become stale while this
    // request waits, so the current role must authorise the mutation too.
    let locked = access_for_update(&mut tx, &org_id, &user.user_id).await?;
    locked.require_write()?;
    if !locked.role().can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to invite members".into(),
        ));
    }
    crate::entitlements::check_can_add_member(&mut tx, state.deployment_mode, &org_id).await?;
    let inserted: Option<String> = sqlx::query_scalar(
        "INSERT INTO organization_memberships (org_id, user_id, role) VALUES ($1, $2, 'member') \
         ON CONFLICT (org_id, user_id) DO NOTHING RETURNING user_id",
    )
    .bind(&org_id)
    .bind(&target_id)
    .fetch_optional(&mut *tx)
    .await?;
    if inserted.is_none() {
        return Err(Error::Conflict("user is already a member".into()));
    }
    // Same stale-grant wipe as `add_member`: an invite is the other path back in.
    delete_org_grants(&mut tx, &org_id, &target_id).await?;
    audit::record_tx(
        &mut tx,
        &org_id,
        &user.user_id,
        "member.invited",
        audit::Context {
            target: Some(&target_id),
            ..Default::default()
        },
    )
    .await?;
    tx.commit().await?;

    Ok(Json(InviteResult {
        user_id: target_id,
        public_key: public_key.as_deref().map(encoding::encode),
    }))
}

#[derive(Serialize)]
struct EnvGrantRef {
    env_id: String,
}

/// `GET /orgs/{org_id}/members/{user_id}/grants` - the ids of this org's environments that `user_id`
/// currently holds a grant to (admin+). The removal flow uses this to enumerate what to re-key.
async fn member_env_grants(
    State(state): State<AppState>,
    user: AuthUser,
    Path((org_id, target)): Path<(String, String)>,
) -> Result<Json<Vec<EnvGrantRef>>> {
    let caller = access(&state.pool, &org_id, &user.user_id).await?.role();
    if !caller.can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to list a member's grants".into(),
        ));
    }
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT eg.env_id FROM environment_grants eg \
         JOIN environments e ON eg.env_id = e.id JOIN projects p ON e.project_id = p.id \
         WHERE p.org_id = $1 AND eg.user_id = $2 ORDER BY eg.env_id",
    )
    .bind(&org_id)
    .bind(&target)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|env_id| EnvGrantRef { env_id })
            .collect(),
    ))
}

/// `POST /orgs/{org_id}/members/{user_id}` - change a member's role (admin+). Changing to or from
/// `owner` requires the caller to be an owner; the last owner cannot be demoted.
async fn update_member(
    State(state): State<AppState>,
    user: AuthUser,
    Path((org_id, target)): Path<(String, String)>,
    Json(body): Json<UpdateMember>,
) -> Result<StatusCode> {
    let caller = access(&state.pool, &org_id, &user.user_id).await?;
    caller.require_write()?;
    let caller = caller.role();
    if !caller.can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to change roles".into(),
        ));
    }
    // Lock the org's owner set for the rest of the transaction so the last-owner guard and the
    // write commit atomically; two owners demoting each other concurrently serialise here.
    let mut tx = state.pool.begin().await?;
    // Recheck under the organisation lock: a concurrent demotion must not leave a stale admin
    // authorised to change another member's role.
    let locked = access_for_update(&mut tx, &org_id, &user.user_id).await?;
    locked.require_write()?;
    let caller = locked.role();
    if !caller.can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to change roles".into(),
        ));
    }
    let owners = lock_owner_count(&mut tx, &org_id).await?;
    let current = member_role(&mut *tx, &org_id, &target).await?;

    if (body.role == Role::Owner || current == Role::Owner) && caller != Role::Owner {
        return Err(Error::Forbidden(
            "only an owner can change the owner role".into(),
        ));
    }
    // A promotion from a stale roster must never demote a newly appointed owner.
    if body
        .expected_role
        .is_some_and(|expected| expected != current)
    {
        return Err(Error::Conflict("member role has changed".into()));
    }
    if current == Role::Owner && body.role != Role::Owner && owners == 1 {
        return Err(Error::Conflict("cannot demote the last owner".into()));
    }

    sqlx::query("UPDATE organization_memberships SET role = $3 WHERE org_id = $1 AND user_id = $2")
        .bind(&org_id)
        .bind(&target)
        .bind(body.role.as_str())
        .execute(&mut *tx)
        .await?;
    audit::record_tx(
        &mut tx,
        &org_id,
        &user.user_id,
        "member.role_changed",
        audit::Context {
            target: Some(&target),
            detail: Some(body.role.as_str()),
            ..Default::default()
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::OK)
}

/// A machine token revoked by a member removal (names, never secrets - the raw token is
/// shown only at creation and must never appear here).
#[derive(Serialize)]
struct RevokedTokenRef {
    token_id: String,
    name: String,
    env_id: String,
}

/// The removal receipt: what a member removal revoked, so the team knows which shared machine
/// tokens to recreate.
#[derive(Serialize)]
struct RemovalReceipt {
    revoked_tokens: Vec<RevokedTokenRef>,
    grants_deleted: i64,
}

/// `DELETE /orgs/{org_id}/members/{user_id}` - remove a member (admin+). Removing an owner requires
/// the caller to be an owner; the last owner cannot be removed.
///
/// Removal revokes every access path the member had, atomically: their `environment_grants` rows
/// and every machine token they created in the org's environments are revoked in the same
/// transaction as the membership delete, so a partial failure cannot leave a half-revoked state.
/// The caller must hold a grant to every environment the target could decrypt that someone else
/// also holds - otherwise the removal fails with `409` naming those environments, rather than
/// proceeding with silently skipped rotations. This checks for the grant row a caller able to
/// re-key would have; the server cannot tell whether a sealed key opens, so it catches a client
/// that skipped a rotation, not an admin set on getting past it.
async fn remove_member(
    State(state): State<AppState>,
    user: AuthUser,
    Path((org_id, target)): Path<(String, String)>,
) -> Result<(StatusCode, Json<RemovalReceipt>)> {
    let caller = access(&state.pool, &org_id, &user.user_id).await?;
    caller.require_write()?;
    let caller = caller.role();
    if !caller.can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to remove members".into(),
        ));
    }
    // Lock the org's owner set for the rest of the transaction so the last-owner guard and the
    // delete commit atomically; two owners removing each other concurrently serialise here.
    let mut tx = state.pool.begin().await?;
    // Recheck under the organisation lock: a concurrent demotion must not leave a stale admin
    // authorised to remove another member.
    let locked = access_for_update(&mut tx, &org_id, &user.user_id).await?;
    locked.require_write()?;
    let caller = locked.role();
    if !caller.can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to remove members".into(),
        ));
    }
    let owners = lock_owner_count(&mut tx, &org_id).await?;
    let current = member_role(&mut *tx, &org_id, &target).await?;

    if current == Role::Owner {
        if caller != Role::Owner {
            return Err(Error::Forbidden("only an owner can remove an owner".into()));
        }
        if owners == 1 {
            return Err(Error::Conflict("cannot remove the last owner".into()));
        }
    }

    // The caller must be able to re-key every environment the target could decrypt: without a
    // rotation the target's cached vault keys stay valid, so an environment the caller cannot
    // open is a hard failure naming it, never a silent skip. The exception is an environment
    // nobody else holds: nobody could re-key it, and nobody else can write a secret there for the
    // target's key to read, so demanding a rotation would only make the target unremovable. Only
    // current members count as holders here: a pre-fix removal can leave a grant row for a
    // departed user, and counting it would 409 a removal nobody remaining can re-key for.
    let target_envs: Vec<String> = sqlx::query_scalar(
        "SELECT eg.env_id FROM environment_grants eg \
         JOIN environments e ON eg.env_id = e.id JOIN projects p ON e.project_id = p.id \
         WHERE p.org_id = $1 AND eg.user_id = $2 \
           AND EXISTS (SELECT 1 FROM environment_grants peer \
                       JOIN organization_memberships m \
                         ON m.org_id = $1 AND m.user_id = peer.user_id \
                       WHERE peer.env_id = eg.env_id AND peer.user_id <> $2) \
         ORDER BY eg.env_id",
    )
    .bind(&org_id)
    .bind(&target)
    .fetch_all(&mut *tx)
    .await?;
    if !target_envs.is_empty() {
        let caller_envs: Vec<String> = sqlx::query_scalar(
            "SELECT eg.env_id FROM environment_grants eg \
             JOIN environments e ON eg.env_id = e.id JOIN projects p ON e.project_id = p.id \
             WHERE p.org_id = $1 AND eg.user_id = $2",
        )
        .bind(&org_id)
        .bind(&user.user_id)
        .fetch_all(&mut *tx)
        .await?;
        let held: HashSet<&str> = caller_envs.iter().map(String::as_str).collect();
        let missing: Vec<&str> = target_envs
            .iter()
            .map(String::as_str)
            .filter(|env| !held.contains(env))
            .collect();
        if !missing.is_empty() {
            return Err(Error::Conflict(format!(
                "cannot complete removal: you hold no grant to environment(s) {}; \
                 ask a member who holds them to share each environment with you and retry, \
                 or to perform the removal themselves",
                missing.join(", ")
            )));
        }
    }

    // The target's grants die with the membership: re-adding them later starts grantless, and
    // only an explicit re-share restores decryption capability.
    let grants_deleted = delete_org_grants(&mut tx, &org_id, &target).await?;

    // Every machine token the target created in this org's environments dies too: they saw the
    // raw token and generated the machine keypair, so only revocation evicts them. Personal
    // (non-org) environments are not ours to revoke and are left untouched. Expired tokens are
    // revoked too (not the active predicate), so "removed member means revoked" has no exceptions.
    let revoked: Vec<(String, String, String)> = sqlx::query_as(
        "UPDATE machine_tokens mt SET revoked_at = now() \
         FROM environments e, projects p \
         WHERE mt.env_id = e.id AND e.project_id = p.id AND p.org_id = $1 \
           AND mt.created_by = $2 AND mt.revoked_at IS NULL \
         RETURNING mt.id, mt.name, mt.env_id",
    )
    .bind(&org_id)
    .bind(&target)
    .fetch_all(&mut *tx)
    .await?;

    sqlx::query("DELETE FROM organization_memberships WHERE org_id = $1 AND user_id = $2")
        .bind(&org_id)
        .bind(&target)
        .execute(&mut *tx)
        .await?;
    // Each revoked token audits as `token.revoked` like a manual revocation (plus the token
    // name, so the team knows what to recreate); the removal itself carries the counts.
    for (token_id, name, env_id) in &revoked {
        audit::record_tx(
            &mut tx,
            &org_id,
            &user.user_id,
            "token.revoked",
            audit::Context {
                target: Some(token_id),
                env_id: Some(env_id),
                detail: Some(name),
            },
        )
        .await?;
    }
    let detail = format!(
        "removed {} grant(s), revoked {} token(s)",
        grants_deleted,
        revoked.len()
    );
    audit::record_tx(
        &mut tx,
        &org_id,
        &user.user_id,
        "member.removed",
        audit::Context {
            target: Some(&target),
            detail: Some(&detail),
            ..Default::default()
        },
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::OK,
        Json(RemovalReceipt {
            revoked_tokens: revoked
                .into_iter()
                .map(|(token_id, name, env_id)| RevokedTokenRef {
                    token_id,
                    name,
                    env_id,
                })
                .collect(),
            grants_deleted: grants_deleted as i64,
        }),
    ))
}

/// True only for the `user_id` foreign-key violation - the referenced user does not exist. Scoped
/// to that one constraint by name so an unrelated FK failure (e.g. a racing org deletion breaking
/// the `org_id` reference) isn't misreported as "user not found".
fn is_user_fk_violation(e: &sqlx::Error) -> bool {
    matches!(
        e,
        sqlx::Error::Database(db)
            if db.code().as_deref() == Some("23503")
                && db.constraint() == Some("organization_memberships_user_fk")
    )
}

#[cfg(test)]
mod tests {
    use super::{LifecycleState, Role};

    #[test]
    fn role_ordering_gates_management() {
        assert!(Role::Owner.can_manage_members());
        assert!(Role::Admin.can_manage_members());
        assert!(!Role::Member.can_manage_members());
        assert!(Role::Owner.rank() > Role::Admin.rank());
        assert!(Role::Admin.rank() > Role::Member.rank());
    }

    #[test]
    fn role_text_round_trips() {
        for role in [Role::Owner, Role::Admin, Role::Member] {
            assert_eq!(Role::from_db(role.as_str()).unwrap(), role);
        }
        assert!(Role::from_db("root").is_err());
    }

    #[test]
    fn lifecycle_states_fail_closed_for_writes() {
        assert_eq!(
            LifecycleState::from_db("active").unwrap(),
            LifecycleState::Active
        );
        assert_eq!(
            LifecycleState::from_db("deleting").unwrap(),
            LifecycleState::Deleting
        );
        assert_eq!(
            LifecycleState::from_db("deleted").unwrap(),
            LifecycleState::Deleted
        );
        assert!(matches!(
            LifecycleState::Deleting.require_write(),
            Err(crate::error::Error::Conflict(_))
        ));
        assert!(matches!(
            LifecycleState::Deleted.require_write(),
            Err(crate::error::Error::NotFound(_))
        ));
        assert!(LifecycleState::from_db("archived").is_err());
    }
}
