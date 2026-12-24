# Changelog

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
