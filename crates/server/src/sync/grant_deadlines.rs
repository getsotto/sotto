//! Assisted removal deadlines are tied to the current grant generation.

use axum::extract::{Path, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};

use crate::auth::AuthUser;
use crate::error::{Error, Result};
use crate::org::{self, Role};
use crate::org_deletion::normalise_rfc3339_timestamp;
use crate::state::AppState;
use crate::sync::access::env_access;

const MANAGE_MESSAGE: &str = "must be an admin or owner to manage grant deadlines";

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/environments/{env_id}/grant-deadlines", get(list))
        .route(
            "/environments/{env_id}/grant-deadlines/{user_id}",
            put(update),
        )
}

#[derive(Serialize, sqlx::FromRow)]
struct Deadline {
    user_id: String,
    grant_generation: i64,
    deadline_revision: Option<i64>,
    deadline_at: Option<String>,
    status: String,
}

#[derive(Serialize)]
struct DeadlineList {
    items: Vec<Deadline>,
}

#[derive(Deserialize)]
struct DeadlineUpdate {
    grant_generation: i64,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    deadline_revision: Option<i64>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    deadline_at: Option<String>,
}

const DEADLINE_VIEW: &str = r#"
    SELECT g.user_id, g.grant_generation, NULLIF(g.last_deadline_revision, -1) AS deadline_revision,
           to_char(d.deadline_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS deadline_at,
           CASE WHEN d.deadline_at IS NULL THEN 'permanent'
                WHEN d.deadline_at <= statement_timestamp() THEN 'overdue'
                ELSE 'scheduled' END AS status
    FROM environment_grants g
    LEFT JOIN assisted_grant_deadlines d
      ON (d.grant_generation, d.env_id, d.user_id) = (g.grant_generation, g.env_id, g.user_id)
      AND d.removal_confirmed_at IS NULL
    WHERE g.env_id = $1
"#;

async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Path(env_id): Path<String>,
) -> Result<Json<DeadlineList>> {
    let (_, access) = env_access(&state, &env_id, &user.user_id).await?;
    if !access.can_manage_structure() {
        return Err(Error::Forbidden(MANAGE_MESSAGE.into()));
    }
    let mut tx = state.pool.begin().await?;
    if let Some(org_id) = access.org_id() {
        let locked = org::access_for_update(&mut tx, org_id, &user.user_id).await?;
        if !locked.role().is_at_least(Role::Admin) {
            return Err(Error::Forbidden(MANAGE_MESSAGE.into()));
        }
    }
    let items = sqlx::query_as::<_, Deadline>(&format!("{DEADLINE_VIEW} ORDER BY g.user_id"))
        .bind(&env_id)
        .fetch_all(&mut *tx)
        .await?;
    require_keyholder(items.iter().any(|grant| grant.user_id == user.user_id))?;
    tx.commit().await?;
    Ok(Json(DeadlineList { items }))
}

async fn update(
    State(state): State<AppState>,
    user: AuthUser,
    Path((env_id, user_id)): Path<(String, String)>,
    Json(body): Json<DeadlineUpdate>,
) -> Result<Json<Deadline>> {
    let (_, access) = env_access(&state, &env_id, &user.user_id).await?;
    access.require_manage_structure(MANAGE_MESSAGE)?;
    let mut tx = state.pool.begin().await?;
    access
        .require_manage_structure_tx(&mut tx, MANAGE_MESSAGE)
        .await?;
    lock_environment(&mut tx, &env_id).await?;

    let holders: Vec<(String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT user_id, grant_generation, NULLIF(last_deadline_revision, -1) \
         FROM environment_grants WHERE env_id = $1 AND user_id IN ($2, $3) \
         ORDER BY user_id FOR UPDATE",
    )
    .bind(&env_id)
    .bind(&user.user_id)
    .bind(&user_id)
    .fetch_all(&mut *tx)
    .await?;
    require_keyholder(holders.iter().any(|(id, ..)| id == &user.user_id))?;
    if !holders.contains(&(
        user_id.clone(),
        body.grant_generation,
        body.deadline_revision,
    )) {
        return Err(stale_deadline());
    }

    let revision: i64 = sqlx::query_scalar(
        "UPDATE environment_grants SET last_deadline_revision = last_deadline_revision + 1 \
         WHERE grant_generation = $1 RETURNING last_deadline_revision",
    )
    .bind(body.grant_generation)
    .fetch_one(&mut *tx)
    .await?;
    if let Some(deadline) = body.deadline_at {
        let normalised = normalise_rfc3339_timestamp(
            &mut tx,
            &deadline,
            "deadline_at must be an RFC 3339 timestamp",
        )
        .await?;
        // Offsets and PostgreSQL precision rounding can cross the four-digit UTC year boundary.
        let in_range: bool = sqlx::query_scalar(
            "SELECT $1::timestamptz >= TIMESTAMPTZ '0001-01-01T00:00:00Z' \
                    AND $1::timestamptz < TIMESTAMPTZ '10000-01-01T00:00:00Z'",
        )
        .bind(&deadline)
        .fetch_one(&mut *tx)
        .await?;
        if !in_range {
            return Err(Error::BadRequest(
                "deadline_at must have a four-digit UTC year".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO assisted_grant_deadlines \
             (grant_generation, env_id, user_id, deadline_at, deadline_revision) \
             VALUES ($1, $2, $3, $4::timestamptz, $5) \
             ON CONFLICT (grant_generation) DO UPDATE SET \
             deadline_at = EXCLUDED.deadline_at, deadline_revision = EXCLUDED.deadline_revision",
        )
        .bind(body.grant_generation)
        .bind(&env_id)
        .bind(&user_id)
        .bind(normalised)
        .bind(revision)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query("DELETE FROM assisted_grant_deadlines WHERE grant_generation = $1")
            .bind(body.grant_generation)
            .execute(&mut *tx)
            .await?;
    }

    let item = sqlx::query_as::<_, Deadline>(&format!("{DEADLINE_VIEW} AND g.user_id = $2"))
        .bind(&env_id)
        .bind(&user_id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(item))
}

pub(super) async fn lock_environment(
    tx: &mut Transaction<'_, Postgres>,
    env_id: &str,
) -> Result<i64> {
    sqlx::query_scalar("SELECT revision FROM environments WHERE id = $1 FOR UPDATE")
        .bind(env_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| Error::NotFound("environment not found".into()))
}

pub(super) fn require_keyholder(has_grant: bool) -> Result<()> {
    if !has_grant {
        return Err(Error::Forbidden("must hold an environment grant".into()));
    }
    Ok(())
}

pub(super) fn stale_deadline() -> Error {
    Error::Precondition(
        "grant generation or deadline revision is stale; refresh grant deadlines".into(),
    )
}
