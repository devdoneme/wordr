use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, extensions, page};
use crate::http::handlers::auth::require;
use crate::wordr::widgets::{self, Widget};

const SIDEBARS: [(&str, &str); 3] = [
    ("sidebar-1", "Sidebar"),
    ("sidebar-2", "Second sidebar (three columns)"),
    ("footer-1", "Footer"),
];

fn kinds(plugin: Vec<(String, String)>) -> Vec<(String, String)> {
    widgets::BUILT_IN
        .iter()
        .map(|(id, label)| ((*id).to_owned(), (*label).to_owned()))
        .chain(plugin)
        .collect()
}

pub async fn index(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let saved = widgets::load().await?;
    let sidebars: Vec<_> = SIDEBARS
        .iter()
        .map(|(id, label)| context! { id, label, widgets => Value::from_serialize(saved.get(*id)) })
        .collect();
    let data = context! { sidebars, kinds => kinds(extensions().await?.widget_types()) };

    page("widgets.html", &session, &me, data).await
}

#[laravel::input]
pub struct WidgetForm {
    action: Option<String>,
    sidebar: Option<String>,
    index: Option<usize>,
    kind: Option<String>,
    title: Option<String>,
    content: Option<String>,
}

pub async fn update(session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "manage_options").await?;
    let input = request.parse::<WidgetForm>()?;
    let sidebar = input.sidebar.unwrap_or_default();

    if !SIDEBARS.iter().any(|(id, _)| *id == sidebar) {
        laravel::abort!(404);
    }

    let mut saved = widgets::load().await?;
    let list = saved.entry(sidebar).or_default();
    let index = input.index.unwrap_or(0);

    match input.action.as_deref() {
        Some("remove") if index < list.len() => {
            list.remove(index);
        }
        Some("up") if index > 0 && index < list.len() => list.swap(index, index - 1),
        Some("add") => {
            let kind = input.kind.unwrap_or_default();

            if !kinds(extensions().await?.widget_types())
                .iter()
                .any(|(id, _)| *id == kind)
            {
                laravel::abort!(404);
            }
            if kind == "html" && !me.can("unfiltered_html") {
                laravel::abort!(403);
            }

            list.push(Widget {
                kind,
                title: input.title.unwrap_or_default(),
                content: input.content.unwrap_or_default(),
            });
        }
        _ => {}
    }

    widgets::save(&saved).await?;

    Ok(back(&session, "/wordr-admin/widgets", "Saved."))
}
