//! `/sitemap.xml` and `/robots.txt`.

use laravel::http::{IntoResponse, StatusCode};
use laravel::prelude::*;

use crate::wordr::posts::{self, Filter};
use crate::wordr::{format, meta, options, seo};

pub async fn sitemap() -> laravel::Result<Response> {
    if seo::hidden().await? {
        return Ok((StatusCode::NOT_FOUND, "").into_response());
    }

    let home = options::get_or("home", "").await?;
    let registry = crate::http::handlers::admin::registry().await?;
    let types = ["post", "page"].into_iter().map(str::to_owned).chain(
        registry
            .custom_types()
            .filter(|kind| kind.public)
            .map(|kind| kind.name.clone()),
    );
    let mut body = format!(
        "<url><loc>{}/</loc></url>\n",
        format::escape(home.trim_end_matches('/'))
    );

    for post_type in types {
        for post in posts::list(&Filter {
            post_type: &post_type,
            limit: 5000,
            ..Filter::default()
        })
        .await?
        .0
        {
            if !post.password.is_empty() || meta::get(post.id, seo::NOINDEX).await?.is_some() {
                continue;
            }
            body.push_str(&format!(
                "<url><loc>{}</loc><lastmod>{}</lastmod></url>\n",
                format::escape(&seo::absolute(&home, &post.url())),
                post.date.chars().take(10).collect::<String>(),
            ));
        }
    }

    Ok(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{body}</urlset>\n")
        .into_response()
        .with_header("content-type", "application/xml; charset=utf-8"))
}

/// The image that `og:image` names when a page and the site have none.
const DEFAULT_IMAGE: &[u8] = include_bytes!("../../../resources/seo/default-og.png");

pub async fn default_image() -> Response {
    DEFAULT_IMAGE
        .to_vec()
        .into_response()
        .with_header("content-type", "image/png")
        .with_header("cache-control", "public, max-age=86400")
}

/// Never lists the admin, whose address may be a secret.
pub async fn robots() -> laravel::Result<Response> {
    let text = if seo::hidden().await? {
        "User-agent: *\nDisallow: /\n".to_owned()
    } else {
        let home = options::get_or("home", "").await?;
        format!(
            "User-agent: *\nDisallow:\n{}\nSitemap: {}/sitemap.xml\n",
            crate::wordr::bots::robots_rules().await?,
            home.trim_end_matches('/'),
        )
    };

    Ok(text
        .into_response()
        .with_header("content-type", "text/plain; charset=utf-8"))
}
