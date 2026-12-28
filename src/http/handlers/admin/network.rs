//! Multisite: sites and network-wide plugins, for the network administrator.

use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::plugins;
use crate::wordr::users::User;
use crate::wordr::{network, site};

async fn network_admin(session: &Session) -> laravel::Result<User> {
    let me = require(session, "manage_network").await?;

    if !site::multisite() {
        laravel::abort!(404);
    }

    Ok(me)
}

pub async fn index(session: Session) -> laravel::Result<Html> {
    let me = network_admin(&session).await?;
    let data = context! {
        sites => Value::from_serialize(site::all().await?),
        plugins => Value::from_serialize(plugins::installed()),
        network_plugins => network::plugins().await?,
    };

    page("network.html", &session, &me, data).await
}

#[laravel::input]
pub struct SiteForm {
    action: Option<String>,
    id: Option<i64>,
    domain: Option<String>,
    title: Option<String>,
    folder: Option<String>,
    confirm: Option<String>,
    slug: Option<String>,
}

pub async fn store(session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = network_admin(&session).await?;
    let input = request.parse::<SiteForm>()?;
    let id = input.id.unwrap_or(0);
    let domain = input.domain.unwrap_or_default();
    let title = input.title.unwrap_or_default();

    let notice = match input.action.as_deref() {
        Some("update") => network::update_site(id, &domain, &title)
            .await?
            .map(|()| "Site saved.".to_owned()),
        Some("delete") => {
            // Deleting cannot be undone, so the host name has to be typed again.
            let typed = input.confirm.unwrap_or_default();

            if site::all().await?.iter().any(|blog| {
                blog.id == id && typed.trim().trim_end_matches('/') == format!("{}{}", blog.domain, blog.folder())
            }) {
                network::delete_site(id).await?.map(|()| "Site deleted.".to_owned())
            } else {
                Err("Type the site's address to delete it.")
            }
        }
        Some(choice @ ("activate" | "deactivate")) => {
            let slug = input.slug.unwrap_or_default();

            if !plugins::installed().iter().any(|plugin| plugin.slug == slug) {
                laravel::abort!(404);
            }

            network::toggle_plugin(&slug, choice == "activate").await?;
            Ok("Saved.".to_owned())
        }
        _ => network::create_site(&domain, &input.folder.unwrap_or_default(), &title, me.id)
            .await?
            .map(|_| "Site created.".to_owned()),
    };

    Ok(back(
        &session,
        "/wordr-admin/network",
        &notice.unwrap_or_else(str::to_owned),
    ))
}
