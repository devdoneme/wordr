use laravel::http::{IntoResponse, Next, middleware};
use laravel::prelude::*;
use laravel::view::Html;
use serde::{Deserialize, Serialize};

use super::admin;
use crate::wordr::admin_path;
use crate::wordr::security;
use crate::wordr::site;
use crate::wordr::users::{self, User};

const SESSION_KEY: &str = "wordr_user";

#[derive(Serialize, Deserialize)]
struct Login {
    id: i64,
    /// Changing the password ends every other session.
    stamp: String,
}

fn stamp(user: &User) -> String {
    user.pass.chars().rev().take(16).collect()
}

pub async fn current_user(session: &Session) -> laravel::Result<Option<User>> {
    let Some(login) = session.get::<Login>(SESSION_KEY) else {
        return Ok(None);
    };

    Ok(users::find(login.id).await?.filter(|user| stamp(user) == login.stamp))
}

/// The logged-in user, who must hold `capability`.
pub async fn require(session: &Session, capability: &str) -> laravel::Result<User> {
    match current_user(session).await? {
        Some(user) if user.can(capability) => Ok(user),
        _ => laravel::abort!(403),
    }
}

#[middleware]
pub async fn require_login(request: Request, next: Next) -> laravel::Result<Response> {
    let session = request.session()?;

    if current_user(session).await?.is_none() {
        return Ok(Redirect::to("/wordr-login").into_response());
    }

    let expected = admin_path::token_of(session)?;

    match admin_path::query_value(request.uri().query(), "k") {
        // The token is in the address, so keep it out of the Referer sent to other sites.
        Some(given) if admin_path::same_token(&given, &expected) => {
            // Admin links and redirects carry the token, so the next page opens without another redirect.
            let response = next.run(request).await;
            let response = site::rewrite(response, true, |address| admin_path::token_link(address, &expected)).await?;

            Ok(response)
        }
        Some(_) => Ok((laravel::http::StatusCode::NOT_FOUND, "Not found").into_response()),
        None => {
            let path = request.uri().path().to_owned();
            Ok(Redirect::to(admin_path::with_token(&path, &expected)).into_response())
        }
    }
}

pub fn sign_in(session: &Session, user: &User) -> laravel::Result<()> {
    session.regenerate()?;
    session.put(
        SESSION_KEY,
        Login {
            id: user.id,
            stamp: stamp(user),
        },
    );
    admin_path::renew_token(session)?;

    Ok(())
}

pub async fn create(session: Session) -> laravel::Result<Html> {
    admin::login_page(&session, None).await
}

#[laravel::input]
pub struct Credentials {
    log: Option<String>,
    pwd: Option<String>,
}

pub async fn store(session: Session, request: Request) -> laravel::Result<Response> {
    let input = request.parse::<Credentials>()?;
    let password = input.pwd.unwrap_or_default();
    let user = security::sign_in(Some(request.ip()), input.log.as_deref().unwrap_or_default(), &password).await?;

    let Some(user) = user else {
        return Ok(admin::login_page(&session, Some("Unknown username or wrong password."))
            .await?
            .into_response());
    };

    sign_in(&session, &user)?;

    // The admin opens at its tokened address, so the first page needs no second redirect.
    let token = admin_path::token_of(&session)?;

    Ok(Redirect::to(admin_path::with_token("/wordr-admin", &token)).into_response())
}

pub async fn destroy(session: Session) -> laravel::Result<Redirect> {
    session.invalidate()?;

    Ok(Redirect::to("/wordr-login"))
}
