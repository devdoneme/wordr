//! The data behind editor screens: icons, the description of a list screen
//! (fields, actions, default view) and the wordpress.org block directory.

use laravel::http::client;
use serde_json::{Value, json};

use super::{Answer, Api, Fail, Out, invalid, not_found, refine};

macro_rules! check {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(fail) => return Ok(Err(fail)),
        }
    };
}

/// WordR's own outline icons: name, label and path data on a 24 by 24 grid.
const ICONS: [(&str, &str, &str); 24] = [
    ("arrow-down", "Arrow Down", "M12 4v16M5 13l7 7 7-7"),
    ("arrow-left", "Arrow Left", "M20 12H4M11 5l-7 7 7 7"),
    ("arrow-right", "Arrow Right", "M4 12h16M13 5l7 7-7 7"),
    ("arrow-up", "Arrow Up", "M12 20V4M5 11l7-7 7 7"),
    ("calendar", "Calendar", "M4 6h16v14H4zM4 10h16M8 3v5M16 3v5"),
    (
        "category",
        "Category",
        "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
    ),
    ("check", "Check", "M4 12l5 5L20 6"),
    ("close", "Close", "M6 6l12 12M18 6L6 18"),
    ("comment", "Comment", "M4 5h16v11H11l-5 4v-4H4z"),
    ("download", "Download", "M12 4v11M7 10l5 5 5-5M5 20h14"),
    ("edit", "Edit", "M4 20l4-1L19 8l-3-3L5 16zM14 7l3 3"),
    ("external", "External Link", "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6"),
    ("home", "Home", "M4 11l8-7 8 7v9h-5v-6H9v6H4z"),
    ("image", "Image", "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4"),
    (
        "link",
        "Link",
        "M10 14l4-4M9 17H7a5 5 0 010-10h2M15 7h2a5 5 0 010 10h-2",
    ),
    ("mail", "Mail", "M3 6h18v12H3zM3 7l9 7 9-7"),
    ("menu", "Menu", "M4 7h16M4 12h16M4 17h16"),
    ("minus", "Minus", "M5 12h14"),
    ("page", "Page", "M6 3h8l4 4v14H6zM14 3v4h4"),
    ("plus", "Plus", "M12 5v14M5 12h14"),
    ("search", "Search", "M11 5a6 6 0 100 12 6 6 0 000-12zM15.5 15.5L20 20"),
    (
        "star",
        "Star",
        "M12 4l2.4 5 5.6.7-4 3.9 1 5.4-5-2.7-5 2.7 1-5.4-4-3.9 5.6-.7z",
    ),
    ("tag", "Tag", "M4 4h8l8 8-8 8-8-8zM8.5 8.5h.01"),
    (
        "user",
        "User",
        "M12 4a4 4 0 100 8 4 4 0 000-8zM5 20c0-4 3-6 7-6s7 2 7 6",
    ),
];

fn icon((name, label, path): &(&str, &str, &str)) -> Value {
    json!({
        "name": format!("core/{name}"),
        "label": label,
        "content": format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" style=\"fill: none\" stroke=\"currentColor\" stroke-width=\"1.5\"><path d=\"{path}\"/></svg>"
        ),
        "collection": "core",
        "keywords": [],
    })
}

/// `icons`, `icons/{collection}` and `icons/{collection}/{name}`.
pub fn icons(api: &Api, path: &[&str]) -> Result<Out, Fail> {
    api.require("edit_posts")?;

    match path {
        [] | ["core"] => Ok(Out::All(refine(
            api,
            ICONS.iter().map(icon).collect(),
            &["name", "label"],
        ))),
        ["core", name] => ICONS
            .iter()
            .find(|i| i.0 == *name)
            .map(|i| Out::One(icon(i)))
            .ok_or_else(not_found),
        _ => Err(not_found()),
    }
}

pub fn icon_collections(api: &Api, slug: Option<&str>) -> Result<Out, Fail> {
    api.require("edit_posts")?;

    let core = json!({ "slug": "core", "label": "WordR", "description": "Default icon collection." });

    match slug {
        None => Ok(Out::All(vec![core])),
        Some("core") => Ok(Out::One(core)),
        Some(_) => Err(not_found()),
    }
}

/// The post type named by `kind=postType&name=…`, with its fields.
fn fields(api: &Api) -> Result<(String, Vec<Value>), Fail> {
    api.require("edit_posts")?;

    let kind = api.text("kind").unwrap_or_default();
    let name = api.text("name").unwrap_or_default();

    if kind != "postType" {
        return Err(invalid("kind must be postType."));
    }
    if api.registry.post_type(&name).is_none() {
        return Err(not_found());
    }

    let field = |id: &str, kind: &str, label: &str| json!({ "id": id, "type": kind, "label": label });
    let choices = |id: &str, label: &str, values: &[(&str, &str)]| {
        let elements: Vec<Value> = values
            .iter()
            .map(|(value, label)| json!({ "value": value, "label": label }))
            .collect();
        json!({ "id": id, "type": "text", "label": label, "elements": elements })
    };
    let mut found = vec![
        field("title", "text", "Title"),
        field("author", "integer", "Author"),
        field("date", "datetime", "Date"),
        field("slug", "text", "Slug"),
        field("excerpt", "text", "Excerpt"),
        field("featured_media", "media", "Featured image"),
        field("password", "password", "Password"),
        choices(
            "status",
            "Status",
            &[
                ("draft", "Draft"),
                ("pending", "Pending"),
                ("publish", "Published"),
                ("future", "Scheduled"),
                ("private", "Private"),
            ],
        ),
        choices("comment_status", "Comments", &[("open", "Open"), ("closed", "Closed")]),
    ];

    if name == "page" {
        found.push(field("parent", "integer", "Parent"));
        found.push(field("menu_order", "integer", "Order"));
    }
    for taxonomy in api.registry.taxonomies_for(&name) {
        found.push(field(&taxonomy.name, "array", &taxonomy.label));
    }

    Ok((name, found))
}

pub fn entity_fields(api: &Api) -> Result<Out, Fail> {
    let (name, fields) = fields(api)?;

    Ok(Out::One(json!({ "kind": "postType", "name": name, "fields": fields })))
}

pub fn entity_actions(api: &Api) -> Result<Out, Fail> {
    let (name, _) = fields(api)?;
    let action = |id: &str, label: &str| json!({ "id": id, "label": label, "origin": { "registeredBy": "core" } });

    Ok(Out::One(json!({
        "kind": "postType",
        "name": name,
        "actions": [
            action("view-post", "View"), action("edit-post", "Edit"), action("view-post-revisions", "View revisions"),
            action("restore", "Restore"), action("move-to-trash", "Trash"), action("permanently-delete", "Delete permanently"),
        ],
    })))
}

pub fn view_config(api: &Api) -> Result<Out, Fail> {
    let (name, fields) = fields(api)?;
    let form: Vec<Value> = fields.iter().map(|field| field["id"].clone()).collect();

    Ok(Out::One(json!({
        "kind": "postType",
        "name": name,
        "version": 1,
        "default_view": {
            "type": "table", "filters": [], "sort": { "field": "date", "direction": "desc" },
            "perPage": 20, "fields": ["author", "status", "date"], "titleField": "title",
        },
        "default_layouts": { "table": {} },
        "view_list": [{ "title": "All", "slug": "all" }],
        "form": { "layout": { "type": "panel" }, "fields": form },
    })))
}

/// Searches wordpress.org for block plugins. They are PHP, so they can be
/// looked at but not installed here.
pub async fn block_directory(api: &Api) -> Answer {
    check!(api.require("manage_options"));

    let term: String = api
        .text("term")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-')
        .take(60)
        .collect();

    if term.is_empty() {
        return Ok(Err(invalid("Send a search term.")));
    }

    let url = format!(
        "https://api.wordpress.org/plugins/info/1.2/?action=query_plugins&request[block]={term}&request[per_page]={}&request[page]={}",
        api.per_page(),
        api.page()
    );
    let unavailable = || {
        Fail(
            502,
            "rest_directory_unavailable",
            "The wordpress.org directory could not be reached.",
        )
    };
    let response = client::get(&url)
        .await
        .and_then(|response| response.ensure_successful());
    let Some(found) = response.ok().and_then(|response| response.json::<Value>().ok()) else {
        return Ok(Err(unavailable()));
    };
    let items: Vec<Value> = found["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            json!({
                "name": p["blocks"].as_object().and_then(|blocks| blocks.keys().next()).map_or(p["slug"].clone(), |k| json!(k)),
                "title": p["name"], "description": p["short_description"], "id": p["slug"],
                "rating": p["rating"].as_f64().unwrap_or(0.0) / 20.0, "rating_count": p["num_ratings"],
                "active_installs": p["active_installs"], "author": p["author"], "icon": p["icons"]["1x"],
                "last_updated": p["last_updated"],
            })
        })
        .collect();
    let count = items.len() as i64;

    Ok(Ok(Out::Page(items, count)))
}
