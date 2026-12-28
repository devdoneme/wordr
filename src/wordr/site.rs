//! Table prefixes and multisite. Site 1 uses the base prefix (`wordr_`); site N uses
//! `wordr_N_`. Users, their meta and the site list are shared by every site.

use laravel::db;
use laravel::http::{IntoResponse, Next, middleware};
use laravel::prelude::*;
use serde::Serialize;

use crate::config::Content;

tokio::task_local! {
    static SITE: i64;
}

pub const SITE_TABLES: [&str; 9] = [
    "posts",
    "postmeta",
    "terms",
    "term_taxonomy",
    "term_relationships",
    "termmeta",
    "comments",
    "commentmeta",
    "options",
];
const SHARED_TABLES: [&str; 4] = ["users", "usermeta", "blogs", "views"];

pub fn multisite() -> bool {
    laravel::config()
        .section::<Content>()
        .multisite
        .as_deref()
        .is_some_and(|value| matches!(value, "1" | "true" | "yes"))
}

/// The site being served, or the one `WORDR_SITE` names for console commands.
pub fn id() -> i64 {
    SITE.try_with(|id| *id)
        .unwrap_or_else(|_| laravel::config().section::<Content>().site.unwrap_or(1))
}

pub fn base_prefix() -> String {
    laravel::config()
        .section::<Content>()
        .table_prefix
        .clone()
        .filter(|prefix| !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or_else(|| "wordr_".to_owned())
}

pub fn prefix_of(site: i64) -> String {
    if site <= 1 {
        base_prefix()
    } else {
        format!("{}{site}_", base_prefix())
    }
}

/// Runs `future` as if a request for `site` had arrived.
pub async fn scope<F: std::future::Future>(site: i64, future: F) -> F::Output {
    SITE.scope(site, future).await
}

/// Replaces `wordr_<table>` names in constant SQL with the current site's tables.
pub fn prefixed(sql: &str, base: &str, site: &str) -> String {
    let mut output = String::with_capacity(sql.len());
    let mut rest = sql;
    let identifier = |c: char| c.is_ascii_alphanumeric() || c == '_';

    while let Some(start) = rest.find("wordr_") {
        let boundary = !rest[..start].chars().next_back().is_some_and(identifier);
        let end = rest[start + 6..]
            .find(|c| !identifier(c))
            .map_or(rest.len(), |i| start + 6 + i);
        let table = &rest[start + 6..end];

        output.push_str(&rest[..start]);

        if boundary && SITE_TABLES.contains(&table) {
            output.push_str(site);
            output.push_str(table);
        } else if boundary && SHARED_TABLES.contains(&table) {
            output.push_str(base);
            output.push_str(table);
        } else {
            output.push_str(&rest[start..end]);
        }

        rest = &rest[end..];
    }

    output.push_str(rest);
    output
}

#[derive(Debug, Serialize, db::FromRow)]
pub struct Blog {
    pub id: i64,
    pub domain: String,
    /// `/`, or `/name/` for a site in a sub-directory.
    pub path: String,
}

impl Blog {
    /// The path without its trailing slash: empty for a site at the root.
    pub fn folder(&self) -> &str {
        self.path.trim_end_matches('/')
    }
}

pub async fn all() -> laravel::Result<Vec<Blog>> {
    super::sql("SELECT CAST(blog_id AS SIGNED) AS id, domain, path FROM wordr_blogs ORDER BY blog_id")?
        .select_as()
        .await
}

/// The site serving `path` on `host`: the one whose folder matches most closely.
fn pick<'a>(blogs: &'a [Blog], host: &str, path: &str) -> Option<&'a Blog> {
    blogs
        .iter()
        .filter(|blog| blog.domain == host)
        .filter(|blog| {
            let folder = blog.folder();
            folder.is_empty() || path == folder || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
        })
        .max_by_key(|blog| blog.folder().len())
}

/// Passes every site-relative address in a page's links through `change`.
pub fn map_addresses(html: &str, change: impl Fn(&str) -> Option<String>) -> String {
    const SLASH: &str = "&#x2f;";
    let mut output = String::with_capacity(html.len() + 256);
    let mut rest = html;

    while let Some(at) = rest.find("=\"") {
        let name_start = rest[..at]
            .rfind(|c: char| !(c.is_ascii_alphabetic() || c == '-'))
            .map_or(0, |i| i + 1);
        let address = matches!(
            &rest[name_start..at],
            "href" | "src" | "action" | "formaction" | "poster"
        );
        output.push_str(&rest[..at + 2]);
        rest = &rest[at + 2..];

        if !address {
            continue;
        }

        let end = rest.find('"').unwrap_or(rest.len());
        let value = rest[..end].replace(SLASH, "/");

        if value.starts_with('/')
            && !value.starts_with("//")
            && let Some(changed) = change(&value)
        {
            // A prefix goes in front and leaves the address as it was written.
            match changed.strip_suffix(&value) {
                Some(prefix) => output.push_str(prefix),
                None => {
                    output.push_str(&changed);
                    rest = &rest[end..];
                }
            }
        }
    }

    output.push_str(rest);
    output
}

/// The address inside `folder`, unless it is there already.
fn inside(folder: &str, value: &str) -> Option<String> {
    let done = value
        .strip_prefix(folder)
        .is_some_and(|tail| tail.is_empty() || tail.starts_with(['/', '?', '#']));

    (!done).then(|| format!("{folder}{value}"))
}

/// Puts `folder` in front of the site-relative addresses in a page.
pub fn under_folder(html: &str, folder: &str) -> String {
    map_addresses(html, |value| inside(folder, value))
}

/// Picks the site by host name and, for sites in sub-directories, by the first
/// path segment, which is removed before routing. Unknown hosts get the main site.
#[middleware]
pub async fn resolve_site(request: Request, next: Next) -> laravel::Result<Response> {
    if !multisite() {
        return Ok(next.run(request).await);
    }

    let host = request
        .host()
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let blogs = all().await?;
    let path = request.uri().path().to_owned();
    let blog = pick(&blogs, &host, &path);
    let site = blog.map_or(1, |blog| blog.id);
    let folder = blog.map_or_else(String::new, |blog| blog.folder().to_owned());

    if folder.is_empty() {
        return Ok(SITE.scope(site, next.run(request)).await.into_response());
    }

    let mut http = request.into_http();
    let trimmed = match path.strip_prefix(&folder) {
        Some("") | None => "/",
        Some(rest) => rest,
    };
    let target = match http.uri().query() {
        Some(query) => format!("{trimmed}?{query}"),
        None => trimmed.to_owned(),
    };
    let mut parts = http.uri().clone().into_parts();
    parts.path_and_query = Some(target.parse().map_err(std::io::Error::other)?);
    *http.uri_mut() = laravel::axum::http::Uri::from_parts(parts).map_err(std::io::Error::other)?;

    let response = SITE
        .scope(site, next.run(Request::from_http(http)))
        .await
        .into_response();

    rewrite(response, true, |value| inside(&folder, value)).await
}

/// Changes a response's redirect target and, for pages, its links.
pub async fn rewrite(
    response: Response,
    in_html: bool,
    change: impl Fn(&str) -> Option<String>,
) -> laravel::Result<Response> {
    let (mut parts, body) = response.into_http().into_parts();
    let header = |name: &str| {
        parts
            .headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
    };
    let location = header("location");

    if location.starts_with('/')
        && !location.starts_with("//")
        && let Some(value) = change(location)
    {
        parts
            .headers
            .insert("location", value.parse().map_err(std::io::Error::other)?);
    }

    let html = in_html
        && parts
            .headers
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/html"));

    let body = if html {
        let bytes = laravel::axum::body::to_bytes(body, 32 << 20)
            .await
            .map_err(std::io::Error::other)?;
        parts.headers.remove("content-length");
        laravel::axum::body::Body::from(map_addresses(&String::from_utf8_lossy(&bytes), change))
    } else {
        body
    };

    Ok(Response::new(laravel::axum::http::Response::from_parts(parts, body)))
}

#[cfg(test)]
mod tests {
    use super::{prefixed, under_folder};

    #[test]
    fn links_move_into_the_folder() {
        assert_eq!(
            under_folder(
                r#"<a href="/x">a</a><img src="&#x2f;y.png"><a href="//cdn/z"><a href="/blog/x"><p data="/no">"#,
                "/blog"
            ),
            r#"<a href="/blog/x">a</a><img src="/blog&#x2f;y.png"><a href="//cdn/z"><a href="/blog/x"><p data="/no">"#
        );
    }

    #[test]
    fn only_table_names_are_prefixed() {
        assert_eq!(
            prefixed(
                "SELECT * FROM wordr_posts p JOIN wordr_users u WHERE k = 'wordr_capabilities' AND xwordr_posts",
                "a_",
                "a_2_"
            ),
            "SELECT * FROM a_2_posts p JOIN a_users u WHERE k = 'wordr_capabilities' AND xwordr_posts"
        );
    }
}
