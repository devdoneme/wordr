//! SEO: site settings and a check of everything published.

use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::wordr::posts::{self, Filter, Post};
use crate::wordr::{format, meta, options, seo};

/// The report on a stored entry.
pub async fn report_on(post: &Post) -> laravel::Result<seo::Report> {
    let field = async |key: &str| -> laravel::Result<String> { Ok(meta::get(post.id, key).await?.unwrap_or_default()) };
    let description = description_of(post, &field(seo::DESCRIPTION).await?);

    Ok(seo::analyze(&seo::Entry {
        title: &post.title,
        seo_title: &field(seo::TITLE).await?,
        description: &description,
        keyword: &field(seo::KEYWORD).await?,
        slug: &post.slug,
        content: &post.content,
        has_image: meta::get(post.id, "_thumbnail_id").await?.is_some(),
        duplicate_title: duplicated(&post.title, post.id).await?,
    }))
}

/// The written description, else the one the page will actually carry.
pub fn description_of(post: &Post, written: &str) -> String {
    if !written.is_empty() {
        written.to_owned()
    } else if !post.excerpt.is_empty() {
        format::strip_tags(&post.excerpt)
    } else {
        format::excerpt(&without_shortcodes(&post.content), 25)
    }
}

/// Drops `[tag ...]` markers and keeps the text between them.
fn without_shortcodes(content: &str) -> String {
    let mut text = String::with_capacity(content.len());
    let mut rest = content;

    while let Some(start) = rest.find('[') {
        text.push_str(&rest[..start]);
        let tag = rest[start + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');

        match rest[start..].find(']').filter(|_| tag) {
            Some(end) => rest = &rest[start + end + 1..],
            None => {
                text.push('[');
                rest = &rest[start + 1..];
            }
        }
    }

    text.push_str(rest);
    text
}

/// Only published entries count, so nothing private is revealed.
pub async fn duplicated(title: &str, except: i64) -> laravel::Result<bool> {
    Ok(crate::wordr::sql("SELECT COUNT(*) FROM wordr_posts WHERE post_title = ? AND ID <> ? AND post_status = 'publish' AND post_type IN ('post', 'page')")?
        .bind(title)
        .bind(except)
        .scalar::<i64>()
        .await?
        .unwrap_or(0)
        > 0)
}

pub async fn index(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let mut entries = Vec::new();

    for post_type in ["post", "page"] {
        for post in posts::list(&Filter {
            post_type,
            limit: 100,
            ..Filter::default()
        })
        .await?
        .0
        {
            let report = report_on(&post).await?;
            let problems: Vec<&str> = report
                .checks
                .iter()
                .filter(|check| !check.ok)
                .map(|check| check.message.as_str())
                .collect();

            entries.push((
                report.score,
                context! {
                    id => post.id,
                    title => post.title,
                    kind => post.post_type,
                    score => report.score,
                    grade => report.grade,
                    problems => problems,
                },
            ));
        }
    }

    // Worst first.
    entries.sort_by_key(|(score, _)| *score);

    let data = context! {
        entries => entries.into_iter().map(|(_, entry)| entry).collect::<Vec<Value>>(),
        visible => !seo::hidden().await?,
        description => options::get_or("seo_home_description", "").await?,
        image => options::get_or("seo_default_image", "").await?,
        verification => options::get_or("seo_verification", "").await?,
    };

    page("seo.html", &session, &me, data).await
}

#[laravel::input]
pub struct SeoForm {
    visible: Option<String>,
    description: Option<String>,
    image: Option<String>,
    verification: Option<String>,
}

pub async fn update(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "manage_options").await?;

    let input = request.parse::<SeoForm>()?;
    let short = |value: Option<String>| value.unwrap_or_default().trim().chars().take(300).collect::<String>();

    options::set("blog_public", if input.visible.is_some() { "1" } else { "0" }).await?;
    options::set("seo_home_description", &short(input.description)).await?;
    options::set("seo_default_image", &short(input.image)).await?;
    options::set("seo_verification", &short(input.verification)).await?;

    Ok(back(&session, "/wordr-admin/seo", "SEO settings saved."))
}
