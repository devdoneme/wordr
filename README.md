# WordR

A port of the WordPress core to Rust, built on [Laravel for Rust](https://laravel.com/rust) (beta, `laravel-rust` 0.5).
Its database is laid out like WordPress's, and anyone can write themes and plugins without compiling anything.

This is a port of the core publishing features, **not all of WordPress**. PHP themes and plugins do not run.

## Start

Needs Rust 1.99+. SQLite is the default database.

```sh
cp .env.example .env && cargo run -- key:generate   # fresh clone only; .env already exists here
cargo run -- migrate
cargo run -- wordr-install --title "My Site" --url http://127.0.0.1:8000
                              # prints the admin password
cargo run                     # http://127.0.0.1:8000  (admin: /wordr-admin)
```

To get the `wordr` command: `cargo install --path .`, `create-theme` and `create-plugin` work in any folder
(they write to `./wordr-content/`); the other commands need this project's `.env`, so run them from here.

## SEO, security and analytics

- **SEO**: each entry has a focus keyword, SEO title, description and "hide from search engines", and a
  score that updates while you type. The SEO screen lists everything that could be better. Pages carry
  description, canonical, Open Graph and article data; `/sitemap.xml` and `/robots.txt` are generated.
- **Security**: lockout after wrong passwords, shortest password, XML-RPC switch, hidden usernames, no code
  changes from the web, HSTS, and a health check.
- **Analytics**: views and visitors counted on the server, without cookies or stored addresses. Signed-in
  people, bots and Do Not Track are left out. Kept for a year.

- **Language** (Settings): English or Vietnamese for the admin and the theme's own text; add words in
  `resources/lang/vi.json`. Post content, the block editor's buttons and plugin screens are not translated.
- **Scripts**: a GA4 measurement ID, and code for the head, the start and the end of the body.
- **Crawlers** (under Security): block AI training bots or any user agent, in robots.txt and with 403.

An existing installation needs `wordr migrate` once, for the analytics table.

## Customize the theme

**Customize** in the admin changes the active theme with a live preview: colors, font, width, the home page
text of the bundled themes, and additional CSS for any theme. A theme offers its own options in
`theme.toml`; templates read them as `custom.<id>`, and `var` sets a CSS variable:

```toml
[[settings]]
id = "accent"
label = "Accent color"
type = "color"          # color, text, textarea or select
default = "#2271b1"
var = "--accent"
```

## Admin colors

**Settings → Admin colors** offers nine schemes, or your own sidebar and accent colors. Text turns dark or
white to stay readable. The choice applies to everyone on that site; the sign-in page keeps the default.

## Bundled themes and plugins

| Theme | For |
|---|---|
| `blog` | personal writing, serif, one column |
| `business` | company site with a hero, services and news |
| `saas` | dark product landing page with features and pricing |

| Plugin | Adds |
|---|---|
| `reading-time` | reading time above each post |
| `shortcode-kit` | `[button]`, `[callout]`, `[faq]` |
| `testimonials` | a post type, `[testimonial]`, a widget and a REST route |

Activate them in the admin, or with `wordr theme-activate saas` and `wordr plugin-activate testimonials`.
The text of the business and SaaS home pages, prices included, is sample text in their `front-page.html`.

## Admin address

The admin is at `/wordr-admin`. To move it, use **Settings → Admin address**, run `wordr admin-path quan-tri`,
or set `WORDR_ADMIN_PATH` (a saved setting comes first). The old address then answers 404, and each site of a
network has its own. `wordr admin-path` prints the current one; `wordr admin-path wordr-admin` puts it back.
The sign-in page stays at `/wordr-login`, and signing in leads to the admin, so this hides the screens from
casual scans but does not replace strong passwords.

## Commands

| Command | |
|---|---|
| `wordr create-theme "My Theme" [--parent default]` | new theme in `wordr-content/themes/` |
| `wordr create-plugin "My Plugin"` | new plugin in `wordr-content/plugins/` |
| `wordr theme-activate <slug>` | |
| `wordr plugin-activate <slug>` / `plugin-deactivate <slug>` | |
| `wordr plugin-install <zip>` / `theme-install <zip>` | install a package |
| `wordr plugin-update <slug>` / `theme-update <slug>` | update from its Update URI |
| `wordr plugin-delete <slug>` / `theme-delete <slug>` | only when inactive |
| `wordr cron` | run due work now |
| `wordr plugin-activate <slug> --network` | on every site |
| `wordr self-update` | replace the program with your newer release (`WORDR_UPDATE_URL`) |
| `wordr multisite-init <host>` / `site-create <host>` | network of sites |
| `wordr wordr-install` | admin account, starter content: About, Contact, FAQ, Privacy Policy, Terms of Service, in the header and footer menus |
| `wordr user-app-password <login>` | password for the REST API |
| `wordr serve --port 8000` | start the server |

## Writing a plugin

`wordr-content/plugins/<slug>/plugin.rhai`, in the [Rhai](https://rhai.rs/book) language. Edits apply on the next page load.

```rust
// Plugin Name: Reading Time
add_filter("the_content", |content| {
    let minutes = strip_tags(content).split(" ").len / 200 + 1;
    `<p>${minutes} min read</p>` + content
});
add_shortcode("year", |attrs| current_time().sub_string(0, 4));
add_action("wordr_head", || `<meta name="generator" content="WordR">`);
register_rest_route("GET", "reading/v1/ping", |request| #{ ok: true });
```

| API | |
|---|---|
| `add_filter(name, fn, priority = 10)` | `the_title`, `the_content`, `the_excerpt`, `comment_text` |
| `add_action(name, fn, priority = 10)` | `init`, `wordr_head`, `wordr_footer`, `sidebar`, `save_post`, `comment_post` |
| `add_shortcode(tag, fn)` | `fn(attrs)` or `fn(attrs, content)` |
| `register_rest_route(method, path, fn)` | served under `/wordr-json/`, **public** |
| `get_option`, `update_option` | writes only to names starting `plugin_` |
| `current_post()`, `get_meta(key)` | the entry being rendered and its custom fields |
| `register_post_type(name, #{ label, public, has_archive, show_in_rest })` | custom post type |
| `register_taxonomy(name, type_or_types, #{ label, hierarchical })` | custom taxonomy |
| `register_widget(id, label, fn)` | `fn(content)` returns HTML |
| `schedule_event(action, seconds)` | runs the `add_action` of that name, at least 60 s apart |
| `wordr_mail(to, subject, body)` | at most 10 per request |
| `esc_html`, `esc_attr`, `strip_tags`, `sanitize_title`, `current_time` | |

Scripts cannot read files or use the network, and runaway loops are stopped. Their HTML output is
**not** escaped or filtered, and REST routes have no authentication: only activate plugins you trust.

## Writing a theme

`wordr-content/themes/<slug>/` holds [Jinja templates](https://docs.rs/minijinja), `style.css`, `theme.toml`
and optional `functions.rhai` (same API as plugins). Missing templates come from the parent theme,
then the built-in one.

| Page | Templates, first match wins |
|---|---|
| Home | `front-page.html`, `home.html`, `index.html` |
| Post | `single-<slug>.html`, `single-<id>.html`, `single.html`, `singular.html` |
| Page | `page-<slug>.html`, `page-<id>.html`, `page.html`, `singular.html` |
| Category / tag | `category-<slug>.html`, `category.html`, `archive.html` |
| Custom type | `single-<type>-<slug>.html`, `single-<type>.html`, `single.html`; `archive-<type>.html` |
| Custom taxonomy | `taxonomy-<name>.html`, `archive.html` |
| Author, search, missing | `author.html` / `search.html`, `archive.html` / `404.html` |

Variables: `site`, `posts`, `post`, `comments`, `menu`, `categories`, `pagination`, `theme_url`,
`wordr_head`, `wordr_footer`, `csrf_token`, `user`, `menus` (`primary`, `footer`; items have `children`),
`widgets` (`sidebar-1`, `footer-1`), and on a `post`: `meta`, `thumbnail`, `terms`. Functions: `do_action`, `apply_filters`, `do_shortcode`.

## Editing and site features

- **Block editor**: text, list, quote, pullquote, code, preformatted, verse, table, image, gallery, video,
  audio, file, embed, buttons, group, columns, details, spacer, separator, more, page break, shortcode and
  HTML, stored as WordPress block markup. Anything else, or a block with settings the editor does not know,
  is kept unchanged and edited as text. Test it with `node tests/editor.js`.
- **Site editor**: `/wordr-admin/site-editor` builds a theme's header, footer, index, single, page and 404
  templates from blocks, with a live preview, click to select, drag and drop, and global colours, width and
  font. Drop onto a container block to move inside it; hold Shift to drop before it. It is for the network
  owner. Saving a template replaces its `.html` file; a hand-written one is kept as `.html.bak`. The blocks
  are WordR's own, not Gutenberg's theme blocks, and the built-in theme must be copied first (the screen
  has a button for that).
- **Theme editor**: the network owner can edit a theme's `.html`, `.css` and `.toml` files in the admin.
- **Posts**: revisions, scheduling, featured image, custom fields, passwords.
- **Embeds**: a link on its own line from YouTube, Vimeo, Dailymotion, Flickr, SoundCloud, Spotify, TikTok,
  Reddit, X, TED, Mixcloud, Scribd, Speaker Deck, SlideShare, Kickstarter, WordPress.tv, VideoPress, Tumblr,
  Issuu, Crowdsignal, Imgur or Pocket Casts. Provider markup is shown in a sandboxed frame. This site is an
  oEmbed provider at `/wordr-json/oembed/1.0/embed`.
- **Media**: thumbnails, title and alternative text, rotate, delete.
- **Menus and widgets**: `/wordr-admin/menus` and `/wordr-admin/widgets`.
- **Email** (password reset, comment moderation): set the `MAIL_*` variables; the default only logs.
- **Cron**: page views trigger it. For a quiet site add a crontab line running `wordr schedule:run` each minute.
- **XML-RPC**: `/xmlrpc.php` with the `wordr`, `metaWeblog`, `blogger` and `mt` methods, using an application
  password only. Pingback is deliberately absent: it lets strangers make a site send requests.

### Installing and updating packages

Upload a zip holding one theme or plugin folder, in the admin or with the commands above. Only the network
owner can do this. **A package runs with the same trust as your own plugins.** For updates, a plugin adds
`// Update URI: https://...` (a theme: `update_uri` in `theme.toml`) returning
`{"version": "1.1", "package": "https://.../x.zip", "sha256": "..."}`. Automatic updates are opt-in per package.

### Multisite

A site has its own host name, or lives in a sub-directory of one (`example.com/shop`).

```sh
wordr multisite-init example.com        # then set WORDR_MULTISITE=true
wordr site-create blog.example.com --title Blog
wordr site-create example.com --path shop --title Shop
```

Themes and plugin files are shared; each site activates its own, and `/wordr-admin/network` adds, renames and
deletes sites and activates plugins everywhere. Super admins are those listed by an imported WordPress
network, otherwise the administrators of the main site.

In a sub-directory site, root-relative links in pages (`/about`, `/wordr-content/...`) are moved into the
folder, so a link to the main site from such a page must be a full address.

## Moving from WordPress

WordR no longer reads a WordPress database as it is. Its tables are named `wordr_*`, and so are meta keys
and internal post types, its classes are `wordr-block-*` and its password hashes use its own key, so
accounts made by WordPress cannot sign in. Moving a site needs a conversion step, which does not exist yet.

## Databases

SQLite (default), MySQL, MariaDB and PostgreSQL. Set the connection and address, then run
`wordr migrate` and `wordr wordr-install`:

```ini
DB_CONNECTION=postgres         # sqlite, mysql, mariadb or postgres
DATABASE_URL=postgres://user:password@127.0.0.1:5432/wordr
```

The tests run on a server too, one at a time, rebuilding its tables, so give them an empty database:
`WORDR_TEST_DATABASE_URL=postgres://... cargo test -- --test-threads=1`. MySQL itself has not been tested.

## REST API

`/wordr-json` follows WordPress's paths, parameters and field names: content (`posts`, `pages`, custom types,
`blocks`, `navigation`) with revisions and autosaves, `media`, terms and `menus`, `menu-items`,
`menu-locations`, `comments`, `users` and application passwords, `settings`, `search`, `types`, `statuses`,
`taxonomies`, `themes`, `plugins`, `templates`, `template-parts`, `global-styles`, `font-families`,
`sidebars`, `widgets`, `widget-types`, `block-types`, `icons`. `pattern-directory`, `block-directory` fetch from
wordpress.org, and `font-collections` from Fontsource. Writing needs `Authorization: Basic` with an application password from
`wordr user-app-password` or the API (WordPress's own application passwords do not carry over).

Measured against WordPress 7.2 on the same seeded content, before WordR renamed its `wordr` names (so post types,
capabilities and class names now differ): all 110 `wordr/v2` routes and their methods exist, 449
query-parameter cases on posts, pages, terms, comments, users, search, media, menus, menu items, blocks and
navigation gave the same results, and 260 of 264 sampled values were equal. That is a sample: it tries a
few values per parameter, and does not compare writes, errors beyond the status code, or plugin, theme,
template and widget values. Known differences:

- Media has no attachment pages: `link` is the file, `description` has no generated image markup, and
  `media_details` has no EXIF `image_meta`.
- Gutenberg's server-side blocks (such as page list) are not rendered; their markup is returned as stored.
- WordR keeps the original state on a post's first edit, so it can list one more revision than WordPress.
- `templates` hold MiniJinja source, not block markup. `block-types` lists the editor's blocks without
  attribute schemas; `block-renderer` renders only the blocks that map to widgets.
- `icons` is WordR's own small set. `view-config`, `entity-fields` and `entity-actions` describe WordR's
  content, not Gutenberg's screens. `block-directory` searches wordpress.org, but its plugins are PHP and
  cannot be installed.
- A widget's id is its position (`sidebar-1_0`), so it changes when widgets above it are removed.
- Plugins and themes cannot be installed from wordpress.org.

## Not ported

- WordPress **PHP themes and plugins**: WordR runs no PHP. Themes and plugins must be written for WordR.
- Pingbacks and trackbacks.
- Gutenberg's theme blocks and block themes; the site editor uses WordR's own blocks.
- Byte-for-byte REST API compatibility with WordPress.

## License

Copyright (c) 2026 devdone (`devdoneme@gmail.com`). All Rights Reserved.

This software is licensed for **use only**. Selling, reselling, commercial exploitation, or redistribution in any form is strictly prohibited without prior written permission. See [LICENSE.md](LICENSE.md) for full terms.

