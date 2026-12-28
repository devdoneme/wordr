//! Posts, pages, custom types, blocks, navigation and fonts: everything stored
//! as a post, with revisions and autosaves.

use serde_json::{Value, json};

use super::{Answer, Api, Fail, Out, forbidden, invalid, no_route, not_found};
use crate::wordr::posts::{self, Draft, Post, Query};
use crate::wordr::types::PostType;
use crate::wordr::users::{self, User};
use crate::wordr::{format, media, meta, options, php, terms, time};

/// Types WordPress registers itself that are stored as posts.
pub const INTERNAL: [(&str, &str, &str); 3] = [
    ("blocks", "wordr_block", "Patterns"),
    ("navigation", "wordr_navigation", "Navigation Menus"),
    ("font-families", "wordr_font_family", "Font Families"),
];

/// The post type behind a collection name, if it is one.
pub fn kind(api: &Api, collection: &str) -> Option<PostType> {
    match collection {
        "posts" => api.registry.post_type("post").cloned(),
        "pages" => api.registry.post_type("page").cloned(),
        "post" | "page" => None,
        other => INTERNAL
            .iter()
            .find(|(base, _, _)| *base == other)
            .map(|(_, name, label)| PostType {
                name: (*name).to_owned(),
                label: (*label).to_owned(),
                public: false,
                has_archive: false,
                show_in_rest: true,
            })
            .or_else(|| api.registry.post_type(other).filter(|kind| kind.show_in_rest).cloned()),
    }
}

pub fn base_of(post_type: &str) -> &str {
    match post_type {
        "post" => "posts",
        "page" => "pages",
        other => INTERNAL
            .iter()
            .find(|(_, name, _)| *name == other)
            .map_or(other, |(base, _, _)| base),
    }
}

/// Whether `user` may change `post`. Contributors lose access once it is live.
pub fn may_edit(user: &User, post: &Post) -> bool {
    let shared = !matches!(
        post.post_type.as_str(),
        "page" | "wordr_navigation" | "wordr_font_family"
    );

    match post.post_type.as_str() {
        "wordr_navigation" | "wordr_font_family" => user.can("manage_options"),
        _ if shared && post.author_id == user.id => {
            user.can("publish_posts") || (user.can("edit_posts") && !post.is_public())
        }
        _ => user.can("edit_others_posts"),
    }
}

fn may_create(user: &User, post_type: &str) -> bool {
    match post_type {
        "wordr_navigation" | "wordr_font_family" => user.can("manage_options"),
        "page" => user.can("edit_others_posts"),
        _ => user.can("edit_posts"),
    }
}

/// Internal types are for people who write; the others follow their status.
fn visible(api: &Api, post: &Post) -> bool {
    let internal = matches!(post.post_type.as_str(), "wordr_block" | "wordr_font_family");
    let public = post.is_public() && (!internal || api.can("edit_posts"));

    public || api.user.as_ref().is_some_and(|user| may_edit(user, post))
}

async fn sticky() -> laravel::Result<Vec<i64>> {
    Ok(options::get("sticky_posts")
        .await?
        .and_then(|value| php::unserialize(&value))
        .and_then(|value| {
            value
                .as_object()
                .map(|map| map.values().filter_map(Value::as_i64).collect())
        })
        .unwrap_or_default())
}

async fn set_sticky(id: i64, on: bool) -> laravel::Result<()> {
    let mut list = sticky().await?;
    list.retain(|item| *item != id);

    if on {
        list.push(id);
    }

    let value = php::serialize(&Value::Array(list.into_iter().map(Value::from).collect()));
    options::set("sticky_posts", &value).await
}

fn iso(date: &str) -> String {
    date.replace(' ', "T")
}

pub async fn resource(api: &Api, post: &Post) -> laravel::Result<Value> {
    let kind = post.post_type.as_str();
    let details = posts::details(post.id).await?;
    let editing = api.editing() && api.user.as_ref().is_some_and(|user| may_edit(user, post));
    let protected = !post.password.is_empty();
    let shown = !protected || editing;
    let mut content =
        json!({ "rendered": if shown { format::autop(&post.content) } else { String::new() }, "protected": protected });
    let blocks = i64::from(post.content.contains("<!-- wordr:"));
    let excerpt = match post.excerpt.as_str() {
        _ if !shown => String::new(),
        "" => format::excerpt(&post.content, 55),
        text => text.to_owned(),
    };
    let base = base_of(kind);
    let found = terms::for_post(post.id).await?;
    let ids = |taxonomy: &str| {
        found
            .iter()
            .filter(|t| t.taxonomy == taxonomy)
            .map(|t| t.id)
            .collect::<Vec<_>>()
    };
    let template = meta::get(post.id, "_wordr_page_template")
        .await?
        .filter(|t| t != "default")
        .unwrap_or_default();
    let thumbnail = meta::get(post.id, "_thumbnail_id")
        .await?
        .and_then(|id| id.parse::<i64>().ok())
        .unwrap_or(0);
    let link = api.url(&posts::path(post).await?);
    let mut links = api.links(base, post.id);
    links["author"] =
        json!([{ "embeddable": true, "href": api.url(&format!("/wordr-json/wordr/v2/users/{}", post.author_id)) }]);

    let mut value = json!({
        "id": post.id,
        "date": iso(&post.date),
        "date_gmt": iso(&post.date_gmt),
        "guid": { "rendered": details.guid },
        "modified": iso(&post.modified),
        "modified_gmt": iso(&details.modified_gmt),
        "slug": post.slug,
        "status": post.status,
        "type": kind,
        "link": link,
        "title": { "rendered": format::escape(&post.title) },
        "excerpt": { "rendered": if excerpt.is_empty() { String::new() } else { format::autop(&format::escape(&excerpt)) }, "protected": protected },
        "author": post.author_id,
        "featured_media": thumbnail,
        "comment_status": post.comment_status,
        "ping_status": details.ping_status,
        "template": template,
        "meta": { "footnotes": meta::get(post.id, "footnotes").await?.unwrap_or_default() },
        "class_list": [],
        "_links": links,
    });

    if editing {
        content["raw"] = post.content.clone().into();
        content["block_version"] = blocks.into();
        value["title"]["raw"] = post.title.clone().into();
        value["excerpt"]["raw"] = post.excerpt.clone().into();
        value["password"] = post.password.clone().into();
        value["generated_slug"] = format::slugify(&post.title).into();
        value["permalink_template"] = api
            .url(if kind == "post" || kind == "page" {
                "/%postname%"
            } else {
                "/%type%/%postname%"
            })
            .into();
    }
    value["content"] = content;

    let mut classes = vec![
        format!("post-{}", post.id),
        kind.to_owned(),
        format!("type-{kind}"),
        format!("status-{}", post.status),
    ];
    let format = found
        .iter()
        .find(|t| t.taxonomy == "post_format")
        .map(|t| t.slug.trim_start_matches("post-format-").to_owned());
    let format = format.unwrap_or_else(|| "standard".to_owned());

    if kind == "post" {
        classes.push(format!("format-{format}"));
    }
    classes.push("hentry".to_owned());
    classes.extend(found.iter().filter_map(|t| match t.taxonomy.as_str() {
        "category" => Some(format!("category-{}", t.slug)),
        "post_tag" => Some(format!("tag-{}", t.slug)),
        _ => None,
    }));
    value["class_list"] = classes.into();

    match kind {
        "post" => {
            value["format"] = format.into();
            value["sticky"] = sticky().await?.contains(&post.id).into();
        }
        "page" => {
            value["parent"] = details.parent.into();
            value["menu_order"] = details.menu_order.into();
        }
        _ => {}
    }
    for taxonomy in api.registry.taxonomies_for(kind) {
        let field = match taxonomy.name.as_str() {
            "category" => "categories",
            "post_tag" => "tags",
            other => other,
        };
        value[field] = ids(&taxonomy.name).into();
    }
    // Blocks and fonts carry their data rather than rendered fields.
    if kind == "wordr_block" {
        value["title"] = json!({ "raw": post.title });
        value["content"] = json!({ "raw": post.content, "protected": protected });
        value["wordr_pattern_category"] = ids("wordr_pattern_category").into();
        value["wordr_pattern_sync_status"] = meta::get(post.id, "wordr_pattern_sync_status")
            .await?
            .unwrap_or_default()
            .into();
    }
    if kind == "wordr_font_family" {
        let settings: Value = serde_json::from_str(&post.content).unwrap_or_default();
        value = json!({ "id": post.id, "theme_json_version": 3, "font_faces": [], "font_family_settings": settings, "_links": api.links(base, post.id) });
    }

    Ok(value)
}

/// Adds `_embedded` author, featured image, terms and replies for `_embed`.
pub async fn embed(api: &Api, item: &mut Value) -> laravel::Result<()> {
    let Some(id) = item["id"].as_i64().filter(|_| item.get("type").is_some()) else {
        return Ok(());
    };
    let mut embedded = serde_json::Map::new();

    if let Some(author) = item["author"].as_i64()
        && let Some(user) = users::find(author).await?
    {
        embedded.insert(
            "author".into(),
            json!([{ "id": user.id, "name": user.display_name, "slug": user.nicename }]),
        );
    }
    if let Some(image) = item["featured_media"].as_i64().filter(|image| *image > 0)
        && let Some(file) = media::find(image).await?
    {
        embedded.insert(
            "wordr:featuredmedia".into(),
            json!([{ "id": file.id, "source_url": api.url(&file.url), "alt_text": file.alt }]),
        );
    }

    let found = terms::for_post(id).await?;

    if !found.is_empty() {
        let list: Vec<Value> = found
            .iter()
            .map(|t| json!({ "id": t.id, "name": t.name, "slug": t.slug, "taxonomy": t.taxonomy, "link": api.url(&t.url()) }))
            .collect();
        embedded.insert("wordr:term".into(), json!([list]));
    }

    item["_embedded"] = embedded.into();

    Ok(())
}

pub(super) fn query(api: &Api, kind: &PostType) -> Result<Query, Fail> {
    let mut orderings = vec![
        "author",
        "date",
        "id",
        "include",
        "modified",
        "parent",
        "relevance",
        "slug",
        "include_slugs",
        "title",
    ];

    if matches!(kind.name.as_str(), "page" | "nav_menu_item") {
        orderings.push("menu_order");
    }
    api.one_of("orderby", &orderings)?;
    api.one_of(
        "status",
        &[
            "publish",
            "future",
            "draft",
            "pending",
            "private",
            "trash",
            "auto-draft",
            "inherit",
            "any",
        ],
    )?;

    let editor = api.can("edit_posts");
    let mut statuses = api.list("status").unwrap_or_default();

    if statuses.iter().any(|status| status != "publish") {
        if !editor {
            return Err(invalid("Status is forbidden."));
        }
        if statuses.iter().any(|status| status == "any") {
            statuses = ["publish", "future", "draft", "pending", "private"]
                .map(str::to_owned)
                .to_vec();
        }
    }

    let mut author = api.ids("author").unwrap_or_default();

    // Without the right to edit other people's work, unpublished means one's own.
    if statuses.iter().any(|status| status != "publish") && !api.can("edit_others_posts") {
        author = vec![api.user.as_ref().map_or(-1, |user| user.id)];
    }

    let date = |name: &str| api.text(name).map(|value| value.replace('T', " "));
    // Filters only apply to the taxonomies this type carries.
    let mut taxonomies: Vec<&str> = api
        .registry
        .taxonomies_for(&kind.name)
        .iter()
        .map(|t| t.name.as_str())
        .collect();

    if kind.name == "wordr_block" {
        taxonomies.push("wordr_pattern_category");
    }

    let (mut wanted_terms, mut unwanted_terms) = (Vec::new(), Vec::new());

    for taxonomy in taxonomies {
        let field = match taxonomy {
            "category" => "categories",
            "post_tag" => "tags",
            other => other,
        };
        if let Some(ids) = api.ids(field) {
            wanted_terms.push((taxonomy.to_owned(), ids));
        }
        if let Some(ids) = api.ids(&format!("{field}_exclude")) {
            unwanted_terms.push((taxonomy.to_owned(), ids));
        }
    }

    Ok(Query {
        post_type: kind.name.clone(),
        mime: None,
        statuses,
        search: api.text("search").unwrap_or_default(),
        include: api.ids("include").unwrap_or_default(),
        exclude: api.ids("exclude").unwrap_or_default(),
        slugs: api.list("slug").unwrap_or_default(),
        authors: author,
        authors_excluded: api.ids("author_exclude").unwrap_or_default(),
        parents: api.ids("parent").unwrap_or_default(),
        terms: wanted_terms,
        terms_excluded: unwanted_terms,
        any_taxonomy: api.text("tax_relation").as_deref() == Some("OR"),
        menu_order: api.number("menu_order"),
        parents_excluded: api.ids("parent_exclude").unwrap_or_default(),
        modified_after: date("modified_after"),
        modified_before: date("modified_before"),
        after: date("after"),
        before: date("before"),
        order_by: api.text("orderby").unwrap_or_else(|| "date".to_owned()),
        ascending: api.text("order").as_deref() == Some("asc"),
        limit: api.per_page(),
        offset: api.offset(),
    })
}

/// Asking for a page after the last one is an error.
pub(super) fn in_range(api: &Api, found: usize) -> Result<(), Fail> {
    if api.page() > 1 && found == 0 {
        return Err(Fail(
            400,
            "rest_post_invalid_page_number",
            "The page number requested is larger than the number of pages available.",
        ));
    }

    Ok(())
}

async fn index(api: &Api, kind: &PostType) -> Answer {
    if matches!(kind.name.as_str(), "wordr_block" | "wordr_font_family") && !api.can("edit_posts") {
        return Ok(Err(forbidden()));
    }

    let mut wanted = match query(api, kind) {
        Ok(wanted) => wanted,
        Err(fail) => return Ok(Err(fail)),
    };

    if api.params.contains_key("sticky") {
        let list = sticky().await?;

        if api.flag("sticky") {
            wanted.include = if list.is_empty() { vec![0] } else { list };
        } else {
            wanted.exclude.extend(list);
        }
    }

    let (found, total) = posts::query(&wanted).await?;
    // WordPress counts nothing when the first page holds nothing.
    let total = if found.is_empty() && api.page() <= 1 { 0 } else { total };

    if let Err(fail) = in_range(api, found.len()) {
        return Ok(Err(fail));
    }

    let mut items = Vec::new();

    for post in &found {
        items.push(resource(api, post).await?);
    }

    Ok(Ok(Out::Page(items, total)))
}

/// Creates a post when `existing` is `None`, otherwise updates it.
async fn save(api: &Api, kind: &PostType, existing: Option<Post>) -> Answer {
    let user = match api.me() {
        Ok(user) => user,
        Err(fail) => return Ok(Err(fail)),
    };
    let allowed = match &existing {
        Some(post) => may_edit(user, post),
        None => may_create(user, &kind.name),
    };

    if !allowed {
        return Ok(Err(forbidden()));
    }

    let creating = existing.is_none();
    let old = existing.unwrap_or(Post {
        status: if kind.name.starts_with("wordr_") {
            "publish"
        } else {
            "draft"
        }
        .to_owned(),
        comment_status: if kind.name == "page" { "closed" } else { "open" }.to_owned(),
        author_id: user.id,
        ..Post::default()
    });
    let mut status = api.text("status").unwrap_or_else(|| old.status.clone());

    if !["publish", "future", "draft", "pending", "private"].contains(&status.as_str()) {
        return Ok(Err(invalid("Invalid status.")));
    }
    if matches!(status.as_str(), "publish" | "private" | "future") && status != old.status && !user.can("publish_posts")
    {
        return Ok(Err(forbidden()));
    }

    let zone = time::zone_name().await?;
    let date = match (api.text("date_gmt"), api.text("date")) {
        (Some(gmt), _) => match time::from_local(&gmt, "UTC") {
            Some((_, gmt)) => time::from_local(&time::to_local(&gmt, &zone).unwrap_or_else(|| gmt.clone()), &zone),
            None => return Ok(Err(invalid("Invalid date."))),
        },
        (None, Some(local)) => match time::from_local(&local, &zone) {
            Some(date) => Some(date),
            None => return Ok(Err(invalid("Invalid date."))),
        },
        _ => None,
    };

    if let Some((_, gmt)) = &date
        && matches!(status.as_str(), "publish" | "future")
    {
        status = if *gmt > crate::wordr::now() {
            "future"
        } else {
            "publish"
        }
        .to_owned();
    }

    let author = match api.number("author") {
        Some(author) if author != old.author_id => {
            if !user.can("edit_others_posts") || users::find(author).await?.is_none() {
                return Ok(Err(forbidden()));
            }
            author
        }
        _ => old.author_id,
    };
    let title = api.text("title").unwrap_or(old.title);
    let mut content = api.text("content").unwrap_or(old.content);
    let mut excerpt = api.text("excerpt").unwrap_or(old.excerpt);

    if kind.name == "wordr_font_family" {
        content = api.text("font_family_settings").unwrap_or(content);
    } else if !user.can("unfiltered_html") {
        content = format::kses(&content);
        excerpt = format::kses(&excerpt);
    }

    let comment_status = match api.text("comment_status") {
        Some(wanted) if matches!(wanted.as_str(), "open" | "closed") => wanted,
        _ => old.comment_status,
    };
    let slug = api.text("slug").unwrap_or(old.slug);
    let draft = Draft {
        author_id: author,
        post_type: &kind.name,
        title: &title,
        content: &content,
        excerpt: &excerpt,
        slug: &slug,
        status: &status,
        comment_status: &comment_status,
        date,
    };
    let id = if creating {
        let id = posts::insert(&draft).await?;
        // Pages take no comments or pings unless asked for.
        if kind.name == "page" {
            posts::set_ping_status(id, "closed").await?;
        }
        id
    } else {
        posts::update(old.id, &draft).await?;
        old.id
    };

    posts::set_author(id, author).await?;
    write_extras(api, user, kind, id).await?;
    terms::recount().await?;

    let mut event = rhai::Map::new();
    event.insert("id".into(), id.into());
    event.insert("title".into(), title.into());
    event.insert("status".into(), status.into());
    event.insert("type".into(), kind.name.clone().into());
    api.extensions.run_action("save_post", Some(event.into()));
    api.extensions.finish().await?;

    let Some(post) = posts::find(id).await? else {
        return Ok(Err(not_found()));
    };
    let value = resource(api, &post).await?;

    Ok(Ok(if creating { Out::Created(value) } else { Out::One(value) }))
}

/// Everything about a post that is not in its own row.
async fn write_extras(api: &Api, user: &User, kind: &PostType, id: i64) -> laravel::Result<()> {
    if let Some(password) = api.text("password") {
        posts::set_password(id, &password).await?;
    }
    if api.params.contains_key("parent") || api.params.contains_key("menu_order") {
        let old = posts::details(id).await?;
        posts::set_order(
            id,
            api.number("parent").unwrap_or(old.parent),
            api.number("menu_order").unwrap_or(old.menu_order),
        )
        .await?;
    }
    if let Some(ping @ ("open" | "closed")) = api.text("ping_status").as_deref() {
        posts::set_ping_status(id, ping).await?;
    }
    if let Some(template) = api.text("template") {
        meta::set(id, "_wordr_page_template", &template).await?;
    }
    if kind.name == "wordr_block"
        && let Some(status) = api
            .params
            .get("meta")
            .and_then(|meta| meta["wordr_pattern_sync_status"].as_str())
    {
        meta::set(id, "wordr_pattern_sync_status", status).await?;
    }
    if let Some(footnotes) = api.params.get("meta").and_then(|meta| meta["footnotes"].as_str()) {
        meta::set(id, "footnotes", footnotes).await?;
    }
    match api.number("featured_media") {
        Some(0) => meta::delete(id, "_thumbnail_id").await?,
        Some(image) if media::find(image).await?.is_some_and(|file| file.is_image) => {
            meta::set(id, "_thumbnail_id", &image.to_string()).await?;
        }
        _ => {}
    }
    if kind.name == "post" && api.params.contains_key("sticky") && user.can("edit_others_posts") {
        set_sticky(id, api.flag("sticky")).await?;
    }
    if let Some(format) = api.text("format").filter(|_| kind.name == "post") {
        let ids = if format == "standard" || !format.chars().all(|c| c.is_ascii_lowercase()) {
            Vec::new()
        } else {
            vec![terms::ensure("post_format", &format!("post-format-{format}")).await?]
        };
        terms::sync(id, &["post_format"], &ids).await?;
    }

    let mut taxonomies: Vec<String> = api
        .registry
        .taxonomies_for(&kind.name)
        .iter()
        .map(|t| t.name.clone())
        .collect();

    if kind.name == "wordr_block" {
        taxonomies.push("wordr_pattern_category".to_owned());
    }

    for taxonomy in taxonomies {
        let field = match taxonomy.as_str() {
            "category" => "categories",
            "post_tag" => "tags",
            other => other,
        };
        let Some(wanted) = api.ids(field) else {
            continue;
        };
        let ids: Vec<i64> = terms::all(&taxonomy)
            .await?
            .iter()
            .filter(|t| wanted.contains(&t.id))
            .map(|t| t.taxonomy_id)
            .collect();
        terms::sync(id, &[&taxonomy], &ids).await?;
    }

    Ok(())
}

async fn destroy(api: &Api, post: Post) -> Answer {
    let user = match api.me() {
        Ok(user) => user,
        Err(fail) => return Ok(Err(fail)),
    };

    if !may_edit(user, &post) {
        return Ok(Err(forbidden()));
    }

    let force = api.flag("force") || post.post_type.starts_with("wordr_");
    let previous = resource(api, &post).await?;

    let value = if force {
        posts::delete_forever(post.id).await?;
        json!({ "deleted": true, "previous": previous })
    } else if post.status == "trash" {
        return Ok(Err(Fail(
            410,
            "rest_already_trashed",
            "The post has already been deleted.",
        )));
    } else {
        posts::set_status(post.id, "trash").await?;
        let mut value = previous;
        value["status"] = "trash".into();
        value
    };
    terms::recount().await?;

    Ok(Ok(Out::One(value)))
}

async fn revision_resource(api: &Api, revision: &Post, parent: &Post) -> laravel::Result<Value> {
    let details = posts::details(revision.id).await?;

    let mut value = json!({
        "id": revision.id,
        "parent": parent.id,
        "author": revision.author_id,
        "date": iso(&revision.date),
        "date_gmt": iso(&revision.date_gmt),
        "modified": iso(&revision.modified),
        "modified_gmt": iso(&details.modified_gmt),
        "slug": revision.slug,
        "guid": { "rendered": details.guid },
        "title": { "rendered": format::escape(&revision.title) },
        "content": { "rendered": format::autop(&revision.content) },
        "excerpt": { "rendered": format::autop(&format::escape(&revision.excerpt)) },
        "meta": { "footnotes": "" },
        "_links": { "parent": [{ "href": api.url(&format!("/wordr-json/wordr/v2/{}/{}", base_of(&parent.post_type), parent.id)) }] },
    });

    if api.editing() {
        value["title"]["raw"] = revision.title.clone().into();
        value["content"]["raw"] = revision.content.clone().into();
        value["excerpt"]["raw"] = revision.excerpt.clone().into();
    }

    Ok(value)
}

/// `revisions` and `autosaves` of one post.
async fn history(api: &Api, parent: Post, autosaves: bool, id: Option<i64>) -> Answer {
    let user = match api.me() {
        Ok(user) => user,
        Err(fail) => return Ok(Err(fail)),
    };

    if !may_edit(user, &parent) {
        return Ok(Err(forbidden()));
    }

    let slug = format!("{}-autosave-v1", parent.id);

    if autosaves && id.is_none() && api.method == "POST" {
        let saved = posts::autosave(
            parent.id,
            user.id,
            &api.text("title").unwrap_or(parent.title.clone()),
            &api.text("content")
                .map(|c| {
                    if user.can("unfiltered_html") {
                        c
                    } else {
                        format::kses(&c)
                    }
                })
                .unwrap_or(parent.content.clone()),
            &api.text("excerpt").unwrap_or(parent.excerpt.clone()),
        )
        .await?;
        let Some(saved) = posts::find(saved).await? else {
            return Ok(Err(not_found()));
        };
        return Ok(Ok(Out::One(revision_resource(api, &saved, &parent).await?)));
    }

    let found: Vec<Post> = posts::revisions(parent.id)
        .await?
        .into_iter()
        .filter(|r| !autosaves || r.slug == slug)
        .collect();

    Ok(match id {
        None => {
            let mut items = Vec::new();
            for revision in &found {
                items.push(revision_resource(api, revision, &parent).await?);
            }
            Ok(Out::All(items))
        }
        Some(id) => match found.into_iter().find(|r| r.id == id) {
            Some(revision) if api.reading() => Ok(Out::One(revision_resource(api, &revision, &parent).await?)),
            Some(revision) if api.deleting() && !autosaves => {
                let previous = revision_resource(api, &revision, &parent).await?;
                posts::delete_forever(revision.id).await?;
                Ok(Out::One(json!({ "deleted": true, "previous": previous })))
            }
            _ => Err(not_found()),
        },
    })
}

pub async fn route(api: &Api, path: &[&str]) -> Answer {
    let Some(kind) = kind(api, path[0]) else {
        return Ok(Err(no_route()));
    };

    if let [_] = path {
        return match api.method.as_str() {
            "GET" | "HEAD" => index(api, &kind).await,
            "POST" => save(api, &kind, None).await,
            _ => Ok(Err(no_route())),
        };
    }

    let Some(post) = (match path[1].parse() {
        Ok(id) => posts::find(id).await?.filter(|post: &Post| post.post_type == kind.name),
        Err(_) => None,
    }) else {
        return Ok(Err(not_found()));
    };

    match &path[2..] {
        [] if api.reading() => {
            let unlocked = post.password.is_empty() || api.text("password") == Some(post.password.clone());

            if !visible(api, &post) {
                return Ok(Err(if api.user.is_none() {
                    Fail(401, "rest_forbidden", "Sorry, you are not allowed to do that.")
                } else {
                    forbidden()
                }));
            }

            let mut value = resource(api, &post).await?;

            if unlocked && !post.password.is_empty() {
                value["content"]["rendered"] = format::autop(&post.content).into();
            }

            Ok(Ok(Out::One(value)))
        }
        [] if api.deleting() => destroy(api, post).await,
        [] => save(api, &kind, Some(post)).await,
        ["font-faces"] if kind.name == "wordr_font_family" => super::extras::font_faces(api, post.id, None).await,
        ["font-faces", id] if kind.name == "wordr_font_family" => {
            super::extras::font_faces(api, post.id, Some(id)).await
        }
        ["revisions"] => history(api, post, false, None).await,
        ["autosaves"] => history(api, post, true, None).await,
        [which @ ("revisions" | "autosaves"), id] => {
            history(api, post, *which == "autosaves", Some(id.parse().unwrap_or(0))).await
        }
        _ => Ok(Err(no_route())),
    }
}
