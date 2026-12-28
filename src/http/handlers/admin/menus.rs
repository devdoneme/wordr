use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::wordr::menus::{self, Target};
use crate::wordr::posts::{self, Filter};
use crate::wordr::{format, terms};

#[laravel::query]
pub struct MenuQuery {
    menu: Option<i64>,
}

pub async fn index(session: Session, Query(query): Query<MenuQuery>) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let all = terms::all("nav_menu").await?;
    let current = query
        .menu
        .filter(|id| all.iter().any(|menu| menu.taxonomy_id == *id))
        .or_else(|| all.first().map(|menu| menu.taxonomy_id))
        .unwrap_or(0);
    let items = if current > 0 {
        menus::items(current).await?
    } else {
        Vec::new()
    };
    let pages = posts::list(&Filter {
        post_type: "page",
        limit: 100,
        ..Filter::default()
    })
    .await?
    .0;
    let mut locations = Vec::new();

    for (location, label) in menus::LOCATIONS {
        locations.push(context! { location, label, menu => menus::assigned(location).await? });
    }

    let data = context! {
        menus => Value::from_serialize(all),
        current,
        items => Value::from_serialize(items),
        pages => Value::from_serialize(pages),
        categories => Value::from_serialize(terms::all("category").await?),
        locations,
    };

    page("menus.html", &session, &me, data).await
}

#[laravel::input]
pub struct MenuForm {
    action: Option<String>,
    name: Option<String>,
    menu: Option<i64>,
    /// `custom`, `page:<id>` or `category:<id>`.
    target: Option<String>,
    title: Option<String>,
    url: Option<String>,
    parent: Option<i64>,
    order: Option<i64>,
    item: Option<i64>,
    primary: Option<i64>,
    footer: Option<i64>,
}

pub async fn update(session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "manage_options").await?;
    let input = request.parse::<MenuForm>()?;
    let mut menu = input.menu.unwrap_or(0);
    let known = terms::all("nav_menu")
        .await?
        .iter()
        .any(|term| term.taxonomy_id == menu);
    let mut notice = "Saved.";

    match input.action.as_deref() {
        Some("create") => {
            let name = input.name.unwrap_or_default();

            if format::slugify(&name).is_empty() {
                notice = "Enter a menu name.";
            } else {
                menu = terms::ensure("nav_menu", &name).await?;
            }
        }
        Some("delete") if known => {
            menus::delete(menu).await?;
            menu = 0;
        }
        Some("add") if known => {
            let choice = input.target.unwrap_or_default();
            let url = input.url.unwrap_or_default();
            let target = match choice.split_once(':') {
                Some(("page", id)) => Some(Target::Post(id.parse().unwrap_or(0))),
                Some(("category", id)) => Some(Target::Term("category", id.parse().unwrap_or(0))),
                _ => menus::is_safe_url(&url).then(|| Target::Custom(&url)),
            };
            let title = input.title.unwrap_or_default();

            match target {
                Some(Target::Custom(_)) if title.is_empty() => notice = "A custom link needs a title.",
                Some(target) => {
                    menus::add_item(
                        menu,
                        &title,
                        target,
                        input.parent.unwrap_or(0),
                        input.order.unwrap_or(0),
                        me.id,
                    )
                    .await?;
                }
                None => notice = "Enter an http, https, mailto, tel or site-relative address.",
            }
        }
        Some("remove") | Some("order") if known => {
            let item = input.item.unwrap_or(0);

            // Only entries of this menu, never another post.
            if menus::items(menu).await?.iter().any(|entry| entry.id == item) {
                if input.action.as_deref() == Some("remove") {
                    posts::delete_forever(item).await?;
                } else {
                    menus::set_order(item, input.order.unwrap_or(0)).await?;
                }
            }
        }
        Some("locations") => {
            menus::assign("primary", input.primary.unwrap_or(0)).await?;
            menus::assign("footer", input.footer.unwrap_or(0)).await?;
        }
        _ => notice = "Choose a menu first.",
    }

    Ok(back(&session, &format!("/wordr-admin/menus?menu={menu}"), notice))
}
