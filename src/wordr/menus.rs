//! Navigation menus, stored as WordPress does: a `nav_menu` term per menu and a
//! `nav_menu_item` post per entry.

use serde::Serialize;

use super::{meta, options, posts, terms};

pub const LOCATIONS: [(&str, &str); 2] = [("primary", "Header menu"), ("footer", "Footer menu")];

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub parent: i64,
    pub order: i64,
    pub children: Vec<Item>,
}

/// Rejects `javascript:` and other schemes that run code when clicked.
pub fn is_safe_url(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();

    ["/", "#", "?", "http://", "https://", "mailto:", "tel:"]
        .iter()
        .any(|start| url.starts_with(start))
}

/// The menu's entries in order, not nested.
pub async fn items(menu: i64) -> laravel::Result<Vec<Item>> {
    let rows = crate::wordr::sql(
        "SELECT CAST(p.ID AS SIGNED) AS id, p.post_title AS title, CAST(p.menu_order AS SIGNED) AS position \
         FROM wordr_posts p JOIN wordr_term_relationships r ON r.object_id = p.ID \
         WHERE r.term_taxonomy_id = ? AND p.post_type = 'nav_menu_item' AND p.post_status = 'publish' \
         ORDER BY p.menu_order, p.ID",
    )?
    .bind(menu)
    .select()
    .await?;
    let mut items = Vec::new();

    for row in rows {
        let id: i64 = row.try_get("id")?;
        let mut title: String = row.try_get("title")?;
        let value = async |key: &str| -> laravel::Result<String> { Ok(meta::get(id, key).await?.unwrap_or_default()) };
        let object: i64 = value("_menu_item_object_id").await?.parse().unwrap_or(0);
        let url = match value("_menu_item_type").await?.as_str() {
            "post_type" => {
                let Some(post) = posts::find(object).await?.filter(posts::Post::is_public) else {
                    continue;
                };
                if title.is_empty() {
                    title = post.title.clone();
                }
                post.url()
            }
            "taxonomy" => {
                let taxonomy = value("_menu_item_object").await?;
                let Some(term) = terms::all(&taxonomy).await?.into_iter().find(|term| term.id == object) else {
                    continue;
                };
                if title.is_empty() {
                    title = term.name.clone();
                }
                term.url()
            }
            _ => value("_menu_item_url").await?,
        };

        items.push(Item {
            id,
            title,
            url: if is_safe_url(&url) { url } else { "#".to_owned() },
            parent: value("_menu_item_menu_item_parent").await?.parse().unwrap_or(0),
            order: row.try_get("position")?,
            children: Vec::new(),
        });
    }

    Ok(items)
}

/// Nests children under their parents. Unknown parents count as top level.
pub fn tree(items: Vec<Item>) -> Vec<Item> {
    let ids: Vec<i64> = items.iter().map(|item| item.id).collect();
    let (mut roots, children): (Vec<Item>, Vec<Item>) = items
        .into_iter()
        .partition(|item| item.parent == item.id || !ids.contains(&item.parent));

    for root in &mut roots {
        root.children = children
            .iter()
            .filter(|child| child.parent == root.id)
            .cloned()
            .collect();
    }

    roots
}

pub async fn assigned(location: &str) -> laravel::Result<i64> {
    if let Some(saved) = options::get(&format!("wordr_menu_{location}")).await? {
        return Ok(saved.parse().unwrap_or(0));
    }

    // An imported site keeps locations in its theme's settings.
    let stylesheet = options::get_or("stylesheet", "").await?;
    let mods = options::get_or(&format!("theme_mods_{stylesheet}"), "").await?;
    let locations = super::php::unserialize(&mods)
        .map(|mods| mods["nav_menu_locations"].clone())
        .unwrap_or_default();
    let term = locations.as_object().and_then(|locations| {
        // Theme location names vary; "primary" also takes the first one.
        locations
            .get(location)
            .or_else(|| (location == "primary").then(|| locations.values().next()).flatten())
    });
    let Some(term) = term.and_then(serde_json::Value::as_i64) else {
        return Ok(0);
    };

    Ok(super::terms::by_id("nav_menu", term)
        .await?
        .map_or(0, |menu| menu.taxonomy_id))
}

pub async fn assign(location: &str, menu: i64) -> laravel::Result<()> {
    options::set(&format!("wordr_menu_{location}"), &menu.to_string()).await
}

/// What an entry points at.
pub enum Target<'a> {
    Custom(&'a str),
    Post(i64),
    Term(&'a str, i64),
}

pub async fn add_item(
    menu: i64,
    title: &str,
    target: Target<'_>,
    parent: i64,
    order: i64,
    author: i64,
) -> laravel::Result<i64> {
    let id = posts::insert(&posts::Draft {
        author_id: author,
        post_type: "nav_menu_item",
        title,
        content: "",
        excerpt: "",
        slug: "menu-item",
        status: "publish",
        comment_status: "closed",
        date: None,
    })
    .await?;
    let (kind, object, object_id, url) = match target {
        Target::Custom(url) => ("custom", "custom".to_owned(), id, url.trim()),
        Target::Post(post) => ("post_type", "page".to_owned(), post, ""),
        Target::Term(taxonomy, term) => ("taxonomy", taxonomy.to_owned(), term, ""),
    };

    for (key, value) in [
        ("_menu_item_type", kind.to_owned()),
        ("_menu_item_object", object),
        ("_menu_item_object_id", object_id.to_string()),
        ("_menu_item_url", url.to_owned()),
        ("_menu_item_menu_item_parent", parent.to_string()),
    ] {
        meta::set(id, key, &value).await?;
    }

    set_order(id, order).await?;
    crate::wordr::sql("INSERT INTO wordr_term_relationships (object_id, term_taxonomy_id) VALUES (?, ?)")?
        .bind(id)
        .bind(menu)
        .insert()
        .await?;

    Ok(id)
}

pub async fn set_order(item: i64, order: i64) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_posts SET menu_order = ? WHERE ID = ? AND post_type = 'nav_menu_item'")?
        .bind(order)
        .bind(item)
        .update()
        .await?;

    Ok(())
}

pub async fn delete(menu: i64) -> laravel::Result<()> {
    for item in items(menu).await? {
        posts::delete_forever(item.id).await?;
    }

    terms::delete(menu).await
}
