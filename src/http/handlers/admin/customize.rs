//! Appearance → Customize: change the active theme with a live preview.

use std::collections::BTreeMap;

use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::{auth::require, front};
use crate::themes::{self, Theme};
use crate::wordr::customize;

pub async fn edit(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let theme = themes::info(&Theme::active().await?.slug);
    let data = context! {
        theme_name => theme.name,
        settings => Value::from_serialize(&theme.settings),
        values => Value::from_serialize(customize::values(&theme.slug).await?),
    };

    page("customize.html", &session, &me, data).await
}

#[laravel::input]
pub struct CustomizeForm {
    key: Option<Vec<String>>,
    value: Option<Vec<Option<String>>>,
    action: Option<String>,
}

impl CustomizeForm {
    fn choices(self) -> BTreeMap<String, String> {
        self.key
            .unwrap_or_default()
            .into_iter()
            .zip(self.value.unwrap_or_default())
            .map(|(key, value)| (key, value.unwrap_or_default()))
            .collect()
    }
}

pub async fn update(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "manage_options").await?;

    let input = request.parse::<CustomizeForm>()?;
    let reset = input.action.as_deref() == Some("reset");
    let choices = if reset { BTreeMap::new() } else { input.choices() };

    customize::save(&Theme::active().await?.slug, &choices).await?;

    Ok(back(
        &session,
        "/wordr-admin/customize",
        if reset {
            "Back to the theme's defaults."
        } else {
            "Saved."
        },
    ))
}

/// The home page with the unsaved choices; nothing is written.
pub async fn preview(session: Session, request: Request) -> laravel::Result<Html> {
    require(&session, "manage_options").await?;

    let theme = Theme::active().await?;
    let settings = themes::info(&theme.slug).settings;
    let choices = customize::clean(&settings, &request.parse::<CustomizeForm>()?.choices());

    front::customizer_preview(session, theme, customize::with_defaults(&settings, &choices)).await
}
