//! Recheck the consenting member's current environment grant without fetching vault material.

use super::*;
use crate::{
    config::Config,
    keychain::Keychain,
    paths,
    remote::{auth, config::GlobalConfig, workflow_auth::https_origin},
};
use reqwest::blocking::Client;
use std::{io::Read, path::Path, time::Duration};
use zeroize::Zeroizing;

pub struct AccessBinding {
    pub issuer: String,
    pub subject: String,
    pub organisation: String,
    pub environment: String,
}

#[derive(serde::Deserialize)]
struct Status {
    user_id: String,
    org_id: String,
    project_id: String,
    environment_id: String,
    grant_present: bool,
}

impl AccessBinding {
    fn session(&self, keychain: &dyn Keychain) -> Option<Zeroizing<String>> {
        auth::bound_session(keychain, &self.issuer, &self.subject)
    }

    fn matches(&self, project: &str, status: Status) -> Option<bool> {
        (status.user_id == self.subject
            && status.org_id == self.organisation
            && status.environment_id == self.environment
            && status.project_id == project)
            .then_some(status.grant_present)
    }

    fn endpoint(&self, login: &GlobalConfig, organisation: Option<&str>) -> Option<reqwest::Url> {
        if organisation != Some(self.organisation.as_str()) {
            return None;
        }
        let mut url = https_origin(login.server_url.as_deref()?)?;
        if url != https_origin(&self.issuer)?
            || login.last_user_id.as_deref() != Some(&self.subject)
            || self.environment.is_empty()
            || self.environment == "."
            || self.environment == ".."
        {
            return None;
        }
        url.path_segments_mut().ok()?.clear().extend([
            "environments",
            &self.environment,
            "grant-status",
        ]);
        Some(url)
    }

    /// Only the saved login origin may receive the session. A workflow override
    /// or project file must never select a different destination.
    pub fn current(
        &self,
        client: &Client,
        data: &Path,
        config: &Config,
        keychain: &dyn Keychain,
    ) -> Option<bool> {
        let login = GlobalConfig::load_from(&paths::config_file(data)).ok()??;
        let url = self.endpoint(&login, config.org_id.as_deref())?;
        let session = self.session(keychain)?;
        let response = client
            .get(url)
            .bearer_auth(session.as_str())
            .header("sotto-api-version", "1")
            .header("Cache-Control", "no-cache")
            .timeout(Duration::from_secs(5))
            .send()
            .ok()?;
        if response.status() != reqwest::StatusCode::OK {
            return None;
        }
        let mut body = Vec::new();
        response.take(16385).read_to_end(&mut body).ok()?;
        if body.len() > 16384 {
            return None;
        }
        self.matches(&config.project_id, serde_json::from_slice(&body).ok()?)
    }
}

impl ApprovalStore {
    pub(crate) fn broker_binding(&self, id: &str) -> Result<AccessBinding> {
        Ok(self.connection.query_row(
            "SELECT issuer, subject, organisation, environment FROM broker_online_delegations WHERE id=?1",
            [id],
            |row| Ok(AccessBinding {
                issuer: row.get(0)?,
                subject: row.get(1)?,
                organisation: row.get(2)?,
                environment: row.get(3)?,
            }),
        )?)
    }
}

#[cfg(test)]
impl AccessBinding {
    pub(crate) fn fixture() -> Self {
        Self {
            issuer: "https://issuer.example.test".into(),
            organisation: "team".into(),
            subject: "user".into(),
            environment: "env".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn broker_login_uses_the_same_https_origin_as_access() {
        let kc = crate::keychain::MemoryKeychain::default();
        let mut binding = AccessBinding::fixture();
        auth::store_login(&kc, &binding.issuer, &binding.subject, "fixture").unwrap();
        binding.issuer = "https://ISSUER.example.test:443/".into();
        assert!(binding.session(&kc).is_some());
        binding.issuer = "https://issuer.example.test:8443".into();
        assert!(binding.session(&kc).is_none());
    }

    #[test]
    fn unrelated_login_cannot_supply_a_broker_session() {
        let kc = crate::keychain::MemoryKeychain::default();
        let binding = AccessBinding::fixture();
        auth::store_login(&kc, &binding.issuer, &binding.subject, "fixture-one").unwrap();
        assert!(binding.session(&kc).is_some());
        auth::store_login(
            &kc,
            "https://other.example.test",
            &binding.subject,
            "fixture-two",
        )
        .unwrap();
        assert!(binding.session(&kc).is_none());
        auth::store_login(&kc, &binding.issuer, "other-user", "fixture-three").unwrap();
        assert!(binding.session(&kc).is_none());
        auth::store_login(&kc, &binding.issuer, &binding.subject, "fixture-one").unwrap();
        auth::store_session(&kc, "fixture-other").unwrap();
        assert!(binding.session(&kc).is_none());
    }

    #[test]
    fn only_the_original_login_and_organisation_can_select_a_status_route() {
        let binding = AccessBinding::fixture();
        let mut login = GlobalConfig {
            server_url: Some(binding.issuer.clone()),
            last_user_id: Some(binding.subject.clone()),
            ..Default::default()
        };
        assert_eq!(
            binding.endpoint(&login, Some("team")).unwrap().as_str(),
            "https://issuer.example.test/environments/env/grant-status"
        );
        assert!(binding.endpoint(&login, None).is_none());
        assert!(binding.endpoint(&login, Some("other")).is_none());
        login.last_user_id = Some("other".into());
        assert!(binding.endpoint(&login, Some("team")).is_none());
        login.last_user_id = Some(binding.subject.clone());
        for origin in [
            "https://other.example.test",
            "http://issuer.example.test",
            "https://issuer.example.test/path",
        ] {
            login.server_url = Some(origin.into());
            assert!(binding.endpoint(&login, Some("team")).is_none());
        }
    }

    #[test]
    fn only_a_matching_response_is_authoritative() {
        let binding = AccessBinding::fixture();
        let status = || Status {
            user_id: "user".into(),
            org_id: "team".into(),
            environment_id: "env".into(),
            project_id: "project".into(),
            grant_present: true,
        };
        assert_eq!(binding.matches("project", status()), Some(true));
        assert_eq!(
            binding.matches(
                "project",
                Status {
                    grant_present: false,
                    ..status()
                }
            ),
            Some(false)
        );
        for wrong in [
            Status {
                user_id: "other".into(),
                ..status()
            },
            Status {
                org_id: "other".into(),
                ..status()
            },
            Status {
                project_id: "other".into(),
                ..status()
            },
            Status {
                environment_id: "other".into(),
                ..status()
            },
        ] {
            assert_eq!(binding.matches("project", wrong), None);
        }
    }
}
