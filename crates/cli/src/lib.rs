//! Sotto CLI library - the local, end-to-end-encrypted secret store behind the `sotto` binary.
//!
//! M2 is local-only (no server, sync, or sharing). The store holds ciphertext and mirrors the
//! server schema so M3 sync is additive.
//!
//! - [`config`] - the committed, secret-free `sotto.toml` project config
//! - [`store`] - the local SQLite store of encrypted rows + version history
//! - [`vault`] - crypto orchestration (sotto-core over the store): the key hierarchy + E2EE secrets
//! - [`keychain`] - OS keychain abstraction (with an in-memory mock for tests)
//! - [`session`] - identity setup, unlock/lock, and the TTL master-key session
//! - [`commands`] - the testable command layer (secret operations) behind the binary
//! - [`paths`] - store / data-directory locations
//! - [`error`] - CLI errors with documented exit codes

pub mod account;
pub mod agent_approvals;
mod agent_ephemeral;
pub mod agent_history;
pub mod agent_mcp;
pub mod agent_policy;
pub mod agent_results;
pub mod agent_runner;
pub mod agent_sessions;
pub mod agent_tasks;
pub mod broker;
mod broker_anthropic;
pub mod broker_grants;
mod broker_openai;
pub mod clipboard;
pub mod commands;
pub mod config;
pub mod dotenv;
pub mod error;
pub mod export;
pub mod feedback;
pub mod keychain;
pub mod paths;
pub mod prompts;
pub mod remote;
mod runner_http;
pub mod session;
pub mod store;
pub mod theme;
pub mod tui;
pub mod vault;
pub mod workload;
mod workload_replay;
