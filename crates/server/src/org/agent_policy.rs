use axum::extract::{Path, Request, State};
use axum::http::header::{HeaderValue, CACHE_CONTROL};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, MethodRouter};
use axum::Json;
use serde::{Deserialize, Serialize};

use super::{access_for_update, access_from_row};
use crate::audit;
use crate::auth::AuthUser;
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::sync::validate_id;

pub(super) fn routes() -> MethodRouter<AppState> {
    get(read).put(write).layer(middleware::from_fn(no_store))
}

async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AgentPolicy {
    delegations_enabled: bool,
    revision: i64,
}

async fn read(
    State(state): State<AppState>,
    user: AuthUser,
    Path(org_id): Path<String>,
) -> Result<Json<AgentPolicy>> {
    validate_id(&org_id, "org_id")?;
    let row: Option<(String, String, bool, i64)> = sqlx::query_as(
        "SELECT m.role, o.lifecycle_state, o.agent_delegations_enabled, o.agent_policy_revision \
         FROM organizations o JOIN organization_memberships m ON m.org_id = o.id \
         WHERE o.id = $1 AND m.user_id = $2",
    )
    .bind(&org_id)
    .bind(&user.user_id)
    .fetch_optional(&state.pool)
    .await?;
    let (role, lifecycle, delegations_enabled, revision) =
        row.ok_or_else(|| Error::NotFound("organisation not found".into()))?;
    access_from_row(Some((role, lifecycle)))?;
    Ok(Json(AgentPolicy {
        delegations_enabled,
        revision,
    }))
}

async fn write(
    State(state): State<AppState>,
    user: AuthUser,
    Path(org_id): Path<String>,
    Json(body): Json<AgentPolicy>,
) -> Result<Json<AgentPolicy>> {
    validate_id(&org_id, "org_id")?;
    let mut tx = state.pool.begin().await?;
    let access = access_for_update(&mut tx, &org_id, &user.user_id).await?;
    access.require_write()?;
    if !access.role().can_manage_members() {
        return Err(Error::Forbidden(
            "must be an admin or owner to change agent policy".into(),
        ));
    }
    let revision = sqlx::query_scalar(
        "UPDATE organizations \
         SET agent_delegations_enabled = $2, agent_policy_revision = agent_policy_revision + 1 \
         WHERE id = $1 AND agent_policy_revision = $3 \
         RETURNING agent_policy_revision",
    )
    .bind(&org_id)
    .bind(body.delegations_enabled)
    .bind(body.revision)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| Error::Conflict("agent policy revision has changed".into()))?;

    let detail = format!(
        "delegations_enabled={}, revision={revision}",
        body.delegations_enabled
    );
    audit::record_tx(
        &mut tx,
        &org_id,
        &user.user_id,
        "org.agent_policy_changed",
        audit::Context {
            detail: Some(&detail),
            ..Default::default()
        },
    )
    .await?;
    tx.commit().await?;
    Ok(Json(AgentPolicy { revision, ..body }))
}
