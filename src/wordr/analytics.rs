//! Page views counted on the server: no cookies, no script, no stored address.
//! A visitor is a hash that changes every day, so people cannot be followed.
//! Signed-in people, bots, "Do Not Track" requests and error pages are left out.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use laravel::http::{Method, Next, middleware};
use laravel::prelude::*;

use super::{options, site, users};

tokio::task_local! {
    static COUNTABLE: Arc<AtomicBool>;
}

/// Called while rendering a public page to someone who is not signed in.
pub fn mark() {
    let _ = COUNTABLE.try_with(|flag| flag.store(true, Ordering::Relaxed));
}

pub async fn enabled() -> laravel::Result<bool> {
    Ok(options::get_or("analytics_enabled", "1").await? == "1")
}

fn is_bot(agent: &str) -> bool {
    let agent = agent.to_ascii_lowercase();

    agent.is_empty()
        || ["bot", "spider", "crawl", "curl", "wget", "headless", "preview"]
            .iter()
            .any(|word| agent.contains(word))
}

/// The other site's host name; empty for our own pages and for none.
fn source(referrer: &str, host: &str) -> String {
    let name = referrer
        .split_once("://")
        .map_or("", |(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default());

    if name == host {
        String::new()
    } else {
        name.chars().take(191).collect()
    }
}

#[middleware]
pub async fn track(request: Request, next: Next) -> laravel::Result<Response> {
    if request.method() != Method::GET {
        return Ok(next.run(request).await);
    }

    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    let (agent, referrer, host, untracked) = (
        header("user-agent"),
        header("referer"),
        header("host"),
        header("dnt") == "1",
    );
    let path: String = request.uri().path().chars().take(191).collect();
    let ip = request.ip().to_string();

    let flag = Arc::new(AtomicBool::new(false));
    let response = COUNTABLE.scope(flag.clone(), next.run(request)).await;

    if flag.load(Ordering::Relaxed)
        && !untracked
        && !is_bot(&agent)
        && enabled().await?
        && let Err(error) = record(&path, &source(&referrer, &host), &ip, &agent).await
    {
        // Counting must never break a page.
        tracing::warn!("analytics: {error}");
    }

    Ok(response)
}

async fn record(path: &str, referrer: &str, ip: &str, agent: &str) -> laravel::Result<()> {
    let day: String = super::now().chars().take(10).collect();
    let secret = std::env::var("APP_KEY").unwrap_or_default();
    let visitor = users::sha256(&format!("{day}|{secret}|{ip}|{agent}"));
    let device = if agent.to_ascii_lowercase().contains("mobi") {
        "mobile"
    } else {
        "desktop"
    };

    super::sql("INSERT INTO wordr_views (blog_id, day, path, referrer, device, visitor) VALUES (?, ?, ?, ?, ?, ?)")?
        .bind(site::id())
        .bind(day)
        .bind(path)
        .bind(referrer)
        .bind(device)
        .bind(&visitor[..16])
        .insert()
        .await?;

    Ok(())
}

fn day_before(days: i64) -> String {
    let then = laravel::now().timestamp().as_second() - days * 86_400;

    laravel::time::Timestamp::from_second(then)
        .map(|at| at.to_string().chars().take(10).collect())
        .unwrap_or_default()
}

/// Views and distinct visitors of each of the last `days` days, oldest first.
pub async fn daily(days: i64) -> laravel::Result<Vec<(String, i64, i64)>> {
    let rows = super::sql("SELECT day, COUNT(*) AS views, COUNT(DISTINCT visitor) AS visitors FROM wordr_views WHERE blog_id = ? AND day >= ? GROUP BY day")?
        .bind(site::id())
        .bind(day_before(days - 1))
        .select()
        .await?;
    let mut counted = std::collections::HashMap::new();

    for row in rows {
        counted.insert(
            row.try_get::<String>("day")?,
            (row.try_get::<i64>("views")?, row.try_get::<i64>("visitors")?),
        );
    }

    Ok((0..days)
        .rev()
        .map(|back| {
            let day = day_before(back);
            let (views, visitors) = counted.get(&day).copied().unwrap_or_default();
            (day, views, visitors)
        })
        .collect())
}

/// The ten most frequent values of one column.
pub async fn top(column: &str, days: i64) -> laravel::Result<Vec<(String, i64)>> {
    let query = match column {
        "path" => {
            "SELECT path AS name, COUNT(*) AS views FROM wordr_views WHERE blog_id = ? AND day >= ? GROUP BY path ORDER BY views DESC LIMIT 10"
        }
        "referrer" => {
            "SELECT referrer AS name, COUNT(*) AS views FROM wordr_views WHERE blog_id = ? AND day >= ? AND referrer <> '' GROUP BY referrer ORDER BY views DESC LIMIT 10"
        }
        _ => {
            "SELECT device AS name, COUNT(*) AS views FROM wordr_views WHERE blog_id = ? AND day >= ? GROUP BY device ORDER BY views DESC"
        }
    };

    super::sql(query)?
        .bind(site::id())
        .bind(day_before(days - 1))
        .select()
        .await?
        .into_iter()
        .map(|row| Ok((row.try_get::<String>("name")?, row.try_get::<i64>("views")?)))
        .collect()
}

/// Drops what is older than a year.
pub async fn prune() -> laravel::Result<()> {
    super::sql("DELETE FROM wordr_views WHERE day < ?")?
        .bind(day_before(365))
        .delete()
        .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{is_bot, source};

    #[test]
    fn bots_and_own_links_are_ignored() {
        assert!(is_bot("Googlebot/2.1") && is_bot("") && !is_bot("Mozilla/5.0 (iPhone) Mobile Safari"));
        assert_eq!(source("https://news.example/a?b", "site.test"), "news.example");
        assert_eq!(source("http://site.test/x", "site.test"), "");
    }
}
