//! Postgres connection pool and schema migrations.

use sqlx::postgres::{PgPool, PgPoolOptions};

use crate::error::{Error, Result};

/// Connect to Postgres and build a connection pool.
pub async fn connect(database_url: &str) -> Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(8)
        .connect(database_url)
        .await
        .map_err(Into::into)
}

/// Apply all pending schema migrations (embedded from `migrations/`).
pub async fn migrate(pool: &PgPool) -> Result<()> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .map_err(|e| Error::Migrate(e.to_string()))
}

/// Connect to an opted-in local database before a test can migrate or write fixture data.
#[cfg(test)]
pub(crate) async fn local_test_pool() -> Option<PgPool> {
    if std::env::var("SOTTO_RUN_DB_TESTS").as_deref() != Ok("1") {
        eprintln!("skipping PostgreSQL fixture: set SOTTO_RUN_DB_TESTS=1");
        return None;
    }

    let url =
        std::env::var("DATABASE_URL").expect("DATABASE_URL is required when SOTTO_RUN_DB_TESTS=1");
    let options: sqlx::postgres::PgConnectOptions = url.parse().expect("parse DATABASE_URL");
    assert!(
        matches!(
            options.get_host(),
            "localhost" | "127.0.0.1" | "::1" | "[::1]"
        ),
        "refusing to run PostgreSQL fixture against a non-local host"
    );

    let pool = PgPoolOptions::new()
        .connect_with(options)
        .await
        .expect("connect to the local test database");
    migrate(&pool)
        .await
        .expect("migrate the local test database");
    Some(pool)
}
