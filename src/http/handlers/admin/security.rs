//! Security: the settings and a short health check.

use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::wordr::{admin_path, bots, options, security, users};

pub async fn index(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let settings = security::settings().await?;
    let https = options::get_or("home", "").await?.starts_with("https://");
    let debug = std::env::var("APP_DEBUG").is_ok_and(|value| value == "true");
    let checks = [
        (
            https,
            "The site address uses HTTPS.",
            "The site address is not HTTPS; passwords can be read on the way.",
        ),
        (
            !debug,
            "Debug mode is off.",
            "Debug mode is on; set APP_DEBUG=false in production.",
        ),
        (
            admin_path::current().await? != admin_path::DEFAULT,
            "The admin address is not the default.",
            "The admin is at the default address.",
        ),
        (
            users::find_by_login("admin").await?.is_none(),
            "No account is called admin.",
            "An account is called admin, the first name attackers try.",
        ),
        (
            settings.attempts > 0,
            "Accounts lock after wrong passwords.",
            "Accounts never lock after wrong passwords.",
        ),
        (
            !settings.xmlrpc,
            "XML-RPC is off.",
            "XML-RPC is on; turn it off if no app uses it.",
        ),
    ];
    let data = context! {
        settings => Value::from_serialize(&settings),
        block_ai => options::get_or("security_block_ai", "0").await? == "1",
        blocked_bots => options::get_or("security_blocked_bots", "").await?,
        ai_bots => bots::AI.join(", "),
        checks => checks.iter().map(|(ok, good, bad)| context! { ok => *ok, message => if *ok { good } else { bad } }).collect::<Vec<_>>(),
    };

    page("security.html", &session, &me, data).await
}

#[laravel::input]
pub struct SecurityForm {
    attempts: Option<i64>,
    lockout_minutes: Option<i64>,
    password_min: Option<i64>,
    xmlrpc: Option<String>,
    hide_users: Option<String>,
    lock_files: Option<String>,
    hsts: Option<String>,
    block_ai: Option<String>,
    blocked_bots: Option<String>,
}

pub async fn update(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "manage_options").await?;

    let input = request.parse::<SecurityForm>()?;
    let flag = |value: &Option<String>| if value.is_some() { "1" } else { "0" };

    // Out of range values are clamped when read.
    options::set("security_attempts", &input.attempts.unwrap_or(5).to_string()).await?;
    options::set(
        "security_lockout_minutes",
        &input.lockout_minutes.unwrap_or(15).to_string(),
    )
    .await?;
    options::set("security_password_min", &input.password_min.unwrap_or(8).to_string()).await?;
    options::set("security_xmlrpc", flag(&input.xmlrpc)).await?;
    options::set("security_hide_users", flag(&input.hide_users)).await?;
    options::set("security_lock_files", flag(&input.lock_files)).await?;
    options::set("security_hsts", flag(&input.hsts)).await?;
    options::set("security_block_ai", flag(&input.block_ai)).await?;
    options::set(
        "security_blocked_bots",
        &bots::parse(&input.blocked_bots.unwrap_or_default()).join("\n"),
    )
    .await?;

    Ok(back(&session, "/wordr-admin/security", "Security settings saved."))
}
