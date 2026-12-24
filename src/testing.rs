use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    let url: &'static str = std::env::var("WORDR_TEST_DATABASE_URL").map_or("sqlite::memory:", |url| url.leak());
    let connection = match url.split(':').next() {
        Some("postgres" | "postgresql") => "postgres",
        Some("mysql") => "mysql",
        Some("mariadb") => "mariadb",
        _ => "sqlite",
    };

    let application = crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "true"),
            // Set WORDR_TEST_DATABASE_URL to run the tests on a server, one at a time.
            ("DB_CONNECTION", connection),
            ("DATABASE_URL", url),
            (
                "WORDR_CONTENT_DIR",
                concat!(env!("CARGO_MANIFEST_DIR"), "/target/test-content"),
            ),
            ("BCRYPT_ROUNDS", "4"),
            ("BROADCAST_CONNECTION", "discard"),
            ("CACHE_STORE", "memory"),
            ("FEATURE_STORE", "memory"),
            ("INERTIA_SSR", "false"),
            ("MAIL_MAILER", "log"),
            ("OTEL_SDK_DISABLED", "true"),
            ("QUEUE_CONNECTION", "sync"),
            ("SEARCH_ENGINE", "database"),
            ("SESSION_DRIVER", "memory"),
            ("SMS_SENDER", "log"),
            ("WORKFLOW_STORE", "memory"),
        ]);

    // A server keeps counting ids across rolled back tests, so there each test
    // rebuilds the tables instead (see `tests/common`).
    if connection == "sqlite" { application.refresh_database() } else { application }
}
