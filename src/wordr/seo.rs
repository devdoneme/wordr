//! Search engine settings: what goes into the page head, the sitemap, and an
//! advisory check of each entry.

use serde::Serialize;
use serde_json::json;

use super::{format, i18n, options};

pub const TITLE: &str = "_seo_title";
pub const DESCRIPTION: &str = "_seo_description";
pub const KEYWORD: &str = "_seo_keyword";
pub const NOINDEX: &str = "_seo_noindex";
pub const PRICE: &str = "_seo_price";
pub const CURRENCY: &str = "_seo_currency";
/// One translation per line: a language code and its address.
pub const TRANSLATIONS: &str = "_seo_translations";

const TITLE_LENGTH: std::ops::RangeInclusive<usize> = 30..=60;
const DESCRIPTION_LENGTH: std::ops::RangeInclusive<usize> = 70..=160;
const WORDS: usize = 300;

/// What an entry is checked on.
#[derive(Default)]
pub struct Entry<'a> {
    pub title: &'a str,
    pub seo_title: &'a str,
    pub description: &'a str,
    pub keyword: &'a str,
    pub slug: &'a str,
    pub content: &'a str,
    pub has_image: bool,
    pub duplicate_title: bool,
}

#[derive(Serialize)]
pub struct Check {
    pub ok: bool,
    pub message: String,
}

#[derive(Serialize)]
pub struct Report {
    /// Share of passed checks, 0 to 100.
    pub score: u32,
    /// `good`, `fair` or `poor`.
    pub grade: &'static str,
    pub checks: Vec<Check>,
}

/// The values of one attribute across the tags of one name.
fn tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let open = format!("<{name}");

    html.match_indices(&open)
        .filter_map(|(at, _)| {
            let tag = &html[at + open.len()..];
            // `<a` must not match `<article`.
            tag.starts_with([' ', '\n', '\t', '>', '/'])
                .then(|| &tag[..tag.find('>').unwrap_or(tag.len())])
        })
        .collect()
}

pub fn analyze(entry: &Entry) -> Report {
    let mut checks = Vec::new();
    let mut check = |ok: bool, good: String, bad: String| {
        checks.push(Check {
            ok,
            message: if ok { good } else { bad },
        })
    };

    let title = if entry.seo_title.is_empty() {
        entry.title
    } else {
        entry.seo_title
    };
    let length = title.chars().count();
    check(
        TITLE_LENGTH.contains(&length),
        format!("Title length is good ({length} characters)."),
        format!(
            "Title is {length} characters; aim for {} to {}.",
            TITLE_LENGTH.start(),
            TITLE_LENGTH.end()
        ),
    );
    check(
        !entry.duplicate_title,
        "Title is unique.".into(),
        "Another published entry has the same title.".into(),
    );

    let length = entry.description.chars().count();
    check(
        DESCRIPTION_LENGTH.contains(&length),
        format!("Meta description length is good ({length} characters)."),
        if length == 0 {
            "No meta description; search engines will pick their own text.".into()
        } else {
            format!(
                "Meta description is {length} characters; aim for {} to {}.",
                DESCRIPTION_LENGTH.start(),
                DESCRIPTION_LENGTH.end()
            )
        },
    );

    let html = format::autop(entry.content);
    let words = format::strip_tags(&html).split_whitespace().count();
    check(
        words >= WORDS,
        format!("Content has {words} words."),
        format!("Content has {words} words; aim for at least {WORDS}."),
    );
    check(
        !tags(&html, "h2").is_empty() || !tags(&html, "h3").is_empty(),
        "Content is split by subheadings.".into(),
        "Add subheadings (H2 or H3).".into(),
    );
    check(
        tags(&html, "h1").is_empty(),
        "No extra H1 in the content.".into(),
        "Remove the H1 from the content; the title is already one.".into(),
    );

    let unlabelled = tags(&html, "img")
        .iter()
        .filter(|tag| !tag.contains("alt=\"") || tag.contains("alt=\"\""))
        .count();
    check(
        unlabelled == 0,
        "Every image has alternative text.".into(),
        format!("{unlabelled} image(s) have no alternative text."),
    );
    check(
        !tags(&html, "a").is_empty(),
        "Content links to other pages.".into(),
        "Add a link to a related page.".into(),
    );
    check(
        entry.has_image || !tags(&html, "img").is_empty(),
        "There is an image to share.".into(),
        "Add a featured image for social sharing.".into(),
    );

    let keyword = entry.keyword.trim().to_lowercase();

    if keyword.is_empty() {
        check(
            false,
            String::new(),
            "Set a focus keyword to check where it appears.".into(),
        );
    } else {
        let has = |text: &str| text.to_lowercase().contains(&keyword);
        let start: String = format::strip_tags(&html)
            .split_whitespace()
            .take(100)
            .collect::<Vec<_>>()
            .join(" ");

        check(
            has(title),
            "Keyword is in the title.".into(),
            "Put the keyword in the title.".into(),
        );
        check(
            has(entry.description),
            "Keyword is in the description.".into(),
            "Put the keyword in the meta description.".into(),
        );
        check(
            has(&start),
            "Keyword appears early in the content.".into(),
            "Use the keyword in the first 100 words.".into(),
        );
        check(
            entry.slug.contains(&format::slugify(&keyword)),
            "Keyword is in the address.".into(),
            "Put the keyword in the slug.".into(),
        );
    }

    let passed = checks.iter().filter(|check| check.ok).count();
    let score = (passed * 100 / checks.len()) as u32;
    let grade = match score {
        80.. => "good",
        50.. => "fair",
        _ => "poor",
    };

    Report { score, grade, checks }
}

/// What the head of one page says.
#[derive(Default)]
pub struct Head {
    pub title: String,
    pub description: String,
    /// Absolute address; empty for pages without one, such as search results.
    pub url: String,
    pub image: String,
    pub noindex: bool,
    /// Publication and change dates, for articles.
    pub published: Option<(String, String, String)>,
    /// The home page: describes the site itself (WebSite, Organization).
    pub website: bool,
    /// A product's price and currency; it gets Product data when the price is set.
    pub product: Option<(String, String)>,
    /// Translations of this page, as (language, address).
    pub alternates: Vec<(String, String)>,
}

/// Parses "language address" lines. Lines with an unsafe language code or a non-web address are dropped.
pub fn alternates(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (language, url) = line.trim().split_once(' ')?;
            let (language, url) = (language.trim(), url.trim());
            let safe_language = !language.is_empty() && language.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            (safe_language && (url.starts_with("https://") || url.starts_with("http://")))
                .then(|| (language.to_owned(), url.to_owned()))
        })
        .collect()
}

/// Addresses in the head are absolute.
pub fn absolute(home: &str, url: &str) -> String {
    if url.is_empty() || url.starts_with("http://") || url.starts_with("https://") {
        url.to_owned()
    } else {
        format!("{}{url}", home.trim_end_matches('/'))
    }
}

/// Whether the site asks search engines to stay away.
pub async fn hidden() -> laravel::Result<bool> {
    Ok(options::get_or("blog_public", "1").await? == "0")
}

pub async fn head(page: Head) -> laravel::Result<String> {
    let escape = format::escape;
    let mut head = String::new();
    let mut tag = |attribute: &str, name: &str, value: &str| {
        if !value.is_empty() {
            head.push_str(&format!(
                "<meta {attribute}=\"{name}\" content=\"{}\">\n",
                escape(value)
            ));
        }
    };

    if page.noindex || hidden().await? {
        tag("name", "robots", "noindex, nofollow");
    }
    tag(
        "name",
        "google-site-verification",
        &options::get_or("seo_verification", "").await?,
    );
    tag("name", "description", &page.description);

    if page.url.is_empty() {
        return Ok(head);
    }

    // og:image is always named: the page's image, else the site's default, else WordR's own.
    let image = if page.image.is_empty() {
        options::get_or("seo_default_image", "").await?
    } else {
        page.image
    };
    let image = if image.is_empty() {
        "/wordr-og.png".to_owned()
    } else {
        image
    };
    let image = absolute(&options::get_or("home", "").await?, &image);

    tag(
        "property",
        "og:type",
        if page.published.is_some() { "article" } else { "website" },
    );
    tag("property", "og:title", &page.title);
    tag("property", "og:description", &page.description);
    tag("property", "og:url", &page.url);
    tag("property", "og:site_name", &options::get_or("blogname", "").await?);
    tag("property", "og:image", &image);
    tag(
        "name",
        "twitter:card",
        if image.is_empty() {
            "summary"
        } else {
            "summary_large_image"
        },
    );
    head.push_str(&format!("<link rel=\"canonical\" href=\"{}\">\n", escape(&page.url)));

    // The site has one language, declared to search engines; x-default names the same address.
    let language = i18n::html_lang(i18n::current().await?).to_owned();
    head.push_str(&format!(
        "<link rel=\"alternate\" hreflang=\"{0}\" href=\"{1}\">\n<link rel=\"alternate\" hreflang=\"x-default\" href=\"{1}\">\n",
        escape(&language),
        escape(&page.url)
    ));
    for (translation, url) in &page.alternates {
        head.push_str(&format!(
            "<link rel=\"alternate\" hreflang=\"{}\" href=\"{}\">\n",
            escape(translation),
            escape(url)
        ));
    }

    let home = absolute(&options::get_or("home", "").await?, "/");
    let site_name = options::get_or("blogname", "").await?;
    let mut blocks = Vec::new();

    if page.website {
        blocks.push(json!({
            "@context": "https://schema.org", "@graph": [
                {
                    "@type": "WebSite", "@id": format!("{home}#website"), "url": home, "name": site_name,
                    "inLanguage": language,
                    "potentialAction": {
                        "@type": "SearchAction",
                        "target": { "@type": "EntryPoint", "urlTemplate": format!("{home}/?s={{search_term_string}}") },
                        "query-input": "required name=search_term_string",
                    },
                },
                { "@type": "Organization", "@id": format!("{home}#organization"), "url": home, "name": site_name },
            ],
        }));
    }

    if let Some((published, modified, author)) = page.published {
        blocks.push(json!({
            "@context": "https://schema.org", "@type": "Article",
            "headline": page.title, "description": page.description, "mainEntityOfPage": page.url,
            "datePublished": published.replace(' ', "T"), "dateModified": modified.replace(' ', "T"),
            "author": { "@type": "Person", "name": author },
        }));
    }

    if let Some((price, currency)) = &page.product {
        if !price.is_empty() && !currency.is_empty() {
            blocks.push(json!({
                "@context": "https://schema.org", "@type": "Product",
                "name": page.title, "description": page.description, "url": page.url,
                "offers": { "@type": "Offer", "price": price, "priceCurrency": currency, "url": page.url },
            }));
        }
    }

    if !page.website {
        blocks.push(json!({
            "@context": "https://schema.org", "@type": "BreadcrumbList",
            "itemListElement": [
                { "@type": "ListItem", "position": 1, "name": site_name, "item": home },
                { "@type": "ListItem", "position": 2, "name": page.title, "item": page.url },
            ],
        }));
    }

    for data in blocks {
        // Without `<` nothing can close the script element.
        head.push_str(&format!(
            "<script type=\"application/ld+json\">{}</script>\n",
            data.to_string().replace('<', "\\u003c")
        ));
    }

    Ok(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_keep_only_safe_lines() {
        assert_eq!(
            alternates("vi https://example.com/vi/a\nbad line\n<x> https://e.com\nfr javascript:alert(1)\nen-GB http://e.com/en"),
            vec![
                ("vi".to_owned(), "https://example.com/vi/a".to_owned()),
                ("en-GB".to_owned(), "http://e.com/en".to_owned()),
            ]
        );
    }

    #[test]
    fn a_thorough_entry_scores_well() {
        let content = format!(
            "<p>Rust blogging made simple.</p><h2>Why</h2><p>{}</p><img src=\"/a.png\" alt=\"Chart\"><a href=\"/about\">About</a>",
            "word ".repeat(320)
        );
        let good = analyze(&Entry {
            title: "Rust blogging for calm and focused teams",
            description: "A practical look at rust blogging for teams that want pages to stay fast and simple.",
            keyword: "Rust blogging",
            slug: "rust-blogging",
            content: &content,
            ..Entry::default()
        });
        assert_eq!(
            good.score,
            100,
            "{:?}",
            good.checks
                .iter()
                .filter(|c| !c.ok)
                .map(|c| &c.message)
                .collect::<Vec<_>>()
        );

        let poor = analyze(&Entry {
            title: "Hi",
            content: "<h1>x</h1><img src=\"a\"><article>",
            duplicate_title: true,
            ..Entry::default()
        });
        assert_eq!(poor.grade, "poor");
        assert!(tags("<article>", "a").is_empty());
    }
}
