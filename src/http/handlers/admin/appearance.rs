//! Themes and plugins: activate, install from a zip, delete and update.

use laravel::http::UploadedFile;
use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::plugins;
use crate::themes::{self, Theme};
use crate::wordr::options;
use crate::wordr::packages::{self, Kind};

pub async fn themes(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let data = context! {
        themes => Value::from_serialize(themes::installed()),
        active => Theme::active().await?.slug,
        can_install => me.can("install_code"),
        auto => packages::auto_updates().await?,
    };

    page("themes.html", &session, &me, data).await
}

#[laravel::input]
pub struct SlugForm {
    slug: Option<String>,
    active: Option<String>,
}

pub async fn activate_theme(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "manage_options").await?;

    let slug = request.parse::<SlugForm>()?.slug.unwrap_or_default();

    if !themes::installed().iter().any(|theme| theme.slug == slug) {
        laravel::abort!(404);
    }

    options::set("wordr_theme", &slug).await?;

    Ok(back(&session, "/wordr-admin/themes", "Theme activated."))
}

pub async fn plugins(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let data = context! {
        plugins => Value::from_serialize(plugins::installed()),
        active => options::list("wordr_active_plugins").await?,
        can_install => me.can("install_code"),
        auto => packages::auto_updates().await?,
    };

    page("plugins.html", &session, &me, data).await
}

pub async fn toggle_plugin(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "manage_options").await?;

    let input = request.parse::<SlugForm>()?;
    let slug = input.slug.unwrap_or_default();

    if !plugins::installed().iter().any(|plugin| plugin.slug == slug) {
        laravel::abort!(404);
    }

    crate::console::toggle_plugin(&slug, input.active.as_deref() == Some("1")).await?;

    Ok(back(&session, "/wordr-admin/plugins", "Updated."))
}

#[laravel::input]
#[validate(anyone)]
pub struct PackageUpload {
    package: Option<UploadedFile>,
}

pub async fn install(
    Params(kind): Params<String>,
    session: Session,
    Valid(upload): Valid<PackageUpload>,
) -> laravel::Result<Redirect> {
    require(&session, "install_code").await?;

    let kind = Kind::parse(&kind).or_abort(404)?;
    let path = format!("/wordr-admin/{}s", kind.name());
    let Some(file) = upload.package else {
        return Ok(back(&session, &path, "Choose a zip file."));
    };
    let notice = match packages::install(kind, &file.bytes().await?, file.client_name(), None) {
        Ok(slug) => format!("Installed {slug}."),
        Err(error) => format!("Not installed: {error}"),
    };

    Ok(back(&session, &path, &notice))
}

#[laravel::input]
pub struct PackageForm {
    slug: Option<String>,
    action: Option<String>,
}

pub async fn manage(Params(kind): Params<String>, session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "install_code").await?;

    let kind = Kind::parse(&kind).or_abort(404)?;
    let input = request.parse::<PackageForm>()?;
    let slug = input.slug.unwrap_or_default();
    let path = format!("/wordr-admin/{}s", kind.name());
    let notice = match input.action.as_deref() {
        Some("delete") => {
            if packages::delete(kind, &slug).await? {
                "Deleted.".to_owned()
            } else {
                "Deactivate it on every site first.".to_owned()
            }
        }
        Some("update") => match packages::update(kind, &slug).await {
            Ok(Some(version)) => format!("Updated to {version}."),
            Ok(None) => "Already up to date, or it declares no Update URI.".to_owned(),
            Err(error) => format!("Update failed: {error}"),
        },
        Some(choice @ ("auto-on" | "auto-off")) => {
            packages::set_auto_update(kind, &slug, choice == "auto-on").await?;
            "Saved.".to_owned()
        }
        _ => "Unknown action.".to_owned(),
    };

    Ok(back(&session, &path, &notice))
}
