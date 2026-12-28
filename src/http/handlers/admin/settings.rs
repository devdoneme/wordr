use laravel::prelude::*;
use laravel::view::Html;
use minijinja::context;

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::wordr::{admin_color, admin_path, i18n, options, time};

pub async fn edit(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let (scheme, side, accent) = admin_color::current().await?;
    let data = context! {
        blogname => options::get_or("blogname", "").await?,
        blogdescription => options::get_or("blogdescription", "").await?,
        home => options::get_or("home", "").await?,
        posts_per_page => options::get_or("posts_per_page", "10").await?,
        timezone_string => time::zone_name().await?,
        now => time::local_now().await?,
        admin_path => admin_path::current().await?,
        languages => minijinja::Value::from_serialize(i18n::LANGUAGES),
        language => i18n::current().await?,
        schemes => minijinja::Value::from_serialize(admin_color::SCHEMES),
        color_scheme => scheme,
        side_color => side,
        accent_color => accent,
    };

    page("settings.html", &session, &me, data).await
}

#[laravel::input]
pub struct SettingsForm {
    blogname: Option<String>,
    blogdescription: Option<String>,
    home: Option<String>,
    posts_per_page: Option<u32>,
    timezone_string: Option<String>,
    admin_path: Option<String>,
    language: Option<String>,
    color_scheme: Option<String>,
    side_color: Option<String>,
    accent_color: Option<String>,
}

pub async fn update(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "manage_options").await?;

    let input = request.parse::<SettingsForm>()?;
    let per_page = input.posts_per_page.unwrap_or(10).clamp(1, 100).to_string();

    options::set("blogname", &input.blogname.unwrap_or_default()).await?;
    options::set("blogdescription", &input.blogdescription.unwrap_or_default()).await?;
    options::set("home", input.home.unwrap_or_default().trim_end_matches('/')).await?;
    options::set("posts_per_page", &per_page).await?;

    if let Some(language) = input
        .language
        .filter(|chosen| i18n::LANGUAGES.iter().any(|(code, _)| code == chosen))
    {
        options::set("WORDRLANG", &language).await?;
    }

    let zone = input.timezone_string.unwrap_or_else(|| "UTC".to_owned());

    if laravel::time::tz::TimeZone::get(&zone).is_err() {
        return Ok(back(
            &session,
            "/wordr-admin/settings",
            "Saved, except the time zone: that name is unknown.",
        ));
    }

    options::set("timezone_string", &zone).await?;

    if let Some(scheme) = input.color_scheme {
        admin_color::set(
            &scheme,
            &input.side_color.unwrap_or_default(),
            &input.accent_color.unwrap_or_default(),
        )
        .await?;
    }

    if let Some(path) = input.admin_path
        && path.trim().trim_matches('/') != admin_path::current().await?
        && let Err(reason) = admin_path::set(&path).await?
    {
        return Ok(back(&session, "/wordr-admin/settings", reason));
    }

    Ok(back(&session, "/wordr-admin/settings", "Settings saved."))
}
