//! Connectors: named keys that other systems use to connect to this site over the REST API, instead of an
//! administrator's username and password. Each key has a scope, and can be turned off, renewed or deleted.

use laravel::prelude::*;
use laravel::view::Html;
use minijinja::context;
use serde_json::{Value, json};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::wordr::users;

/// The scopes a key can have, with what each one allows. See `rest_api::scope_allows`.
const SCOPES: [(&str, &str); 3] = [
    ("read", "Read only"),
    ("edit", "Edit content"),
    ("full", "Full access, as the owner"),
];

/// The session key that holds a new key for the one page that shows it.
const NEW_KEY: &str = "connector_key";

fn scope_label(scope: &str) -> &'static str {
    SCOPES
        .iter()
        .find(|(name, _)| *name == scope)
        .map_or("Full access, as the owner", |(_, label)| label)
}

fn valid_scope(scope: &str) -> bool {
    SCOPES.iter().any(|(name, _)| *name == scope)
}

pub async fn index(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let connectors: Vec<Value> = users::app_passwords(me.id)
        .await?
        .into_iter()
        .map(|entry| {
            json!({
                "uuid": entry.uuid,
                "name": entry.name,
                "created": entry.created,
                "scope": entry.scope,
                "scope_label": scope_label(&entry.scope),
                "enabled": !entry.disabled,
            })
        })
        .collect();
    let new_key: Option<String> = session.pull(NEW_KEY);
    let scopes: Vec<Value> = SCOPES
        .iter()
        .map(|(name, label)| json!({ "name": name, "label": label }))
        .collect();

    page(
        "connectors.html",
        &session,
        &me,
        context! {
            connectors => connectors,
            new_key => new_key,
            scopes => scopes,
        },
    )
    .await
}

#[laravel::input]
pub struct ConnectorForm {
    name: Option<String>,
    scope: Option<String>,
    enabled: Option<String>,
}

/// Creates a key. Its value is shown once, on the next page.
pub async fn store(session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "manage_options").await?;
    let input = request.parse::<ConnectorForm>()?;
    let name = input.name.unwrap_or_default().trim().to_owned();
    let scope = input.scope.unwrap_or_else(|| "full".to_owned());

    if name.is_empty() {
        return Ok(back(&session, "/wordr-admin/connectors", "Give the connector a name."));
    }
    if !valid_scope(&scope) {
        return Ok(back(
            &session,
            "/wordr-admin/connectors",
            "Choose a scope from the list.",
        ));
    }

    let password = users::create_named_app_password(me.id, &name).await?;
    users::update_app_password(me.id, &users::app_password_uuid(&password), &name, &scope, false).await?;
    session.flash(NEW_KEY, password);

    Ok(back(
        &session,
        "/wordr-admin/connectors",
        "Connector created. Copy its key now: it is not shown again.",
    ))
}

/// Changes a key's name, scope, and whether it is enabled.
pub async fn update(Params(uuid): Params<String>, session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "manage_options").await?;
    let input = request.parse::<ConnectorForm>()?;
    let name = input.name.unwrap_or_default().trim().to_owned();
    let scope = input.scope.unwrap_or_else(|| "full".to_owned());

    if name.is_empty() || !valid_scope(&scope) {
        return Ok(back(
            &session,
            "/wordr-admin/connectors",
            "Give the connector a name and choose a scope.",
        ));
    }

    users::update_app_password(me.id, &uuid, &name, &scope, input.enabled.is_none()).await?;

    Ok(back(&session, "/wordr-admin/connectors", "Connector saved."))
}

/// Replaces a key with a new one that keeps its name and scope. The old key stops working at once.
pub async fn renew(Params(uuid): Params<String>, session: Session) -> laravel::Result<Redirect> {
    let me = require(&session, "manage_options").await?;

    match users::regenerate_app_password(me.id, &uuid).await? {
        Some(password) => {
            session.flash(NEW_KEY, password);
            Ok(back(
                &session,
                "/wordr-admin/connectors",
                "Connector renewed. Copy its new key now: it is not shown again. The old key no longer works.",
            ))
        }
        None => Ok(back(
            &session,
            "/wordr-admin/connectors",
            "That connector does not exist.",
        )),
    }
}

/// Deletes a key. Whatever used it can no longer connect.
pub async fn destroy(Params(uuid): Params<String>, session: Session) -> laravel::Result<Redirect> {
    let me = require(&session, "manage_options").await?;

    users::revoke_app_passwords(me.id, Some(&uuid)).await?;

    Ok(back(
        &session,
        "/wordr-admin/connectors",
        "Connector deleted. Whatever used its key can no longer connect.",
    ))
}
