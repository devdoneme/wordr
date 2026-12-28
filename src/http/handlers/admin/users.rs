use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::{require, sign_in};
use crate::wordr::security;
use crate::wordr::{site, users};

pub async fn index(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "read").await?;
    let list: Vec<_> = if me.can("manage_options") {
        users::all()
            .await?
            .into_iter()
            .filter(|user| user.is_member())
            .map(|user| serde_json::json!({ "id": user.id, "login": user.login, "email": user.email, "role": user.role() }))
            .collect()
    } else {
        Vec::new()
    };
    let data = context! {
        users => Value::from_serialize(list),
        roles => users::ROLES.to_vec(),
        multisite => site::multisite(),
        can_create => me.can("manage_options") && (!site::multisite() || me.can("manage_network")),
    };

    page("users.html", &session, &me, data).await
}

#[laravel::input]
pub struct UserForm {
    login: Option<String>,
    email: Option<String>,
    password: Option<String>,
    role: Option<String>,
}

pub async fn store(session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "manage_options").await?;

    let input = request.parse::<UserForm>()?;
    let (login, email, password) = (
        input.login.unwrap_or_default(),
        input.email.unwrap_or_default(),
        input.password.unwrap_or_default(),
    );
    let role = input.role.unwrap_or_default();
    let existing = users::find_by_login(&login).await?;

    // In a network, a site administrator may only add accounts that already exist.
    if site::multisite()
        && let Some(user) = &existing
    {
        let notice = if user.is_member() {
            "That user already belongs to this site."
        } else {
            users::set_role(user.id, &role).await?;
            "Existing user added to this site."
        };
        return Ok(back(&session, "/wordr-admin/users", notice));
    }

    if site::multisite() && !me.can("manage_network") {
        return Ok(back(
            &session,
            "/wordr-admin/users",
            "Only the network administrator can create accounts.",
        ));
    }

    let shortest = security::password_min().await?;
    let short = format!("A username, a valid email and a password of at least {shortest} characters are required.");
    let notice = if login.is_empty() || login.len() > 60 || !email.contains('@') || password.chars().count() < shortest
    {
        short.as_str()
    } else if existing.is_some() || users::find_by_login(&email).await?.is_some() {
        "That username or email is already taken."
    } else {
        users::create(&login, &email, &password, &role).await?;
        "User added."
    };

    Ok(back(&session, "/wordr-admin/users", notice))
}

pub async fn destroy(Params(id): Params<i64>, session: Session) -> laravel::Result<Redirect> {
    let me = require(&session, "manage_options").await?;

    if id == me.id {
        return Ok(back(&session, "/wordr-admin/users", "You cannot delete yourself."));
    }

    let notice = if site::multisite() {
        users::remove_from_site(id).await?;
        "User removed from this site."
    } else {
        users::delete(id, me.id).await?;
        "User deleted; their posts are now yours."
    };

    Ok(back(&session, "/wordr-admin/users", notice))
}

#[laravel::input]
pub struct PasswordForm {
    current: Option<String>,
    password: Option<String>,
}

/// Changes the signed-in user's own password.
pub async fn password(session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "read").await?;
    let input = request.parse::<PasswordForm>()?;
    let password = input.password.unwrap_or_default();

    let shortest = security::password_min().await?;
    let short = format!("Use at least {shortest} characters.");
    let notice = if !users::check_password(input.current.as_deref().unwrap_or_default(), &me.pass) {
        "Your current password is wrong."
    } else if password.chars().count() < shortest {
        short.as_str()
    } else {
        users::set_password(me.id, &password).await?;
        // Every other session ends; this one is signed in again.
        sign_in(&session, &users::find(me.id).await?.or_abort(404)?)?;
        "Password changed."
    };

    Ok(back(&session, "/wordr-admin/users", notice))
}
