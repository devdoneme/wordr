//! Terms, comments, media, users, application passwords and menus.

use laravel::http::UploadedFile;
use serde_json::{Value, json};

use super::posts as rest_posts;
use super::{Answer, Api, Fail, Out, forbidden, invalid, no_route, not_found, refine};
use crate::wordr::media::{self, Attachment};
use crate::wordr::menus;
use crate::wordr::posts::{self, Draft, Filter, Post, Query};
use crate::wordr::terms::{self, Term};
use crate::wordr::types::PostType;
use crate::wordr::users::{self, User};
use crate::wordr::{comments, format, meta, options, site};

/// `?`-style guard: returns the refusal from the enclosing answer.
macro_rules! check {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(fail) => return Ok(Err(fail)),
        }
    };
}

// Terms.

async fn term(api: &Api, found: &Term) -> laravel::Result<Value> {
    let details = terms::details(found.taxonomy_id).await?;
    let base = base_of(&found.taxonomy);
    let mut value = json!({
        "id": found.id,
        "count": found.count,
        "description": details.0,
        "link": api.url(&terms::path(found).await?),
        "name": found.name,
        "slug": found.slug,
        "taxonomy": found.taxonomy,
        "meta": [],
        "_links": api.links(base, found.id),
    });

    if found.taxonomy == "nav_menu" {
        let mut locations = Vec::new();
        for (location, _) in menus::LOCATIONS {
            if menus::assigned(location).await? == found.taxonomy_id {
                locations.push(location);
            }
        }
        value["locations"] = json!(locations);
        value["auto_add"] = json!(false);
    } else if found.taxonomy != "post_tag" {
        value["parent"] = json!(details.1);
    }

    Ok(value)
}

fn base_of(taxonomy: &str) -> &str {
    match taxonomy {
        "category" => "categories",
        "post_tag" => "tags",
        "nav_menu" => "menus",
        other => other,
    }
}

fn taxonomy_of(collection: &str) -> &str {
    match collection {
        "categories" => "category",
        "tags" => "post_tag",
        "menus" => "nav_menu",
        other => other,
    }
}

async fn save_menu_locations(api: &Api, menu: i64) -> laravel::Result<()> {
    let Some(wanted) = api.list("locations") else {
        return Ok(());
    };

    for (location, _) in menus::LOCATIONS {
        if wanted.iter().any(|name| name == location) {
            menus::assign(location, menu).await?;
        } else if menus::assigned(location).await? == menu {
            menus::assign(location, 0).await?;
        }
    }

    Ok(())
}

async fn terms_route(api: &Api, collection: &str, id: Option<i64>) -> Answer {
    let taxonomy = taxonomy_of(collection);
    let menu = taxonomy == "nav_menu";

    if menu && !api.can("manage_options") && !api.can("edit_posts") {
        return Ok(Err(if api.user.is_none() {
            Fail(401, "rest_cannot_view", "Sorry, you are not allowed to do that.")
        } else {
            forbidden()
        }));
    }

    let capability = if menu { "manage_options" } else { "manage_categories" };
    let found = match id {
        Some(id) => Some(match terms::by_id(taxonomy, id).await? {
            Some(found) => found,
            None => return Ok(Err(not_found())),
        }),
        None => None,
    };

    if api.reading() {
        check!(api.one_of(
            "orderby",
            &[
                "id",
                "include",
                "name",
                "slug",
                "include_slugs",
                "term_group",
                "description",
                "count"
            ]
        ));
        if menu && api.params.contains_key("post") {
            return Ok(Err(forbidden()));
        }

        return Ok(Ok(match found {
            Some(found) => Out::One(term(api, &found).await?),
            None => {
                let mut items = Vec::new();
                let post = api.number("post");
                let all = match post {
                    Some(post) => {
                        let readable = posts::find(post)
                            .await?
                            .is_some_and(|p| p.is_public() && p.password.is_empty());
                        let found = if readable || api.can("edit_others_posts") {
                            terms::for_post(post).await?
                        } else {
                            Vec::new()
                        };
                        found.into_iter().filter(|t| t.taxonomy == taxonomy).collect()
                    }
                    None => terms::all(taxonomy).await?,
                };

                for found in all.iter().filter(|t| !api.flag("hide_empty") || t.count > 0) {
                    items.push(term(api, found).await?);
                }
                if let Some(parent) = api.number("parent") {
                    items.retain(|item| item["parent"] == parent);
                }

                Out::All(refine(api, items, &["name", "slug"]))
            }
        }));
    }

    check!(api.require(capability));

    if api.deleting() {
        let Some(found) = found else {
            return Ok(Err(no_route()));
        };
        // Terms cannot be trashed.
        if !api.flag("force") {
            return Ok(Err(Fail(
                501,
                "rest_trash_not_supported",
                "Terms do not support trashing. Set 'force=true' to delete.",
            )));
        }
        let previous = term(api, &found).await?;
        terms::delete(found.taxonomy_id).await?;
        return Ok(Ok(Out::One(json!({ "deleted": true, "previous": previous }))));
    }

    let creating = found.is_none();
    let found = match found {
        Some(found) => {
            let name = api.text("name").unwrap_or_else(|| found.name.clone());
            if !terms::rename(&found, &name, &api.text("slug").unwrap_or_default()).await? {
                return Ok(Err(invalid("That name or slug cannot be used.")));
            }
            found
        }
        None => {
            let name = api.text("name").unwrap_or_default();
            if format::slugify(&name).is_empty() {
                return Ok(Err(invalid("A name is required.")));
            }
            if terms::find(taxonomy, &format::slugify(&name)).await?.is_some() {
                return Ok(Err(Fail(
                    400,
                    "term_exists",
                    "A term with the name provided already exists.",
                )));
            }
            let taxonomy_id = terms::ensure(taxonomy, &name).await?;
            let made = terms::all(taxonomy)
                .await?
                .into_iter()
                .find(|t| t.taxonomy_id == taxonomy_id);
            let Some(made) = made else {
                return Ok(Err(not_found()));
            };
            if let Some(slug) = api.text("slug") {
                terms::rename(&made, &name, &slug).await?;
            }
            made
        }
    };

    let details = terms::details(found.taxonomy_id).await?;
    terms::set_details(
        found.taxonomy_id,
        &api.text("description").unwrap_or(details.0),
        api.number("parent")
            .filter(|parent| *parent != found.id)
            .unwrap_or(details.1),
    )
    .await?;

    if menu {
        save_menu_locations(api, found.taxonomy_id).await?;
    }

    let Some(found) = terms::by_id(taxonomy, found.id).await? else {
        return Ok(Err(not_found()));
    };
    let value = term(api, &found).await?;

    Ok(Ok(if creating { Out::Created(value) } else { Out::One(value) }))
}

// Comments.

fn avatar(email: &str) -> Value {
    let hash = users::sha256(&email.trim().to_ascii_lowercase());
    let url = |size: u32| format!("https://secure.gravatar.com/avatar/{hash}?s={size}&d=mm&r=g");

    json!({ "24": url(24), "48": url(48), "96": url(96) })
}

async fn comment_path(c: &comments::Comment) -> laravel::Result<String> {
    let page = match posts::find(c.post_id).await? {
        Some(post) => posts::path(&post).await?,
        None => "/".to_owned(),
    };

    Ok(format!("{page}#comment-{}", c.id))
}

async fn comment(api: &Api, c: &comments::Comment) -> laravel::Result<Value> {
    let (user_id, url, date_gmt) = comments::details(c.id).await?;
    let mut value = json!({
        "id": c.id,
        "post": c.post_id,
        "parent": c.parent,
        "author": user_id,
        "author_name": c.author,
        "author_url": url,
        "author_avatar_urls": avatar(&c.email),
        "date": c.date.replace(' ', "T"),
        "date_gmt": date_gmt.replace(' ', "T"),
        "content": { "rendered": format::autop(&format::kses(&c.content)) },
        "link": api.url(&comment_path(c).await?),
        "status": match c.approved.as_str() { "1" => "approved", "0" => "hold", other => other },
        "type": "comment",
        "meta": { "_wordr_note_status": null },
        "_links": api.links("comments", c.id),
    });

    if api.editing() && api.can("moderate_comments") {
        value["content"]["raw"] = c.content.clone().into();
        value["author_email"] = c.email.clone().into();
    }

    Ok(value)
}

/// Approved comments on published, unprotected posts are public.
async fn comment_visible(api: &Api, c: &comments::Comment) -> laravel::Result<bool> {
    Ok(api.can("moderate_comments")
        || (c.approved == "1"
            && posts::find(c.post_id)
                .await?
                .is_some_and(|p| p.is_public() && p.password.is_empty())))
}

async fn listed_comments(api: &Api) -> laravel::Result<Result<Out, Fail>> {
    if let Err(fail) = api.one_of(
        "orderby",
        &["date", "date_gmt", "id", "include", "post", "parent", "type"],
    ) {
        return Ok(Err(fail));
    }

    let moderator = api.can("moderate_comments");
    let statuses: &[&str] = match api.text("status").as_deref() {
        None | Some("approve" | "approved") => &["1"],
        Some("hold") if moderator => &["0"],
        Some("spam") if moderator => &["spam"],
        Some("trash") if moderator => &["trash"],
        Some("any") if moderator => &["1", "0"],
        Some("any") => &["1"],
        _ => &[],
    };
    let posts = api.ids("post");
    let parents = api.ids("parent");
    let parents_excluded = api.ids("parent_exclude").unwrap_or_default();
    let include = api.ids("include");
    let exclude = api.ids("exclude").unwrap_or_default();
    let authors = api.ids("author");
    let authors_excluded = api.ids("author_exclude").unwrap_or_default();
    let email = api.text("author_email").filter(|_| moderator);
    let search = api.text("search").unwrap_or_default().to_lowercase();
    let (after, before) = (api.text("after"), api.text("before"));
    // Only comments are stored here, so other types match nothing.
    let typed = api.text("type").is_none_or(|kind| kind == "comment");
    let mut found = Vec::new();

    for status in statuses.iter().filter(|_| typed) {
        for c in comments::list(status).await? {
            let author = comments::details(c.id).await?.0;
            let date = c.date.replace(' ', "T");
            let matches = posts.as_ref().is_none_or(|ids| ids.contains(&c.post_id))
                && parents.as_ref().is_none_or(|ids| ids.contains(&c.parent))
                && !parents_excluded.contains(&c.parent)
                && include.as_ref().is_none_or(|ids| ids.contains(&c.id))
                && !exclude.contains(&c.id)
                && authors.as_ref().is_none_or(|ids| ids.contains(&author))
                && !authors_excluded.contains(&author)
                && email.as_ref().is_none_or(|wanted| c.email.eq_ignore_ascii_case(wanted))
                && after.as_ref().is_none_or(|wanted| date > *wanted)
                && before.as_ref().is_none_or(|wanted| date < *wanted)
                && (search.is_empty() || c.content.to_lowercase().contains(&search));

            if matches && comment_visible(api, &c).await? {
                found.push((date, author, c));
            }
        }
    }

    match api.text("orderby").as_deref() {
        Some("id") => found.sort_by_key(|(_, _, c)| c.id),
        Some("post") => found.sort_by_key(|(_, _, c)| (c.post_id, c.id)),
        Some("parent") => found.sort_by_key(|(_, _, c)| (c.parent, c.id)),
        Some("include") => {
            let wanted = include.clone().unwrap_or_default();
            found.retain(|(_, _, c)| wanted.contains(&c.id));
            found.sort_by_key(|(_, _, c)| wanted.iter().position(|id| *id == c.id));
        }
        _ => found.sort_by(|a, b| (&a.0, a.2.id).cmp(&(&b.0, b.2.id))),
    }
    // Newest first unless asked otherwise.
    if api.text("orderby").as_deref() != Some("include") && api.text("order").as_deref() != Some("asc") {
        found.reverse();
    }

    let mut items = Vec::new();

    for (_, _, c) in &found {
        items.push(comment(api, c).await?);
    }

    Ok(Ok(Out::All(items)))
}

async fn comments_route(api: &Api, id: Option<i64>) -> Answer {
    let found = match id {
        Some(id) => Some(match comments::find(id).await? {
            Some(found) => found,
            None => return Ok(Err(not_found())),
        }),
        None => None,
    };
    let status = match api.text("status").as_deref() {
        Some("approved" | "approve") => Some("1"),
        Some("hold") => Some("0"),
        Some("spam") => Some("spam"),
        Some("trash") => Some("trash"),
        _ => None,
    };

    if api.reading() {
        return Ok(match found {
            Some(found) if comment_visible(api, &found).await? => Ok(Out::One(comment(api, &found).await?)),
            Some(_) => Err(forbidden()),
            None => listed_comments(api).await?,
        });
    }

    let user = check!(api.me());
    let content = api.text("content").map(|text| format::kses(&text));

    let Some(found) = found else {
        if api.method != "POST" {
            return Ok(Err(no_route()));
        }
        let post = posts::find(api.number("post").unwrap_or_default())
            .await?
            .filter(|post| post.is_public() && post.comment_status == "open" && post.password.is_empty());
        let Some(post) = post else {
            return Ok(Err(forbidden()));
        };
        let content = content.unwrap_or_default();
        if content.trim().is_empty() {
            return Ok(Err(invalid("Write a comment.")));
        }
        let id = comments::insert(&comments::NewComment {
            post_id: post.id,
            user_id: user.id,
            author: &user.display_name,
            email: &user.email,
            content: &content,
            approved: user.can("moderate_comments"),
        })
        .await?;
        if let Some(parent) = api.number("parent")
            && comments::find(parent).await?.is_some_and(|c| c.post_id == post.id)
        {
            comments::set_parent(id, parent).await?;
        }
        let Some(made) = comments::find(id).await? else {
            return Ok(Err(not_found()));
        };
        return Ok(Ok(Out::Created(comment(api, &made).await?)));
    };

    check!(api.require("moderate_comments"));

    if api.deleting() {
        let previous = comment(api, &found).await?;
        return Ok(Ok(Out::One(if api.flag("force") {
            comments::delete(found.id).await?;
            json!({ "deleted": true, "previous": previous })
        } else {
            comments::set_status(found.id, "trash").await?;
            let mut value = previous;
            value["status"] = "trash".into();
            value
        })));
    }

    if let Some(content) = content {
        comments::edit(found.id, &content).await?;
    }
    if let Some(status) = status {
        comments::set_status(found.id, status).await?;
    }
    let Some(found) = comments::find(found.id).await? else {
        return Ok(Err(not_found()));
    };

    Ok(Ok(Out::One(comment(api, &found).await?)))
}

// Media.

async fn file(api: &Api, file: &Attachment) -> laravel::Result<Value> {
    let post = posts::find(file.id).await?.unwrap_or_default();
    let details = posts::details(file.id).await?;
    let mut measured = media::measurements(file.id).await?;
    let sizes = json!({
        "thumbnail": { "source_url": api.url(&file.thumbnail) },
        "medium": { "source_url": api.url(&file.medium) },
        "large": { "source_url": api.url(&file.large) },
        "full": { "source_url": api.url(&file.url) },
    });

    measured.insert("sizes".to_owned(), sizes);
    let size = measured.get("filesize").cloned().unwrap_or(Value::Null);
    let name = file.url.rsplit('/').next().unwrap_or_default().to_owned();

    Ok(json!({
        "id": file.id,
        "date": post.date.replace(' ', "T"),
        "date_gmt": post.date_gmt.replace(' ', "T"),
        "modified": post.modified.replace(' ', "T"),
        "modified_gmt": details.modified_gmt.replace(' ', "T"),
        "guid": { "rendered": details.guid },
        "slug": post.slug,
        "status": post.status,
        "type": "attachment",
        "class_list": [format!("post-{}", file.id), "attachment", "type-attachment", format!("status-{}", post.status), "hentry"],
        "featured_media": 0,
        "filename": name,
        "filesize": size,
        "link": api.url(&file.url),
        "title": { "rendered": format::escape(&file.title) },
        "author": post.author_id,
        "comment_status": post.comment_status,
        "ping_status": details.ping_status,
        "template": "",
        "meta": [],
        "description": { "rendered": format::autop(&post.content) },
        "caption": { "rendered": format::autop(&post.excerpt) },
        "alt_text": file.alt,
        "media_type": if file.is_image { "image" } else { "file" },
        "mime_type": file.mime,
        "post": (details.parent > 0).then_some(details.parent),
        "source_url": api.url(&file.url),
        "media_details": measured,
        "_links": api.links("media", file.id),
    }))
}

pub async fn upload(api: &Api, sent: Option<UploadedFile>) -> Answer {
    let user = check!(api.require("upload_files"));
    let Some(sent) = sent else {
        return Ok(Err(invalid("Send the file as multipart field `file`.")));
    };
    let extension = sent.extension().unwrap_or_default().to_owned();

    Ok(
        match media::store(user.id, sent.client_name(), &extension, sent.bytes().await?.to_vec()).await? {
            Ok(id) => match media::find(id).await? {
                Some(found) => Ok(Out::Created(file(api, &found).await?)),
                None => Err(not_found()),
            },
            Err(_) => Err(invalid("That file is not allowed.")),
        },
    )
}

async fn media_list(api: &Api) -> Answer {
    check!(api.one_of("status", &["inherit", "private", "trash"]));

    let kind = PostType {
        name: "attachment".to_owned(),
        label: String::new(),
        public: true,
        has_archive: false,
        show_in_rest: true,
    };
    // `status` was checked against the attachment list above.
    let mut wanted = check!(
        rest_posts::query(api, &kind).or_else(|fail| if api.params.contains_key("status") {
            Ok(Query::default())
        } else {
            Err(fail)
        })
    );
    wanted.post_type = kind.name;
    wanted.statuses = api.list("status").unwrap_or_else(|| vec!["inherit".to_owned()]);
    wanted.mime = api.text("mime_type").or_else(|| {
        api.text("media_type").map(|kind| {
            format!(
                "{}/%",
                kind.chars().filter(char::is_ascii_alphabetic).collect::<String>()
            )
        })
    });

    let (posts, total) = posts::query(&wanted).await?;
    check!(rest_posts::in_range(api, posts.len()));
    let mut items = Vec::new();

    for post in &posts {
        if let Some(found) = media::find(post.id).await? {
            items.push(file(api, &found).await?);
        }
    }

    Ok(Ok(Out::Page(
        items,
        if posts.is_empty() && api.page() <= 1 { 0 } else { total },
    )))
}

/// Uploaded files may be listed by the people who upload; a single file is
/// public once it is attached to a published post.
async fn media_route(api: &Api, id: Option<i64>, action: Option<&str>) -> Answer {
    let Some(id) = id else {
        if !api.reading() {
            return Ok(Err(invalid("Send the file as multipart field `file`.")));
        }
        check!(api.require("upload_files"));
        return media_list(api).await;
    };
    let Some(found) = media::find(id).await? else {
        return Ok(Err(not_found()));
    };
    let owner = posts::find(id).await?.map(|post| post.author_id);
    let parent = posts::details(id).await?.parent;
    let attached = parent > 0
        && posts::find(parent)
            .await?
            .is_some_and(|p| p.is_public() && p.password.is_empty());
    let mine = api
        .user
        .as_ref()
        .is_some_and(|user| user.can("upload_files") && (owner == Some(user.id) || user.can("edit_others_posts")));

    if api.reading() && action.is_none() {
        let readable = attached || api.can("upload_files");
        return Ok(if readable {
            Ok(Out::One(file(api, &found).await?))
        } else {
            Err(forbidden())
        });
    }
    if !mine {
        check!(api.me());
        return Ok(Err(forbidden()));
    }

    match action {
        Some("edit") => {
            let turns = api.number("rotation").unwrap_or(0).rem_euclid(360) / 90;
            for _ in 0..turns {
                if !media::rotate(id).await? {
                    return Ok(Err(invalid("This file cannot be edited.")));
                }
            }
        }
        // Thumbnails are made when the file is uploaded.
        Some("post-process") => {}
        Some(_) => return Ok(Err(no_route())),
        None if api.deleting() => {
            let previous = file(api, &found).await?;
            media::delete(id).await?;
            return Ok(Ok(Out::One(json!({ "deleted": true, "previous": previous }))));
        }
        None => {
            media::update(
                id,
                &api.text("title").unwrap_or(found.title),
                &api.text("alt_text").unwrap_or(found.alt),
            )
            .await?;

            if api.params.contains_key("caption") || api.params.contains_key("description") {
                let old = posts::find(id).await?.unwrap_or_default();
                let clean = |text: String| format::kses(&text);
                media::set_texts(
                    id,
                    &api.text("caption").map_or(old.excerpt, clean),
                    &api.text("description").map_or(old.content, clean),
                )
                .await?;
            }
        }
    }

    Ok(match media::find(id).await? {
        Some(found) => Ok(Out::One(file(api, &found).await?)),
        None => Err(not_found()),
    })
}

// Users.

/// The capability names WordPress grants to its built-in roles.
const CAPABILITIES: &str = "switch_themes edit_themes activate_plugins edit_plugins edit_users edit_files manage_options \
    moderate_comments manage_categories manage_links upload_files import unfiltered_html edit_posts edit_others_posts \
    edit_published_posts publish_posts edit_pages read level_10 level_9 level_8 level_7 level_6 level_5 level_4 level_3 \
    level_2 level_1 level_0 edit_others_pages edit_published_pages publish_pages delete_pages delete_others_pages \
    delete_published_pages delete_posts delete_others_posts delete_published_posts delete_private_posts edit_private_posts \
    read_private_posts delete_private_pages edit_private_pages read_private_pages delete_users create_users \
    unfiltered_upload edit_dashboard update_plugins delete_plugins install_plugins update_themes install_themes \
    update_core list_users remove_users promote_users edit_theme_options delete_themes export";

async fn account(api: &Api, user: &User) -> laravel::Result<Value> {
    let get = async |key: &str| -> laravel::Result<String> { Ok(users::meta(user.id, key).await?.unwrap_or_default()) };
    let own = api
        .user
        .as_ref()
        .is_some_and(|me| me.id == user.id || me.can("manage_options"));
    let mut value = json!({
        "id": user.id,
        "name": user.display_name,
        "slug": user.nicename,
        "url": users::url(user.id).await?,
        "description": get("description").await?,
        "link": api.url(&format!("/author/{}", user.nicename)),
        "avatar_urls": avatar(&user.email),
        "meta": [],
        "_links": api.links("users", user.id),
    });

    if own && api.text("context").as_deref() == Some("edit") {
        value["username"] = json!(user.login);
        value["email"] = json!(user.email);
        value["roles"] = json!([user.role()]);
        let mut capabilities: serde_json::Map<String, Value> = CAPABILITIES
            .split_whitespace()
            .filter(|name| user.can(name))
            .map(|name| (name.to_owned(), Value::Bool(true)))
            .collect();
        capabilities.insert(user.role().to_owned(), Value::Bool(true));
        value["capabilities"] = capabilities.into();
        value["extra_capabilities"] = json!({ user.role(): true });
        value["first_name"] = json!(get("first_name").await?);
        value["last_name"] = json!(get("last_name").await?);
        value["nickname"] = json!(get("nickname").await?);
        let locale = get("locale").await?;
        value["locale"] = json!(if locale.is_empty() {
            options::get_or("WORDRLANG", "en_US").await?
        } else {
            locale
        });
        value["meta"] = json!({ "persisted_preferences": [] });
        value["registered_date"] = json!(users::registered(user.id).await?.replace(' ', "T"));
    }

    Ok(value)
}

async fn has_published(user_id: i64) -> laravel::Result<bool> {
    Ok(posts::list(&Filter {
        author_id: user_id,
        limit: 0,
        ..Filter::default()
    })
    .await?
    .1 > 0)
}

/// Who may change an account's sign-in details: the person themselves, or an
/// administrator; in a network, only its owner may do it for someone else.
fn manages_sign_in(me: &User, id: i64) -> bool {
    me.id == id || (me.can("manage_options") && (!site::multisite() || me.can("manage_network")))
}

async fn save_user(api: &Api, id: Option<i64>) -> Answer {
    let me = check!(api.me());
    let admin = me.can("manage_options");
    let password = api.text("password").unwrap_or_default();
    let email = api.text("email").unwrap_or_default();
    let role = api.list("roles").and_then(|roles| roles.into_iter().next());

    if !password.is_empty() && password.chars().count() < crate::wordr::security::password_min().await? {
        return Ok(Err(invalid("That password is too short.")));
    }
    if !email.is_empty() && !email.contains('@') {
        return Ok(Err(invalid("That email is not valid.")));
    }
    if role.as_ref().is_some_and(|role| !users::ROLES.contains(&role.as_str())) {
        return Ok(Err(invalid("Unknown role.")));
    }
    if !email.is_empty()
        && users::find_by_login(&email)
            .await?
            .is_some_and(|other| Some(other.id) != id)
    {
        return Ok(Err(invalid("That email is already used.")));
    }

    let creating = id.is_none();
    let id = match id {
        None => {
            if !admin || (site::multisite() && !me.can("manage_network")) {
                return Ok(Err(forbidden()));
            }
            let login = api.text("username").unwrap_or_default();
            if login.is_empty() || login.len() > 60 || email.is_empty() || password.is_empty() {
                return Ok(Err(invalid("username, email and password are required.")));
            }
            if users::find_by_login(&login).await?.is_some() {
                return Ok(Err(invalid("That username is taken.")));
            }
            users::create(&login, &email, &password, role.as_deref().unwrap_or("subscriber")).await?
        }
        Some(id) => {
            let credentials = !password.is_empty() || !email.is_empty();

            if (me.id != id && !admin) || (role.is_some() && !admin) || (credentials && !manages_sign_in(me, id)) {
                return Ok(Err(forbidden()));
            }
            if users::find(id).await?.filter(User::is_member).is_none() {
                return Ok(Err(not_found()));
            }
            if !email.is_empty() {
                users::set_email(id, &email).await?;
            }
            if !password.is_empty() {
                users::set_password(id, &password).await?;
            }
            if let Some(role) = &role
                && me.id != id
            {
                users::set_role(id, role).await?;
            }
            id
        }
    };

    if let Some(name) = api.text("name").filter(|name| !name.trim().is_empty()) {
        users::set_display_name(id, name.trim()).await?;
    }
    for key in ["first_name", "last_name", "nickname", "description", "locale"] {
        if let Some(value) = api.text(key) {
            users::set_meta(id, key, &format::strip_tags(&value)).await?;
        }
    }
    if let Some(url) = api.text("url")
        && (url.is_empty() || url.starts_with("http://") || url.starts_with("https://"))
    {
        users::set_url(id, &url).await?;
    }

    let Some(user) = users::find(id).await? else {
        return Ok(Err(not_found()));
    };
    let mut value = account(api, &user).await?;
    value["email"] = json!(user.email);
    value["roles"] = json!([user.role()]);

    Ok(Ok(if creating { Out::Created(value) } else { Out::One(value) }))
}

async fn users_route(api: &Api, path: &[&str]) -> Answer {
    if crate::wordr::security::hide_users().await? {
        check!(api.me());
    }

    let id = match path.first() {
        None => None,
        Some(&"me") => Some(check!(api.me()).id),
        Some(id) => match id.parse() {
            Ok(id) => Some(id),
            Err(_) => return Ok(Err(not_found())),
        },
    };

    if let (Some(id), Some(&"application-passwords")) = (id, path.get(1)) {
        return application_passwords(api, id, path.get(2).copied()).await;
    }
    if path.len() > 1 {
        return Ok(Err(no_route()));
    }

    let Some(id) = id else {
        if api.method == "POST" {
            return save_user(api, None).await;
        }
        check!(api.one_of(
            "orderby",
            &[
                "id",
                "include",
                "name",
                "registered_date",
                "slug",
                "include_slugs",
                "email",
                "url"
            ]
        ));
        check!(api.one_of("search_columns", &["id", "username", "slug", "email", "name"]));

        let roles = api.list("roles");
        let capabilities = api.list("capabilities").filter(|_| api.can("manage_options"));
        let authors_only = api.text("who").as_deref() == Some("authors") || api.flag("has_published_posts");
        let mut items = Vec::new();

        for user in users::all().await? {
            // Like WordPress, the public only sees people who have published.
            let listed = (api.can("manage_options") && user.is_member()) || has_published(user.id).await?;

            if listed
                && roles
                    .as_ref()
                    .is_none_or(|roles| roles.iter().any(|role| role == user.role()))
                && capabilities
                    .as_ref()
                    .is_none_or(|all| all.iter().all(|capability| user.can(capability)))
                && (!authors_only || user.can("edit_posts") || has_published(user.id).await?)
            {
                items.push(account(api, &user).await?);
            }
        }

        return Ok(Ok(Out::All(refine(api, items, &["name", "slug"]))));
    };

    if api.reading() {
        let allowed = api
            .user
            .as_ref()
            .is_some_and(|me| me.id == id || me.can("manage_options"));

        return Ok(match users::find(id).await? {
            Some(user) if allowed || has_published(id).await? => {
                let mut value = account(api, &user).await?;
                // The user who is signed in can see which connector key the request used, and its scope.
                if api.me().ok().is_some_and(|me| me.id == user.id)
                    && let Some(signed) = api.signed_by.as_deref()
                    && let Some(entry) = users::app_passwords(user.id)
                        .await?
                        .into_iter()
                        .find(|entry| entry.uuid == signed)
                {
                    value["connector"] =
                        json!({ "name": entry.name, "scope": entry.scope, "enabled": !entry.disabled });
                }
                Ok(Out::One(value))
            }
            _ => Err(not_found()),
        });
    }

    if !api.deleting() {
        return save_user(api, Some(id)).await;
    }

    let me = check!(api.require("manage_options"));

    if id == me.id {
        return Ok(Err(invalid("You cannot delete yourself.")));
    }
    let Some(user) = users::find(id).await?.filter(User::is_member) else {
        return Ok(Err(not_found()));
    };
    let previous = account(api, &user).await?;

    if site::multisite() {
        users::remove_from_site(id).await?;
    } else {
        if !api.flag("force") {
            return Ok(Err(Fail(
                501,
                "rest_trash_not_supported",
                "Users do not support trashing. Set 'force=true' to delete.",
            )));
        }
        let reassign = api.number("reassign").filter(|other| *other != id).unwrap_or(me.id);
        users::delete(id, reassign).await?;
    }

    Ok(Ok(Out::One(json!({ "deleted": true, "previous": previous }))))
}

fn password_record(entry: &users::AppPassword) -> Value {
    json!({
        "uuid": entry.uuid, "app_id": "", "name": entry.name, "created": entry.created.replace(' ', "T"),
        "scope": entry.scope, "enabled": !entry.disabled,
        "last_used": null, "last_ip": null, "_links": {},
    })
}

async fn application_passwords(api: &Api, id: i64, uuid: Option<&str>) -> Answer {
    let me = check!(api.me());

    if !manages_sign_in(me, id) || users::find(id).await?.is_none() {
        return Ok(Err(forbidden()));
    }

    let entries = users::app_passwords(id).await?;

    Ok(match uuid {
        None if api.reading() => Ok(Out::All(entries.iter().map(password_record).collect())),
        None if api.deleting() => {
            let count = entries.len();
            users::revoke_app_passwords(id, None).await?;
            Ok(Out::One(json!({ "deleted": true, "count": count })))
        }
        None => {
            let name = api.text("name").unwrap_or_default();
            if name.trim().is_empty() {
                return Ok(Err(invalid("A name is required.")));
            }
            let scope = api.text("scope").unwrap_or_else(|| "full".to_owned());
            if !matches!(scope.as_str(), "read" | "edit" | "full") {
                return Ok(Err(invalid("The scope must be read, edit or full.")));
            }
            let password = users::create_named_app_password(id, name.trim()).await?;
            users::update_app_password(id, &users::app_password_uuid(&password), name.trim(), &scope, false).await?;
            let entry = users::app_passwords(id).await?.pop();
            let mut value = entry.as_ref().map_or_else(|| json!({}), password_record);
            value["password"] = json!(password);
            Ok(Out::Created(value))
        }
        // The password that signed this request, when it is one of this user's.
        Some("introspect") => match api
            .signed_by
            .as_deref()
            .and_then(|signed| entries.iter().find(|entry| entry.uuid == signed))
        {
            Some(entry) if api.reading() => Ok(Out::One(password_record(entry))),
            _ => Err(not_found()),
        },
        Some(uuid) => match entries.iter().find(|entry| entry.uuid == uuid) {
            None => Err(not_found()),
            Some(entry) if api.reading() => Ok(Out::One(password_record(entry))),
            Some(entry) if api.deleting() => {
                let previous = password_record(entry);
                users::revoke_app_passwords(id, Some(uuid)).await?;
                Ok(Out::One(json!({ "deleted": true, "previous": previous })))
            }
            // Renewing replaces the key: the answer carries the new password once, and the old one stops working.
            Some(_) if api.flag("renew") => match users::regenerate_app_password(id, uuid).await? {
                Some(password) => {
                    let fresh = users::app_passwords(id)
                        .await?
                        .into_iter()
                        .find(|item| item.uuid == users::app_password_uuid(&password));
                    let mut value = fresh.as_ref().map_or_else(|| json!({}), password_record);
                    value["password"] = json!(password);
                    Ok(Out::One(value))
                }
                None => Err(not_found()),
            },
            Some(entry) => {
                let name = api.text("name").unwrap_or_else(|| entry.name.clone());
                let scope = api.text("scope").unwrap_or_else(|| entry.scope.clone());
                if !matches!(scope.as_str(), "read" | "edit" | "full") {
                    return Ok(Err(invalid("The scope must be read, edit or full.")));
                }
                let enabled = if api.params.contains_key("enabled") {
                    api.flag("enabled")
                } else {
                    !entry.disabled
                };
                users::update_app_password(id, uuid, &name, &scope, !enabled).await?;
                let mut value = password_record(entry);
                value["name"] = json!(name);
                value["scope"] = json!(scope);
                value["enabled"] = json!(enabled);
                Ok(Out::One(value))
            }
        },
    })
}

// Menu items.

async fn menu_item(api: &Api, post: &Post) -> laravel::Result<Value> {
    let get = async |key: &str| -> laravel::Result<String> { Ok(meta::get(post.id, key).await?.unwrap_or_default()) };
    let kind = get("_menu_item_type").await?;
    let object = get("_menu_item_object").await?;
    let object_id: i64 = get("_menu_item_object_id").await?.parse().unwrap_or(0);
    let mut url = get("_menu_item_url").await?;
    let mut title = post.title.clone();

    match kind.as_str() {
        "post_type" => {
            if let Some(target) = posts::find(object_id).await? {
                url = api.url(&target.url());
                if title.is_empty() {
                    title = target.title;
                }
            }
        }
        "taxonomy" => {
            if let Some(target) = terms::by_id(&object, object_id).await? {
                url = api.url(&target.url());
                if title.is_empty() {
                    title = target.name;
                }
            }
        }
        _ => {}
    }

    let menu = terms::for_post(post.id)
        .await?
        .into_iter()
        .find(|t| t.taxonomy == "nav_menu");

    Ok(json!({
        "id": post.id,
        "title": if api.editing() { json!({ "rendered": format::escape(&title), "raw": post.title }) } else { json!({ "rendered": format::escape(&title) }) },
        "status": post.status,
        "url": url,
        "attr_title": post.excerpt,
        "description": post.content,
        "type": kind,
        "type_label": match kind.as_str() { "post_type" => "Page", "taxonomy" => "Category", _ => "Custom Link" },
        "object": object,
        // A custom link points at itself.
        "object_id": if kind == "custom" && object_id == 0 { post.id } else { object_id },
        "parent": get("_menu_item_menu_item_parent").await?.parse::<i64>().unwrap_or(0),
        "menu_order": posts::details(post.id).await?.menu_order,
        "target": get("_menu_item_target").await?,
        "classes": [""],
        "xfn": [get("_menu_item_xfn").await?],
        "invalid": false,
        "menus": menu.map_or(0, |t| t.id),
        "meta": [],
        "_links": api.links("menu-items", post.id),
    }))
}

async fn menu_items(api: &Api, id: Option<i64>) -> Answer {
    check!(api.require("edit_posts"));

    let found = match id {
        Some(id) => Some(
            match posts::find(id).await?.filter(|p| p.post_type == "nav_menu_item") {
                Some(found) => found,
                None => return Ok(Err(not_found())),
            },
        ),
        None => None,
    };

    if api.reading() {
        return Ok(Ok(match found {
            Some(found) => Out::One(menu_item(api, &found).await?),
            None => {
                let kind = PostType {
                    name: "nav_menu_item".to_owned(),
                    label: String::new(),
                    public: false,
                    has_archive: false,
                    show_in_rest: true,
                };
                let mut wanted = check!(rest_posts::query(api, &kind));

                if api.text("orderby").is_none() {
                    wanted.order_by = "menu_order".to_owned();
                }
                // Items are read in menu order unless asked otherwise.
                wanted.ascending = api.text("order").as_deref() != Some("desc");
                for (name, group) in [
                    ("menus", &mut wanted.terms),
                    ("menus_exclude", &mut wanted.terms_excluded),
                ] {
                    if let Some(ids) = api.ids(name) {
                        group.push(("nav_menu".to_owned(), ids));
                    }
                }

                let (mut posts, total) = posts::query(&wanted).await?;
                check!(rest_posts::in_range(api, posts.len()));
                if api.text("orderby").as_deref() == Some("include") {
                    posts.sort_by_key(|post| wanted.include.iter().position(|id| *id == post.id));
                }
                let mut items = Vec::new();
                for post in &posts {
                    items.push(menu_item(api, post).await?);
                }
                Out::Page(items, if posts.is_empty() && api.page() <= 1 { 0 } else { total })
            }
        }));
    }

    let me = check!(api.require("manage_options"));

    if api.deleting() {
        let Some(found) = found else {
            return Ok(Err(no_route()));
        };
        let previous = menu_item(api, &found).await?;
        posts::delete_forever(found.id).await?;
        return Ok(Ok(Out::One(json!({ "deleted": true, "previous": previous }))));
    }

    let creating = found.is_none();
    let previous = match &found {
        Some(found) => menu_item(api, found).await?,
        None => {
            json!({ "type": "custom", "object": "custom", "object_id": 0, "url": "", "parent": 0, "menus": 0, "menu_order": 0 })
        }
    };
    let field = |name: &str| {
        api.text(name).unwrap_or_else(|| match &previous[name] {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
    };
    let (kind, url) = (field("type"), field("url"));

    if !["custom", "post_type", "taxonomy"].contains(&kind.as_str()) {
        return Ok(Err(invalid("Unknown menu item type.")));
    }
    if kind == "custom" && !menus::is_safe_url(&url) {
        return Ok(Err(invalid(
            "Enter an http, https, mailto, tel or site-relative address.",
        )));
    }

    // `previous` was built for reading; the stored title is the post's own.
    let title = api
        .text("title")
        .unwrap_or_else(|| found.as_ref().map_or_else(String::new, |f| f.title.clone()));
    let draft = Draft {
        author_id: me.id,
        post_type: "nav_menu_item",
        title: &title,
        content: &format::kses(&api.text("description").unwrap_or_default()),
        excerpt: &api.text("attr_title").unwrap_or_default(),
        slug: "",
        status: "publish",
        comment_status: "closed",
        date: None,
    };
    let id = match &found {
        Some(found) => {
            posts::update(found.id, &draft).await?;
            found.id
        }
        None => posts::insert(&draft).await?,
    };

    for (key, value) in [
        ("_menu_item_type", kind.clone()),
        ("_menu_item_object", field("object")),
        ("_menu_item_object_id", field("object_id")),
        ("_menu_item_url", if kind == "custom" { url } else { String::new() }),
        ("_menu_item_menu_item_parent", field("parent")),
        (
            "_menu_item_target",
            if api.text("target").as_deref() == Some("_blank") {
                "_blank".to_owned()
            } else {
                String::new()
            },
        ),
    ] {
        meta::set(id, key, &value).await?;
    }
    posts::set_order(id, 0, field("menu_order").parse().unwrap_or(0)).await?;

    let menu: i64 = field("menus").parse().unwrap_or(0);
    if let Some(menu) = terms::by_id("nav_menu", menu).await? {
        terms::sync(id, &["nav_menu"], &[menu.taxonomy_id]).await?;
    }
    terms::recount().await?;

    let Some(post) = posts::find(id).await? else {
        return Ok(Err(not_found()));
    };
    let value = menu_item(api, &post).await?;

    Ok(Ok(if creating { Out::Created(value) } else { Out::One(value) }))
}

async fn menu_item_autosaves(api: &Api, id: i64, autosave: Option<&str>) -> Answer {
    let me = check!(api.require("manage_options"));
    let Some(item) = posts::find(id).await?.filter(|p| p.post_type == "nav_menu_item") else {
        return Ok(Err(not_found()));
    };

    if autosave.is_none() && api.method == "POST" {
        let title = api.text("title").unwrap_or_else(|| item.title.clone());
        posts::autosave(item.id, me.id, &title, &item.content, &item.excerpt).await?;
    } else if !api.reading() {
        return Ok(Err(no_route()));
    }

    let name = format!("{id}-autosave-v1");
    let mut found = Vec::new();

    for saved in posts::revisions(id).await?.into_iter().filter(|r| r.slug == name) {
        let mut value = menu_item(api, &item).await?;
        value["id"] = json!(saved.id);
        value["parent"] = json!(id);
        value["title"] = json!({ "rendered": format::escape(&saved.title), "raw": saved.title });
        found.push(value);
    }

    Ok(match autosave {
        None if api.reading() => Ok(Out::All(found)),
        None => found.pop().map(Out::One).ok_or_else(not_found),
        Some(wanted) => found
            .into_iter()
            .find(|v| v["id"].as_i64() == wanted.parse().ok())
            .map(Out::One)
            .ok_or_else(not_found),
    })
}

async fn menu_locations(api: &Api, name: Option<&str>) -> Answer {
    check!(api.require("edit_posts"));

    let mut found = Vec::new();

    for (location, label) in menus::LOCATIONS {
        let assigned = menus::assigned(location).await?;
        let menu = terms::all("nav_menu")
            .await?
            .into_iter()
            .find(|t| t.taxonomy_id == assigned)
            .map_or(0, |t| t.id);
        found.push((location, json!({ "name": location, "description": label, "menu": menu, "_links": api.links("menu-locations", location) })));
    }

    Ok(match name {
        None => Ok(Out::One(Value::Object(
            found.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        ))),
        Some(name) => found
            .into_iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| Out::One(v))
            .ok_or_else(not_found),
    })
}

pub async fn route(api: &Api, path: &[&str]) -> Answer {
    let collection = path[0];
    let rest = &path[1..];

    if collection == "users" {
        return users_route(api, rest).await;
    }
    if collection == "menu-locations" {
        return menu_locations(api, rest.first().copied()).await;
    }

    let id = match rest.first() {
        Some(id) => match id.parse::<i64>() {
            Ok(id) => Some(id),
            Err(_) => return Ok(Err(not_found())),
        },
        None => None,
    };

    if collection == "media" && rest.len() <= 2 {
        return media_route(api, id, rest.get(1).copied()).await;
    }
    if collection == "menu-items"
        && let (Some(id), Some(&"autosaves")) = (id, rest.get(1))
    {
        return menu_item_autosaves(api, id, rest.get(2).copied()).await;
    }
    if rest.len() > 1 {
        return Ok(Err(no_route()));
    }

    match collection {
        "comments" => comments_route(api, id).await,
        "menu-items" => menu_items(api, id).await,
        _ => terms_route(api, collection, id).await,
    }
}
