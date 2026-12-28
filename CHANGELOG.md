# Changelog

## v0.3.0 (2026-12-28)

- Language choice in Settings lists 33 languages, from Français and Deutsch to Tiếng Việt and 简体中文.
  Only Tiếng Việt has translated admin and theme text; the others keep English text and set `<html lang>`.

## v0.2.1 (2026-12-28)

- Every page names its `og:image`: the page's image, else the site's default image in SEO settings,
  else WordR's own image at `/wordr-og.png`. Pages without a picture had no `og:image` before.

## v0.2.0 (2026-12-28)

- Theme layouts: one column, two columns with the sidebar on the left or on the right, or three columns,
  chosen in Customize. Every bundled theme and the built-in default theme have it, and the three-column
  layout uses a second sidebar area.
- Font choice in the bundled themes includes eight Google fonts, loaded only when one is chosen.
- New sites name their menus Main menu and Footer menu.
- Accounts-free connectors, admin URL tokens, and starter pages kept as drafts until published.

## v0.1.0 (2026-12-24)

First release of WordR, a WordPress-style CMS on Laravel for Rust.

- Posts, pages, categories, tags, comments, media, menus, widgets, revisions, custom fields and scheduling.
- Block editor, site editor, theme customizer and admin colors.
- Themes (MiniJinja) and plugins (Rhai), with `wordr create-theme` and `wordr create-plugin`.
  Bundled: blog, business and saas themes; reading-time, shortcode-kit and testimonials plugins.
- REST API, XML-RPC, multisite.
- SEO with a content check, security settings, cookie-less analytics.
- Header and footer scripts (GA4), crawler blocking.
- Admin and theme text in English or Vietnamese.
- SQLite, PostgreSQL and MariaDB.

Not tested: MySQL, sending mail through a real SMTP server, self-update from a real update server,
running behind a reverse proxy.
