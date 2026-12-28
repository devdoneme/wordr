//! oEmbed: an address alone on its line becomes the provider's player or card.
//! Only the providers listed here are asked, and their markup is framed so it
//! cannot touch the page. Answers are cached in post meta, as WordPress does.

use std::time::Duration;

use laravel::http::client;
use serde_json::{Value, json};

use super::{format, meta, users};

const PROVIDERS: &[(&str, &str)] = &[
    ("dailymotion.com", "https://www.dailymotion.com/services/oembed"),
    ("dai.ly", "https://www.dailymotion.com/services/oembed"),
    ("flickr.com", "https://www.flickr.com/services/oembed/"),
    ("flic.kr", "https://www.flickr.com/services/oembed/"),
    ("soundcloud.com", "https://soundcloud.com/oembed"),
    ("open.spotify.com", "https://open.spotify.com/oembed"),
    ("tiktok.com", "https://www.tiktok.com/oembed"),
    ("reddit.com", "https://www.reddit.com/oembed"),
    ("twitter.com", "https://publish.twitter.com/oembed"),
    ("x.com", "https://publish.twitter.com/oembed"),
    ("ted.com", "https://www.ted.com/services/v1/oembed.json"),
    ("mixcloud.com", "https://app.mixcloud.com/oembed/"),
    ("scribd.com", "https://www.scribd.com/services/oembed"),
    ("speakerdeck.com", "https://speakerdeck.com/oembed.json"),
    ("slideshare.net", "https://www.slideshare.net/api/oembed/2"),
    ("kickstarter.com", "https://www.kickstarter.com/services/oembed"),
    ("wordpress.tv", "https://wordpress.tv/oembed/"),
    ("videopress.com", "https://public-api.wordpress.com/oembed/"),
    ("tumblr.com", "https://www.tumblr.com/oembed/1.0"),
    ("issuu.com", "https://issuu.com/oembed"),
    ("crowdsignal.com", "https://api.crowdsignal.com/oembed"),
    ("imgur.com", "https://api.imgur.com/oembed"),
    ("pca.st", "https://pca.st/oembed.json"),
];

const PER_ENTRY: usize = 10;
const DAY: i64 = 86_400;

fn endpoint(url: &str) -> Option<&'static str> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);

    PROVIDERS
        .iter()
        .find(|(known, _)| *known == host)
        .map(|(_, endpoint)| *endpoint)
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let length = tag[start..].find('"')?;

    Some(&tag[start..start + length])
}

/// Turns a provider's answer into markup that is safe to put in the page.
fn markup(data: &Value, url: &str) -> Option<String> {
    let number = |key: &str, default: i64| data[key].as_i64().filter(|n| (1..=2000).contains(n)).unwrap_or(default);
    let title = format::escape(data["title"].as_str().unwrap_or_default());

    if data["type"] == "photo" {
        let source = data["url"].as_str().filter(|source| source.starts_with("https://"))?;
        return Some(format!(
            "<div class=\"embed\"><a href=\"{}\"><img src=\"{}\" alt=\"{title}\"></a></div>",
            format::escape(url),
            format::escape(source),
        ));
    }

    let html = data["html"].as_str().filter(|html| html.len() <= 20_000)?.trim();
    let (width, height) = (number("width", 560), number("height", 360));

    // A lone frame is rebuilt from its address...
    if html.starts_with("<iframe")
        && html.matches('<').count() <= 2
        && let Some(source) = attribute(html, "src").filter(|source| source.starts_with("https://"))
    {
        return Some(format!(
            "<div class=\"embed\"><iframe src=\"{}\" title=\"{title}\" sandbox=\"allow-scripts allow-same-origin allow-popups\" \
             loading=\"lazy\" allowfullscreen width=\"{width}\" height=\"{height}\"></iframe></div>",
            source.replace('"', ""),
        ));
    }

    // ...and anything with scripts runs in a frame with no access to this site.
    Some(format!(
        "<div class=\"embed\"><iframe srcdoc=\"{}\" title=\"{title}\" sandbox=\"allow-scripts allow-popups\" \
         loading=\"lazy\" width=\"{width}\" height=\"{height}\"></iframe></div>",
        format::escape(html),
    ))
}

async fn fetch(endpoint: &str, url: &str) -> Option<String> {
    let encoded: String = url.bytes().map(|byte| format!("%{byte:02X}")).collect();
    let request = client::get(format!("{endpoint}?format=json&url={encoded}"));
    let response = tokio::time::timeout(Duration::from_secs(5), request)
        .await
        .ok()?
        .ok()?
        .ensure_successful()
        .ok()?;

    markup(&response.json::<Value>().ok()?, url)
}

async fn resolve(post_id: i64, endpoint: &str, url: &str) -> laravel::Result<Option<String>> {
    let key = format!("_oembed_{}", &users::sha256(url)[..32]);
    let now = laravel::now().timestamp().as_second();

    if let Some(cached) = meta::get(post_id, &key)
        .await?
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    {
        let html = cached["html"].as_str().map(str::to_owned);
        let lifetime = if html.is_some() { 30 * DAY } else { DAY };

        if now - cached["at"].as_i64().unwrap_or(0) < lifetime {
            return Ok(html);
        }
    }

    let html = fetch(endpoint, url).await;
    meta::set(post_id, &key, &json!({ "at": now, "html": html }).to_string()).await?;

    Ok(html)
}

/// Replaces the addresses that stand alone on a line of an entry's content.
pub async fn apply(post_id: i64, html: &str) -> laravel::Result<String> {
    let mut lines = Vec::new();
    let mut asked = 0;

    for line in html.lines() {
        let trimmed = line.trim();
        let url = trimmed
            .strip_prefix("<p>")
            .and_then(|t| t.strip_suffix("</p>"))
            .unwrap_or(trimmed)
            .trim();
        let plain = url.starts_with("https://") && !url.contains([' ', '<', '"']);
        let mut replacement = if plain { format::player(url) } else { None };

        if replacement.is_none()
            && plain
            && asked < PER_ENTRY
            && let Some(endpoint) = endpoint(url)
        {
            asked += 1;
            replacement = resolve(post_id, endpoint, url).await?;
        }

        lines.push(replacement.unwrap_or_else(|| line.to_owned()));
    }

    Ok(lines.join("\n"))
}
