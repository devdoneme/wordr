//! Colours of the admin screens: a named scheme, or two colours of one's own.

use serde::Serialize;

use super::options;

#[derive(Serialize)]
pub struct Scheme {
    pub slug: &'static str,
    pub name: &'static str,
    /// Sidebar background.
    pub side: &'static str,
    /// Buttons, links and the current menu entry.
    pub accent: &'static str,
}

const fn scheme(slug: &'static str, name: &'static str, side: &'static str, accent: &'static str) -> Scheme {
    Scheme {
        slug,
        name,
        side,
        accent,
    }
}

/// The first one is the default.
pub const SCHEMES: [Scheme; 9] = [
    scheme("default", "Default", "#1d2327", "#2271b1"),
    scheme("light", "Light", "#e5e5e5", "#0073aa"),
    scheme("modern", "Modern", "#1e1e1e", "#3858e9"),
    scheme("blue", "Blue", "#52accc", "#096484"),
    scheme("coffee", "Coffee", "#46403c", "#916745"),
    scheme("ectoplasm", "Ectoplasm", "#413256", "#6c7e22"),
    scheme("midnight", "Midnight", "#25282b", "#c43d33"),
    scheme("ocean", "Ocean", "#3f5358", "#4f7d6b"),
    scheme("sunrise", "Sunrise", "#b43c38", "#b35a14"),
];

pub const CUSTOM: &str = "custom";

fn channels(color: &str) -> Option<[u8; 3]> {
    let hex = color
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))?;
    let part = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();

    Some([part(0)?, part(2)?, part(4)?])
}

/// Whether dark text reads better than white on this colour.
fn is_light(color: &str) -> bool {
    channels(color).is_some_and(|[r, g, b]| u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 150_000)
}

/// The chosen scheme's slug and its sidebar and accent colours.
pub async fn current() -> laravel::Result<(String, String, String)> {
    let slug = options::get_or("admin_color", SCHEMES[0].slug).await?;
    let fallback = SCHEMES.iter().find(|scheme| scheme.slug == slug).unwrap_or(&SCHEMES[0]);

    if slug != CUSTOM {
        return Ok((
            fallback.slug.to_owned(),
            fallback.side.to_owned(),
            fallback.accent.to_owned(),
        ));
    }

    let own = async |name: &str, fallback: &str| -> laravel::Result<String> {
        let value = options::get_or(name, fallback).await?;

        // It goes into a style sheet, so nothing but a colour is accepted.
        Ok(if channels(&value).is_some() {
            value
        } else {
            fallback.to_owned()
        })
    };

    Ok((
        slug,
        own("admin_color_side", fallback.side).await?,
        own("admin_color_accent", fallback.accent).await?,
    ))
}

pub async fn set(slug: &str, side: &str, accent: &str) -> laravel::Result<()> {
    if slug == CUSTOM {
        if channels(side).is_none() || channels(accent).is_none() {
            return Ok(());
        }
        options::set("admin_color_side", side).await?;
        options::set("admin_color_accent", accent).await?;
    } else if !SCHEMES.iter().any(|scheme| scheme.slug == slug) {
        return Ok(());
    }

    options::set("admin_color", slug).await
}

/// Overrides for the variables in `admin.css`. Empty for the default.
pub async fn css() -> laravel::Result<String> {
    let (slug, side, accent) = current().await?;

    Ok(if slug == SCHEMES[0].slug {
        String::new()
    } else {
        variables(&side, &accent)
    })
}

fn variables(side: &str, accent: &str) -> String {
    let (side_text, side_hover, side_link) = if is_light(side) {
        ("#1d2327", "color-mix(in srgb, var(--side) 90%, black)", "#1d2327")
    } else {
        ("#f0f0f1", "color-mix(in srgb, var(--side) 85%, black)", "#fff")
    };
    let on_accent = if is_light(accent) { "#1d2327" } else { "#fff" };

    format!(
        ":root {{ --side: {side}; --side-text: {side_text}; --side-hover: {side_hover}; --side-link: {side_link}; \
         --accent: {accent}; --on-accent: {on_accent}; --accent-dark: color-mix(in srgb, {accent} 80%, black); \
         --accent-soft: color-mix(in srgb, {accent} 8%, white); }}"
    )
}

#[cfg(test)]
mod tests {
    use super::{channels, variables};

    #[test]
    fn only_colours_pass_and_text_stays_readable() {
        assert!(channels("#2271b1").is_some());
        assert!(channels("red").is_none() && channels("#12345}").is_none() && channels("#éééééé").is_none());
        assert!(variables("#e5e5e5", "#ffee00").contains("--side-text: #1d2327"));
        assert!(variables("#e5e5e5", "#ffee00").contains("--on-accent: #1d2327"));
    }
}
