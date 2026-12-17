//! Sotto sync / API server.
//!
//! The server is **zero-knowledge**: it stores ciphertext (secret names/values/data-keys, wrapped
//! vault keys) plus structural metadata, and never sees plaintext or keys.
//!
//! - [`config`] - server configuration from the environment
//! - [`db`] - Postgres connection pool + migrations
//! - [`auth`] - GitHub OAuth login, sessions, and the [`auth::AuthUser`] request extractor
//! - [`account`] - account crypto-material sync (KDF params, public key, sealed private keys, …)
//! - [`org`] - organisations, memberships, and roles (the team-RBAC substrate)
//! - [`billing`] - Stripe checkout/portal/webhook, assigning the tier entitlements enforce
//! - [`machine`] - per-environment machine tokens (CI / service access)
//! - [`sync`] - projects, environments, and the secret snapshot/batch hot path
//! - [`share`] - one-time / expiring share links (the viral funnel)
//! - [`community`] - cached public GitHub stars/contributors for the landing page
//! - [`telemetry`] - anonymous opt-out version ping (sender + hosted ingest)
//! - [`state`] - shared application state ([`state::AppState`])
//! - [`error`] - server error type

#![allow(clippy::double_must_use)]

pub mod access_connections;
mod access_grant_inventory;
pub mod access_issuer;
mod access_metadata;
mod access_proof;
#[cfg(feature = "e2e-access-protocol")]
#[doc(hidden)]
pub mod access_protocol_fixture;
mod access_status;
pub mod account;
mod api_version;
pub mod audit;
pub mod auth;
pub mod billing;
pub mod billing_catalogue;
pub mod billing_operations;
pub mod billing_recovery_executor;
#[doc(hidden)]
pub mod billing_refunds;
#[doc(hidden)]
pub mod billing_transfer_api;
#[doc(hidden)]
pub mod billing_transfer_ops;
#[doc(hidden)]
pub mod billing_transfer_worker;
#[doc(hidden)]
pub mod billing_transfers;
pub mod clock;
#[doc(hidden)]
pub mod cloud_action_policy;
pub mod cloud_coverage;
pub mod cloud_coverage_authority;
pub mod cloud_coverage_reconciliation;
pub mod cloud_coverage_revalidation;
pub mod cloud_coverage_store;
#[doc(hidden)]
pub mod cloud_operations;
pub mod cloud_provider;
pub mod cloud_provider_refresh;
#[doc(hidden)]
pub mod cloud_provider_refresh_inputs;
#[doc(hidden)]
pub mod cloud_provider_refresh_jobs;
#[doc(hidden)]
pub mod cloud_provider_refresh_worker;
pub mod cloud_provider_stripe;
#[doc(hidden)]
pub mod cloud_provider_stripe_authority;
#[doc(hidden)]
pub mod cloud_provider_stripe_corrections;
#[doc(hidden)]
pub mod cloud_provider_stripe_coverage;
pub mod founding_allocator;
pub mod founding_price_notices;
pub mod founding_schedule;
pub mod founding_schedule_worker;
// Dormant Stripe history transport; it remains unwired until the complete-history contract lands.
#[doc(hidden)]
pub mod cloud_provider_stripe_adapter;
#[doc(hidden)]
pub mod cloud_provider_stripe_event_repair;
pub mod cloud_provider_stripe_event_repair_executor;
#[doc(hidden)]
pub mod cloud_provider_stripe_http;
#[doc(hidden)]
pub mod cloud_provider_stripe_personal_refresh;
#[doc(hidden)]
pub mod cloud_provider_stripe_refresh_executor;
#[doc(hidden)]
pub mod cloud_provider_stripe_renewal_store;
#[doc(hidden)]
pub mod cloud_provider_stripe_renewals;
#[doc(hidden)]
pub mod cloud_provider_stripe_repair;
#[doc(hidden)]
pub mod cloud_provider_stripe_sponsored;
#[doc(hidden)]
pub mod cloud_provider_stripe_sponsored_adapter;
#[doc(hidden)]
pub mod cloud_provider_stripe_sponsored_refresh;
#[doc(hidden)]
pub mod cloud_provider_stripe_sponsored_store;
#[doc(hidden)]
pub mod cloud_retention_lifecycle;
pub mod cloud_shared_retention;
pub mod community;
pub mod config;
pub mod contact_email;
pub mod contact_verification;
pub mod db;
pub mod encoding;
pub mod entitlements;
pub mod error;
#[doc(hidden)]
pub mod export;
pub mod health;
pub mod internal_coverage;
pub mod machine;
#[doc(hidden)]
pub mod notifications;
pub mod org;
pub mod person_eligibility;
pub mod personal_billing;
#[doc(hidden)]
pub mod retention;
#[doc(hidden)]
pub mod retention_ops;
// The lifecycle seam, HTTP adapter, and worker remain doc-hidden: deletion is enabled per
// deployment rather than presented as a stable public API surface, and the internal seam is not
// something an embedder should call directly.
#[doc(hidden)]
pub mod org_deletion;
#[doc(hidden)]
pub mod org_deletion_api;
#[doc(hidden)]
pub mod org_deletion_worker;
// Operational deletion controls stay behind their dedicated bearer token and remain separate from
// the user-facing API. Metrics and operator observations use different secrets by design.
#[doc(hidden)]
pub mod org_deletion_metrics;
#[doc(hidden)]
pub mod org_deletion_ops;
pub mod server_info;
pub mod share;
#[doc(hidden)]
pub mod sponsored_billing;
pub mod sponsored_billing_recovery_executor;
pub mod state;
pub mod sync;
pub mod telemetry;

use axum::middleware;
use axum::Router;

use crate::state::AppState;

/// Build the full application router (health + auth + account + org + sync + share) over the shared
/// state. Shared by the binary and the end-to-end tests so they exercise the same wiring.
///
/// The destructive organisation-deletion routes are the one conditional part of this wiring. They
/// are registered only when [`AppState::organisation_deletion_enabled`] is set, which follows the
/// worker opt-in; a deployment that has not opted in serves `404` for them, exactly as it did
/// before the routes existed. Gating registration rather than checking inside each handler means a
/// route added to [`org_deletion_api`] later cannot become reachable by forgetting the check.
pub fn app(state: AppState) -> Router {
    // Built before `with_state` so the branch is on the flag, not on a per-request extraction.
    let organisation_deletion = if state.organisation_deletion_enabled {
        org_deletion_api::router()
    } else {
        Router::new()
    };
    let billing_transfers = if state.billing_transfers_enabled {
        billing_transfer_api::router()
    } else {
        Router::new()
    };
    let billing_transfer_setup = if state.billing_transfer_setup_enabled {
        billing_transfer_api::setup_router()
    } else {
        Router::new()
    };
    let billing_transfer_ops = if state.billing_transfer_operator_token.is_some() {
        billing_transfer_ops::router()
    } else {
        Router::new()
    };
    let cloud_retention_ops = if state.cloud_retention_operator_token.is_some() {
        retention_ops::router()
    } else {
        Router::new()
    };
    let cloud_retention_purge_ops = if state.cloud_retention_purge_enabled
        && state.cloud_retention_destructive_token.is_some()
        && state.cloud_retention_evidence_hmac_key.is_some()
        && state.cloud_retention_build_sha.is_some()
    {
        retention_ops::purge_router()
    } else {
        Router::new()
    };
    let internal_coverage_ops = if state.internal_coverage_operator_token.is_some() {
        internal_coverage::router()
    } else {
        Router::new()
    };
    let cloud_notice_ops = if state.cloud_retention_operator_token.is_some() {
        notifications::operator_router()
    } else {
        Router::new()
    };
    Router::new()
        .merge(health::router())
        .merge(auth::router())
        .merge(audit::router())
        .merge(entitlements::router())
        .merge(account::router())
        .merge(export::router())
        .merge(person_eligibility::router())
        .merge(org::router())
        .merge(billing::router())
        .merge(billing_transfers)
        .merge(billing_transfer_setup)
        .merge(billing_transfer_ops)
        .merge(cloud_retention_ops)
        .merge(cloud_retention_purge_ops)
        .merge(cloud_notice_ops)
        .merge(internal_coverage_ops)
        .merge(if state.billing_transfer_operator_token.is_some() {
            founding_price_notices::operator_router()
        } else {
            Router::new()
        })
        .merge(machine::router())
        .merge(notifications::router())
        .merge(contact_verification::router())
        .merge(sync::router())
        .merge(share::router())
        .merge(server_info::router())
        .merge(community::router())
        .merge(telemetry::router())
        .merge(org_deletion_metrics::router())
        .merge(cloud_operations::router())
        .merge(org_deletion_ops::router())
        .merge(organisation_deletion)
        // Human hosted action checks are shadow-only in this slice. The middleware records
        // would-deny decisions while existing ACL, grant, lifecycle, and export responses remain
        // unchanged until the later activation gate.
        .layer(middleware::from_fn_with_state(
            state.clone(),
            cloud_action_policy::shadow,
        ))
        .route_layer(middleware::from_fn(api_version::negotiate))
        .with_state(state)
}
