//! The languages of the admin and of themes. Only the fixed text of templates
//! is translated, before they are rendered, so what people write never is.
//! English is the source; `resources/lang/vi.json` maps it to Vietnamese.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::options;

/// Language codes and their names in the language itself, as shown in Settings.
/// Only `vi` has a translation file; the others keep English admin text.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("en_US", "English"),
    ("vi", "Tiếng Việt"),
    ("bg_BG", "Български"),
    ("bn_BD", "বাংলা"),
    ("cs_CZ", "Čeština"),
    ("da_DK", "Dansk"),
    ("de_DE", "Deutsch"),
    ("el", "Ελληνικά"),
    ("es_ES", "Español"),
    ("fi", "Suomi"),
    ("fil", "Filipino"),
    ("fr_FR", "Français"),
    ("hi_IN", "हिन्दी"),
    ("hr", "Hrvatski"),
    ("hu_HU", "Magyar"),
    ("id_ID", "Bahasa Indonesia"),
    ("it_IT", "Italiano"),
    ("ja", "日本語"),
    ("km", "ភាសាខ្មែរ"),
    ("ko_KR", "한국어"),
    ("ms_MY", "Bahasa Melayu"),
    ("my_MM", "မြန်မာဘာသာ"),
    ("nb_NO", "Norsk bokmål"),
    ("nl_NL", "Nederlands"),
    ("pl_PL", "Polski"),
    ("pt_BR", "Português do Brasil"),
    ("pt_PT", "Português"),
    ("ro_RO", "Română"),
    ("ru_RU", "Русский"),
    ("sk_SK", "Slovenčina"),
    ("sv_SE", "Svenska"),
    ("th", "ไทย"),
    ("tr_TR", "Türkçe"),
    ("uk", "Українська"),
    ("zh_CN", "简体中文"),
    ("zh_TW", "繁體中文"),
];

static VI: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../resources/lang/vi.json")).expect("resources/lang/vi.json")
});

/// The site's language, `en_US` when unset or unknown.
pub async fn current() -> laravel::Result<&'static str> {
    let chosen = options::get_or("WORDRLANG", "en_US").await?;

    Ok(LANGUAGES
        .iter()
        .map(|(code, _)| *code)
        .find(|code| *code == chosen)
        .unwrap_or("en_US"))
}

/// For `<html lang>`.
pub fn html_lang(language: &str) -> &str {
    language.split('_').next().unwrap_or("en")
}

/// `text` in `language`, or unchanged when there is no translation.
pub fn text<'a>(language: &str, text: &'a str) -> &'a str {
    match language {
        "vi" => VI.get(text).map_or(text, String::as_str),
        _ => text,
    }
}

/// A template with its fixed text translated.
pub fn template(language: &str, source: &str) -> String {
    if language == "en_US" {
        return source.to_owned();
    }

    map(source, &mut |segment| text(language, segment).to_owned())
}

/// Calls `f` for each piece of fixed text: between tags, in `placeholder`,
/// `title` and `aria-label`, and quoted inside `{{ }}`.
fn map(source: &str, f: &mut dyn FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;

    while !rest.is_empty() {
        let taken = if let Some(end) = jinja(rest) {
            let block = &rest[..end];
            out.push_str(&if block.starts_with("{{") {
                quoted(block, f)
            } else {
                block.to_owned()
            });
            end
        } else if let Some(end) = raw_element(rest) {
            out.push_str(&rest[..end]);
            end
        } else if starts_tag(rest) {
            let end = tag_end(rest);
            out.push_str(&attributes(&rest[..end], f));
            end
        } else {
            let end = rest
                .char_indices()
                .skip(1)
                .find(|(at, _)| jinja(&rest[*at..]).is_some() || starts_tag(&rest[*at..]))
                .map_or(rest.len(), |(at, _)| at);
            out.push_str(&trimmed(&rest[..end], f));
            end
        };
        rest = &rest[taken..];
    }

    out
}

/// Translates the words and keeps the space around them.
fn trimmed(text: &str, f: &mut dyn FnMut(&str) -> String) -> String {
    let words = text.trim();

    if !words.chars().any(char::is_alphabetic) {
        return text.to_owned();
    }

    let start = text.len() - text.trim_start().len();

    format!("{}{}{}", &text[..start], f(words), &text[start + words.len()..])
}

/// The length of the Jinja block `rest` starts with.
fn jinja(rest: &str) -> Option<usize> {
    let close = match rest.get(..2)? {
        "{{" => "}}",
        "{%" => "%}",
        "{#" => "#}",
        _ => return None,
    };

    Some(rest.find(close).map_or(rest.len(), |at| at + 2))
}

/// The length of a `<script>` or `<style>` element, which is left alone.
fn raw_element(rest: &str) -> Option<usize> {
    let close = ["script", "style"]
        .into_iter()
        .find(|name| rest.strip_prefix('<').is_some_and(|after| after.starts_with(name)))
        .map(|name| format!("</{name}>"))?;

    Some(rest.find(&close).map_or(rest.len(), |at| at + close.len()))
}

fn starts_tag(rest: &str) -> bool {
    rest.strip_prefix('<')
        .is_some_and(|after| after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!'))
}

fn tag_end(tag: &str) -> usize {
    let mut at = 1;
    let mut quote = None;

    while at < tag.len() {
        if let Some(end) = jinja(&tag[at..]) {
            at += end;
            continue;
        }
        let c = tag[at..].chars().next().unwrap_or('>');
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return at + 1,
            _ => {}
        }
        at += c.len_utf8();
    }

    tag.len()
}

fn attributes(tag: &str, f: &mut dyn FnMut(&str) -> String) -> String {
    let mut out = tag.to_owned();

    for name in [" placeholder=\"", " title=\"", " aria-label=\""] {
        if let Some(start) = out.find(name).map(|at| at + name.len())
            && let Some(length) = out[start..].find('"')
            && !out[start..start + length].contains('{')
        {
            let translated = f(&out[start..start + length]);
            out.replace_range(start..start + length, &translated);
        }
    }

    out
}

/// Translates `"…"` strings inside an output block.
fn quoted(block: &str, f: &mut dyn FnMut(&str) -> String) -> String {
    block
        .split('"')
        .enumerate()
        .map(|(i, part)| if i % 2 == 1 { f(part) } else { part.to_owned() })
        .collect::<Vec<_>>()
        .join("\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fixed_text_is_offered_for_translation() {
        let source = "<a href=\"/x\" title=\"Hint\">{% if a > 1 %}  Posts {% endif %}{{ post.title }}{{ \"Users\" if b else c }}</a><script>Posts()</script>";
        let marked = map(source, &mut |text| format!("[{text}]"));

        assert_eq!(
            marked,
            "<a href=\"/x\" title=\"[Hint]\">{% if a > 1 %}  [Posts] {% endif %}{{ post.title }}{{ \"[Users]\" if b else c }}</a><script>Posts()</script>"
        );
    }
}
