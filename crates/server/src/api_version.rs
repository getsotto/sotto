//! Version selection for the Sotto HTTP API. Existing clients always default to v1.

use axum::extract::{MatchedPath, Request};
use axum::http::{header::VARY, HeaderValue};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::Error;

const HEADER: &str = "sotto-api-version";
const V1: HeaderValue = HeaderValue::from_static("1");

pub(crate) async fn negotiate(path: MatchedPath, request: Request, next: Next) -> Response {
    // Infrastructure, browser redirects and provider callbacks have separate contracts.
    match path.as_str() {
        "/health"
        | "/health/ready"
        | "/auth/github/login"
        | "/auth/github/callback"
        | "/billing/refunds/{request_id}/review"
        | "/billing/refunds/{request_id}/resolve"
        | "/billing/refunds/{request_id}/process"
        | "/billing/webhook"
        | "/webhooks/resend" => return next.run(request).await,
        p if p.starts_with("/ops/")
            || p.starts_with("/telemetry/")
            || p.starts_with("/integrations/") =>
        {
            return next.run(request).await;
        }
        _ => {}
    }

    let mut versions = request.headers().get_all(HEADER).iter();
    let mut response = match (versions.next(), versions.next()) {
        (None, None) => next.run(request).await,
        (Some(version), None) if version == V1 => next.run(request).await,
        _ => Error::BadRequest("Expected a single Sotto-API-Version header with value 1".into())
            .into_response(),
    };
    response.headers_mut().insert(HEADER, V1);
    response
        .headers_mut()
        .append(VARY, HeaderValue::from_static(HEADER));
    response
}
