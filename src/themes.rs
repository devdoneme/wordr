//! Themes are MiniJinja templates in `wordr-content/themes/<slug>/`, chosen with
//! the WordPress template hierarchy. A template a theme does not provide comes
//! from its parent theme, then from the built-in default theme.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use minijinja::{Environment, Value};
use serde::{Deserialize, Serialize};

use crate::plugins::Extensions;
use crate::wordr::{content_dir, i18n, options};

pub const DEFAULT: &str = "default";

/// The files `wordr create-theme` writes, which also form the built-in theme.
pub const STUB: [(&str, &str); 10] = [
    ("theme.toml", include_str!("../stubs/theme/theme.toml")),
    ("style.css", include_str!("../stubs/theme/style.css")),
    ("functions.rhai", include_str!("../stubs/theme/functions.rhai")),
    ("header.html", include_str!("../stubs/theme/header.html")),
    ("footer.html", include_str!("../stubs/theme/footer.html")),
    ("index.html", include_str!("../stubs/theme/index.html")),
    ("single.html", include_str!("../stubs/theme/single.html")),
    ("page.html", include_str!("../stubs/theme/page.html")),
    ("comments.html", include_str!("../stubs/theme/comments.html")),
    ("404.html", include_str!("../stubs/theme/404.html")),
];

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ThemeInfo {
    #[serde(skip_deserializing)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub update_uri: String,
    /// What the customizer offers.
    #[serde(default)]
    pub settings: Vec<crate::wordr::customize::Setting>,
}

pub fn info(slug: &str) -> ThemeInfo {
    let mut info: ThemeInfo = std::fs::read_to_string(content_dir::themes().join(slug).join("theme.toml"))
        .ok()
        // The built-in theme needs no folder.
        .or_else(|| (slug == DEFAULT).then(|| STUB[0].1.replace("__NAME__", "Default")))
        .and_then(|source| {
            toml::from_str(&source)
                .inspect_err(|error| tracing::warn!("theme {slug}: {error}"))
                .ok()
        })
        .unwrap_or_default();

    info.slug = slug.to_owned();

    if info.name.is_empty() {
        info.name = slug.to_owned();
    }

    info
}

pub fn installed() -> Vec<ThemeInfo> {
    let mut slugs: Vec<String> = std::fs::read_dir(content_dir::themes())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|slug| content_dir::is_slug(slug))
        .collect();

    if !slugs.iter().any(|slug| slug == DEFAULT) {
        slugs.push(DEFAULT.to_owned());
    }

    slugs.sort();
    slugs.iter().map(|slug| info(slug)).collect()
}

pub struct Theme {
    pub slug: String,
    /// Templates used instead of the files, for previews.
    pub overrides: BTreeMap<String, String>,
    /// The language of the theme's own text.
    language: &'static str,
    dirs: Vec<PathBuf>,
}

impl Theme {
    pub async fn active() -> laravel::Result<Self> {
        let slug = options::get_or("wordr_theme", DEFAULT).await?;

        let mut theme = Self::named(if content_dir::is_slug(&slug) { &slug } else { DEFAULT });
        theme.language = i18n::current().await?;

        Ok(theme)
    }

    pub fn named(slug: &str) -> Self {
        let mut dirs = vec![content_dir::themes().join(slug)];

        if let Some(parent) = info(slug).parent.filter(|parent| content_dir::is_slug(parent)) {
            dirs.push(content_dir::themes().join(parent));
        }

        Self {
            slug: slug.to_owned(),
            overrides: BTreeMap::new(),
            language: "en_US",
            dirs,
        }
    }

    /// A template as it would be rendered.
    pub fn source(&self, name: &str) -> Option<String> {
        load(&self.dirs, name)
    }

    pub fn functions(&self) -> Option<PathBuf> {
        self.dirs
            .iter()
            .map(|dir| dir.join("functions.rhai"))
            .find(|path| path.is_file())
    }

    /// Renders the first template of `candidates` that exists, else `index.html`.
    pub fn render(
        &self,
        candidates: &[String],
        context: Value,
        extensions: &Arc<Extensions>,
    ) -> Result<String, minijinja::Error> {
        let mut environment = Environment::new();
        let dirs = self.dirs.clone();

        let overrides = self.overrides.clone();
        let language = self.language;
        environment.set_loader(move |name| {
            Ok(overrides
                .get(name)
                .cloned()
                .or_else(|| load(&dirs, name).map(|source| i18n::template(language, &source))))
        });

        let actions = extensions.clone();
        environment.add_function("do_action", move |name: &str| {
            Value::from_safe_string(actions.run_action(name, None))
        });
        let filters = extensions.clone();
        environment.add_function("apply_filters", move |name: &str, value: String| {
            filters.apply_filters(name, value)
        });
        let shortcodes = extensions.clone();
        environment.add_function("do_shortcode", move |content: &str| {
            Value::from_safe_string(shortcodes.do_shortcodes(content))
        });

        let name = candidates
            .iter()
            .map(String::as_str)
            .find(|name| environment.get_template(name).is_ok())
            .unwrap_or("index.html");

        environment.get_template(name)?.render(context)
    }
}

/// Theme directories first, then the built-in default theme.
fn load(dirs: &[PathBuf], name: &str) -> Option<String> {
    if !Path::new(name)
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }

    dirs.iter()
        .find_map(|dir| std::fs::read_to_string(dir.join(name)).ok())
        .or_else(|| {
            STUB.iter()
                .find(|(file, _)| *file == name && name.ends_with(".html"))
                .map(|(_, source)| (*source).to_owned())
        })
}
