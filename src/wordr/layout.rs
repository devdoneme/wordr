//! The visual site editor's data: blocks for each template and a few global
//! styles, kept in the theme's `site-editor.json` and compiled to templates.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{content_dir, format, menus};

const FILE: &str = "site-editor.json";

/// The templates the editor can build.
pub const TEMPLATES: [&str; 6] = ["header", "footer", "index", "single", "page", "404"];

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Block {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
    #[serde(default)]
    pub children: Vec<Block>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Styles {
    pub accent: String,
    pub text: String,
    pub background: String,
    pub width: String,
    pub font: String,
}

fn is_color(value: &str) -> bool {
    value
        .strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

fn is_length(value: &str) -> bool {
    ["px", "rem", "em", "%"]
        .iter()
        .find_map(|unit| value.strip_suffix(unit))
        .is_some_and(|number| {
            !number.is_empty() && number.len() <= 5 && number.chars().all(|c| c.is_ascii_digit() || c == '.')
        })
}

fn is_font(value: &str) -> bool {
    !value.is_empty() && value.len() <= 200 && value.chars().all(|c| c.is_ascii_alphanumeric() || " ,-'\"".contains(c))
}

impl Styles {
    /// Only values that cannot leave their declaration are written out.
    pub fn css(&self) -> String {
        let mut rules = String::new();

        if is_color(&self.accent) {
            rules.push_str(&format!(":root{{--accent:{}}}", self.accent));
        }
        if is_color(&self.text) {
            rules.push_str(&format!(":root{{--text:{}}}", self.text));
        }
        if is_color(&self.background) {
            rules.push_str(&format!("body{{background:{}}}", self.background));
        }
        if is_length(&self.width) {
            rules.push_str(&format!(".wrap{{max-width:{}}}", self.width));
        }
        if is_font(&self.font) {
            rules.push_str(&format!("body{{font-family:{}}}", self.font));
        }

        rules
    }

    /// The `styles` object of a WordPress global-styles record.
    pub fn to_rest(&self) -> Value {
        json!({
            "color": { "text": self.text, "background": self.background },
            "typography": { "fontFamily": self.font },
            "elements": { "link": { "color": { "text": self.accent } } },
            "layout": { "contentSize": self.width },
        })
    }

    pub fn merge(&mut self, styles: &Value) {
        for (target, path) in [
            (&mut self.text, "/color/text"),
            (&mut self.background, "/color/background"),
            (&mut self.font, "/typography/fontFamily"),
            (&mut self.accent, "/elements/link/color/text"),
            (&mut self.width, "/layout/contentSize"),
        ] {
            if let Some(value) = styles.pointer(path).and_then(Value::as_str) {
                *target = value.to_owned();
            }
        }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub styles: Styles,
    /// Only the templates built here; the others stay as written by hand.
    pub templates: BTreeMap<String, Vec<Block>>,
}

pub fn load(theme: &str) -> Layout {
    std::fs::read_to_string(content_dir::themes().join(theme).join(FILE))
        .ok()
        .and_then(|source| serde_json::from_str(&source).ok())
        .unwrap_or_default()
}

/// Writes the layout and the templates it builds. A template written by hand is
/// kept beside the new one as `.bak` the first time.
pub fn save(theme: &str, layout: &Layout) -> Result<(), &'static str> {
    let folder = content_dir::themes().join(theme);

    if !content_dir::is_slug(theme) || !folder.is_dir() {
        return Err("The built-in theme cannot be edited; create a theme first.");
    }

    let managed = load(theme).templates;
    let write = |name: &str, text: String| {
        std::fs::write(folder.join(name), text).map_err(|_| "The theme folder is not writable.")
    };

    for (name, blocks) in &layout.templates {
        if !TEMPLATES.contains(&name.as_str()) {
            return Err("Unknown template.");
        }

        let file = format!("{name}.html");

        if !managed.contains_key(name) && folder.join(&file).is_file() {
            std::fs::copy(folder.join(&file), folder.join(format!("{file}.bak")))
                .map_err(|_| "The theme folder is not writable.")?;
        }
        write(&file, compile(name, blocks, false))?;
    }

    write(
        FILE,
        serde_json::to_string_pretty(layout).map_err(|_| "Could not save the layout.")?,
    )
}

/// Text placed in a template: neither HTML nor template syntax.
fn text(value: &str) -> String {
    format::escape(value).replace('{', "&#123;")
}

fn address(value: &str) -> String {
    if menus::is_safe_url(value) {
        text(value)
    } else {
        String::new()
    }
}

/// The source of one template. `preview` marks every block with its position so
/// the editor can find it on the canvas.
pub fn compile(name: &str, blocks: &[Block], preview: bool) -> String {
    let body = list(blocks, "", false, preview);

    match name {
        "header" => format!(
            "<!DOCTYPE html>\n<html lang=\"{{{{ site.language }}}}\">\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <title>{{% if title %}}{{{{ title }}}} – {{% endif %}}{{{{ site.name }}}}</title>\n\
             <link rel=\"stylesheet\" href=\"{{{{ theme_url }}}}/style.css\">\n\
             <link rel=\"alternate\" type=\"application/rss+xml\" title=\"{{{{ site.name }}}}\" href=\"/feed\">\n\
             {{{{ wordr_head }}}}\n</head>\n<body class=\"{{{{ body_class }}}}\">\n<div class=\"wrap\">\n<header class=\"site\">\n{body}</header>\n<main>\n"
        ),
        "footer" => format!(
            "</main>\n<footer class=\"site\">\n{body}</footer>\n</div>\n{{{{ wordr_footer }}}}\n</body>\n</html>\n"
        ),
        _ => format!("{{% include \"header.html\" %}}\n{body}{{% include \"footer.html\" %}}\n"),
    }
}

fn list(blocks: &[Block], parent: &str, in_loop: bool, preview: bool) -> String {
    blocks
        .iter()
        .enumerate()
        .map(|(index, block)| {
            let path = if parent.is_empty() {
                index.to_string()
            } else {
                format!("{parent}.{index}")
            };
            let html = render(block, &path, in_loop, preview);

            if preview {
                format!("<div data-block=\"{path}\" style=\"display:contents\">{html}</div>\n")
            } else {
                format!("{html}\n")
            }
        })
        .collect()
}

fn render(block: &Block, path: &str, in_loop: bool, preview: bool) -> String {
    let attr = |name: &str| block.attrs.get(name).map(String::as_str).unwrap_or_default();
    let inner = |in_loop: bool| list(&block.children, path, in_loop, preview);
    let link = |term: &str| format!("<a href=\"/{term}/{{{{ t.slug }}}}\">{{{{ t.name }}}}</a> ");

    match block.kind.as_str() {
        "site-title" => "<h1><a href=\"/\">{{ site.name }}</a></h1>".to_owned(),
        "tagline" => "<p class=\"muted\">{{ site.description }}</p>".to_owned(),
        "navigation" => {
            let items = if attr("location") == "footer" { "menus.footer" } else { "menu" };
            format!(
                "<nav><a href=\"/\">Home</a> {{% for item in {items} %}}<span class=\"item\"><a href=\"{{{{ item.url }}}}\">{{{{ item.title }}}}</a>\
                 {{% if item.children %}}<span class=\"sub\">{{% for child in item.children %}}<a href=\"{{{{ child.url }}}}\">{{{{ child.title }}}}</a>{{% endfor %}}</span>{{% endif %}}</span>{{% endfor %}}</nav>"
            )
        }
        "search" => "<form action=\"/\" method=\"get\"><input type=\"search\" name=\"s\" placeholder=\"Search…\" value=\"{{ search_query }}\"></form>".to_owned(),
        "heading" => {
            let level = attr("level").parse::<u8>().unwrap_or(2).clamp(1, 6);
            format!("<h{level}>{}</h{level}>", text(attr("text")))
        }
        "paragraph" => format!("<p>{}</p>", text(attr("text"))),
        "image" => format!("<figure><img src=\"{}\" alt=\"{}\"></figure>", address(attr("url")), text(attr("alt"))),
        "separator" => "<hr>".to_owned(),
        "spacer" => format!("<div style=\"height:{}px\"></div>", attr("height").parse::<u16>().unwrap_or(32).min(1000)),
        "columns" => format!("<div class=\"wordr-block-columns\">\n{}</div>", inner(in_loop)),
        "column" => format!("<div class=\"wordr-block-column\">\n{}</div>", inner(in_loop)),
        "group" => format!("<div class=\"wordr-block-group\">\n{}</div>", inner(in_loop)),
        "html" => attr("code").replace('{', "&#123;"),
        "archive-title" => "{% if archive_title %}<h2>{{ archive_title }}</h2>{% endif %}".to_owned(),
        "post-list" if !in_loop => format!(
            "{{% for post in posts %}}<article>\n{}</article>\n{{% else %}}<p>Nothing found.</p>{{% endfor %}}",
            inner(true)
        ),
        "post-title" if in_loop => "<h2><a href=\"{{ post.url }}\">{{ post.title }}</a></h2>".to_owned(),
        "post-title" => "<h2>{{ post.title }}</h2>".to_owned(),
        "post-meta" => "<p class=\"meta\">{{ post.date }} · <a href=\"/author/{{ post.author_slug }}\">{{ post.author }}</a></p>".to_owned(),
        "featured-image" => "{% if post.thumbnail %}<p><img src=\"{{ post.thumbnail.large }}\" alt=\"{{ post.thumbnail.alt }}\"></p>{% endif %}".to_owned(),
        "post-content" if in_loop => "<p>{{ post.excerpt }}</p>".to_owned(),
        "post-content" => "{{ post.content|safe }}".to_owned(),
        "post-terms" => format!(
            "<p class=\"meta\">{{% for t in post.categories %}}{}{{% endfor %}}{{% for t in post.tags %}}{}{{% endfor %}}</p>",
            link("category"),
            link("tag")
        ),
        "comments" if !in_loop => "{% include \"comments.html\" %}".to_owned(),
        "pagination" => "<nav>{% if pagination.newer %}<a href=\"{{ pagination.newer }}\">← Newer posts</a>{% endif %} \
                         {% if pagination.older %}<a href=\"{{ pagination.older }}\">Older posts →</a>{% endif %}</nav>".to_owned(),
        "sidebar" => "{% if widgets[\"sidebar-1\"] %}<aside class=\"sidebar\">{{ widgets[\"sidebar-1\"] }}</aside>{% endif %}{{ do_action(\"sidebar\") }}".to_owned(),
        "footer-widgets" => "{% if widgets[\"footer-1\"] %}<div class=\"footer-widgets\">{{ widgets[\"footer-1\"] }}</div>{% endif %}".to_owned(),
        "categories-list" => format!("{{% if categories %}}<p>Categories: {{% for t in categories %}}{}{{% endfor %}}</p>{{% endif %}}", link("category")),
        _ => String::new(),
    }
}

/// Starting points that look like the default theme.
pub fn defaults() -> BTreeMap<String, Vec<Block>> {
    let block = |kind: &str| Block {
        kind: kind.to_owned(),
        ..Block::default()
    };
    let many = |kinds: &[&str]| kinds.iter().map(|kind| block(kind)).collect::<Vec<_>>();
    let list = Block {
        children: many(&["post-title", "post-meta", "post-content"]),
        ..block("post-list")
    };
    let missing = Block {
        attrs: BTreeMap::from([("text".to_owned(), "Page not found".to_owned())]),
        ..block("heading")
    };

    [
        ("header", many(&["site-title", "tagline", "navigation", "search"])),
        ("footer", many(&["categories-list", "sidebar", "footer-widgets"])),
        ("index", vec![block("archive-title"), list, block("pagination")]),
        (
            "single",
            many(&[
                "post-title",
                "post-meta",
                "featured-image",
                "post-content",
                "post-terms",
                "comments",
            ]),
        ),
        (
            "page",
            many(&["post-title", "featured-image", "post-content", "comments"]),
        ),
        ("404", vec![missing]),
    ]
    .into_iter()
    .map(|(name, blocks)| (name.to_owned(), blocks))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_cannot_become_markup_or_template_code() {
        let block = Block {
            kind: "paragraph".to_owned(),
            attrs: BTreeMap::from([("text".to_owned(), "<b>{{ csrf_token }}{% raw %}".to_owned())]),
            children: Vec::new(),
        };
        let source = compile("page", &[block], false);

        assert!(
            source.contains("<p>&lt;b&gt;&#123;&#123; csrf_token }}&#123;% raw %}</p>"),
            "{source}"
        );

        let styles = Styles {
            accent: "red;}body{display:none".to_owned(),
            width: "900px".to_owned(),
            ..Styles::default()
        };

        assert_eq!(styles.css(), ".wrap{max-width:900px}");
    }

    #[test]
    fn default_layouts_are_valid_templates() {
        for (name, blocks) in defaults() {
            let source = compile(&name, &blocks, true);
            assert!(
                minijinja::Environment::new().add_template("t", &source).is_ok(),
                "{name}: {source}"
            );
        }
    }
}
