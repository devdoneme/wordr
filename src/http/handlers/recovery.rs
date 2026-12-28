//! "Lost your password?": an emailed link that works once, for one day.

use laravel::http::IntoResponse;
use laravel::prelude::*;
use laravel::view::Html;

use super::admin;
use crate::wordr::users::{self, User};
use crate::wordr::{mail, options, security};

const LIFETIME: i64 = 86_400;

pub async fn lost(session: Session) -> laravel::Result<Html> {
    admin::recovery_page(&session, "lost", None, "", "").await
}

#[laravel::input]
pub struct LostForm {
    log: Option<String>,
}

pub async fn send(session: Session, request: Request) -> laravel::Result<Html> {
    let login = request.parse::<LostForm>()?.log.unwrap_or_default();

    if let Some(user) = users::find_by_login(&login).await? {
        let key = users::random_token()?;
        let stored = format!("{}:{}", laravel::now().timestamp().as_second(), users::sha256(&key));
        crate::wordr::sql("UPDATE wordr_users SET user_activation_key = ? WHERE ID = ?")?
            .bind(stored)
            .bind(user.id)
            .update()
            .await?;

        // The configured address, never the request's Host header, which the sender controls.
        let home = options::get_or("home", "").await?;
        let login: String = user.login.bytes().map(|byte| format!("%{byte:02X}")).collect();
        let body = format!(
            "Someone asked to reset the password of this account. If it was you, open:\n\n\
             {home}/wordr-login/reset?login={login}&key={key}\n\nThe link works for one day. Otherwise ignore this email."
        );
        mail::send(&user.email, "Password reset", &body).await;
    }

    // The same answer either way, so accounts cannot be discovered.
    admin::recovery_page(
        &session,
        "lost",
        Some("If that account exists, we have emailed it a link."),
        "",
        "",
    )
    .await
}

async fn user_for(login: &str, key: &str) -> laravel::Result<Option<User>> {
    let Some(user) = users::find_by_login(login).await? else {
        return Ok(None);
    };
    let stored = crate::wordr::sql("SELECT user_activation_key FROM wordr_users WHERE ID = ?")?
        .bind(user.id)
        .scalar::<String>()
        .await?
        .unwrap_or_default();
    let valid = stored.split_once(':').is_some_and(|(sent, hash)| {
        sent.parse::<i64>()
            .is_ok_and(|sent| laravel::now().timestamp().as_second() - sent < LIFETIME)
            && hash == users::sha256(key)
    });

    Ok(valid.then_some(user))
}

#[laravel::query]
pub struct ResetQuery {
    login: Option<String>,
    key: Option<String>,
}

pub async fn form(session: Session, Query(query): Query<ResetQuery>) -> laravel::Result<Response> {
    let (login, key) = (query.login.unwrap_or_default(), query.key.unwrap_or_default());

    if user_for(&login, &key).await?.is_none() {
        return Ok(
            admin::recovery_page(&session, "lost", Some("That link is invalid or has expired."), "", "")
                .await?
                .into_response(),
        );
    }

    Ok(admin::recovery_page(&session, "reset", None, &login, &key)
        .await?
        .into_response())
}

#[laravel::input]
pub struct ResetForm {
    login: Option<String>,
    key: Option<String>,
    pwd: Option<String>,
}

pub async fn reset(session: Session, request: Request) -> laravel::Result<Response> {
    let input = request.parse::<ResetForm>()?;
    let (login, key) = (input.login.unwrap_or_default(), input.key.unwrap_or_default());
    let password = input.pwd.unwrap_or_default();

    let Some(user) = user_for(&login, &key).await? else {
        return Ok(
            admin::recovery_page(&session, "lost", Some("That link is invalid or has expired."), "", "")
                .await?
                .into_response(),
        );
    };

    let shortest = security::password_min().await?;

    if password.chars().count() < shortest {
        let message = format!("Use at least {shortest} characters.");
        return Ok(admin::recovery_page(&session, "reset", Some(&message), &login, &key)
            .await?
            .into_response());
    }

    users::set_password(user.id, &password).await?;

    Ok(Redirect::to("/wordr-login").into_response())
}
