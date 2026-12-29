use laravel::http::IntoResponse;
use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, extensions, page, registry};
use crate::http::handlers::auth::require;
use crate::wordr::posts::{self, Draft, Filter, Post};
use crate::wordr::seo;
use crate::wordr::types::{PostType, Registry};
use crate::wordr::users::User;
use crate::wordr::{format, media, meta, terms, time};

/// Whether `user` may change `post`. Contributors lose access once it is live.
fn may_edit(user: &User, post: &Post) -> bool {
    if post.post_type == "page" || post.author_id != user.id {
        user.can("edit_others_posts")
    } else {
        user.can("publish_posts") || (user.can("edit_posts") && !post.is_public())
    }
}

fn check_type(user: &User, registry: &Registry, post_type: &str) -> laravel::Result<PostType> {
    let kind = registry.post_type(post_type).cloned().or_abort(404)?;

    if post_type == "page" && !user.can("edit_others_posts") {
        laravel::abort!(403);
    }

    Ok(kind)
}

/// The entry `id`, if it is of an editable type and `user` may change it.
async fn editable(user: &User, registry: &Registry, id: i64) -> laravel::Result<Post> {
    let post = posts::find(id)
        .await?
        .filter(|post| registry.post_type(&post.post_type).is_some())
        .or_abort(404)?;

    if !may_edit(user, &post) {
        laravel::abort!(403);
    }

    Ok(post)
}

#[laravel::query]
pub struct ListQuery {
    post_type: Option<String>,
    status: Option<String>,
    s: Option<String>,
    paged: Option<i64>,
}

pub async fn index(session: Session, Query(query): Query<ListQuery>) -> laravel::Result<Html> {
    let me = require(&session, "edit_posts").await?;
    let post_type = query.post_type.unwrap_or_else(|| "post".to_owned());
    let kind = check_type(&me, &registry().await?, &post_type)?;

    let status = query.status.unwrap_or_else(|| "any".to_owned());
    let search = query.s.unwrap_or_default();
    let number = query.paged.unwrap_or(1).clamp(1, 1_000_000);
    let (found, total) = posts::list(&Filter {
        post_type: &post_type,
        status: &status,
        search: &search,
        author_id: if me.can("edit_others_posts") { 0 } else { me.id },
        limit: 20,
        offset: (number - 1) * 20,
        ..Filter::default()
    })
    .await?;
    let data = context! {
        post_type,
        type_label => kind.label,
        status,
        search,
        total,
        number,
        has_more => number * 20 < total,
        posts => Value::from_serialize(&found),
    };

    page("posts.html", &session, &me, data).await
}

async fn form(session: &Session, me: &User, registry: &Registry, post: &Post) -> laravel::Result<Html> {
    let saved = post.id > 0;
    let selected = if saved {
        terms::for_post(post.id).await?
    } else {
        Vec::new()
    };
    let mut choices = Vec::new();

    for taxonomy in registry.taxonomies_for(&post.post_type) {
        choices.push(context! {
            name => taxonomy.name,
            label => taxonomy.label,
            hierarchical => taxonomy.hierarchical,
            terms => Value::from_serialize(if taxonomy.hierarchical { terms::all(&taxonomy.name).await? } else { Vec::new() }),
            typed => selected.iter().filter(|term| term.taxonomy == taxonomy.name).map(|term| term.name.clone()).collect::<Vec<_>>().join(", "),
        });
    }

    let fields: Vec<_> = if saved {
        meta::all(post.id)
            .await?
            .into_iter()
            .filter(|(key, _)| !key.starts_with('_'))
            .collect()
    } else {
        Vec::new()
    };
    let thumbnail: i64 = if saved {
        meta::get(post.id, "_thumbnail_id")
            .await?
            .and_then(|id| id.parse().ok())
            .unwrap_or(0)
    } else {
        0
    };
    let revisions = if saved {
        posts::revisions(post.id).await?
    } else {
        Vec::new()
    };
    let images: Vec<_> = if me.can("upload_files") {
        media::recent(100)
            .await?
            .into_iter()
            .filter(|file| file.is_image)
            .collect()
    } else {
        Vec::new()
    };
    let search = async |key: &str| -> laravel::Result<String> {
        Ok(if saved {
            meta::get(post.id, key).await?.unwrap_or_default()
        } else {
            String::new()
        })
    };
    let report = if saved {
        Some(super::seo::report_on(post).await?)
    } else {
        None
    };
    let data = context! {
        seo => context! {
            title => search(seo::TITLE).await?,
            description => search(seo::DESCRIPTION).await?,
            keyword => search(seo::KEYWORD).await?,
            noindex => !search(seo::NOINDEX).await?.is_empty(),
            price => search(seo::PRICE).await?,
            currency => search(seo::CURRENCY).await?,
            translations => search(seo::TRANSLATIONS).await?,
        },
        report => report.map(|report| Value::from_serialize(&report)),
        post => Value::from_serialize(post),
        password => post.password,
        url => if saved { post.url() } else { String::new() },
        taxonomies => choices,
        selected => selected.iter().map(|term| term.taxonomy_id).collect::<Vec<_>>(),
        fields => fields,
        thumbnail,
        images => Value::from_serialize(images),
        revisions => Value::from_serialize(revisions.iter().map(|r| (r.id, r.date.clone(), r.title.clone())).collect::<Vec<_>>()),
        publish_on => if post.status == "future" { post.date.replace(' ', "T") } else { String::new() },
        can_publish => me.can("publish_posts"),
        timezone => time::zone_name().await?,
    };

    page("edit.html", session, me, data).await
}

/// Scores what is in the editor now, without saving it.
pub async fn check(session: Session, request: Request) -> laravel::Result<Response> {
    require(&session, "edit_posts").await?;

    let input = request.parse::<PostForm>()?;
    let title = input.title.unwrap_or_default();
    let content = input.content.unwrap_or_default();
    let draft = Post {
        excerpt: input.excerpt.unwrap_or_default(),
        content: content.clone(),
        ..Post::default()
    };
    let slug = input
        .slug
        .filter(|slug| !slug.is_empty())
        .unwrap_or_else(|| format::slugify(&title));
    let report = seo::analyze(&seo::Entry {
        title: &title,
        seo_title: &input.seo_title.unwrap_or_default(),
        description: &super::seo::description_of(&draft, &input.seo_description.unwrap_or_default()),
        keyword: &input.seo_keyword.unwrap_or_default(),
        slug: &slug,
        content: &content,
        has_image: input.thumbnail.is_some_and(|image| image > 0),
        duplicate_title: super::seo::duplicated(&title, input.post_id.unwrap_or(0)).await?,
    });
    let body = serde_json::to_string(&report).map_err(std::io::Error::other)?;

    Ok(body.into_response().with_header("content-type", "application/json"))
}

#[laravel::query]
pub struct NewQuery {
    post_type: Option<String>,
}

pub async fn create(session: Session, Query(query): Query<NewQuery>) -> laravel::Result<Html> {
    let me = require(&session, "edit_posts").await?;
    let post_type = query.post_type.unwrap_or_else(|| "post".to_owned());
    let registry = registry().await?;
    check_type(&me, &registry, &post_type)?;

    let post = Post {
        post_type,
        status: "draft".to_owned(),
        comment_status: "open".to_owned(),
        ..Post::default()
    };

    form(&session, &me, &registry, &post).await
}

pub async fn edit(Params(id): Params<i64>, session: Session) -> laravel::Result<Html> {
    let me = require(&session, "edit_posts").await?;
    let registry = registry().await?;
    let post = editable(&me, &registry, id).await?;

    form(&session, &me, &registry, &post).await
}

#[laravel::input]
pub struct PostForm {
    post_type: Option<String>,
    title: Option<String>,
    content: Option<String>,
    excerpt: Option<String>,
    slug: Option<String>,
    status: Option<String>,
    comment_status: Option<String>,
    password: Option<String>,
    publish_on: Option<String>,
    thumbnail: Option<i64>,
    /// Ticked terms of hierarchical taxonomies.
    terms: Option<Vec<i64>>,
    /// Comma separated names, parallel to `typed_taxonomies`.
    typed: Option<Vec<Option<String>>>,
    typed_taxonomies: Option<Vec<String>>,
    meta_key: Option<Vec<Option<String>>>,
    meta_value: Option<Vec<Option<String>>>,
    /// Sent by the editor, so that an absent field means "cleared".
    post_id: Option<i64>,
    seo_present: Option<String>,
    seo_title: Option<String>,
    seo_description: Option<String>,
    seo_keyword: Option<String>,
    seo_noindex: Option<String>,
    seo_price: Option<String>,
    seo_currency: Option<String>,
    seo_translations: Option<String>,
}

async fn save(me: &User, session: &Session, existing: Option<Post>, input: PostForm) -> laravel::Result<Redirect> {
    let extensions = extensions().await?;
    let registry = extensions.registry();
    let post_type = match &existing {
        Some(post) => post.post_type.clone(),
        None => input.post_type.unwrap_or_else(|| "post".to_owned()),
    };
    check_type(me, &registry, &post_type)?;

    let mut status = match input.status.as_deref() {
        Some("publish") if me.can("publish_posts") => "publish",
        Some("private") if me.can("publish_posts") => "private",
        Some("future") if me.can("publish_posts") => "future",
        Some("publish" | "private" | "future" | "pending") => "pending",
        _ => "draft",
    };
    let date = match input.publish_on.as_deref() {
        Some(value) if me.can("publish_posts") => time::from_local(value, &time::zone_name().await?),
        _ => None,
    };

    match &date {
        Some((_, gmt)) if matches!(status, "publish" | "future") => {
            status = if *gmt > crate::wordr::now() {
                "future"
            } else {
                "publish"
            };
        }
        _ if status == "future" && !existing.as_ref().is_some_and(|post| post.status == "future") => status = "publish",
        _ => {}
    }

    let title = input.title.unwrap_or_default();
    let mut content = input.content.unwrap_or_default();
    let mut excerpt = input.excerpt.unwrap_or_default();

    if !me.can("unfiltered_html") {
        content = format::kses(&content);
        excerpt = format::kses(&excerpt);
    }

    let slug = input.slug.unwrap_or_default();
    let draft = Draft {
        author_id: me.id,
        post_type: &post_type,
        title: &title,
        content: &content,
        excerpt: &excerpt,
        slug: &slug,
        status,
        comment_status: if input.comment_status.is_some() {
            "open"
        } else {
            "closed"
        },
        date,
    };
    let id = match existing {
        Some(post) => {
            posts::update(post.id, &draft).await?;
            post.id
        }
        None => posts::insert(&draft).await?,
    };

    posts::set_password(id, &input.password.unwrap_or_default()).await?;

    let keys = input.meta_key.unwrap_or_default();
    let values = input.meta_value.unwrap_or_default();
    let fields: Vec<(String, String)> = keys
        .into_iter()
        .zip(values.into_iter().chain(std::iter::repeat(None)))
        .filter_map(|(key, value)| Some((key?, value.unwrap_or_default())))
        .collect();
    meta::save_custom(id, &fields).await?;

    if input.seo_present.is_some() {
        for (key, value) in [
            (seo::TITLE, input.seo_title),
            (seo::DESCRIPTION, input.seo_description),
            (seo::KEYWORD, input.seo_keyword),
            (seo::NOINDEX, input.seo_noindex),
            (seo::PRICE, input.seo_price),
            (seo::CURRENCY, input.seo_currency),
            (seo::TRANSLATIONS, input.seo_translations),
        ] {
            // Translations take a line each, so they may run longer.
            let limit = if key == seo::TRANSLATIONS { 2000 } else { 300 };
            let value: String = value.unwrap_or_default().trim().chars().take(limit).collect();

            if value.is_empty() {
                meta::delete(id, key).await?;
            } else {
                meta::set(id, key, &value).await?;
            }
        }
    }

    match input.thumbnail.filter(|image| *image > 0) {
        Some(image) if media::find(image).await?.is_some_and(|file| file.is_image) => {
            meta::set(id, "_thumbnail_id", &image.to_string()).await?;
        }
        _ => meta::delete(id, "_thumbnail_id").await?,
    }

    save_terms(
        id,
        &registry,
        &post_type,
        input.terms.unwrap_or_default(),
        input.typed_taxonomies.unwrap_or_default(),
        input.typed.unwrap_or_default(),
    )
    .await?;

    let mut event = rhai::Map::new();
    event.insert("id".into(), id.into());
    event.insert("title".into(), title.into());
    event.insert("status".into(), status.into());
    event.insert("type".into(), post_type.into());
    extensions.run_action("save_post", Some(event.into()));
    extensions.finish().await?;

    Ok(back(session, &format!("/wordr-admin/post/{id}"), "Saved."))
}

async fn save_terms(
    id: i64,
    registry: &Registry,
    post_type: &str,
    ticked: Vec<i64>,
    typed_taxonomies: Vec<String>,
    typed: Vec<Option<String>>,
) -> laravel::Result<()> {
    let taxonomies = registry.taxonomies_for(post_type);

    if taxonomies.is_empty() {
        return Ok(());
    }

    let mut ids = Vec::new();

    for taxonomy in &taxonomies {
        if taxonomy.hierarchical {
            let known: Vec<i64> = terms::all(&taxonomy.name)
                .await?
                .iter()
                .map(|term| term.taxonomy_id)
                .collect();
            let mut chosen: Vec<i64> = ticked.iter().copied().filter(|id| known.contains(id)).collect();

            if taxonomy.name == "category" && chosen.is_empty() {
                chosen.push(terms::ensure("category", "Uncategorized").await?);
            }

            ids.extend(chosen);
        }
    }

    for (name, value) in typed_taxonomies.iter().zip(typed) {
        if !taxonomies.iter().any(|t| !t.hierarchical && t.name == *name) {
            continue;
        }

        for term in value
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|term| !term.is_empty())
        {
            if !format::slugify(term).is_empty() {
                ids.push(terms::ensure(name, term).await?);
            }
        }
    }

    let names: Vec<&str> = taxonomies.iter().map(|taxonomy| taxonomy.name.as_str()).collect();

    terms::sync(id, &names, &ids).await
}

pub async fn store(session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "edit_posts").await?;
    let input = request.parse::<PostForm>()?;

    save(&me, &session, None, input).await
}

pub async fn update(Params(id): Params<i64>, session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "edit_posts").await?;
    let post = editable(&me, &registry().await?, id).await?;
    let input = request.parse::<PostForm>()?;

    save(&me, &session, Some(post), input).await
}

#[laravel::input]
pub struct StatusForm {
    status: Option<String>,
}

/// Moves a post to the trash, restores it as a draft, or deletes it for good.
pub async fn status(Params(id): Params<i64>, session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "edit_posts").await?;
    let post = editable(&me, &registry().await?, id).await?;

    match request.parse::<StatusForm>()?.status.as_deref() {
        Some("delete") if post.status == "trash" => posts::delete_forever(id).await?,
        Some("trash") => posts::set_status(id, "trash").await?,
        _ => posts::set_status(id, "draft").await?,
    }
    terms::recount().await?;

    Ok(back(
        &session,
        &format!("/wordr-admin/edit?post_type={}", post.post_type),
        "Updated.",
    ))
}

pub async fn restore(Params((id, revision)): Params<(i64, i64)>, session: Session) -> laravel::Result<Redirect> {
    let me = require(&session, "edit_posts").await?;
    editable(&me, &registry().await?, id).await?;

    let notice = if posts::restore_revision(id, revision).await? {
        "Revision restored."
    } else {
        "No such revision."
    };

    Ok(back(&session, &format!("/wordr-admin/post/{id}"), notice))
}
