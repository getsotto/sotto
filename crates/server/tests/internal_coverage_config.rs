//! Startup configuration for internal coverage grants. This runs in its own test binary because it
//! sets process environment variables that other tests must not observe.

use sotto_server::config::Config;

#[test]
fn startup_rejects_an_internal_coverage_token_shared_with_billing_operators() {
    let shared = "shared-operator-credential-0123456789";
    std::env::set_var("DATABASE_URL", "postgres://sotto@127.0.0.1:5432/sotto");
    std::env::set_var("SOTTO_DEPLOYMENT_MODE", "cloud");
    std::env::set_var("SOTTO_INTERNAL_COVERAGE_OPERATOR_TOKEN", shared);
    std::env::set_var("SOTTO_BILLING_OPERATOR_TOKEN", shared);
    let Err(error) = Config::from_env() else {
        panic!("a shared billing operator credential must stop startup");
    };
    assert!(
        error
            .to_string()
            .contains("SOTTO_INTERNAL_COVERAGE_OPERATOR_TOKEN must not be reused"),
        "unexpected startup error: {error}"
    );

    std::env::set_var(
        "SOTTO_BILLING_OPERATOR_TOKEN",
        "separate-billing-operator-credential-01",
    );
    Config::from_env().expect("distinct credentials are accepted");
}
