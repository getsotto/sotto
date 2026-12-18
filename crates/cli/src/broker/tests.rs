use reqwest::{header::CONTENT_TYPE, Method};

use super::*;
use crate::broker_grants::Policy;

const KEY: &str = "synthetic-broker-test-key";
const PROMPT: &[u8] = br#"{"model":"test-model","input":"Fixture prompt","max_output_tokens":64}"#;

fn with_broker(provider: &str, test: impl FnOnce(&Broker<'_>)) {
    let directory = tempfile::tempdir().unwrap();
    let approvals = ApprovalStore::open(directory.path()).unwrap();
    let project = "fixture-project";
    let root = "fixture-root";
    let grant = approvals
        .broker_create(
            project,
            root,
            Policy {
                provider: provider.into(),
                credential: "FIXTURE_API_KEY".into(),
                environment: "dev".into(),
                vault_binding: "fixture".into(),
                models: vec!["test-model".into()],
                ttl_seconds: 60,
                max_requests: 3,
                max_output_tokens: 64,
                total_output_tokens: 192,
            },
        )
        .unwrap();
    test(&Broker {
        client: Client::builder().no_proxy().build().unwrap(),
        approvals: &approvals,
        project,
        root,
        id: &grant.id,
        deadline: None,
    });
}

fn unlock(_: &Grant) -> Option<Zeroizing<Vec<u8>>> {
    Some(Zeroizing::new(KEY.as_bytes().to_vec()))
}

fn openai_response(first: &str, second: &str) -> Value {
    json!({
        "object": "response",
        "status": "completed",
        "id": "fixture-response-id",
        "metadata": {"ignored": "fixture metadata"},
        "output": [
            {"type": "reasoning", "summary": [{"type": "summary_text", "text": "fixture reasoning"}]},
            {
                "type": "message",
                "status": "completed",
                "role": "assistant",
                "content": [
                    {"type": "output_text", "text": first, "annotations": [{"title": "fixture citation"}]},
                    {"type": "output_text", "text": second}
                ]
            }
        ]
    })
}

fn stored_grant(broker: &Broker<'_>) -> Grant {
    let mut grants = broker
        .approvals
        .broker_list(broker.project, broker.root)
        .unwrap();
    assert_eq!(grants.len(), 1);
    grants.pop().unwrap()
}

#[test]
fn openai_dispatches_a_fixed_text_request_and_returns_only_text() {
    with_broker("openai", |broker| {
        let response = broker.handle(
            PROMPT,
            |grant| {
                assert_eq!(grant.credential, "FIXTURE_API_KEY");
                assert_eq!(grant.environment, "dev");
                unlock(grant)
            },
            |request| {
                assert_eq!(request.timeout(), Some(&Duration::from_secs(90)));
                assert_eq!(request.method(), Method::POST);
                assert_eq!(
                    request.url().as_str(),
                    "https://api.openai.com/v1/responses"
                );
                let headers = request.headers();
                assert_eq!(headers.len(), 2);
                assert_eq!(headers[CONTENT_TYPE], "application/json");
                let authorisation = &headers[reqwest::header::AUTHORIZATION];
                assert_eq!(authorisation.to_str().unwrap(), format!("Bearer {KEY}"));
                assert!(authorisation.is_sensitive());
                let body = request.body().unwrap().as_bytes().unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(body).unwrap(),
                    json!({
                        "model": "test-model",
                        "input": "Fixture prompt",
                        "max_output_tokens": 64,
                        "store": false,
                        "stream": false,
                    })
                );
                Some(openai_response("Fixture", " answer"))
            },
        );
        assert_eq!(response, json!({"text":"Fixture answer"}));
    });
}

#[test]
fn suppresses_a_reflected_key_across_text_blocks() {
    with_broker("openai", |broker| {
        let (first, second) = KEY.split_at(10);
        let response = broker.handle(PROMPT, unlock, |_| Some(openai_response(first, second)));
        assert_eq!(response, json!({"error":"provider_error"}));
    });
}

#[test]
fn transport_failure_charges_the_request_and_exhausts_the_grant() {
    with_broker("openai", |broker| {
        for requests in 1..=3 {
            let response = broker.handle(PROMPT, unlock, |_| None);
            assert_eq!(response, json!({"error":"provider_error"}));
            let grant = stored_grant(broker);
            assert_eq!(grant.requests, requests);
            assert_eq!(grant.reserved_output_tokens, requests * 64);
        }
        let response = broker.handle(
            PROMPT,
            |_| panic!("exhausted grant reached unlock"),
            |_| panic!("exhausted grant reached transport"),
        );
        assert_eq!(response, json!({"error":"denied"}));
        assert_eq!(stored_grant(broker).requests, 3);
    });
}

#[test]
fn extra_fields_are_rejected_before_unlock_and_dispatch() {
    with_broker("openai", |broker| {
        for (field, value) in [
            ("url", json!("https://example.invalid/fixture")),
            ("headers", json!({"x-fixture": "fixture header"})),
            ("tools", json!([])),
            ("stream", json!(true)),
            ("store", json!(true)),
        ] {
            let mut input: Value = serde_json::from_slice(PROMPT).unwrap();
            input[field] = value;
            let response = broker.handle(
                &serde_json::to_vec(&input).unwrap(),
                |_| panic!("unknown field reached unlock"),
                |_| panic!("unknown field reached transport"),
            );
            assert_eq!(response, json!({"error":"invalid_request"}), "{field}");
        }
        assert_eq!(stored_grant(broker).requests, 0);
    });
}

#[test]
fn revocation_during_unlock_prevents_dispatch() {
    with_broker("openai", |broker| {
        let response = broker.handle(
            PROMPT,
            |grant| {
                broker
                    .approvals
                    .broker_revoke(broker.project, Some(broker.root), &grant.id)
                    .unwrap();
                unlock(grant)
            },
            |_| panic!("revoked grant reached transport"),
        );
        assert_eq!(response, json!({"error":"denied"}));
        let grant = stored_grant(broker);
        assert!(grant.revoked);
        assert_eq!((grant.requests, grant.reserved_output_tokens), (0, 0));
    });
}

#[test]
fn oversized_frames_stop_processing_without_dispatch() {
    let mut input = vec![b' '; FRAME as usize - 1];
    input.push(b'\n');
    input.extend(std::iter::repeat_n(b' ', FRAME as usize));
    input.extend_from_slice(b"\nnext frame\n");
    let mut output = Vec::new();
    let mut handled = 0;
    frames(input.as_slice(), &mut output, |line| {
        handled += 1;
        assert_eq!(line.len() as u64, FRAME);
        json!({"text":"fixture"})
    })
    .unwrap();
    assert_eq!(handled, 1);
    let replies: Vec<Value> = serde_json::Deserializer::from_slice(&output)
        .into_iter()
        .collect::<serde_json::Result<_>>()
        .unwrap();
    assert_eq!(
        replies,
        [
            json!({"text":"fixture"}),
            json!({"error":"invalid_request"})
        ]
    );
}

#[test]
fn response_reader_rejects_oversized_json() {
    let mut body = b"null".to_vec();
    body.resize(RESPONSE as usize, b' ');
    assert_eq!(read_response(body.as_slice()), Some(Value::Null));
    body.push(b' ');
    assert_eq!(read_response(body.as_slice()), None);
}

#[test]
fn lookup_uses_granted_environment_and_checks_lock_each_time() {
    use crate::{keychain::MemoryKeychain, session, vault::Vault};
    let store = Store::open_in_memory().unwrap();
    let keys = MemoryKeychain::default();
    session::init(&store, &keys, b"test password", Duration::from_secs(3600)).unwrap();
    let master = session::current_master_key(&keys).unwrap().unwrap();
    let pair = session::account_keypair(&store, &master).unwrap();
    let project = Vault::create_project(&store, &pair, "test").unwrap();
    let mut config = Config {
        project_id: project.id,
        project: "test".into(),
        environment: "dev".into(),
        org_id: None,
    };
    let app = App::new(&store, &keys);
    app.set(&config, "TEST_KEY", b"fixture").unwrap();
    app.set(&config, "OTHER", b"unrelated").unwrap();
    config.environment = "different".into();
    let binding = vault_binding(&store, &config.project_id, "dev").unwrap();
    let read = || lookup(&store, &keys, &config, "dev", "TEST_KEY", &binding);
    assert_eq!(read().unwrap().as_slice(), b"fixture");
    assert!(lookup(&store, &keys, &config, "dev", "MISSING", &binding).is_none());
    let mut dev = config.clone();
    dev.environment = "dev".into();
    app.set(&dev, "TEST_KEY", b"rotated").unwrap();
    assert_eq!(read().unwrap().as_slice(), b"rotated");
    store
        .transaction(|tx| {
            tx.execute(
                "UPDATE environments SET name='archived' WHERE name='dev'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    Vault::create_environment(&store, &pair, &dev.project_id, "dev").unwrap();
    app.set(&dev, "TEST_KEY", b"replacement").unwrap();
    assert!(read().is_none(), "grant followed the replacement vault");
    let new_binding = vault_binding(&store, &config.project_id, "dev").unwrap();
    let new_read = || lookup(&store, &keys, &config, "dev", "TEST_KEY", &new_binding);
    assert_eq!(new_read().unwrap().as_slice(), b"replacement");
    session::lock(&keys).unwrap();
    assert!(new_read().is_none());
}

#[test]
fn anthropic_routes_only_to_messages_and_uses_its_own_credentials() {
    with_broker("anthropic", |broker| {
        let reply = broker.handle(PROMPT, unlock, |request| {
            assert_eq!(request.timeout(), Some(&Duration::from_secs(90)));
            assert_eq!(request.method(), Method::POST);
            assert_eq!(
                request.url().as_str(),
                "https://api.anthropic.com/v1/messages"
            );
            assert_eq!(request.headers()["x-api-key"], KEY);
            assert!(request.headers()["x-api-key"].is_sensitive());
            assert_eq!(request.headers()["anthropic-version"], "2023-06-01");
            assert!(!request.headers().contains_key(AUTHORIZATION));
            let body: Value =
                serde_json::from_slice(request.body().unwrap().as_bytes().unwrap()).unwrap();
            assert_eq!(
                body,
                crate::broker_anthropic::body("test-model", "Fixture prompt", 64)
            );
            Some(json!({
                "type":"message",
                "role":"assistant",
                "stop_reason":"end_turn",
                "content":[{"type":"text","text":"ok"}]
            }))
        });
        assert_eq!(reply, json!({"text":"ok"}));
        let wrong = broker.handle(PROMPT, unlock, |_| Some(openai_response("wrong", "format")));
        assert_eq!(wrong, json!({"error":"provider_error"}));
        assert_eq!(stored_grant(broker).reserved_output_tokens, 128);
    });
}

#[test]
fn expired_workload_cannot_reserve_or_dispatch() {
    with_broker("openai", |broker| {
        let runner = Broker {
            deadline: Some(1),
            client: broker.client.clone(),
            ..*broker
        };
        let response = runner.handle(PROMPT, unlock, |_| {
            panic!("expired workload reached provider")
        });
        assert_eq!(response, json!({"error":"denied"}));
        assert_eq!(stored_grant(&runner).requests, 0);
    });
}

fn delegate_fixture(broker: &Broker<'_>) -> Grant {
    broker
        .approvals
        .broker_delegate(
            broker.project,
            broker.root,
            broker.id,
            crate::broker_grants::Delegation {
                access: crate::broker_grants::AccessBinding::fixture(),
                request_id: uuid::Uuid::new_v4(),
                model: "test-model".into(),
                ttl_seconds: 30,
                max_requests: 2,
                max_output_tokens: 64,
                total_output_tokens: 128,
            },
        )
        .unwrap()
}

#[test]
fn parent_revocation_blocks_a_live_delegated_broker_before_unlock() {
    with_broker("openai", |broker| {
        let child = delegate_fixture(broker);
        let runner = Broker {
            id: &child.id,
            client: broker.client.clone(),
            ..*broker
        };
        let response = runner.handle_checked(
            PROMPT,
            |_| Some(true),
            unlock,
            |_| Some(openai_response("o", "k")),
        );
        assert_eq!(response, json!({"text":"ok"}));
        broker
            .approvals
            .broker_revoke(broker.project, Some(broker.root), broker.id)
            .unwrap();
        let denied = runner.handle(
            PROMPT,
            |_| panic!("unexpected unlock"),
            |_| panic!("unexpected dispatch"),
        );
        assert_eq!(denied, json!({"error":"denied"}));
        let grants = broker
            .approvals
            .broker_list(broker.project, broker.root)
            .unwrap();
        assert_eq!(grants.len(), 2);
        assert!(grants
            .iter()
            .all(|g| g.revoked && g.requests == 1 && g.reserved_output_tokens == 64));
    });
}

#[test]
fn unavailable_access_is_transient_but_an_absent_grant_revokes_the_child() {
    with_broker("openai", |broker| {
        let child = delegate_fixture(broker);
        let runner = Broker {
            id: &child.id,
            client: broker.client.clone(),
            ..*broker
        };
        for (status, error) in [
            (None, "unavailable"),
            (Some(false), "denied"),
            (Some(true), "denied"),
        ] {
            let reply = runner.handle_checked(
                PROMPT,
                |binding| {
                    assert_eq!(binding.subject, "user");
                    assert_ne!(status, Some(true), "revoked children must fail locally");
                    status
                },
                |_| panic!("unexpected unlock"),
                |_| panic!("unexpected dispatch"),
            );
            assert_eq!(reply, json!({"error":error}));
        }
        let grants = broker
            .approvals
            .broker_list(broker.project, broker.root)
            .unwrap();
        assert!(grants.iter().all(|g| g.requests == 0
            && g.reserved_output_tokens == 0
            && g.revoked == g.parent_id.is_some()));
    });
}

#[test]
fn legacy_delegation_without_an_issuer_cannot_dispatch() {
    with_broker("openai", |broker| {
        let id = uuid::Uuid::new_v4().to_string();
        broker.approvals.connection.execute(
            "INSERT INTO broker_delegations
             (id,parent_id,request_id,model,expires_at_ms,max_requests,max_output_tokens,total_output_tokens)
             SELECT ?1,id,?2,'test-model',expires_at_ms,1,64,64 FROM broker_grants WHERE id=?3",
            rusqlite::params![id,uuid::Uuid::new_v4().to_string(),broker.id],
        ).unwrap();
        let runner = Broker {
            id: &id,
            client: broker.client.clone(),
            ..*broker
        };
        let reply = runner.handle_checked(
            PROMPT,
            |_| panic!("unexpected status request"),
            |_| panic!("unexpected unlock"),
            |_| panic!("unexpected dispatch"),
        );
        assert_eq!(reply, json!({"error":"denied"}));
        assert!(broker
            .approvals
            .broker_list(broker.project, broker.root)
            .unwrap()
            .iter()
            .all(|grant| grant.requests == 0));
    });
}

#[test]
fn access_recovery_and_a_lost_reply_preserve_shared_reservations() {
    with_broker("openai", |broker| {
        let child = delegate_fixture(broker);
        let runner = Broker {
            id: &child.id,
            client: broker.client.clone(),
            ..*broker
        };
        let unavailable = runner.handle_checked(
            PROMPT,
            |_| None,
            |_| panic!("unexpected unlock"),
            |_| panic!("unexpected dispatch"),
        );
        assert_eq!(unavailable, json!({"error":"unavailable"}));

        // The provider succeeded, but the client disappeared before reading its reply.
        let mut dispatches = 0;
        let input = [PROMPT, b"\n", PROMPT, b"\n"].concat();
        let mut closed = [0_u8; 0];
        let error = frames(&input[..], &mut closed[..], |line| {
            let response = runner.handle_checked(
                line,
                |_| Some(true),
                unlock,
                |_| {
                    dispatches += 1;
                    Some(openai_response("o", "k"))
                },
            );
            assert_eq!(response, json!({"text":"ok"}));
            response
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
        assert_eq!(dispatches, 1);

        let reopened = ApprovalStore::open(broker.approvals.data_dir()).unwrap();
        let recovered = Broker {
            approvals: &reopened,
            ..runner
        };
        let denied = recovered.handle_checked(
            PROMPT,
            |_| Some(false),
            |_| panic!("revoked grant unlocked"),
            |_| panic!("revoked grant dispatched"),
        );
        assert_eq!(denied, json!({"error":"denied"}));
        let grants = reopened.broker_list(broker.project, broker.root).unwrap();
        assert_eq!(grants.len(), 2);
        for grant in grants {
            assert_eq!(grant.requests, 1);
            assert_eq!(grant.reserved_output_tokens, 64);
            assert_eq!(grant.revoked, grant.id == child.id);
        }
    });
}
