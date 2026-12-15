use super::*;
use serde_json::{json, Value};

// Synthetic RS256 fixture signed once with a disposable key. Only the public key is retained.
const N: &str = "1UxVjaKMS0eaKgM6BJqVzztxh8DWlwyoePm916N6uPxBH8-_mzC0Rvx7G0idkv3TutVfd8gaAbKBPF9gFYEvmYQnyhPNZ_Z3mPGKaQau36xWdnSZz9Cq3dXkqhKdxpHbQB3KXYnLIvaXRn9f5OCHHMl1Yyf6xX3kirjTjkVG8iw4w2ynjeSD4fP2f1grcZ-wk6bhiUPrehEIjOlijFnyxRJWHan0UjnLZ-AXeLSHvFB95QtCPj5rtJmJEOUeyOcN_THHe4ksT4t_aL1ohCLfNaKZDiZ1yS7Sn-mRHq6gij8fMYUXYWiiA3II9drAiQPNtVDo1X9wYHJHAQ8vR4t_UQ";
const SIGNATURE:&str="FCymCgwQTc1Wywn_R5Kf7azrS24U0z9g20jyvB7lvigh3lys34ZviPjUaZTTcS1P_63JiDQvirVBa6ICxHLDXq5x3d8Fxgas8tr8wB5dJZrgLiHijDSdiGoY8dnYzYJBt5yKkD4PgSrcMPPeudVG9QkaKgw5NHEezWkQnd5WRmmf_1NwDSOjbWtpMC1hOUqfSEzsnymW-G6SrgB6OJ5j7dnnvBNJAd4AKnXnqNKIl70ouXXGADP73WQ0VgJRmrVNDifpxugHJVrKa2Cyy709PxuFaNV65thGTc034pYTa-tTZivZb38RWDIPK_jE0Ghp89nCGDjBCncus32buckJ3w";
const CLAIMS: &str = r#"{"iss":"https://token.actions.githubusercontent.com","aud":"sotto:ci:evaluation","jti":"test-id","iat":1000,"nbf":999,"exp":1300,"repository_id":"42","repository_owner_id":"23","workflow_ref":"owner/repo/.github/workflows/eval.yml@refs/heads/main","ref":"refs/heads/main","event_name":"push","run_id":"123","run_attempt":"1"}"#;

fn keys() -> KeySet {
    serde_json::from_value(
        json!({"keys":[{"kid":"test","kty":"RSA","alg":"RS256","use":"sig","n":N,"e":"AQAB"}]}),
    )
    .unwrap()
}
fn policy() -> GithubPolicy {
    GithubPolicy {
        repository_id: 42,
        owner_id: 23,
        workflow_ref: "owner/repo/.github/workflows/eval.yml@refs/heads/main".into(),
    }
}
fn token(payload: &str) -> String {
    format!(
        "{}.{}.{}",
        B64.encode(r#"{"alg":"RS256","kid":"test"}"#),
        B64.encode(payload),
        SIGNATURE
    )
}

#[test]
fn signed_identity_exposes_only_verified_metadata() {
    let raw = token(CLAIMS);
    let claims = Token::parse(&raw).unwrap().authenticate(&keys()).unwrap();
    let id = claims
        .check(&policy(), "sotto:ci:evaluation", 1000)
        .unwrap();
    assert_eq!(
        json!(id),
        json!({"repository_id":42,"owner_id":23,"workflow_ref":policy().workflow_ref,
 "run_id":123,"run_attempt":1,"expires_at":1300})
    );
    assert!(claims.check(&policy(), "sotto:ci:other", 1000).is_none());
    assert!(claims
        .check(&policy(), "sotto:ci:evaluation", 1300)
        .is_none());
}

#[test]
fn altered_payload_and_wrong_signing_key_fail() {
    let raw = token(&CLAIMS.replace("123", "124"));
    assert!(Token::parse(&raw).unwrap().authenticate(&keys()).is_none());
    let raw = token(CLAIMS);
    let parsed = Token::parse(&raw).unwrap();
    let mut set = keys();
    set.keys[0].kid = "other".into();
    assert!(parsed.authenticate(&set).is_none());
    set.keys[0].kid = "test".into();
    set.keys[0].usage = "enc".into();
    assert!(parsed.authenticate(&set).is_none());
    for header in [
        r#"{"alg":"none","kid":"test"}"#,
        r#"{"alg":"RS256","kid":"test","crit":["other"]}"#,
    ] {
        assert!(Token::parse(&format!("{}.e30.AA", B64.encode(header))).is_none());
    }
}

#[test]
fn policy_requires_direct_push_with_exact_owner_repository_workflow_and_time() {
    for (field, value) in [
        ("iss", json!("https://example.invalid")),
        ("aud", json!("wrong")),
        ("jti", json!("")),
        ("iat", json!(1001)),
        ("nbf", json!(1001)),
        ("exp", json!(1601)),
        ("repository_id", json!("7")),
        ("repository_owner_id", json!("9")),
        ("ref", json!("refs/heads/other")),
        ("event_name", json!("pull_request_target")),
        (
            "job_workflow_ref",
            json!("other/repo/.github/workflows/eval.yml@refs/heads/main"),
        ),
        (
            "workflow_ref",
            json!("owner/repo/.github/workflows/other.yml@refs/heads/main"),
        ),
        ("run_attempt", json!("0")),
        ("run_id", json!("bad")),
    ] {
        let mut value_set: Value = serde_json::from_str(CLAIMS).unwrap();
        value_set[field] = value;
        let claims: Claims = serde_json::from_value(value_set).unwrap();
        assert!(
            claims
                .check(&policy(), "sotto:ci:evaluation", 1000)
                .is_none(),
            "{field}"
        );
    }
}

#[test]
fn no_network_needed_to_reject_invalid_or_expired_identity() {
    let temp = tempfile::tempdir().unwrap();
    let store = ApprovalStore::open(temp.path()).unwrap();
    let mut verifier = Verifier {
        keys: Some((Instant::now(), keys())),
    };
    for input in [
        "not-a-token".into(),
        token(CLAIMS),
        "x".repeat(TOKEN_LIMIT + 1),
    ] {
        assert!(verifier
            .verify(|| Ok(&store), &policy(), "sotto:ci:evaluation", &input)
            .is_err());
    }
}

#[test]
fn at_signs_in_workflow_names_and_branches_are_literal() {
    let mut policy = policy();
    policy.workflow_ref =
        "owner/repo/.github/workflows/eval@host.yml@refs/heads/main@release".into();
    policy.validate().unwrap();
    let mut claims: Claims = serde_json::from_str(CLAIMS).unwrap();
    claims.workflow_ref.clone_from(&policy.workflow_ref);
    claims.git_ref = "refs/heads/main@release".into();
    assert!(claims.check(&policy, "sotto:ci:evaluation", 1000).is_some());
}
