//! Code added to every public page: a GA4 id, and free snippets for the head,
//! the start of the body and the end of it.

use super::options;

pub const GA4: &str = "script_ga4";
pub const HEAD: &str = "script_head";
pub const BODY: &str = "script_body";
pub const FOOTER: &str = "script_footer";

/// `G-` and then letters and digits, so it is safe inside the snippet.
pub fn is_ga4_id(id: &str) -> bool {
    id.strip_prefix("G-").is_some_and(|rest| {
        (4..=20).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    })
}

fn ga4(id: &str) -> String {
    if !is_ga4_id(id) {
        return String::new();
    }

    format!(
        "<script async src=\"https://www.googletagmanager.com/gtag/js?id={id}\"></script>\n\
         <script>window.dataLayer=window.dataLayer||[];function gtag(){{dataLayer.push(arguments);}}gtag('js',new Date());gtag('config','{id}');</script>\n"
    )
}

pub struct Scripts {
    pub head: String,
    pub body: String,
    pub footer: String,
}

pub async fn load() -> laravel::Result<Scripts> {
    Ok(Scripts {
        head: ga4(&options::get_or(GA4, "").await?) + options::get_or(HEAD, "").await?.as_str(),
        body: options::get_or(BODY, "").await?,
        footer: options::get_or(FOOTER, "").await?,
    })
}

/// Puts `code` right after the opening `<body>` tag.
pub fn after_body_tag(html: &mut String, code: &str) {
    if code.is_empty() {
        return;
    }
    if let Some(end) = html
        .find("<body")
        .and_then(|start| html[start..].find('>').map(|end| start + end + 1))
    {
        html.insert_str(end, code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_ids_become_a_snippet() {
        assert!(ga4("G-ABC123XYZ").contains("gtag('config','G-ABC123XYZ')"));
        assert!(ga4("G-1');alert(1)//").is_empty() && ga4("UA-1").is_empty());

        let mut html = "<html><body class=\"a\">x</body>".to_owned();
        after_body_tag(&mut html, "<i>");
        assert_eq!(html, "<html><body class=\"a\"><i>x</body>");
    }
}
