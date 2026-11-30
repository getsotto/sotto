//! Signed read of connection and completed purge evidence for a prior Access link.

use axum::extract::{OriginalUri, Path, Request, State};
use axum::http::header;
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Serialize;
use sqlx::PgPool;

use crate::access_connections::Issuer;
use crate::access_proof;
use crate::error::{Error, Result};
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/orgs/{org_id}/connection-status", get(status))
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ConnectionStatus {
    Connected,
    Disconnected,
    DeletionPending,
    Purged,
}

#[derive(Serialize)]
struct StatusResponse {
    status: ConnectionStatus,
}

async fn status(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path(org_id): Path<String>,
    OriginalUri(target): OriginalUri,
    request: Request,
) -> impl axum::response::IntoResponse {
    let result = async {
        let key = issuer.deployment_proof_key();
        let (proof, _) = access_proof::verify(&key, request, target, false).await?;
        access_proof::consume(&app.pool, &key, proof).await?;
        let state = lookup(&app.pool, &org_id, &issuer.connection_registration()).await?;
        Ok::<_, Error>(Json(StatusResponse { status: state }))
    }
    .await;
    ([(header::CACHE_CONTROL, "no-store")], result)
}

/// Resolve scope and lifecycle in one snapshot so a concurrent disconnect or purge cannot
/// produce an answer assembled from two different states.
async fn lookup(pool: &PgPool, org_id: &str, registration: &[u8]) -> Result<ConnectionStatus> {
    let state: Option<Option<String>> = sqlx::query_scalar(
        "SELECT CASE
           WHEN e.org_id IS NOT NULL AND (o.id IS NULL OR o.lifecycle_state = 'deleted') THEN 'purged'
           WHEN e.org_id IS NOT NULL THEN NULL
           WHEN o.lifecycle_state = 'deleting' THEN 'deletion_pending'
           WHEN o.lifecycle_state = 'active' AND l.outcome = 'active'
                AND c.active_attempt_id IS NOT NULL AND c.registration = $2 THEN 'connected'
           WHEN o.lifecycle_state = 'active' AND l.outcome IN ('disconnected', 'superseded')
                AND c.org_id IS NOT NULL
                AND (c.active_attempt_id IS NULL OR c.registration <> $2) THEN 'disconnected'
         END
         FROM (SELECT $1::text AS org_id) scope
         LEFT JOIN access_prior_links l ON l.org_id = scope.org_id AND l.registration = $2
         LEFT JOIN access_purge_evidence e ON e.org_id = scope.org_id AND e.registration = $2
         LEFT JOIN organizations o ON o.id = scope.org_id
         LEFT JOIN access_org_connections c ON c.org_id = scope.org_id
         WHERE l.org_id IS NOT NULL OR e.org_id IS NOT NULL",
    )
    .bind(org_id)
    .bind(registration)
    .fetch_optional(pool)
    .await?;
    match state {
        Some(Some(value)) => match value.as_str() {
            "connected" => Ok(ConnectionStatus::Connected),
            "disconnected" => Ok(ConnectionStatus::Disconnected),
            "deletion_pending" => Ok(ConnectionStatus::DeletionPending),
            "purged" => Ok(ConnectionStatus::Purged),
            _ => Err(Error::Internal("unknown Access status projection".into())),
        },
        None => Err(Error::NotFound("Access connection not found".into())),
        Some(None) => Err(Error::NotConfigured(
            "Access connection status is unavailable".into(),
        )),
    }
}
