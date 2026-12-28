//! Header and footer code. It runs in every visitor's browser, so it needs the
//! same right as writing unfiltered HTML.

use laravel::prelude::*;
use laravel::view::Html;
use minijinja::context;

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::wordr::{options, scripts};

pub async fn edit(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "unfiltered_html").await?;
    let data = context! {
        ga4 => options::get_or(scripts::GA4, "").await?,
        head => options::get_or(scripts::HEAD, "").await?,
        body => options::get_or(scripts::BODY, "").await?,
        footer => options::get_or(scripts::FOOTER, "").await?,
    };

    page("scripts.html", &session, &me, data).await
}

#[laravel::input]
pub struct ScriptsForm {
    ga4: Option<String>,
    head: Option<String>,
    body: Option<String>,
    footer: Option<String>,
}

pub async fn update(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "unfiltered_html").await?;
    require(&session, "manage_options").await?;

    let input = request.parse::<ScriptsForm>()?;
    let ga4 = input.ga4.unwrap_or_default().trim().to_ascii_uppercase();

    if !ga4.is_empty() && !scripts::is_ga4_id(&ga4) {
        return Ok(back(
            &session,
            "/wordr-admin/scripts",
            "A GA4 measurement ID looks like G-XXXXXXXXXX. Nothing was saved.",
        ));
    }

    options::set(scripts::GA4, &ga4).await?;
    for (name, code) in [
        (scripts::HEAD, input.head),
        (scripts::BODY, input.body),
        (scripts::FOOTER, input.footer),
    ] {
        options::set(name, &code.unwrap_or_default()).await?;
    }

    Ok(back(&session, "/wordr-admin/scripts", "Scripts saved."))
}
