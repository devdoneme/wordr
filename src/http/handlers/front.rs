use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use laravel::http::{IntoResponse, StatusCode};
use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};
use serde::Serialize;

use super::auth::current_user;
use crate::plugins::Extensions;
use crate::themes::Theme;
use crate::wordr::admin_path;
use crate::wordr::media::{self, Attachment};
use crate::wordr::posts::{self, Filter, Post};
use crate::wordr::terms::{self, Term};
use crate::wordr::types::Registry;
use crate::wordr::users::{self, User};
use crate::wordr::{
    analytics, comments, cron, customize, format, i18n, layout, mail, menus, meta, oembed, options, scripts, security,
    seo, widgets,
};

#[derive(Serialize)]
struct PostView {
    id: i64,
    url: String,
    title: String,
    excerpt: String,
    content: String,
    date: String,
    author: String,
    author_slug: String,
    categories: Vec<Term>,
    tags: Vec<Term>,
    comments_open: bool,
    meta: BTreeMap<String, String>,
    thumbnail: Option<Attachment>,
    /// Terms of every taxonomy the entry belongs to, keyed by taxonomy.
    terms: BTreeMap<String, Vec<Term>>,
}

/// Everything one page render needs: the active theme and the loaded plugins.
struct Site {
    theme: Theme,
    extensions: Arc<Extensions>,
    session: Session,
    user: Option<User>,
    registry: Registry,
}

#[derive(Default)]
struct Page {
    title: String,
    body_class: &'static str,
    templates: Vec<String>,
    archive_title: String,
    search_query: String,
    posts: Vec<PostView>,
    post: Option<PostView>,
    comments: Vec<serde_json::Value>,
    newer: Option<String>,
    older: Option<String>,
    /// Extra styles for a site-editor preview.
    styles: Option<String>,
    /// A real page for a visitor, not an error or a preview.
    counted: bool,
    /// Search engine tags; `None` in previews.
    seo: Option<seo::Head>,
    /// Unsaved customizer choices, for its preview.
    custom: Option<BTreeMap<String, String>>,
}

impl Site {
    async fn load(session: Session) -> laravel::Result<Self> {
        if let Err(error) = cron::tick(false).await {
            tracing::warn!("cron: {error}");
        }

        let theme = Theme::active().await?;
        let extensions = Arc::new(Extensions::load(theme.functions().as_deref()).await?);
        let user = current_user(&session).await?;

        let registry = extensions.registry();

        Ok(Self {
            theme,
            extensions,
            session,
            user,
            registry,
        })
    }

    /// Whether the visitor has entered the post's password.
    fn is_unlocked(&self, post: &Post) -> bool {
        post.password.is_empty()
            || self
                .session
                .get::<HashMap<String, String>>(UNLOCKED)
                .is_some_and(|unlocked| unlocked.get(&post.id.to_string()) == Some(&users::sha256(&post.password)))
    }

    /// Stored content after paragraphs, shortcodes and `the_content` filters.
    async fn content(&self, post: &Post) -> laravel::Result<String> {
        if !self.is_unlocked(post) {
            return Ok(format!(
                "<p>This content is password protected.</p><form method=\"post\" action=\"/wordr-postpass\">\
                 <input type=\"hidden\" name=\"_token\" value=\"{}\"><input type=\"hidden\" name=\"post_id\" value=\"{}\">\
                 <p><input type=\"password\" name=\"post_password\" placeholder=\"Password\" required></p>\
                 <p><button type=\"submit\">Enter</button></p></form>",
                format::escape(&self.session.token()),
                post.id,
            ));
        }

        let html = oembed::apply(post.id, &format::autop(&post.content)).await?;
        let html = self.extensions.do_shortcodes(&html);

        Ok(self.extensions.apply_filters("the_content", html))
    }

    async fn view_of(&self, post: &Post, full: bool) -> laravel::Result<PostView> {
        let open = self.is_unlocked(post);
        let fields: BTreeMap<String, String> = if open {
            meta::all(post.id)
                .await?
                .into_iter()
                .filter(|(key, _)| !key.starts_with('_'))
                .collect()
        } else {
            BTreeMap::new()
        };
        let thumbnail = match meta::get(post.id, "_thumbnail_id")
            .await?
            .and_then(|id| id.parse().ok())
        {
            Some(id) if open => media::find(id).await?,
            _ => None,
        };

        let mut current = rhai::Map::new();
        current.insert("id".into(), post.id.into());
        current.insert("title".into(), post.title.clone().into());
        current.insert("type".into(), post.post_type.clone().into());
        current.insert("slug".into(), post.slug.clone().into());
        let script_meta = fields
            .iter()
            .map(|(key, value)| (key.as_str().into(), value.clone().into()))
            .collect();
        self.extensions.set_post(current, script_meta);

        let excerpt = if !open {
            String::new()
        } else if post.excerpt.is_empty() {
            format::excerpt(&self.extensions.do_shortcodes(&post.content), 55)
        } else {
            post.excerpt.clone()
        };
        let mut by_taxonomy: BTreeMap<String, Vec<Term>> = BTreeMap::new();

        if full {
            for term in terms::for_post(post.id).await? {
                by_taxonomy.entry(term.taxonomy.clone()).or_default().push(term);
            }
        }

        let categories = by_taxonomy.get("category").cloned().unwrap_or_default();
        let tags = by_taxonomy.get("post_tag").cloned().unwrap_or_default();

        Ok(PostView {
            id: post.id,
            url: post.url(),
            title: self.extensions.apply_filters("the_title", post.title.clone()),
            excerpt: self.extensions.apply_filters("the_excerpt", excerpt),
            content: if full { self.content(post).await? } else { String::new() },
            date: post.date.chars().take(10).collect(),
            author: post.author_name.clone().unwrap_or_default(),
            author_slug: post.author_slug.clone().unwrap_or_default(),
            categories,
            tags,
            comments_open: post.comment_status == "open" && open,
            meta: fields,
            thumbnail,
            terms: by_taxonomy,
        })
    }

    /// Plugin output for `wordr_head`, plus the site editor's global styles.
    fn head(&self, preview: Option<&str>) -> String {
        let css = preview.map_or_else(|| layout::load(&self.theme.slug).styles.css(), str::to_owned);
        let mut head = self.extensions.run_action("wordr_head", None);

        if !css.is_empty() {
            head.push_str(&format!("<style>{css}</style>"));
        }

        head
    }

    async fn render(&self, page: Page) -> laravel::Result<Html> {
        let mut navigation: BTreeMap<&str, Vec<menus::Item>> = BTreeMap::new();

        for (location, _) in menus::LOCATIONS {
            let menu = menus::assigned(location).await?;

            if menu > 0 {
                navigation.insert(location, menus::tree(menus::items(menu).await?));
            }
        }

        // Without a header menu, list the pages.
        if !navigation.contains_key("primary") {
            let pages = posts::list(&Filter {
                post_type: "page",
                limit: 20,
                ..Filter::default()
            })
            .await?
            .0;
            let items = pages
                .iter()
                .map(|page| menus::Item {
                    id: page.id,
                    title: page.title.clone(),
                    url: page.url(),
                    parent: 0,
                    order: 0,
                    children: Vec::new(),
                })
                .collect();
            navigation.insert("primary", items);
        }

        let sidebars = widgets::render(&self.extensions).await?;
        let categories: Vec<Term> = terms::all("category")
            .await?
            .into_iter()
            .filter(|term| term.count > 0)
            .collect();

        let custom = match &page.custom {
            Some(values) => values.clone(),
            None => customize::values(&self.theme.slug).await?,
        };
        let customized = customize::style(&crate::themes::info(&self.theme.slug).settings, &custom);
        let search = match page.seo {
            Some(head) => seo::head(head).await?,
            None => String::new(),
        };
        // Previews in the editors run no third-party code.
        let code = match (&page.custom, &page.styles) {
            (None, None) => scripts::load().await?,
            _ => scripts::Scripts {
                head: String::new(),
                body: String::new(),
                footer: String::new(),
            },
        };
        let data = context! {
            custom => Value::from_serialize(&custom),
            site => context! {
                name => options::get_or("blogname", "WordR").await?,
                description => options::get_or("blogdescription", "").await?,
                language => i18n::html_lang(i18n::current().await?),
            },
            theme_url => format!("/wordr-content/themes/{}", self.theme.slug),
            title => page.title,
            body_class => page.body_class,
            archive_title => page.archive_title,
            search_query => page.search_query,
            posts => Value::from_serialize(&page.posts),
            post => Value::from_serialize(&page.post),
            comments => Value::from_serialize(&page.comments),
            pagination => context! { newer => page.newer, older => page.older },
            menu => Value::from_serialize(navigation.get("primary")),
            menus => Value::from_serialize(&navigation),
            widgets => sidebars.into_iter().map(|(id, html)| (id, Value::from_safe_string(html))).collect::<Value>(),
            categories => Value::from_serialize(&categories),
            notice => self.session.get::<String>("notice"),
            csrf_token => self.session.token(),
            user => Value::from_serialize(&self.user),
            wordr_head => Value::from_safe_string(search + self.head(page.styles.as_deref()).as_str() + customized.as_str() + code.head.as_str()),
            wordr_footer => Value::from_safe_string(self.extensions.run_action("wordr_footer", None) + code.footer.as_str()),
        };
        let mut html = self
            .theme
            .render(&page.templates, data, &self.extensions)
            .map_err(|error| std::io::Error::other(format!("theme {}: {error:#}", self.theme.slug)))?;

        scripts::after_body_tag(&mut html, &code.body);
        self.extensions.finish().await?;

        if self.user.is_none() && page.counted {
            analytics::mark();
        }

        Ok(Html::raw(html))
    }

    async fn not_found(&self) -> laravel::Result<Response> {
        let page = Page {
            title: "Page not found".to_owned(),
            body_class: "error404",
            seo: Some(seo::Head {
                noindex: true,
                ..seo::Head::default()
            }),
            templates: vec!["404.html".to_owned()],
            ..Page::default()
        };

        Ok((StatusCode::NOT_FOUND, self.render(page).await?).into_response())
    }

    async fn listing(&self, mut page: Page, filter: Filter<'_>, path: &str, number: i64) -> laravel::Result<Response> {
        let per_page = options::get_or("posts_per_page", "10")
            .await?
            .parse()
            .unwrap_or(10)
            .clamp(1, 100);
        let number = number.clamp(1, 1_000_000);
        let (found, total) = posts::list(&Filter {
            limit: per_page,
            offset: (number - 1) * per_page,
            ..filter
        })
        .await?;

        for post in &found {
            page.posts.push(self.view_of(post, false).await?);
        }

        let separator = if path.contains('?') { '&' } else { '?' };
        page.newer = (number > 1).then(|| format!("{path}{separator}paged={}", number - 1));
        page.older = (number * per_page < total).then(|| format!("{path}{separator}paged={}", number + 1));

        Ok(self.render(page).await?.into_response())
    }

    async fn singular(&self, post: Post) -> laravel::Result<Response> {
        let can_preview = self
            .user
            .as_ref()
            .is_some_and(|user| user.can("edit_others_posts") || (user.id == post.author_id && user.can("edit_posts")));

        let public_type = self.registry.post_type(&post.post_type).is_some_and(|kind| kind.public);

        if !public_type || post.status == "trash" || !(post.is_public() || can_preview) {
            return self.not_found().await;
        }

        let kind = if post.post_type == "page" { "page" } else { "single" };
        let mut templates = if matches!(post.post_type.as_str(), "post" | "page") {
            vec![format!("{kind}-{}.html", post.slug), format!("{kind}-{}.html", post.id)]
        } else {
            vec![
                format!("single-{}-{}.html", post.post_type, post.slug),
                format!("single-{}.html", post.post_type),
            ]
        };
        templates.push(format!("{kind}.html"));
        templates.push("singular.html".to_owned());

        let comments = if self.is_unlocked(&post) {
            comments::approved_for(post.id)
                .await?
                .into_iter()
                .map(|comment| {
                    let content = self
                        .extensions
                        .apply_filters("comment_text", format::autop(&format::kses(&comment.content)));

                    serde_json::json!({
                        "id": comment.id, "author": comment.author, "date": comment.date,
                        "parent": comment.parent, "content": content,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let view = self.view_of(&post, true).await?;
        let field =
            async |key: &str| -> laravel::Result<String> { Ok(meta::get(post.id, key).await?.unwrap_or_default()) };
        let written = field(seo::TITLE).await?;
        let title = if written.is_empty() {
            view.title.clone()
        } else {
            written
        };
        // A locked entry says nothing about its content.
        let description = if !post.password.is_empty() {
            String::new()
        } else {
            let written = field(seo::DESCRIPTION).await?;
            if written.is_empty() {
                format::excerpt(&view.excerpt, 25)
            } else {
                written
            }
        };
        let head = seo::Head {
            title: title.clone(),
            description,
            url: if post.is_public() {
                seo::absolute(&options::get_or("home", "").await?, &post.url())
            } else {
                String::new()
            },
            image: view
                .thumbnail
                .as_ref()
                .filter(|_| post.password.is_empty())
                .map(|image| image.url.clone())
                .unwrap_or_default(),
            noindex: !post.is_public() || !field(seo::NOINDEX).await?.is_empty(),
            published: (post.post_type == "post").then(|| (post.date.clone(), post.date.clone(), view.author.clone())),
            website: false,
            product: Some((field(seo::PRICE).await?, field(seo::CURRENCY).await?)).filter(|_| post.password.is_empty()),
            alternates: seo::alternates(&field(seo::TRANSLATIONS).await?),
        };
        let page = Page {
            counted: true,
            seo: Some(head),
            title,
            body_class: if kind == "page" { "page" } else { "single" },
            templates,
            post: Some(view),
            comments,
            ..Page::default()
        };

        Ok(self.render(page).await?.into_response())
    }
}

/// The home page as the customizer's unsaved choices would show it.
pub async fn customizer_preview(
    session: Session,
    theme: Theme,
    custom: BTreeMap<String, String>,
) -> laravel::Result<Html> {
    let mut site = Site::load(session).await?;
    site.theme = theme;

    let mut page = Page {
        body_class: "home",
        templates: vec!["front-page.html".to_owned(), "home.html".to_owned()],
        custom: Some(custom),
        ..Page::default()
    };

    for post in &posts::list(&Filter {
        limit: 5,
        ..Filter::default()
    })
    .await?
    .0
    {
        page.posts.push(site.view_of(post, false).await?);
    }

    site.render(page).await
}

/// One sample page of a theme with unsaved templates, for the site editor.
pub async fn preview(session: Session, theme: Theme, template: &str, css: &str) -> laravel::Result<Html> {
    let mut site = Site::load(session).await?;
    site.extensions = Arc::new(Extensions::load(theme.functions().as_deref()).await?);
    site.theme = theme;

    let mut page = Page {
        title: "Preview".to_owned(),
        templates: vec![format!("{template}.html")],
        styles: Some(css.to_owned()),
        ..Page::default()
    };

    match template {
        "single" | "page" => {
            let post_type = if template == "page" { "page" } else { "post" };
            let (found, _) = posts::list(&Filter {
                post_type,
                limit: 1,
                ..Filter::default()
            })
            .await?;

            if let Some(post) = found.first() {
                page.post = Some(site.view_of(post, true).await?);
            }
            page.body_class = "single";
        }
        _ => {
            for post in &posts::list(&Filter {
                limit: 5,
                ..Filter::default()
            })
            .await?
            .0
            {
                page.posts.push(site.view_of(post, false).await?);
            }
            page.archive_title = "Archive title".to_owned();
            page.older = Some("#".to_owned());
        }
    }

    site.render(page).await
}

#[laravel::query]
pub struct HomeQuery {
    s: Option<String>,
    p: Option<i64>,
    page_id: Option<i64>,
    paged: Option<i64>,
}

pub async fn home(session: Session, Query(query): Query<HomeQuery>) -> laravel::Result<Response> {
    let site = Site::load(session).await?;
    let number = query.paged.unwrap_or(1);

    if let Some(id) = query.p.or(query.page_id) {
        return match posts::find(id).await? {
            Some(post) => site.singular(post).await,
            None => site.not_found().await,
        };
    }

    if let Some(search) = query.s {
        let page = Page {
            title: format!("Search: {search}"),
            archive_title: format!("Search results for “{search}”"),
            counted: true,
            body_class: "search",
            seo: Some(seo::Head {
                noindex: true,
                ..seo::Head::default()
            }),
            templates: vec!["search.html".to_owned(), "archive.html".to_owned()],
            search_query: search.clone(),
            ..Page::default()
        };
        let path = format!("/?s={}", percent(&search));

        return site
            .listing(
                page,
                Filter {
                    search: &search,
                    ..Filter::default()
                },
                &path,
                number,
            )
            .await;
    }

    let name = options::get_or("blogname", "WordR").await?;
    let written = options::get_or("seo_home_description", "").await?;
    let page = Page {
        counted: true,
        body_class: "home",
        templates: vec!["front-page.html".to_owned(), "home.html".to_owned()],
        seo: Some(seo::Head {
            title: name,
            description: if written.is_empty() {
                options::get_or("blogdescription", "").await?
            } else {
                written
            },
            url: seo::absolute(&options::get_or("home", "").await?, "/"),
            website: true,
            ..seo::Head::default()
        }),
        ..Page::default()
    };

    site.listing(page, Filter::default(), "/", number).await
}

fn percent(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

const UNLOCKED: &str = "unlocked";

/// `/<slug>`: a post, a page, or the archive of a custom post type.
pub async fn singular(
    Params(slug): Params<String>,
    session: Session,
    Query(query): Query<Paged>,
) -> laravel::Result<Response> {
    let site = Site::load(session).await?;

    if let Some(post) = posts::find_by_slug(&slug).await? {
        return site.singular(post).await;
    }

    let Some(kind) = site.registry.post_type(&slug).filter(|kind| kind.has_archive).cloned() else {
        return site.not_found().await;
    };
    let page = Page {
        title: kind.label.clone(),
        archive_title: kind.label,
        counted: true,
        body_class: "archive",
        templates: vec![format!("archive-{}.html", kind.name), "archive.html".to_owned()],
        ..Page::default()
    };
    let filter = Filter {
        post_type: &kind.name,
        ..Filter::default()
    };

    site.listing(page, filter, &format!("/{}", kind.name), query.paged.unwrap_or(1))
        .await
}

/// `/<type>/<slug>` and `/<taxonomy>/<term>`.
pub async fn section(
    Params((base, slug)): Params<(String, String)>,
    session: Session,
    Query(query): Query<Paged>,
) -> laravel::Result<Response> {
    let site = Site::load(session).await?;

    if site
        .registry
        .post_type(&base)
        .is_some_and(|kind| !matches!(kind.name.as_str(), "post" | "page"))
    {
        return match posts::find_by_type(&base, &slug).await? {
            Some(post) => site.singular(post).await,
            None => site.not_found().await,
        };
    }

    let Some(taxonomy) = site.registry.taxonomy(&base).cloned() else {
        return nested_page(&[base, slug], site.session).await;
    };
    let Some(term) = terms::find(&base, &slug).await? else {
        return site.not_found().await;
    };
    let page = Page {
        title: term.name.clone(),
        archive_title: term.name.clone(),
        counted: true,
        body_class: "archive",
        templates: vec![format!("taxonomy-{base}.html"), "archive.html".to_owned()],
        ..Page::default()
    };
    // A taxonomy attached to several types lists the first of them.
    let post_type = taxonomy
        .post_types
        .first()
        .cloned()
        .unwrap_or_else(|| "post".to_owned());
    let filter = Filter {
        post_type: &post_type,
        term_taxonomy_id: term.taxonomy_id,
        ..Filter::default()
    };

    site.listing(
        page,
        filter,
        &format!("/{base}/{}", percent(&slug)),
        query.paged.unwrap_or(1),
    )
    .await
}

#[laravel::input]
pub struct PostPassword {
    post_id: Option<i64>,
    post_password: Option<String>,
}

/// Unlocks a password-protected entry for this session.
pub async fn unlock(session: Session, request: Request) -> laravel::Result<Redirect> {
    let input = request.parse::<PostPassword>()?;
    let post = posts::find(input.post_id.unwrap_or_default())
        .await?
        .filter(Post::is_public)
        .or_abort(404)?;

    if !post.password.is_empty() && input.post_password.as_deref() == Some(post.password.as_str()) {
        let mut unlocked: HashMap<String, String> = session.get(UNLOCKED).unwrap_or_default();
        unlocked.insert(post.id.to_string(), users::sha256(&post.password));
        session.put(UNLOCKED, unlocked);
    }

    Ok(Redirect::to(post.url()))
}

/// The page at a nested path such as `about/team`, if the parents match.
async fn nested_page(segments: &[String], session: Session) -> laravel::Result<Response> {
    let found = match segments.last() {
        Some(slug) => posts::find_by_type("page", slug).await?,
        None => None,
    };
    let site = Site::load(session).await?;

    match found {
        Some(page) if posts::path(&page).await? == format!("/{}", segments.join("/")) => site.singular(page).await,
        _ => site.not_found().await,
    }
}

/// WordPress date permalinks from an imported site, or a page two levels down.
pub async fn dated(
    Params((year, month, slug)): Params<(String, String, String)>,
    session: Session,
) -> laravel::Result<Response> {
    if year.parse::<u16>().is_ok() && month.parse::<u8>().is_ok() {
        return Ok(Redirect::to(format!("/{}", percent(&slug))).permanent().into_response());
    }

    nested_page(&[year, month, slug], session).await
}

pub async fn dated_by_day(
    Params((year, month, day, slug)): Params<(String, String, String, String)>,
    session: Session,
) -> laravel::Result<Response> {
    if year.parse::<u16>().is_ok() && month.parse::<u8>().is_ok() && day.parse::<u8>().is_ok() {
        return Ok(Redirect::to(format!("/{}", percent(&slug))).permanent().into_response());
    }

    nested_page(&[year, month, day, slug], session).await
}

#[laravel::query]
pub struct Paged {
    paged: Option<i64>,
}

async fn term_archive(
    taxonomy: &str,
    base: &str,
    slug: String,
    session: Session,
    number: i64,
) -> laravel::Result<Response> {
    let site = Site::load(session).await?;
    let Some(term) = terms::find(taxonomy, &slug).await? else {
        return site.not_found().await;
    };
    let page = Page {
        title: term.name.clone(),
        archive_title: term.name.clone(),
        counted: true,
        body_class: "archive",
        templates: vec![
            format!("{base}-{}.html", term.slug),
            format!("{base}.html"),
            "archive.html".to_owned(),
        ],
        ..Page::default()
    };
    let filter = Filter {
        term_taxonomy_id: term.taxonomy_id,
        ..Filter::default()
    };

    site.listing(page, filter, &format!("/{base}/{}", percent(&term.slug)), number)
        .await
}

pub async fn category(
    Params(slug): Params<String>,
    session: Session,
    Query(query): Query<Paged>,
) -> laravel::Result<Response> {
    // Child categories live under their parents: the last part names the term.
    let slug = slug
        .rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or_default()
        .to_owned();

    term_archive("category", "category", slug, session, query.paged.unwrap_or(1)).await
}

pub async fn tag(
    Params(slug): Params<String>,
    session: Session,
    Query(query): Query<Paged>,
) -> laravel::Result<Response> {
    term_archive("post_tag", "tag", slug, session, query.paged.unwrap_or(1)).await
}

pub async fn author(
    Params(slug): Params<String>,
    session: Session,
    Query(query): Query<Paged>,
) -> laravel::Result<Response> {
    let site = Site::load(session).await?;
    let listed = if security::hide_users().await? {
        Vec::new()
    } else {
        users::all().await?
    };
    let Some(author) = listed.into_iter().find(|user| user.nicename == slug) else {
        return site.not_found().await;
    };
    let page = Page {
        title: author.display_name.clone(),
        archive_title: format!("Posts by {}", author.display_name),
        counted: true,
        body_class: "archive author",
        templates: vec!["author.html".to_owned(), "archive.html".to_owned()],
        ..Page::default()
    };
    let filter = Filter {
        author_id: author.id,
        ..Filter::default()
    };

    site.listing(
        page,
        filter,
        &format!("/author/{}", percent(&slug)),
        query.paged.unwrap_or(1),
    )
    .await
}

pub async fn missing(session: Session) -> laravel::Result<Response> {
    Site::load(session).await?.not_found().await
}

pub async fn feed() -> laravel::Result<Response> {
    let home = options::get_or("home", "").await?;
    let mut items = String::new();

    for post in posts::list(&Filter {
        limit: 20,
        ..Filter::default()
    })
    .await?
    .0
    {
        let link = format::escape(&format!("{home}{}", post.url()));
        let summary = if post.password.is_empty() {
            format::excerpt(&post.content, 55)
        } else {
            String::new()
        };

        items.push_str(&format!(
            "<item><title>{}</title><link>{link}</link><guid>{link}</guid><description>{}</description></item>",
            format::escape(&post.title),
            format::escape(&summary),
        ));
    }

    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>{}</title><link>{}</link><description>{}</description>{items}</channel></rss>",
        format::escape(&options::get_or("blogname", "WordR").await?),
        format::escape(&home),
        format::escape(&options::get_or("blogdescription", "").await?),
    );

    Ok(xml
        .into_response()
        .with_header("content-type", "application/rss+xml; charset=utf-8"))
}

#[laravel::input]
pub struct CommentInput {
    comment_post_id: Option<i64>,
    author: Option<String>,
    email: Option<String>,
    content: Option<String>,
    /// Honeypot: people never see this field, so only bots fill it.
    website: Option<String>,
}

pub async fn comment(session: Session, request: Request) -> laravel::Result<Redirect> {
    let input = request.parse::<CommentInput>()?;
    let post = posts::find(input.comment_post_id.unwrap_or_default()).await?;
    let unlocked: HashMap<String, String> = session.get(UNLOCKED).unwrap_or_default();
    let Some(post) = post.filter(|post| {
        post.is_public()
            && post.comment_status == "open"
            && (post.password.is_empty() || unlocked.get(&post.id.to_string()) == Some(&users::sha256(&post.password)))
    }) else {
        laravel::abort!(403);
    };

    if input.website.is_some() {
        return Ok(Redirect::to(post.url()));
    }

    let user = current_user(&session).await?;
    let (author, email) = match &user {
        Some(user) => (user.display_name.clone(), user.email.clone()),
        None => (input.author.unwrap_or_default(), input.email.unwrap_or_default()),
    };
    let content = input.content.unwrap_or_default();

    if author.is_empty() || !email.contains('@') || content.is_empty() || content.len() > 65_000 || author.len() > 245 {
        session.flash("notice", "Please fill in your name, a valid email and a comment.");
        return Ok(Redirect::to(format!("{}#comments", post.url())));
    }

    let approved = user.as_ref().is_some_and(|user| user.can("moderate_comments"));
    let id = comments::insert(&comments::NewComment {
        post_id: post.id,
        user_id: user.map_or(0, |user| user.id),
        author: &author,
        email: &email,
        content: &content,
        approved,
    })
    .await?;

    let extensions = Extensions::load(Theme::active().await?.functions().as_deref()).await?;
    let mut event = rhai::Map::new();
    event.insert("id".into(), id.into());
    event.insert("post_id".into(), post.id.into());
    event.insert("content".into(), content.into());
    extensions.run_action("comment_post", Some(event.into()));
    extensions.finish().await?;

    if !approved {
        if let Some(owner) = users::find(post.author_id).await? {
            let home = options::get_or("home", "").await?;
            let body = format!(
                "A comment on \"{}\" is waiting for moderation:\n\n{home}/{}/comments",
                post.title,
                admin_path::current().await?
            );
            mail::send(&owner.email, "Please moderate a comment", &body).await;
        }

        session.flash("notice", "Your comment is awaiting moderation.");
    }

    Ok(Redirect::to(format!("{}#comments", post.url())))
}
