pub mod analytics;
pub mod appearance;
pub mod comments;
pub mod connectors;
pub mod customize;
pub mod editor;
pub mod media;
pub mod menus;
pub mod network;
pub mod posts;
pub mod scripts;
pub mod security;
pub mod seo;
pub mod settings;
pub mod site_editor;
pub mod terms;
pub mod users;
pub mod widgets;

use laravel::http::IntoResponse;
use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Environment, Value, context};

use super::auth::require;
use crate::plugins::Extensions;
use crate::themes::Theme;
use crate::wordr::posts::{self as wordr_posts, Filter};
use crate::wordr::types::Registry;
use crate::wordr::users::User;
use crate::wordr::{i18n, site};

macro_rules! templates {
    ($($name:literal),+) => {
        [$(($name, include_str!(concat!("../../../../resources/admin/", $name)))),+]
    };
}

const TEMPLATES: [(&str, &str); 26] = templates!(
    "layout.html",
    "login.html",
    "recovery.html",
    "dashboard.html",
    "posts.html",
    "edit.html",
    "terms.html",
    "comments.html",
    "media.html",
    "users.html",
    "themes.html",
    "plugins.html",
    "settings.html",
    "menus.html",
    "widgets.html",
    "network.html",
    "media-edit.html",
    "theme-editor.html",
    "site-editor.html",
    "admin.css",
    "customize.html",
    "seo.html",
    "security.html",
    "analytics.html",
    "scripts.html",
    "connectors.html"
);

fn render(language: &str, name: &str, data: Value) -> laravel::Result<Html> {
    let mut environment = Environment::new();

    for (template, source) in TEMPLATES {
        let source = match template.ends_with(".html") {
            true => i18n::template(language, source),
            false => source.to_owned(),
        };
        environment
            .add_template_owned(template, source)
            .map_err(std::io::Error::other)?;
    }

    let html = environment
        .get_template(name)
        .and_then(|template| template.render(data))
        .map_err(std::io::Error::other)?;

    Ok(Html::raw(html))
}

/// The plugins and theme functions, for their post types, hooks and widgets.
pub async fn extensions() -> laravel::Result<Extensions> {
    Extensions::load(Theme::active().await?.functions().as_deref()).await
}

pub async fn registry() -> laravel::Result<Registry> {
    Ok(extensions().await?.registry())
}

/// Renders an admin screen inside the shared layout.
async fn page(name: &str, session: &Session, me: &User, data: Value) -> laravel::Result<Html> {
    let registry = registry().await?;
    let language = i18n::current().await?;

    render(
        language,
        name,
        context! {
            me => Value::from_serialize(me),
            role => me.role(),
            is_admin => me.can("manage_options"),
            can_script => me.can("manage_options") && me.can("unfiltered_html"),
            is_network_admin => site::multisite() && me.can("manage_network"),
            can_moderate => me.can("moderate_comments"),
            can_upload => me.can("upload_files"),
            can_edit => me.can("edit_posts"),
            custom_types => Value::from_serialize(registry.custom_types().collect::<Vec<_>>()),
            csrf_token => session.token(),
            notice => session.get::<String>("notice").map(|notice| i18n::text(language, &notice).to_owned()),
            palette => crate::wordr::admin_color::css().await?,
            html_lang => i18n::html_lang(language),
            ..data
        },
    )
}

pub async fn login_page(session: &Session, error: Option<&str>) -> laravel::Result<Html> {
    let language = i18n::current().await?;
    let error = error.map(|error| i18n::text(language, error));

    render(
        language,
        "login.html",
        context! { error, csrf_token => session.token() },
    )
}

pub async fn recovery_page(
    session: &Session,
    step: &str,
    message: Option<&str>,
    login: &str,
    key: &str,
) -> laravel::Result<Html> {
    let language = i18n::current().await?;
    let message = message.map(|message| i18n::text(language, message));

    render(
        language,
        "recovery.html",
        context! { step, message, login, key, csrf_token => session.token() },
    )
}

fn back(session: &Session, path: &str, notice: &str) -> Redirect {
    session.flash("notice", notice);
    Redirect::to(path)
}

pub async fn dashboard(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "read").await?;
    let count = async |post_type: &str, status: &str| -> laravel::Result<i64> {
        Ok(wordr_posts::list(&Filter {
            post_type,
            status,
            limit: 0,
            ..Filter::default()
        })
        .await?
        .1)
    };
    let data = context! {
        published => count("post", "publish").await?,
        drafts => count("post", "draft").await?,
        pages => count("page", "publish").await?,
        comment_count => crate::wordr::sql("SELECT COUNT(*) FROM wordr_comments WHERE comment_approved = '1'")?
            .scalar::<i64>()
            .await?
            .unwrap_or(0),
        recent => Value::from_serialize(
            wordr_posts::list(&Filter { limit: 5, ..Filter::default() })
                .await?
                .0
                .iter()
                .map(|post| context! {
                    title => post.title,
                    url => post.url(),
                    author => post.author_name,
                    date => post.date.chars().take(10).collect::<String>(),
                })
                .collect::<Vec<_>>(),
        ),
    };

    page("dashboard.html", &session, &me, data).await
}

/// The block editor, kept as a file so it can be tested on its own.
pub async fn editor_script() -> Response {
    include_str!("../../../../resources/admin/editor.js")
        .into_response()
        .with_header("content-type", "text/javascript; charset=utf-8")
}

pub async fn site_editor_script() -> Response {
    include_str!("../../../../resources/admin/site-editor.js")
        .into_response()
        .with_header("content-type", "text/javascript; charset=utf-8")
}
