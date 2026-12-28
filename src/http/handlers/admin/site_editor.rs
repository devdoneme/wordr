//! The visual site editor: blocks for each template, global styles and a live
//! preview.

use std::collections::BTreeMap;

use laravel::prelude::*;
use laravel::view::Html;
use minijinja::context;

use super::{back, page};
use crate::http::handlers::{auth::require, front};
use crate::themes::{self, Theme};
use crate::wordr::layout::{self, Layout};
use crate::wordr::{content_dir, options};

#[laravel::query]
pub struct SiteEditorQuery {
    theme: Option<String>,
}

pub async fn edit(session: Session, Query(query): Query<SiteEditorQuery>) -> laravel::Result<Html> {
    let me = require(&session, "install_code").await?;
    let slug = match query.theme {
        Some(slug) => slug,
        None => Theme::active().await?.slug,
    };
    let editable = content_dir::is_slug(&slug) && content_dir::themes().join(&slug).is_dir();
    let saved = if editable {
        layout::load(&slug)
    } else {
        Layout::default()
    };
    let mut templates = layout::defaults();
    templates.extend(saved.templates.clone());
    let managed: Vec<&String> = saved.templates.keys().collect();
    let state = serde_json::json!({ "styles": saved.styles, "templates": templates, "managed": managed });
    let data = context! { theme => slug, editable, state => serde_json::to_string(&state)? };

    page("site-editor.html", &session, &me, data).await
}

#[laravel::input]
#[validate(anyone)]
pub struct SiteEditorInput {
    theme: Option<String>,
    template: Option<String>,
    layout: Option<String>,
    action: Option<String>,
}

fn parse(layout: Option<String>) -> Option<Layout> {
    serde_json::from_str(&layout?).ok()
}

pub async fn update(session: Session, Valid(input): Valid<SiteEditorInput>) -> laravel::Result<Redirect> {
    require(&session, "install_code").await?;

    let slug = input.theme.unwrap_or_default();
    let target = format!(
        "/wordr-admin/site-editor?theme={}",
        if content_dir::is_slug(&slug) { &slug } else { "" }
    );

    if input.action.as_deref() == Some("create") {
        return Ok(match create_theme(&slug)? {
            Ok(()) => {
                options::set("wordr_theme", &slug).await?;
                back(&session, &target, "Theme created and activated.")
            }
            Err(reason) => back(&session, "/wordr-admin/site-editor", reason),
        });
    }

    let Some(layout) = parse(input.layout) else {
        return Ok(back(&session, &target, "The layout could not be read."));
    };

    Ok(match layout::save(&slug, &layout) {
        Ok(()) => back(&session, &target, "Saved."),
        Err(reason) => back(&session, &target, reason),
    })
}

/// A copy of the built-in theme under a new name.
fn create_theme(slug: &str) -> std::io::Result<Result<(), &'static str>> {
    let folder = content_dir::themes().join(slug);

    if !content_dir::is_slug(slug) || slug == themes::DEFAULT || folder.exists() {
        return Ok(Err("Choose a new name of letters, digits, - and _."));
    }

    std::fs::create_dir_all(&folder)?;

    for (file, source) in themes::STUB {
        let source = if file == "theme.toml" {
            format!("name = \"{slug}\"\nversion = \"1.0.0\"\n")
        } else {
            source.to_owned()
        };
        std::fs::write(folder.join(file), source)?;
    }

    Ok(Ok(()))
}

/// Renders the unsaved layout without writing anything.
pub async fn preview(session: Session, Valid(input): Valid<SiteEditorInput>) -> laravel::Result<Html> {
    require(&session, "install_code").await?;

    let slug = input.theme.unwrap_or_default();
    let template = input.template.unwrap_or_default();
    let layout = parse(input.layout).unwrap_or_default();

    if !content_dir::is_slug(&slug) || !layout::TEMPLATES.contains(&template.as_str()) {
        laravel::abort!(422);
    }

    let mut theme = Theme::named(&slug);
    let part = matches!(template.as_str(), "header" | "footer");

    theme.overrides = layout
        .templates
        .iter()
        .filter(|(name, _)| layout::TEMPLATES.contains(&name.as_str()))
        .map(|(name, blocks)| (format!("{name}.html"), layout::compile(name, blocks, *name == template)))
        .collect::<BTreeMap<_, _>>();

    front::preview(
        session,
        theme,
        if part { "index" } else { &template },
        &layout.styles.css(),
    )
    .await
}
