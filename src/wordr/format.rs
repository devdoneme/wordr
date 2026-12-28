pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
}

/// Removes tags from `html` and decodes the common entities.
pub fn strip_tags(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;

    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                text.push(' ');
            }
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }

    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&amp;", "&")
}

pub fn excerpt(html: &str, words: usize) -> String {
    let text = strip_tags(html);
    let mut parts = text.split_whitespace();
    let mut excerpt = parts.by_ref().take(words).collect::<Vec<_>>().join(" ");

    if parts.next().is_some() {
        excerpt.push('…');
    }

    excerpt
}

const BLOCK_TAGS: [&str; 18] = [
    "<p",
    "<div",
    "<h1",
    "<h2",
    "<h3",
    "<h4",
    "<h5",
    "<h6",
    "<ul",
    "<ol",
    "<li",
    "<pre",
    "<blockquote",
    "<table",
    "<figure",
    "<!--",
    "<hr",
    "<form",
];

/// WordPress `autop`: blank lines separate paragraphs, single newlines become `<br>`.
pub fn autop(content: &str) -> String {
    let content = content.replace("\r\n", "\n");

    if content.contains("<!-- wordr:") || content.contains("<pre") {
        return content;
    }

    content
        .split("\n\n")
        .map(str::trim)
        .filter(|chunk| !chunk.is_empty())
        .map(|chunk| {
            // A shortcode alone in a paragraph produces its own markup...
            let shortcode = chunk.starts_with('[') && chunk.ends_with(']');

            if shortcode || BLOCK_TAGS.iter().any(|tag| chunk.starts_with(tag)) {
                chunk.to_owned()
            } else {
                format!("<p>{}</p>", chunk.replace('\n', "<br>\n"))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The player for a YouTube or Vimeo address, the two embeds that need no
/// request to the provider.
pub fn player(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let valid = |id: &str| {
        (1..=20).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    let source = if let Some(query) = rest.strip_prefix("youtube.com/watch?v=") {
        let id = query.split('&').next()?;
        valid(id).then(|| format!("https://www.youtube-nocookie.com/embed/{id}"))?
    } else if let Some(id) = rest.strip_prefix("youtu.be/") {
        let id = id.split('?').next()?;
        valid(id).then(|| format!("https://www.youtube-nocookie.com/embed/{id}"))?
    } else {
        let id = rest.strip_prefix("vimeo.com/")?;
        (valid(id) && id.chars().all(|c| c.is_ascii_digit())).then(|| format!("https://player.vimeo.com/video/{id}"))?
    };

    Some(format!(
        "<div class=\"embed\"><iframe src=\"{source}\" loading=\"lazy\" allowfullscreen width=\"560\" height=\"315\"></iframe></div>"
    ))
}

/// WordPress `sanitize_title`.
pub fn slugify(title: &str) -> String {
    let mut slug = String::new();

    for c in title.to_lowercase().chars() {
        let c = fold(c);

        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }

    slug.truncate(slug.floor_char_boundary(190));
    slug.trim_end_matches('-').to_owned()
}

fn fold(c: char) -> char {
    const GROUPS: [(&str, char); 7] = [
        ("àáạảãâầấậẩẫăằắặẳẵ", 'a'),
        ("èéẹẻẽêềếệểễ", 'e'),
        ("ìíịỉĩ", 'i'),
        ("òóọỏõôồốộổỗơờớợởỡ", 'o'),
        ("ùúụủũưừứựửữ", 'u'),
        ("ỳýỵỷỹ", 'y'),
        ("đ", 'd'),
    ];

    GROUPS
        .iter()
        .find(|(from, _)| from.contains(c))
        .map_or(c, |(_, to)| *to)
}

/// Strips scripts and event handlers from HTML written by untrusted roles.
pub fn kses(html: &str) -> String {
    ammonia::clean(html)
}
