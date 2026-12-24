use laravel::http::{IntoResponse, Next, middleware};
use laravel::prelude::*;
use laravel::view::Html;
use serde::{Deserialize, Serialize};

use super::admin;
use crate::wordr::security;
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
    if current_user(request.session()?).await?.is_none() {
        return Ok(Redirect::to("/wordr-login").into_response());
    }

    Ok(next.run(request).await)
}

pub fn sign_in(session: &Session, user: &User) -> laravel::Result<()> {
    session.regenerate()?;
    session.put(SESSION_KEY, Login { id: user.id, stamp: stamp(user) });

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
        return Ok(admin::login_page(&session, Some("Unknown username or wrong password.")).await?.into_response());
    };

    sign_in(&session, &user)?;

    Ok(Redirect::to("/wordr-admin").into_response())
}

pub async fn destroy(session: Session) -> laravel::Result<Redirect> {
    session.invalidate()?;

    Ok(Redirect::to("/wordr-login"))
}
