//! Widgets placed in the theme's sidebars, stored as JSON in one option.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::format::{self, escape};
use super::posts::{self, Filter};
use super::{comments, options, php, terms};
use crate::plugins::Extensions;

const OPTION: &str = "wordr_widgets";

pub const BUILT_IN: [(&str, &str); 7] = [
    ("text", "Text"),
    ("html", "Custom HTML"),
    ("recent_posts", "Recent Posts"),
    ("recent_comments", "Recent Comments"),
    ("categories", "Categories"),
    ("pages", "Pages"),
    ("search", "Search"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Widget {
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub content: String,
}

pub type Sidebars = BTreeMap<String, Vec<Widget>>;

pub async fn load() -> laravel::Result<Sidebars> {
    match options::get(OPTION).await? {
        Some(value) => Ok(serde_json::from_str(&value).unwrap_or_default()),
        None => from_wordpress().await,
    }
}

async fn unserialized(option: &str) -> laravel::Result<Value> {
    Ok(options::get(option)
        .await?
        .and_then(|text| php::unserialize(&text))
        .unwrap_or_default())
}

/// A block widget that WordPress fills in while rendering: its heading and the
/// built-in widget that does the same.
fn dynamic_block(content: &str) -> Option<(String, &'static str)> {
    let kind = [
        ("latest-posts", "recent_posts"),
        ("latest-comments", "recent_comments"),
        ("categories", "categories"),
        ("page-list", "pages"),
        ("search", "search"),
        ("archives", ""),
    ]
    .into_iter()
    .find(|(block, _)| content.contains(&format!("<!-- wordr:{block} ")))?
    .1;
    let title = content
        .split_once("<h2")
        .and_then(|(_, rest)| rest.split_once('>'))
        .and_then(|(_, rest)| rest.split_once("</h2>"))
        .map_or_else(String::new, |(title, _)| format::strip_tags(title));

    Some((title, kind))
}

/// The widgets of an imported site. Its first two areas become the sidebar and
/// the footer.
async fn from_wordpress() -> laravel::Result<Sidebars> {
    let areas = unserialized("sidebars_widgets").await?;
    let Some(areas) = areas.as_object() else {
        return Ok(Sidebars::new());
    };
    let mut sidebars = Sidebars::new();
    let used = areas
        .iter()
        .filter(|(name, _)| !name.ends_with("_inactive_widgets") || name.as_str() == "array_version");

    for ((_, ids), target) in used.zip(["sidebar-1", "footer-1"]) {
        let mut widgets = Vec::new();

        for id in ids
            .as_object()
            .into_iter()
            .flat_map(|ids| ids.values())
            .filter_map(Value::as_str)
        {
            let Some((base, number)) = id.rsplit_once('-') else {
                continue;
            };
            let settings = &unserialized(&format!("widget_{base}")).await?[number];
            let text = |key: &str| settings[key].as_str().unwrap_or_default().to_owned();
            let count = settings["number"].as_i64().map(|n| n.to_string()).unwrap_or_default();
            let (kind, content) = match base {
                "text" => ("html", text("text")),
                "custom_html" => ("html", text("content")),
                "block" => match dynamic_block(&text("content")) {
                    // Archives have no counterpart, so that widget is left out.
                    Some((_, "")) => continue,
                    Some((title, kind)) => {
                        widgets.push(Widget {
                            kind: kind.to_owned(),
                            title,
                            content: String::new(),
                        });
                        continue;
                    }
                    None => ("html", text("content")),
                },
                "recent-posts" => ("recent_posts", count),
                "recent-comments" => ("recent_comments", count),
                "categories" => ("categories", String::new()),
                "pages" => ("pages", String::new()),
                "search" => ("search", String::new()),
                _ => continue,
            };

            widgets.push(Widget {
                kind: kind.to_owned(),
                title: text("title"),
                content,
            });
        }

        sidebars.insert(target.to_owned(), widgets);
    }

    Ok(sidebars)
}

pub async fn save(sidebars: &Sidebars) -> laravel::Result<()> {
    options::set(OPTION, &serde_json::to_string(sidebars)?).await
}

fn list(items: impl Iterator<Item = (String, String)>) -> String {
    let items: String = items
        .map(|(url, title)| format!("<li><a href=\"{}\">{}</a></li>", escape(&url), escape(&title)))
        .collect();

    format!("<ul>{items}</ul>")
}

pub async fn body(widget: &Widget, extensions: &Extensions) -> laravel::Result<String> {
    let number: i64 = widget.content.trim().parse().unwrap_or(5).clamp(1, 20);

    Ok(match widget.kind.as_str() {
        "text" => format::autop(&escape(&widget.content)),
        "html" => extensions.do_shortcodes(&widget.content),
        "recent_posts" => {
            let found = posts::list(&Filter {
                limit: number,
                ..Filter::default()
            })
            .await?
            .0;
            list(found.iter().map(|post| (post.url(), post.title.clone())))
        }
        "recent_comments" => {
            let items: String = comments::recent()
                .await?
                .into_iter()
                .filter(|comment| comment.approved == "1")
                .take(number as usize)
                .map(|comment| {
                    format!(
                        "<li>{} on <a href=\"/?p={}\">{}</a></li>",
                        escape(&comment.author),
                        comment.post_id,
                        escape(comment.post_title.as_deref().unwrap_or_default()),
                    )
                })
                .collect();
            format!("<ul>{items}</ul>")
        }
        "categories" => {
            let found = terms::all("category").await?;
            list(
                found
                    .iter()
                    .filter(|term| term.count > 0)
                    .map(|term| (term.url(), term.name.clone())),
            )
        }
        "pages" => {
            let found = posts::list(&Filter {
                post_type: "page",
                limit: 50,
                ..Filter::default()
            })
            .await?
            .0;
            list(found.iter().map(|post| (post.url(), post.title.clone())))
        }
        "search" => {
            "<form action=\"/\" method=\"get\"><input type=\"search\" name=\"s\" placeholder=\"Search…\"></form>"
                .to_owned()
        }
        custom => extensions.widget(custom, &widget.content).unwrap_or_default(),
    })
}

/// The HTML of every sidebar, keyed by sidebar id.
pub async fn render(extensions: &Extensions) -> laravel::Result<BTreeMap<String, String>> {
    let mut rendered = BTreeMap::new();

    for (sidebar, widgets) in load().await? {
        let mut html = String::new();

        for widget in &widgets {
            let title = if widget.title.is_empty() {
                String::new()
            } else {
                format!("<h3>{}</h3>", escape(&widget.title))
            };

            html.push_str(&format!(
                "<section class=\"widget widget-{}\">{title}{}</section>",
                escape(&widget.kind),
                body(widget, extensions).await?
            ));
        }

        rendered.insert(sidebar, html);
    }

    Ok(rendered)
}
