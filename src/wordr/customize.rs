//! The theme customizer. A theme declares what can be changed with
//! `[[settings]]` in its `theme.toml`; the choices are stored per site.
//! Templates read them as `custom.<id>`, and those with a `var` also set that
//! CSS variable. Every theme also takes additional CSS.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::options;
use crate::themes;

/// The id of the additional CSS box.
pub const CSS: &str = "additional_css";

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Setting {
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// `color`, `text`, `textarea` or `select`.
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub default: String,
    /// CSS custom property this sets, such as `--accent`.
    #[serde(default)]
    pub var: Option<String>,
    /// `[label, value]` pairs of a `select`.
    #[serde(default)]
    pub options: Vec<(String, String)>,
}

fn is_color(value: &str) -> bool {
    value
        .strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The value to store for a setting, or `None` if it is not acceptable.
fn accept(setting: &Setting, value: &str) -> Option<String> {
    match setting.kind.as_str() {
        "color" => is_color(value).then(|| value.to_owned()),
        "select" => setting
            .options
            .iter()
            .any(|(_, known)| known == value)
            .then(|| value.to_owned()),
        _ => Some(value.chars().take(2000).collect()),
    }
}

/// What differs from the theme's defaults, out of what was submitted.
pub fn clean(settings: &[Setting], input: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut kept: BTreeMap<String, String> = settings
        .iter()
        .filter_map(|setting| {
            let value = accept(setting, input.get(&setting.id)?)?;
            (value != setting.default).then(|| (setting.id.clone(), value))
        })
        .collect();

    if let Some(css) = input.get(CSS).filter(|css| !css.trim().is_empty()) {
        // Without `<` it cannot close the style element.
        kept.insert(CSS.to_owned(), css.replace('<', "").chars().take(20_000).collect());
    }

    kept
}

/// Every setting's value: the stored one, else the theme's default.
pub fn with_defaults(settings: &[Setting], stored: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut values: BTreeMap<String, String> = settings
        .iter()
        .map(|setting| {
            let value = stored.get(&setting.id).and_then(|value| accept(setting, value));
            (setting.id.clone(), value.unwrap_or_else(|| setting.default.clone()))
        })
        .collect();

    values.insert(CSS.to_owned(), stored.get(CSS).cloned().unwrap_or_default());

    values
}

fn option(theme: &str) -> String {
    format!("customize_{theme}")
}

pub async fn stored(theme: &str) -> laravel::Result<BTreeMap<String, String>> {
    Ok(serde_json::from_str(&options::get_or(&option(theme), "{}").await?).unwrap_or_default())
}

pub async fn values(theme: &str) -> laravel::Result<BTreeMap<String, String>> {
    Ok(with_defaults(&themes::info(theme).settings, &stored(theme).await?))
}

/// Saves the choices; an empty map goes back to the theme's defaults.
pub async fn save(theme: &str, input: &BTreeMap<String, String>) -> laravel::Result<()> {
    let kept = clean(&themes::info(theme).settings, input);

    options::set(
        &option(theme),
        &serde_json::to_string(&kept).map_err(std::io::Error::other)?,
    )
    .await
}

/// The Google Fonts family a font option names: a stack whose first family is
/// quoted, such as `"Inter", system-ui, sans-serif`. System stacks are not.
fn google_family(value: &str) -> Option<&str> {
    let (family, _) = value.trim_start().strip_prefix('"')?.split_once('"')?;
    let plain = !family.is_empty() && family.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ');

    plain.then_some(family)
}

/// The `@import` that loads a chosen Google font. It must come first in the
/// style block, and it is the only request a visitor's browser makes to Google.
fn google_import(family: &str) -> String {
    format!(
        "@import url('https://fonts.googleapis.com/css2?family={}:wght@400;700&display=swap');",
        family.replace(' ', "+")
    )
}

/// Column rules for a `layout` other than one column. The templates place the
/// sidebars only for these, in the areas named here.
fn layout_css(layout: &str) -> &'static str {
    match layout {
        "two-left" => {
            "main.layout-two-left{display:grid;gap:40px;align-items:start;grid-template-columns:minmax(0,260px) minmax(0,1fr);grid-template-areas:\"side1 content\"}"
        }
        "two-right" => {
            "main.layout-two-right{display:grid;gap:40px;align-items:start;grid-template-columns:minmax(0,1fr) minmax(0,260px);grid-template-areas:\"content side1\"}"
        }
        "three" => {
            "main.layout-three{display:grid;gap:40px;align-items:start;grid-template-columns:minmax(0,220px) minmax(0,1fr) minmax(0,220px);grid-template-areas:\"side1 content side2\"}"
        }
        _ => "",
    }
}

/// The style block for the page head. Untouched settings add nothing, so the
/// theme's style sheet stays in charge.
pub fn style(settings: &[Setting], values: &BTreeMap<String, String>) -> String {
    let changed = |setting: &Setting| values.get(&setting.id).filter(|value| **value != setting.default);
    let imports: String = settings
        .iter()
        .filter(|setting| setting.var.as_deref() == Some("--font"))
        .filter_map(|setting| google_family(changed(setting)?))
        .map(google_import)
        .collect();
    let variables: String = settings
        .iter()
        .filter_map(|setting| {
            let var = setting.var.as_deref()?;
            let value = changed(setting)?;
            let named = var.starts_with("--") && var.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');

            named.then(|| format!("{var}: {value}; "))
        })
        .collect();
    let extra = values.get(CSS).map(String::as_str).unwrap_or_default();
    let root = if variables.is_empty() {
        String::new()
    } else {
        format!(":root {{ {variables}}}\n")
    };
    let columns = match values.get("layout").map(|layout| layout_css(layout)) {
        Some(rules) if !rules.is_empty() => format!(
            "\n.layout-content{{grid-area:content;min-width:0}}.layout-side-1{{grid-area:side1;min-width:0}}.layout-side-2{{grid-area:side2;min-width:0}}\n{rules}\n"
        ),
        _ => String::new(),
    };

    if imports.is_empty() && root.is_empty() && extra.is_empty() && columns.is_empty() {
        String::new()
    } else {
        format!("<style>{imports}{root}{columns}{extra}</style>")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_acceptable_values_are_kept() {
        let settings = [
            Setting {
                id: "accent".into(),
                kind: "color".into(),
                default: "#000000".into(),
                var: Some("--accent".into()),
                ..Setting::default()
            },
            Setting {
                id: "width".into(),
                kind: "select".into(),
                options: vec![("Wide".into(), "900px".into())],
                var: Some("--width".into()),
                ..Setting::default()
            },
        ];
        let input = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<BTreeMap<_, _>>()
        };

        assert!(
            clean(
                &settings,
                &input(&[("accent", "red}x"), ("width", "1px}"), ("other", "1")])
            )
            .is_empty()
        );

        let kept = clean(
            &settings,
            &input(&[
                ("accent", "#ff0000"),
                ("width", "900px"),
                (CSS, "a>b{}</style><script>"),
            ]),
        );
        let css = style(&settings, &with_defaults(&settings, &kept));

        assert!(css.contains("--accent: #ff0000; --width: 900px;"));
        assert_eq!(css.matches('<').count(), 2, "only the style element's own tags: {css}");
    }

    #[test]
    fn columns_are_styled_only_when_the_layout_has_them() {
        let settings = [Setting {
            id: "layout".into(),
            default: "one-column".into(),
            ..Setting::default()
        }];
        let with = |layout: &str| BTreeMap::from([("layout".to_owned(), layout.to_owned())]);

        assert!(style(&settings, &with("one-column")).is_empty());

        let three = style(&settings, &with("three"));
        assert!(three.contains("grid-template-areas:\"side1 content side2\""), "{three}");
        assert!(three.contains(".layout-side-2{grid-area:side2"), "{three}");

        let two_right = style(&settings, &with("two-right"));
        assert!(two_right.contains("grid-template-areas:\"content side1\""), "{two_right}");
        assert!(!two_right.contains("side2\""), "{two_right}");
    }

    #[test]
    fn only_a_quoted_first_family_loads_from_google() {
        assert_eq!(google_family(r#""Playfair Display", Georgia, serif"#), Some("Playfair Display"));
        assert_eq!(google_family("Georgia, \"Times New Roman\", serif"), None);
        assert_eq!(google_family("system-ui, sans-serif"), None);
        assert_eq!(google_family(r#""Bad;}", serif"#), None);

        let settings = [Setting {
            id: "font".into(),
            default: "system-ui, sans-serif".into(),
            var: Some("--font".into()),
            ..Setting::default()
        }];
        let values = BTreeMap::from([("font".to_owned(), r#""Playfair Display", serif"#.to_owned())]);
        let css = style(&settings, &values);

        assert!(css.starts_with(
            "<style>@import url('https://fonts.googleapis.com/css2?family=Playfair+Display:wght@400;700&display=swap');:root {"
        ));
    }
}
