#![allow(dead_code)]

use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

pub const PASSWORD: &str = "correct-horse-battery";

pub fn content(path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/test-content")
        .join(path)
}

pub async fn install(app: &Application) {
    if std::env::var_os("WORDR_TEST_DATABASE_URL").is_some() {
        app.command("migrate:fresh --force").await.assert_successful();
    }

    app.command(&format!("wordr-install --password {PASSWORD}"))
        .await
        .assert_successful();
}

pub async fn login(app: &Application, user: &str) -> TestResponse {
    let response = app.post("/wordr-login").form([("log", user), ("pwd", PASSWORD)]).await;
    response.assert_redirect_to("/wordr-admin");
    response
}

pub async fn add_user(app: &Application, admin: &TestResponse, login_name: &str, role: &str) {
    app.post("/wordr-admin/users")
        .with_cookies_from(admin)
        .form([
            ("login", login_name),
            ("email", &format!("{login_name}@example.com")),
            ("password", PASSWORD),
            ("role", role),
        ])
        .await
        .assert_redirect_to("/wordr-admin/users");
}

pub fn base64(text: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(text)
}
