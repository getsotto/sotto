//! Read-only workflow facts scoped to an active Access organisation connection.

use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use crate::access_connections::{active_credential, Issuer};
use crate::access_issuer::AccessIssuer;
use crate::cloud_action_policy::{self, ActionClass, ShadowDecision};
use crate::error::{Error, Result};
use crate::org::Role;
use crate::person_eligibility::{self, EligibilityState};
use crate::state::AppState;

pub(crate) fn routes(cloud_pilot: bool) -> Router<AppState> {
    let routes = Router::new()
        .route("/orgs/{org_id}/members/{user_id}", get(membership))
        .route("/orgs/{org_id}/environments/{env_id}", get(ownership))
        .route(
            "/orgs/{org_id}/environments/{env_id}/members/{user_id}/readiness",
            get(readiness),
        )
        .route(
            "/orgs/{org_id}/environments/{env_id}/members/{user_id}/grant-status",
            get(grant_status),
        )
        .route(
            "/orgs/{org_id}/environments/{env_id}/members/{user_id}/grant-deadline-status",
            get(grant_deadline_status),
        );
    let routes = if cloud_pilot {
        routes
            .route(
                "/orgs/{org_id}/members/{user_id}/eligibility",
                get(eligibility),
            )
            .route(
                "/orgs/{org_id}/environments/{env_id}/members/{user_id}/reviewer-threshold",
                post(reviewer_threshold).layer(DefaultBodyLimit::max(8192)),
            )
    } else {
        routes
    };
    routes.layer(middleware::map_response(async |mut response: Response| {
        let unauthorized = response.status() == StatusCode::UNAUTHORIZED;
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if unauthorized {
            headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }))
}

#[derive(Serialize)]
struct Membership {
    role: Option<Role>,
}

#[derive(Serialize)]
struct Ownership {
    environment_belongs: bool,
}

#[derive(Serialize, sqlx::FromRow)]
struct GrantStatus {
    member: bool,
    grant_present: bool,
}

#[derive(Serialize)]
struct Readiness {
    environment_belongs: bool,
    #[serde(flatten)]
    grant: GrantStatus,
    reviewer_available: bool,
}

async fn snapshot(pool: &PgPool) -> Result<Transaction<'static, Postgres>> {
    let mut tx = pool.begin().await?;
    // Include credential validity and every returned fact in the same consistent view.
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

pub(crate) async fn authorised_snapshot(
    pool: &PgPool,
    issuer: &AccessIssuer,
    org_id: &str,
    headers: &HeaderMap,
) -> Result<Transaction<'static, Postgres>> {
    let (scheme, credential) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .ok_or(Error::Unauthorized)?;
    if !scheme.eq_ignore_ascii_case("Bearer") || !credential.starts_with("sac_") {
        return Err(Error::Unauthorized);
    }

    let mut tx = snapshot(pool).await?;
    if !active_credential(&mut tx, issuer, org_id, credential).await? {
        return Err(Error::Unauthorized);
    }
    Ok(tx)
}

async fn member_role(db: &mut PgConnection, org_id: &str, user_id: &str) -> Result<Option<Role>> {
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM organization_memberships WHERE org_id = $1 AND user_id = $2",
    )
    .bind(org_id)
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    role.as_deref().map(Role::from_db).transpose()
}

async fn require_environment(db: &mut PgConnection, org_id: &str, env_id: &str) -> Result<()> {
    let belongs: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM environments e JOIN projects p ON p.id = e.project_id
                       WHERE e.id = $1 AND p.org_id = $2)",
    )
    .bind(env_id)
    .bind(org_id)
    .fetch_one(db)
    .await?;
    if !belongs {
        return Err(Error::NotFound("environment not found".into()));
    }
    Ok(())
}

async fn grant_facts(
    db: &mut PgConnection,
    org_id: &str,
    env_id: &str,
    user_id: &str,
) -> Result<GrantStatus> {
    sqlx::query_as(
        "SELECT m.user_id IS NOT NULL AS member, g.user_id IS NOT NULL AS grant_present
         FROM environments e JOIN projects p ON p.id = e.project_id
         LEFT JOIN organization_memberships m ON m.org_id = p.org_id AND m.user_id = $3
         LEFT JOIN environment_grants g ON g.env_id = e.id AND g.user_id = m.user_id
         WHERE p.org_id = $1 AND e.id = $2",
    )
    .bind(org_id)
    .bind(env_id)
    .bind(user_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| Error::NotFound("environment not found".into()))
}

async fn has_reviewer(db: &mut PgConnection, org_id: &str, user_id: &str) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM organization_memberships
                       WHERE org_id = $1 AND user_id <> $2 AND role IN ('admin', 'owner'))",
    )
    .bind(org_id)
    .bind(user_id)
    .fetch_one(db)
    .await?)
}

async fn membership(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path((org_id, user_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Membership>> {
    let mut tx = authorised_snapshot(&app.pool, &issuer, &org_id, &headers).await?;
    let role = member_role(&mut tx, &org_id, &user_id).await?;
    tx.commit().await?;
    Ok(Json(Membership { role }))
}

#[derive(Serialize)]
struct Eligibility {
    submit: bool,
    review: bool,
    read_history: bool,
    withdraw_own: bool,
    publish: bool,
    relabel: bool,
    unpublish: bool,
}

async fn eligibility(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path((org_id, user_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Eligibility>> {
    let mut tx = authorised_snapshot(&app.pool, &issuer, &org_id, &headers).await?;
    let role = member_role(&mut tx, &org_id, &user_id)
        .await?
        .ok_or_else(|| Error::NotFound("organisation member not found".into()))?;
    let view =
        person_eligibility::load_view_for_policy_in_snapshot(&app, &mut tx, &user_id, None).await?;
    tx.commit().await?;
    if view.state == EligibilityState::Unavailable {
        return Err(Error::NotConfigured(
            "Cloud eligibility is unavailable".into(),
        ));
    }
    let allows =
        |action| cloud_action_policy::decide(action, view.state) == ShadowDecision::Allowed;
    let manage_catalogue =
        role.is_at_least(Role::Admin) && allows(ActionClass::AccessCatalogueManage);
    Ok(Json(Eligibility {
        submit: allows(ActionClass::AccessSubmit),
        review: role.is_at_least(Role::Admin) && allows(ActionClass::AccessReview),
        read_history: allows(ActionClass::AccessHistoryRead),
        withdraw_own: allows(ActionClass::AccessWithdrawOwn),
        publish: manage_catalogue,
        relabel: manage_catalogue,
        unpublish: manage_catalogue,
    }))
}

const MAX_REVIEWER_EVALUATIONS: usize = 50;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewerThresholdRequest {
    threshold: usize,
    #[serde(default, deserialize_with = "candidate_ids_if_present")]
    candidate_ids: Option<Vec<String>>,
}

fn candidate_ids_if_present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Vec<String>>, D::Error> {
    Vec::deserialize(deserializer).map(Some)
}

impl ReviewerThresholdRequest {
    fn validate(&self) -> Result<()> {
        if !(1..=10).contains(&self.threshold) {
            return Err(Error::BadRequest(
                "threshold must be between 1 and 10".into(),
            ));
        }
        if self.candidate_ids.as_ref().is_some_and(|ids| {
            ids.len() > MAX_REVIEWER_EVALUATIONS
                || ids.iter().any(|id| id.is_empty() || id.contains('\0'))
        }) {
            return Err(Error::BadRequest(
                "candidate_ids must contain at most 50 valid IDs".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ReviewerThresholdStatus {
    Sufficient,
    Insufficient,
    TemporarilyUnknown,
}

impl ReviewerThresholdStatus {
    fn assess(threshold: usize, eligible: usize, possible: usize) -> Self {
        if eligible >= threshold {
            Self::Sufficient
        } else if eligible + possible < threshold {
            Self::Insufficient
        } else {
            Self::TemporarilyUnknown
        }
    }
}

#[derive(Serialize)]
struct ReviewerThresholdResponse {
    status: ReviewerThresholdStatus,
}

async fn reviewer_threshold(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path((org_id, env_id, user_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    body: std::result::Result<Json<ReviewerThresholdRequest>, JsonRejection>,
) -> Result<Json<ReviewerThresholdResponse>> {
    let mut tx = authorised_snapshot(&app.pool, &issuer, &org_id, &headers).await?;
    let Json(request) =
        body.map_err(|_| Error::BadRequest("invalid reviewer threshold request".into()))?;
    request.validate()?;
    let status =
        reviewer_threshold_in_snapshot(&app, &mut tx, &org_id, &env_id, &user_id, request).await?;
    tx.commit().await?;
    Ok(Json(ReviewerThresholdResponse { status }))
}

async fn reviewer_threshold_in_snapshot(
    app: &AppState,
    tx: &mut Transaction<'_, Postgres>,
    org_id: &str,
    env_id: &str,
    user_id: &str,
    request: ReviewerThresholdRequest,
) -> Result<ReviewerThresholdStatus> {
    require_environment(tx, org_id, env_id).await?;
    if member_role(tx, org_id, user_id).await?.is_none() {
        return Err(Error::NotFound("member not found".into()));
    }

    // At most a threshold's worth of extra IDs is needed to bound the possible result.
    let candidates: Vec<String> = sqlx::query_scalar(
        "SELECT user_id FROM organization_memberships
         WHERE org_id = $1 AND user_id <> $2 AND role IN ('admin', 'owner')
           AND ($3::text[] IS NULL OR user_id = ANY($3))
         ORDER BY user_id LIMIT $4",
    )
    .bind(org_id)
    .bind(user_id)
    .bind(request.candidate_ids.as_deref())
    .bind((MAX_REVIEWER_EVALUATIONS + request.threshold) as i64)
    .fetch_all(&mut **tx)
    .await?;

    let mut eligible = 0;
    let mut possible = candidates.len();
    let mut status = ReviewerThresholdStatus::assess(request.threshold, eligible, possible);
    if status != ReviewerThresholdStatus::TemporarilyUnknown {
        return Ok(status);
    }

    let snapshot_time =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM transaction_timestamp()))::bigint")
            .fetch_one(&mut **tx)
            .await?;

    for candidate in candidates.iter().take(MAX_REVIEWER_EVALUATIONS) {
        if status != ReviewerThresholdStatus::TemporarilyUnknown {
            break;
        }
        let view = person_eligibility::load_view_for_policy_in_snapshot(
            app,
            tx,
            candidate,
            Some(snapshot_time),
        )
        .await?;
        if view.state != EligibilityState::Unavailable {
            possible -= 1;
            if cloud_action_policy::decide(ActionClass::AccessReview, view.state)
                == ShadowDecision::Allowed
            {
                eligible += 1;
            }
        }
        status = ReviewerThresholdStatus::assess(request.threshold, eligible, possible);
    }
    Ok(status)
}

async fn ownership(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path((org_id, env_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Json<Ownership>> {
    let mut tx = authorised_snapshot(&app.pool, &issuer, &org_id, &headers).await?;
    require_environment(&mut tx, &org_id, &env_id).await?;
    tx.commit().await?;
    Ok(Json(Ownership {
        environment_belongs: true,
    }))
}

async fn readiness(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path((org_id, env_id, user_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Json<Readiness>> {
    let mut tx = authorised_snapshot(&app.pool, &issuer, &org_id, &headers).await?;
    let grant = grant_facts(&mut tx, &org_id, &env_id, &user_id).await?;
    let reviewer_available = has_reviewer(&mut tx, &org_id, &user_id).await?;
    tx.commit().await?;
    Ok(Json(Readiness {
        environment_belongs: true,
        grant,
        reviewer_available,
    }))
}

async fn grant_status(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path((org_id, env_id, user_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Result<Json<GrantStatus>> {
    let mut tx = authorised_snapshot(&app.pool, &issuer, &org_id, &headers).await?;
    let grant = grant_facts(&mut tx, &org_id, &env_id, &user_id).await?;
    tx.commit().await?;
    Ok(Json(grant))
}

#[derive(Serialize, sqlx::FromRow)]
struct GrantDeadlineStatus {
    status: String,
    grant_generation: Option<i64>,
    #[serde(skip)]
    deadline_at: Option<String>,
    #[serde(skip)]
    deadline_revision: Option<i64>,
}

#[derive(Serialize)]
struct GrantDeadlineResponse {
    #[serde(flatten)]
    status: GrantDeadlineStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    deadline_at: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deadline_revision: Option<Option<i64>>,
}

#[derive(Deserialize)]
struct DeadlineStatusQuery {
    grant_generation: Option<i64>,
    include_deadline: Option<bool>,
    include_revision: Option<bool>,
}

async fn deadline_status_fact(
    db: &mut PgConnection,
    env_id: &str,
    user_id: &str,
    grant_generation: Option<i64>,
) -> Result<GrantDeadlineStatus> {
    Ok(sqlx::query_as(
        "SELECT CASE
           WHEN g.grant_generation IS NOT NULL AND active.deadline_at <= statement_timestamp() THEN 'overdue'
           WHEN g.grant_generation IS NOT NULL AND active.deadline_at IS NOT NULL THEN 'scheduled'
           WHEN g.grant_generation IS NOT NULL THEN 'permanent'
           WHEN last.removal_confirmed_at IS NOT NULL THEN 'removed'
           ELSE 'unavailable'
         END AS status, COALESCE(g.grant_generation, last.grant_generation) AS grant_generation,
         CASE WHEN recorded.deadline >= TIMESTAMPTZ '0001-01-01T00:00:00Z'
                    AND recorded.deadline < TIMESTAMPTZ '10000-01-01T00:00:00Z'
              THEN to_char(recorded.deadline AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')
         END AS deadline_at, active.deadline_revision
         FROM (VALUES (1)) AS subject(dummy)
         LEFT JOIN environment_grants g ON g.env_id = $1 AND g.user_id = $2
           AND ($3::bigint IS NULL OR g.grant_generation = $3)
         LEFT JOIN assisted_grant_deadlines active ON (active.grant_generation, active.env_id, active.user_id) = (g.grant_generation, g.env_id, g.user_id)
           AND active.removal_confirmed_at IS NULL
         LEFT JOIN LATERAL (
           SELECT grant_generation, removal_confirmed_at, deadline_at FROM assisted_grant_deadlines
           WHERE env_id = $1 AND user_id = $2 AND ($3::bigint IS NULL OR grant_generation = $3)
           ORDER BY grant_generation DESC LIMIT 1
         ) last ON true
         CROSS JOIN LATERAL (VALUES (
             CASE WHEN g.grant_generation IS NOT NULL THEN active.deadline_at
                  WHEN last.removal_confirmed_at IS NOT NULL THEN last.deadline_at END
         )) recorded(deadline)",
    )
    .bind(env_id)
    .bind(user_id)
    .bind(grant_generation)
    .fetch_one(db)
    .await?)
}

async fn grant_deadline_status(
    State(app): State<AppState>,
    Extension(issuer): Issuer,
    Path((org_id, env_id, user_id)): Path<(String, String, String)>,
    Query(query): Query<DeadlineStatusQuery>,
    headers: HeaderMap,
) -> Result<Json<GrantDeadlineResponse>> {
    let mut tx = authorised_snapshot(&app.pool, &issuer, &org_id, &headers).await?;
    require_environment(&mut tx, &org_id, &env_id).await?;
    if member_role(&mut tx, &org_id, &user_id).await?.is_none() {
        return Err(Error::NotFound("member not found".into()));
    }
    let mut status =
        deadline_status_fact(&mut tx, &env_id, &user_id, query.grant_generation).await?;
    tx.commit().await?;
    let deadline_at = if query.include_deadline == Some(true) {
        if status.deadline_at.is_none()
            && matches!(status.status.as_str(), "scheduled" | "overdue" | "removed")
        {
            // A legacy deadline outside the RFC 3339 UTC range cannot confirm an observation.
            status.status = "unavailable".into();
        }
        Some(status.deadline_at.take())
    } else {
        None
    };
    let deadline_revision =
        (query.include_revision == Some(true)).then_some(status.deadline_revision);
    Ok(Json(GrantDeadlineResponse {
        status,
        deadline_at,
        deadline_revision,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn reviewer_threshold_validates_candidate_lists() {
        let parse = |value: serde_json::Value| {
            serde_json::from_value::<ReviewerThresholdRequest>(value).unwrap()
        };
        let unrestricted = parse(serde_json::json!({"threshold": 1}));
        assert!(unrestricted.validate().is_ok());
        assert_eq!(unrestricted.candidate_ids, None);
        let empty = parse(serde_json::json!({"threshold": 10, "candidate_ids": []}));
        assert!(empty.validate().is_ok());
        assert_eq!(empty.candidate_ids, Some(vec![]));
        for value in [
            serde_json::json!({"threshold": 0}),
            serde_json::json!({"threshold": 11}),
            serde_json::json!({"threshold": 1, "candidate_ids": vec!["id"; 51]}),
        ] {
            assert!(parse(value).validate().is_err());
        }
        assert!(serde_json::from_value::<ReviewerThresholdRequest>(
            serde_json::json!({"threshold": 1, "candidate_ids": null})
        )
        .is_err());
        assert!(serde_json::from_value::<ReviewerThresholdRequest>(
            serde_json::json!({"threshold": 1, "candidateIds": []})
        )
        .is_err());
    }

    #[test]
    fn reviewer_threshold_only_reports_uncertainty_when_it_can_change_the_result() {
        use ReviewerThresholdStatus::*;

        assert_eq!(ReviewerThresholdStatus::assess(1, 0, 0), Insufficient);
        assert_eq!(ReviewerThresholdStatus::assess(3, 1, 1), Insufficient);
        assert_eq!(ReviewerThresholdStatus::assess(3, 1, 2), TemporarilyUnknown);
        assert_eq!(ReviewerThresholdStatus::assess(3, 3, 2), Sufficient);
    }

    #[tokio::test]
    async fn readiness_keeps_its_snapshot_when_grants_and_roles_change() {
        let Some(pool) = crate::db::local_test_pool().await else {
            return;
        };
        let org_id = Uuid::new_v4().to_string();
        let env_id = Uuid::new_v4().to_string();
        let requester = Uuid::new_v4().to_string();
        let reviewer = Uuid::new_v4().to_string();

        let mut fixture = pool.begin().await.unwrap();
        sqlx::query(
            "INSERT INTO users (id, oauth_provider, oauth_subject)
             VALUES ($1, 'github', $1), ($2, 'github', $2)",
        )
        .bind(&requester)
        .bind(&reviewer)
        .execute(&mut *fixture)
        .await
        .unwrap();
        sqlx::query("INSERT INTO organizations (id, enc_name) VALUES ($1, decode('01', 'hex'))")
            .bind(&org_id)
            .execute(&mut *fixture)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO organization_memberships (org_id, user_id, role)
             VALUES ($1, $2, 'owner'), ($1, $3, 'admin')",
        )
        .bind(&org_id)
        .bind(&requester)
        .bind(&reviewer)
        .execute(&mut *fixture)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO projects (id, owner_id, org_id, enc_name)
             VALUES ($1, $2, $1, decode('01', 'hex'))",
        )
        .bind(&org_id)
        .bind(&requester)
        .execute(&mut *fixture)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO environments (id, project_id, enc_name)
             VALUES ($1, $2, decode('01', 'hex'))",
        )
        .bind(&env_id)
        .bind(&org_id)
        .execute(&mut *fixture)
        .await
        .unwrap();
        fixture.commit().await.unwrap();

        let mut read = snapshot(&pool).await.unwrap();
        let initial = grant_facts(&mut read, &org_id, &env_id, &requester)
            .await
            .unwrap();
        assert!(initial.member);
        assert!(!initial.grant_present);

        let mut writer = pool.begin().await.unwrap();
        sqlx::query(
            "INSERT INTO environment_grants (env_id, user_id, enc_vault_key)
             VALUES ($1, $2, decode('01', 'hex'))",
        )
        .bind(&env_id)
        .bind(&requester)
        .execute(&mut *writer)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE organization_memberships SET role = 'member' WHERE org_id = $1 AND user_id = $2",
        )
        .bind(&org_id)
        .bind(&reviewer)
        .execute(&mut *writer)
        .await
        .unwrap();
        writer.commit().await.unwrap();

        assert!(has_reviewer(&mut read, &org_id, &requester).await.unwrap());
        read.commit().await.unwrap();
        let mut fresh = snapshot(&pool).await.unwrap();
        assert!(!has_reviewer(&mut fresh, &org_id, &requester).await.unwrap());
        assert!(
            grant_facts(&mut fresh, &org_id, &env_id, &requester)
                .await
                .unwrap()
                .grant_present
        );
        fresh.commit().await.unwrap();

        let mut deadline = pool.begin().await.unwrap();
        assert_eq!(
            deadline_status_fact(&mut deadline, &env_id, &requester, None)
                .await
                .unwrap()
                .status,
            "permanent"
        );
        sqlx::query(
            "INSERT INTO assisted_grant_deadlines (grant_generation, env_id, user_id, deadline_at)
             SELECT grant_generation, env_id, user_id, now() + interval '1 day'
             FROM environment_grants WHERE env_id = $1 AND user_id = $2",
        )
        .bind(&env_id)
        .bind(&requester)
        .execute(&mut *deadline)
        .await
        .unwrap();
        assert_eq!(
            deadline_status_fact(&mut deadline, &env_id, &requester, None)
                .await
                .unwrap()
                .status,
            "scheduled"
        );
        sqlx::query("UPDATE assisted_grant_deadlines SET deadline_at = statement_timestamp() WHERE env_id = $1")
            .bind(&env_id)
            .execute(&mut *deadline)
            .await
            .unwrap();
        assert_eq!(
            deadline_status_fact(&mut deadline, &env_id, &requester, None)
                .await
                .unwrap()
                .status,
            "overdue"
        );
        sqlx::query("DELETE FROM environment_grants WHERE env_id = $1 AND user_id = $2")
            .bind(&env_id)
            .bind(&requester)
            .execute(&mut *deadline)
            .await
            .unwrap();
        assert_eq!(
            deadline_status_fact(&mut deadline, &env_id, &requester, None)
                .await
                .unwrap()
                .status,
            "unavailable"
        );
        sqlx::query(
            "UPDATE assisted_grant_deadlines SET removal_confirmed_at = now() WHERE env_id = $1",
        )
        .bind(&env_id)
        .execute(&mut *deadline)
        .await
        .unwrap();
        assert_eq!(
            deadline_status_fact(&mut deadline, &env_id, &requester, None)
                .await
                .unwrap()
                .status,
            "removed"
        );
        sqlx::query(
            "INSERT INTO environment_grants (env_id, user_id, enc_vault_key)
             VALUES ($1, $2, decode('01', 'hex'))",
        )
        .bind(&env_id)
        .bind(&requester)
        .execute(&mut *deadline)
        .await
        .unwrap();
        assert_eq!(
            deadline_status_fact(&mut deadline, &env_id, &requester, None)
                .await
                .unwrap()
                .status,
            "permanent"
        );
        deadline.rollback().await.unwrap();

        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(&org_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM users WHERE id IN ($1, $2)")
            .bind(&requester)
            .bind(&reviewer)
            .execute(&pool)
            .await
            .unwrap();
    }
}
