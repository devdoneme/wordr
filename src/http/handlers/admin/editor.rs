//! Editing a theme's templates and styles in the browser.

use std::path::PathBuf;

use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::themes;
use crate::wordr::content_dir;

/// Templates, styles and settings. Scripts are left to the file system.
pub(crate) fn editable(name: &str) -> bool {
    name.len() <= 100
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && [".html", ".css", ".toml"].iter().any(|suffix| name.ends_with(suffix))
}

pub(crate) fn files(slug: &str) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(content_dir::themes().join(slug))
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| editable(name))
        .collect();
    found.sort();
    found
}

fn folder(slug: &str) -> laravel::Result<PathBuf> {
    if !themes::installed().iter().any(|theme| theme.slug == slug) || !content_dir::themes().join(slug).is_dir() {
        laravel::abort!(404);
    }

    Ok(content_dir::themes().join(slug))
}

#[laravel::query]
pub struct EditorQuery {
    theme: Option<String>,
    file: Option<String>,
}

pub async fn edit(session: Session, Query(query): Query<EditorQuery>) -> laravel::Result<Html> {
    let me = require(&session, "install_code").await?;
    let slug = query.theme.unwrap_or_default();
    let dir = folder(&slug)?;
    let files = files(&slug);
    let file = query
        .file
        .filter(|name| files.contains(name))
        .or_else(|| files.first().cloned())
        .unwrap_or_default();
    let source = if file.is_empty() {
        String::new()
    } else {
        std::fs::read_to_string(dir.join(&file))?
    };
    let data = context! { theme => slug, files => Value::from_serialize(files), file, source };

    page("theme-editor.html", &session, &me, data).await
}

#[laravel::input]
pub struct EditorForm {
    theme: Option<String>,
    file: Option<String>,
    source: Option<String>,
}

pub async fn update(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "install_code").await?;

    let input = request.parse::<EditorForm>()?;
    let slug = input.theme.unwrap_or_default();
    let dir = folder(&slug)?;
    let file = input.file.unwrap_or_default();

    // A new template may be created; nothing outside the theme folder.
    if !editable(&file) {
        return Ok(back(
            &session,
            &format!("/wordr-admin/theme-editor?theme={slug}"),
            "Use a .html, .css or .toml file name.",
        ));
    }

    let source = input.source.unwrap_or_default().replace("\r\n", "\n");
    let path = format!("/wordr-admin/theme-editor?theme={slug}&file={file}");

    // A broken template would take pages down, so it is not saved.
    if file.ends_with(".html")
        && let Err(error) = minijinja::Environment::new().add_template("check", &source)
    {
        return Ok(back(&session, &path, &format!("Not saved: {error}")));
    }

    std::fs::write(dir.join(&file), source)?;

    Ok(back(&session, &path, "Saved."))
}
