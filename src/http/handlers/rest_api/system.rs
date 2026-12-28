//! Discovery, types, statuses, taxonomies, settings, search, themes, plugins,
//! templates, styles, widgets and block metadata.

use base64::Engine as _;
use laravel::http::UploadedFile;
use serde_json::{Map, Value, json};

use super::posts::{base_of, kind};
use super::{Answer, Api, Fail, Out, editor_data, extras, forbidden, invalid, no_route, not_found, refine};
use crate::plugins;
use crate::themes::{self, Theme};
use crate::wordr::packages::{self, Kind};
use crate::wordr::types::{PostType, Taxonomy};
use crate::wordr::widgets::{self, Widget};
use crate::wordr::{analytics, customize};
use crate::wordr::{content_dir, format, layout, network, options, posts, site, terms, time, users};

macro_rules! check {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(fail) => return Ok(Err(fail)),
        }
    };
}

/// Every route, with its methods, as `/wordr-json` lists them.
const ROUTES: &[(&str, &str)] = &[
    ("/", "GET"),
    ("/oembed/1.0/embed", "GET"),
    ("/wordr/v2", "GET"),
    ("/wordr/v2/posts", "GET,POST"),
    ("/wordr/v2/posts/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/posts/(?P<parent>[\\d]+)/revisions", "GET"),
    (
        "/wordr/v2/posts/(?P<parent>[\\d]+)/revisions/(?P<id>[\\d]+)",
        "DELETE,GET",
    ),
    ("/wordr/v2/posts/(?P<id>[\\d]+)/autosaves", "GET,POST"),
    ("/wordr/v2/posts/(?P<parent>[\\d]+)/autosaves/(?P<id>[\\d]+)", "GET"),
    ("/wordr/v2/pages", "GET,POST"),
    ("/wordr/v2/pages/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/pages/(?P<parent>[\\d]+)/revisions", "GET"),
    (
        "/wordr/v2/pages/(?P<parent>[\\d]+)/revisions/(?P<id>[\\d]+)",
        "DELETE,GET",
    ),
    ("/wordr/v2/pages/(?P<id>[\\d]+)/autosaves", "GET,POST"),
    ("/wordr/v2/pages/(?P<parent>[\\d]+)/autosaves/(?P<id>[\\d]+)", "GET"),
    ("/wordr/v2/media", "GET,POST"),
    ("/wordr/v2/media/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/media/(?P<id>[\\d]+)/post-process", "POST"),
    ("/wordr/v2/media/(?P<id>[\\d]+)/edit", "POST"),
    ("/wordr/v2/menu-items", "GET,POST"),
    ("/wordr/v2/menu-items/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/blocks", "GET,POST"),
    ("/wordr/v2/blocks/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/blocks/(?P<parent>[\\d]+)/revisions", "GET"),
    (
        "/wordr/v2/blocks/(?P<parent>[\\d]+)/revisions/(?P<id>[\\d]+)",
        "DELETE,GET",
    ),
    ("/wordr/v2/blocks/(?P<id>[\\d]+)/autosaves", "GET,POST"),
    ("/wordr/v2/blocks/(?P<parent>[\\d]+)/autosaves/(?P<id>[\\d]+)", "GET"),
    ("/wordr/v2/navigation", "GET,POST"),
    ("/wordr/v2/navigation/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/navigation/(?P<parent>[\\d]+)/revisions", "GET"),
    (
        "/wordr/v2/navigation/(?P<parent>[\\d]+)/revisions/(?P<id>[\\d]+)",
        "DELETE,GET",
    ),
    ("/wordr/v2/navigation/(?P<id>[\\d]+)/autosaves", "GET,POST"),
    (
        "/wordr/v2/navigation/(?P<parent>[\\d]+)/autosaves/(?P<id>[\\d]+)",
        "GET",
    ),
    ("/wordr/v2/templates", "GET,POST"),
    ("/wordr/v2/templates/lookup", "GET"),
    ("/wordr/v2/templates/(?P<id>[\\/\\w%-]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/template-parts", "GET,POST"),
    ("/wordr/v2/template-parts/lookup", "GET"),
    (
        "/wordr/v2/template-parts/(?P<id>[\\/\\w%-]+)",
        "DELETE,GET,PATCH,POST,PUT",
    ),
    ("/wordr/v2/global-styles/themes/(?P<stylesheet>[\\w-]+)", "GET"),
    ("/wordr/v2/global-styles/(?P<id>[\\w-]+)", "GET,PATCH,POST,PUT"),
    ("/wordr/v2/font-families", "GET,POST"),
    ("/wordr/v2/font-families/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/types", "GET"),
    ("/wordr/v2/types/(?P<type>[\\w-]+)", "GET"),
    ("/wordr/v2/statuses", "GET"),
    ("/wordr/v2/statuses/(?P<status>[\\w-]+)", "GET"),
    ("/wordr/v2/taxonomies", "GET"),
    ("/wordr/v2/taxonomies/(?P<taxonomy>[\\w-]+)", "GET"),
    ("/wordr/v2/categories", "GET,POST"),
    ("/wordr/v2/categories/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/tags", "GET,POST"),
    ("/wordr/v2/tags/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/menus", "GET,POST"),
    ("/wordr/v2/menus/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/wordr_pattern_category", "GET,POST"),
    (
        "/wordr/v2/wordr_pattern_category/(?P<id>[\\d]+)",
        "DELETE,GET,PATCH,POST,PUT",
    ),
    ("/wordr/v2/users", "GET,POST"),
    ("/wordr/v2/users/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/users/me", "DELETE,GET,PATCH,POST,PUT"),
    (
        "/wordr/v2/users/(?P<user_id>(?:[\\d]+|me))/application-passwords",
        "DELETE,GET,POST",
    ),
    (
        "/wordr/v2/users/(?P<user_id>(?:[\\d]+|me))/application-passwords/introspect",
        "GET",
    ),
    (
        "/wordr/v2/users/(?P<user_id>(?:[\\d]+|me))/application-passwords/(?P<uuid>[\\w\\-]+)",
        "DELETE,GET,PATCH,POST,PUT",
    ),
    ("/wordr/v2/comments", "GET,POST"),
    ("/wordr/v2/comments/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/search", "GET"),
    ("/wordr/v2/block-renderer/(?P<name>[a-z0-9-]+/[a-z0-9-]+)", "GET,POST"),
    ("/wordr/v2/block-types", "GET"),
    ("/wordr/v2/block-types/(?P<namespace>[a-zA-Z0-9_-]+)", "GET"),
    (
        "/wordr/v2/block-types/(?P<namespace>[a-zA-Z0-9_-]+)/(?P<name>[a-zA-Z0-9_-]+)",
        "GET",
    ),
    ("/wordr/v2/settings", "GET,PATCH,POST,PUT"),
    ("/wordr/v2/admin-settings", "GET,PATCH,POST,PUT"),
    ("/wordr/v2/sites", "GET,POST"),
    ("/wordr/v2/sites/(?P<id>[\\d]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/analytics", "GET"),
    ("/wordr/v2/cron", "POST"),
    ("/wordr/v2/themes/(?P<stylesheet>[\\w-]+)/customize", "GET,PATCH,POST"),
    ("/wordr/v2/themes", "GET,POST"),
    ("/wordr/v2/themes/(?P<stylesheet>[\\w-]+)", "DELETE,GET,PATCH,POST"),
    ("/wordr/v2/themes/(?P<stylesheet>[\\w-]+)/update", "POST"),
    ("/wordr/v2/themes/(?P<stylesheet>[\\w-]+)/files", "GET"),
    (
        "/wordr/v2/themes/(?P<stylesheet>[\\w-]+)/files/(?P<file>[\\w.-]+)",
        "GET,PATCH,POST,PUT",
    ),
    ("/wordr/v2/plugins", "GET,POST"),
    (
        "/wordr/v2/plugins/(?P<plugin>[\\w-]+(?:\\/[\\w-]+)?)",
        "DELETE,GET,PATCH,POST,PUT",
    ),
    ("/wordr/v2/plugins/(?P<plugin>[\\w-]+(?:\\/[\\w-]+)?)/update", "POST"),
    ("/wordr/v2/sidebars", "GET"),
    ("/wordr/v2/sidebars/(?P<id>[\\w-]+)", "GET,PATCH,POST,PUT"),
    ("/wordr/v2/widget-types", "GET"),
    ("/wordr/v2/widget-types/(?P<id>[a-zA-Z0-9_-]+)", "GET"),
    ("/wordr/v2/widget-types/(?P<id>[a-zA-Z0-9_-]+)/encode", "POST"),
    ("/wordr/v2/widget-types/(?P<id>[a-zA-Z0-9_-]+)/render", "POST"),
    ("/wordr/v2/widgets", "GET,POST"),
    ("/wordr/v2/widgets/(?P<id>[\\w\\-]+)", "DELETE,GET,PATCH,POST,PUT"),
    ("/wordr/v2/block-patterns/patterns", "GET"),
    ("/wordr/v2/block-patterns/categories", "GET"),
    ("/wordr/v2/menu-locations", "GET"),
    ("/wordr/v2/icons", "GET"),
    ("/wordr/v2/icons/(?P<collection>[a-z0-9_-]+)", "GET"),
    ("/wordr/v2/icons/(?P<name>[a-z0-9_-]+/[a-z0-9_-]+)", "GET"),
    ("/wordr/v2/icon-collections", "GET"),
    ("/wordr/v2/icon-collections/(?P<slug>[a-z0-9_-]+)", "GET"),
    ("/wordr/v2/entity-fields", "GET"),
    ("/wordr/v2/entity-actions", "GET"),
    ("/wordr/v2/view-config", "GET"),
    ("/wordr/v2/block-directory/search", "GET"),
    ("/wordr/v2/menu-items/(?P<id>[\\d]+)/autosaves", "GET,POST"),
    (
        "/wordr/v2/menu-items/(?P<parent>[\\d]+)/autosaves/(?P<id>[\\d]+)",
        "GET",
    ),
    (
        "/wordr/v2/font-families/(?P<font_family_id>[\\d]+)/font-faces",
        "GET,POST",
    ),
    (
        "/wordr/v2/font-families/(?P<font_family_id>[\\d]+)/font-faces/upload",
        "POST",
    ),
    (
        "/wordr/v2/font-families/(?P<font_family_id>[\\d]+)/font-faces/(?P<id>[\\d]+)",
        "DELETE,GET",
    ),
    (
        "/wordr/v2/global-styles/themes/(?P<stylesheet>[\\w-]+)/variations",
        "GET",
    ),
    ("/wordr/v2/global-styles/(?P<parent>[\\w-]+)/revisions", "GET"),
    (
        "/wordr/v2/global-styles/(?P<parent>[\\w-]+)/revisions/(?P<id>[\\d]+)",
        "GET",
    ),
    ("/wordr/v2/pattern-directory/patterns", "GET"),
    ("/wordr/v2/font-collections", "GET"),
    ("/wordr/v2/font-collections/(?P<slug>[\\w-]+)", "GET"),
    ("/wordr/v2/templates/(?P<parent>[\\/\\w%-]+)/revisions", "GET"),
    (
        "/wordr/v2/templates/(?P<parent>[\\/\\w%-]+)/revisions/(?P<id>[\\d]+)",
        "DELETE,GET",
    ),
    ("/wordr/v2/templates/(?P<id>[\\/\\w%-]+)/autosaves", "GET,POST"),
    (
        "/wordr/v2/templates/(?P<parent>[\\/\\w%-]+)/autosaves/(?P<id>[\\d]+)",
        "GET",
    ),
    ("/wordr/v2/template-parts/(?P<parent>[\\/\\w%-]+)/revisions", "GET"),
    (
        "/wordr/v2/template-parts/(?P<parent>[\\/\\w%-]+)/revisions/(?P<id>[\\d]+)",
        "DELETE,GET",
    ),
    ("/wordr/v2/template-parts/(?P<id>[\\/\\w%-]+)/autosaves", "GET,POST"),
    (
        "/wordr/v2/template-parts/(?P<parent>[\\/\\w%-]+)/autosaves/(?P<id>[\\d]+)",
        "GET",
    ),
    ("/wordr/v2/menu-locations/(?P<location>[\\w-]+)", "GET"),
];

pub async fn index(api: &Api) -> laravel::Result<Value> {
    let routes: Map<String, Value> = ROUTES
        .iter()
        .map(|(path, methods)| {
            let methods: Vec<&str> = methods.split(',').collect();
            (
                (*path).to_owned(),
                json!({ "namespace": "wordr/v2", "methods": methods, "endpoints": [{ "methods": methods }] }),
            )
        })
        .collect();

    Ok(json!({
        "name": options::get_or("blogname", "").await?,
        "description": options::get_or("blogdescription", "").await?,
        "url": api.home,
        "home": api.home,
        "gmt_offset": options::get_or("gmt_offset", "0").await?,
        "timezone_string": options::get_or("timezone_string", "").await?,
        "namespaces": ["oembed/1.0", "wordr/v2"],
        "authentication": { "application-passwords": { "endpoints": {} } },
        "routes": routes,
    }))
}

/// This site as an oEmbed provider.
pub async fn oembed(api: &Api) -> Answer {
    let url = api.text("url").unwrap_or_default();
    let slug = url.strip_prefix(&api.home).unwrap_or(&url).trim_matches('/').to_owned();
    let post = posts::find_by_slug(&slug)
        .await?
        .filter(|post| post.is_public() && post.password.is_empty());
    let Some(post) = post else {
        return Ok(Err(not_found()));
    };
    let link = api.url(&post.url());

    Ok(Ok(Out::One(json!({
        "version": "1.0",
        "type": "rich",
        "provider_name": options::get_or("blogname", "").await?,
        "provider_url": api.home,
        "title": post.title,
        "author_name": post.author_name,
        "width": 600,
        "height": 200,
        "html": format!("<blockquote><a href=\"{}\">{}</a></blockquote>", format::escape(&link), format::escape(&post.title)),
    }))))
}

/// Types with their own storage that WordPress also lists.
const OTHER_TYPES: [(&str, &str, &str); 6] = [
    ("attachment", "Media", "media"),
    ("nav_menu_item", "Navigation Menu Items", "menu-items"),
    ("wordr_template", "Templates", "templates"),
    ("wordr_template_part", "Template Parts", "template-parts"),
    ("wordr_global_styles", "Global Styles", "global-styles"),
    (
        "wordr_font_face",
        "Font Faces",
        "font-families/(?P<font_family_id>[\\d]+)/font-faces",
    ),
];

fn all_types(api: &Api) -> Vec<PostType> {
    let mut found = api.registry.post_types.clone();
    found.extend(OTHER_TYPES.iter().map(|(name, label, _)| PostType {
        name: (*name).to_owned(),
        label: (*label).to_owned(),
        public: *name == "attachment",
        has_archive: false,
        show_in_rest: true,
    }));
    found.extend(super::posts::INTERNAL.iter().filter_map(|(base, _, _)| kind(api, base)));
    found
}

fn describe_type(api: &Api, post_type: &PostType) -> Value {
    let taxonomies: Vec<&str> = api
        .registry
        .taxonomies_for(&post_type.name)
        .iter()
        .map(|t| t.name.as_str())
        .collect();

    json!({
        "name": post_type.label,
        "slug": post_type.name,
        "description": "",
        "hierarchical": post_type.name == "page",
        "has_archive": post_type.has_archive,
        "icon": match post_type.name.as_str() {
            "post" => json!("dashicons-admin-post"),
            "page" => json!("dashicons-admin-page"),
            "attachment" => json!("dashicons-admin-media"),
            _ => Value::Null,
        },
        "rest_base": OTHER_TYPES.iter().find(|other| other.0 == post_type.name).map_or_else(|| base_of(&post_type.name), |other| other.2),
        "rest_namespace": "wordr/v2",
        "taxonomies": taxonomies,
        "template": [],
        "template_lock": false,
        "_links": api.links("types", &post_type.name),
    })
}

fn describe_taxonomy(api: &Api, taxonomy: &Taxonomy) -> Value {
    let base = match taxonomy.name.as_str() {
        "category" => "categories",
        "post_tag" => "tags",
        other => other,
    };

    json!({
        "name": taxonomy.label,
        "slug": taxonomy.name,
        "description": "",
        "hierarchical": taxonomy.hierarchical,
        "rest_base": base,
        "rest_namespace": "wordr/v2",
        "types": taxonomy.post_types,
        "_links": api.links("taxonomies", &taxonomy.name),
    })
}

/// Each status: slug, name, and whether visitors can query it.
const STATUSES: [(&str, &str, bool); 6] = [
    ("publish", "Published", true),
    ("future", "Scheduled", false),
    ("draft", "Draft", false),
    ("pending", "Pending", false),
    ("private", "Private", false),
    ("trash", "Trash", false),
];

fn describe_status(api: &Api, (slug, name, public): (&str, &str, bool)) -> Value {
    json!({ "name": name, "slug": slug, "public": public, "queryable": public, "date_floating": matches!(slug, "draft" | "pending"), "_links": api.links("statuses", slug) })
}

/// A collection keyed by slug, or one member of it.
fn keyed(items: Vec<(String, Value)>, name: Option<&str>) -> Result<Out, Fail> {
    match name {
        None => Ok(Out::One(Value::Object(items.into_iter().collect()))),
        Some(name) => items
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, v)| Out::One(v))
            .ok_or_else(not_found),
    }
}

/// REST name, option, default and whether it is a number.
const SETTINGS: [(&str, &str, &str, bool); 20] = [
    ("title", "blogname", "", false),
    ("description", "blogdescription", "", false),
    ("url", "siteurl", "", false),
    ("email", "admin_email", "", false),
    ("timezone", "timezone_string", "", false),
    ("date_format", "date_format", "F j, Y", false),
    ("time_format", "time_format", "g:i a", false),
    ("start_of_week", "start_of_week", "1", true),
    ("language", "WORDRLANG", "en_US", false),
    ("use_smilies", "use_smilies", "1", true),
    ("default_category", "default_category", "1", true),
    ("default_post_format", "default_post_format", "0", false),
    ("posts_per_page", "posts_per_page", "10", true),
    ("show_on_front", "show_on_front", "posts", false),
    ("page_on_front", "page_on_front", "0", true),
    ("page_for_posts", "page_for_posts", "0", true),
    ("page_for_privacy_policy", "wordr_page_for_privacy_policy", "0", true),
    ("default_ping_status", "default_ping_status", "open", false),
    ("default_comment_status", "default_comment_status", "open", false),
    ("site_icon", "site_icon", "0", true),
];

async fn settings(api: &Api) -> Answer {
    check!(api.require("manage_options"));

    if !api.reading() {
        for (name, option, _, number) in SETTINGS {
            let Some(value) = api.text(name) else {
                continue;
            };
            // The address and account email decide who controls the site.
            if matches!(name, "url" | "email") {
                return Ok(Err(invalid("Change the address and email on the server.")));
            }
            if name == "timezone" && !value.is_empty() && laravel::time::tz::TimeZone::get(&value).is_err() {
                return Ok(Err(invalid("Unknown time zone.")));
            }
            if number && value.parse::<i64>().is_err() {
                return Ok(Err(invalid("That setting is a number.")));
            }
            options::set(option, &value).await?;
        }
    }

    let mut found = Map::new();

    for (name, option, default, number) in SETTINGS {
        let value = options::get_or(option, default).await?;
        let value = match name {
            "timezone" => json!(time::zone_name().await?),
            "use_smilies" => json!(value == "1"),
            _ if number => json!(value.parse::<i64>().unwrap_or(0)),
            _ => json!(value),
        };
        found.insert(name.to_owned(), value);
    }
    found.insert("site_logo".to_owned(), Value::Null);

    Ok(Ok(Out::One(Value::Object(found))))
}

async fn search(api: &Api) -> Answer {
    check!(api.one_of("type", &["post", "term", "post-format"]));
    check!(api.one_of("context", &["view", "embed"]));

    let wanted = api.list("subtype").unwrap_or_default();
    let include = api.ids("include");
    let exclude = api.ids("exclude").unwrap_or_default();
    let allowed = |id: i64| include.as_ref().is_none_or(|ids| ids.contains(&id)) && !exclude.contains(&id);
    let text = api.text("search").unwrap_or_default().to_lowercase();
    let mut found = Vec::new();

    if api.text("type").as_deref() == Some("term") {
        let mut all = Vec::new();
        for taxonomy in &api.registry.taxonomies {
            all.extend(
                terms::all(&taxonomy.name)
                    .await?
                    .into_iter()
                    .filter(|t| wanted.is_empty() || wanted.iter().any(|w| w == "any" || *w == t.taxonomy)),
            );
        }
        all.sort_by_key(|t| t.name.to_lowercase());

        for term in all
            .iter()
            .filter(|t| t.name.to_lowercase().contains(&text) && allowed(t.id))
        {
            found.push(json!({ "id": term.id, "title": term.name, "url": api.url(&term.url()), "type": "term", "subtype": term.taxonomy }));
        }
    } else {
        let mut matches = Vec::new();

        for post_type in api.registry.post_types.iter().filter(|t| t.public) {
            if wanted.is_empty() || wanted.iter().any(|w| w == "any" || *w == post_type.name) {
                let filter = posts::Filter {
                    post_type: &post_type.name,
                    search: &text,
                    limit: 200,
                    ..posts::Filter::default()
                };
                matches.extend(posts::list(&filter).await?.0);
            }
        }
        // Titles that match come first, then the newest.
        matches.sort_by(|a, b| {
            let in_title = |p: &posts::Post| !text.is_empty() && p.title.to_lowercase().contains(&text);
            (in_title(b), &b.date, b.id).cmp(&(in_title(a), &a.date, a.id))
        });

        for p in matches.iter().filter(|p| allowed(p.id)) {
            found.push(json!({
                "id": p.id, "title": p.title, "url": api.url(&posts::path(p).await?), "type": "post", "subtype": p.post_type,
                "_links": { "self": [{ "href": api.url(&format!("/wordr-json/wordr/v2/{}/{}", base_of(&p.post_type), p.id)) }] },
            }));
        }
    }

    Ok(Ok(Out::All(found)))
}

// Themes and plugins.

async fn theme_records(api: &Api) -> laravel::Result<Vec<(String, Value)>> {
    let active = Theme::active().await?.slug;
    let mut found = themes::installed();

    if !found.iter().any(|theme| theme.slug == themes::DEFAULT) {
        found.push(themes::ThemeInfo {
            slug: themes::DEFAULT.to_owned(),
            name: "Default".to_owned(),
            ..Default::default()
        });
    }

    Ok(found
        .into_iter()
        .map(|theme| {
            let value = json!({
                "stylesheet": theme.slug,
                "template": theme.parent.clone().unwrap_or_else(|| theme.slug.clone()),
                "name": { "raw": theme.name, "rendered": format::escape(&theme.name) },
                "description": { "raw": theme.description, "rendered": format::escape(&theme.description) },
                "author": { "raw": "", "rendered": "" },
                "author_uri": { "raw": "", "rendered": "" },
                "theme_uri": { "raw": "", "rendered": "" },
                "template_uri": api.url(&format!("/wordr-content/themes/{}", theme.slug)),
                "stylesheet_uri": api.url(&format!("/wordr-content/themes/{}", theme.slug)),
                "version": theme.version,
                "status": if theme.slug == active { "active" } else { "inactive" },
                "textdomain": theme.slug,
                "tags": { "raw": [], "rendered": "" },
                "screenshot": "",
                "requires_php": "",
                "requires_wordr": "",
                "is_block_theme": false,
                "theme_supports": { "responsive-embeds": true, "post-thumbnails": true, "menus": true, "widgets": true },
                "default_template_types": [],
                "default_template_part_areas": [],
                "_links": api.links("themes", &theme.slug),
            });
            (theme.slug, value)
        })
        .collect())
}

async fn themes_route(api: &Api, name: Option<&str>) -> Answer {
    if !api.reading() {
        return activate_theme(api, name).await;
    }

    check!(api.require("edit_posts"));

    let records = theme_records(api).await?;

    Ok(match name {
        None => {
            let wanted = api.list("status");
            Ok(Out::All(
                records
                    .into_iter()
                    .map(|(_, v)| v)
                    .filter(|v| {
                        wanted
                            .as_ref()
                            .is_none_or(|w| w.iter().any(|s| v["status"] == s.as_str()))
                    })
                    .collect(),
            ))
        }
        Some(name) => records
            .into_iter()
            .find(|(slug, _)| slug == name)
            .map(|(_, v)| Out::One(v))
            .ok_or_else(not_found),
    })
}

async fn plugin_record(api: &Api, info: &plugins::PluginInfo) -> laravel::Result<Value> {
    let networked = network::plugins().await?.contains(&info.slug);
    let active = options::list("wordr_active_plugins").await?.contains(&info.slug);

    Ok(json!({
        "plugin": format!("{}/plugin", info.slug),
        "status": if networked { "network-active" } else if active { "active" } else { "inactive" },
        "name": info.name,
        "plugin_uri": "",
        "author": info.author,
        "author_uri": "",
        "description": { "raw": info.description, "rendered": format::escape(&info.description) },
        "version": info.version,
        "network_only": false,
        "requires_wordr": "",
        "requires_php": "",
        "textdomain": info.slug,
        "_links": api.links("plugins", format!("{}/plugin", info.slug)),
    }))
}

/// A theme's editable files, as the theme editor lists them: `.html`, `.css` and `.toml`.
async fn theme_files(api: &Api, slug: &str, file: Option<&str>) -> Answer {
    check!(api.require("install_code"));
    let folder = content_dir::themes().join(slug);

    if !themes::installed().iter().any(|theme| theme.slug == slug) || !folder.is_dir() {
        return Ok(Err(not_found()));
    }

    match file {
        None if api.reading() => {
            let names = crate::http::handlers::admin::editor::files(slug);
            Ok(Ok(Out::All(
                names
                    .into_iter()
                    .map(|name| json!({ "name": name, "theme": slug }))
                    .collect(),
            )))
        }
        None => Ok(Err(no_route())),
        Some(name) if !crate::http::handlers::admin::editor::editable(name) => Ok(Err(not_found())),
        Some(name) if api.reading() => {
            let content = std::fs::read_to_string(folder.join(name)).map_err(|_| not_found());
            Ok(content.map(|content| Out::One(json!({ "name": name, "theme": slug, "content": content }))))
        }
        Some(_) if api.deleting() => Ok(Err(no_route())),
        Some(name) => {
            let source = api.text("content").unwrap_or_default().replace("\r\n", "\n");

            if name.ends_with(".html") && minijinja::Environment::new().add_template("check", &source).is_err() {
                return Ok(Err(invalid(
                    "The template has a syntax error, so the file was not saved.",
                )));
            }

            std::fs::write(folder.join(name), &source)?;
            Ok(Ok(Out::One(json!({ "name": name, "theme": slug, "saved": true }))))
        }
    }
}

/// Makes a theme the active one: PATCH or POST `/themes/{stylesheet}` with `status: active`.
async fn activate_theme(api: &Api, name: Option<&str>) -> Answer {
    check!(api.require("manage_options"));

    let (Some(slug), false) = (name, api.deleting()) else {
        return Ok(Err(no_route()));
    };

    if api.text("status").as_deref() != Some("active") {
        return Ok(Err(invalid("Set status to active to make this theme the active one.")));
    }

    if slug != themes::DEFAULT && !themes::installed().iter().any(|theme| theme.slug == slug) {
        return Ok(Err(not_found()));
    }

    options::set("wordr_theme", &Theme::named(slug).slug).await?;

    let records = theme_records(api).await?;
    Ok(records
        .into_iter()
        .find(|(stylesheet, _)| stylesheet == slug)
        .map(|(_, value)| Out::One(value))
        .ok_or_else(not_found))
}

async fn plugins_route(api: &Api, path: &[&str]) -> Answer {
    let me = check!(api.require("manage_options"));

    let Some(slug) = path.first() else {
        if !api.reading() {
            return Ok(Err(Fail(
                501,
                "rest_cannot_install_plugin",
                "Send the plugin zip as multipart field `file` to POST wordr/v2/plugins.",
            )));
        }
        let mut items = Vec::new();
        for info in plugins::installed() {
            items.push(plugin_record(api, &info).await?);
        }
        let status = api.list("status");
        items.retain(|item| {
            status
                .as_ref()
                .is_none_or(|w| w.iter().any(|s| item["status"] == s.as_str()))
        });
        return Ok(Ok(Out::All(refine(api, items, &["name", "plugin"]))));
    };
    if path.len() >= 2 && path.last() == Some(&"update") {
        return plugin_update(api, slug).await;
    }
    let Some(info) = plugins::installed().into_iter().find(|info| info.slug == *slug) else {
        return Ok(Err(Fail(404, "rest_plugin_not_found", "Plugin not found.")));
    };

    if api.deleting() {
        check!(api.require("install_code"));
        let previous = plugin_record(api, &info).await?;
        if !packages::delete(Kind::Plugin, &info.slug).await? {
            return Ok(Err(invalid("Deactivate the plugin first.")));
        }
        return Ok(Ok(Out::One(json!({ "deleted": true, "previous": previous }))));
    }

    if !api.reading() {
        match api.text("status").as_deref() {
            Some("active") => crate::console::toggle_plugin(&info.slug, true).await?,
            Some("inactive") => {
                if network::plugins().await?.contains(&info.slug) {
                    if !me.can("manage_network") {
                        return Ok(Err(forbidden()));
                    }
                    network::toggle_plugin(&info.slug, false).await?;
                }
                crate::console::toggle_plugin(&info.slug, false).await?;
            }
            Some("network-active") if site::multisite() && me.can("manage_network") => {
                network::toggle_plugin(&info.slug, true).await?;
            }
            _ => return Ok(Err(invalid("status must be active, inactive or network-active."))),
        }
    }

    Ok(Ok(Out::One(plugin_record(api, &info).await?)))
}

// Templates: the active theme's files.

const PARTS: [&str; 3] = ["header", "footer", "comments"];

fn template_record(api: &Api, theme: &Theme, name: &str, part: bool) -> Option<Value> {
    let file = format!("{name}.html");
    let source = theme.source(&file)?;
    let own = content_dir::themes().join(&theme.slug).join(&file).is_file();
    let collection = if part { "template-parts" } else { "templates" };
    let id = format!("{}//{name}", theme.slug);

    Some(json!({
        "id": id,
        "slug": name,
        "theme": theme.slug,
        "type": if part { "wordr_template_part" } else { "wordr_template" },
        "source": if own { "theme" } else { "plugin" },
        "origin": null,
        "original_source": "theme",
        "content": { "raw": source, "block_version": 0 },
        "title": { "raw": name, "rendered": name },
        "description": "",
        "status": "publish",
        "wordr_id": 0,
        "has_theme_file": own,
        "is_custom": !own,
        "author": 0,
        "author_text": "",
        "date": null,
        "modified": null,
        "area": if part { json!(if name == "comments" { "uncategorized" } else { name }) } else { Value::Null },
        "_links": api.links(collection, &id),
    }))
}

fn template_names(theme: &Theme, part: bool) -> Vec<String> {
    let mut names: Vec<String> = themes::STUB.iter().map(|(file, _)| (*file).to_owned()).collect();

    if let Ok(entries) = std::fs::read_dir(content_dir::themes().join(&theme.slug)) {
        names.extend(entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok()));
    }

    let mut names: Vec<String> = names
        .into_iter()
        .filter_map(|file| file.strip_suffix(".html").map(str::to_owned))
        .filter(|name| PARTS.contains(&name.as_str()) == part)
        .collect();
    names.sort();
    names.dedup();
    names
}

fn is_template_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn history_key(theme: &str, part: bool, name: &str) -> String {
    format!("{}_{theme}_{name}", if part { "part" } else { "template" })
}

async fn templates(api: &Api, path: &[&str], part: bool) -> Answer {
    check!(api.require("edit_posts"));

    let theme = Theme::active().await?;

    if let ["lookup"] = path {
        let wanted = api.text("slug").unwrap_or_default();
        let names = template_names(&theme, part);
        // `single-post` falls back to `single`, then to the index.
        let mut candidate = wanted.as_str();
        let found = loop {
            if names.iter().any(|n| n == candidate) {
                break Some(candidate);
            }
            match candidate.rsplit_once('-') {
                Some((shorter, _)) => candidate = shorter,
                None => break names.iter().find(|n| *n == "index").map(String::as_str),
            }
        };
        return Ok(found
            .and_then(|n| template_record(api, &theme, n, part))
            .map(Out::One)
            .ok_or_else(not_found));
    }

    // `templates/{theme}//{name}/revisions` and `.../autosaves`.
    if let [slug, name, which @ ("revisions" | "autosaves"), rest @ ..] = path {
        if *slug != theme.slug || PARTS.contains(name) != part {
            return Ok(Err(not_found()));
        }
        let Some(current) = template_record(api, &theme, name, part) else {
            return Ok(Err(not_found()));
        };
        let tail: Vec<&str> = std::iter::once(*which).chain(rest.iter().copied()).collect();
        let key = history_key(&theme.slug, part, name);

        return extras::history(
            api,
            &key,
            &tail,
            current["content"]["raw"].as_str().unwrap_or_default(),
            |version| {
                let mut value = current.clone();
                value["wordr_id"] = json!(version.id);
                value["author"] = json!(version.author);
                value["modified"] = json!(version.date);
                value["content"]["raw"] = json!(version.content);
                value["parent"] = current["id"].clone();
                value
            },
        )
        .await;
    }

    if api.reading() {
        return Ok(match path {
            [] => Ok(Out::All(
                template_names(&theme, part)
                    .iter()
                    .filter_map(|n| template_record(api, &theme, n, part))
                    .collect(),
            )),
            [slug, name] if *slug == theme.slug && PARTS.contains(name) == part => {
                template_record(api, &theme, name, part)
                    .map(Out::One)
                    .ok_or_else(not_found)
            }
            _ => Err(not_found()),
        });
    }

    let me = check!(api.require("install_code"));

    let name = match path {
        [] => api.text("slug").unwrap_or_default(),
        [slug, name] if *slug == theme.slug => (*name).to_owned(),
        _ => return Ok(Err(not_found())),
    };
    let folder = content_dir::themes().join(&theme.slug);

    if !is_template_name(&name) || PARTS.contains(&name.as_str()) != part {
        return Ok(Err(invalid("That template name is not valid here.")));
    }
    if !folder.is_dir() {
        return Ok(Err(invalid(
            "The built-in theme cannot be edited; create a theme first.",
        )));
    }

    let file = folder.join(format!("{name}.html"));

    if api.deleting() {
        let Some(previous) = template_record(api, &theme, &name, part).filter(|_| file.is_file()) else {
            return Ok(Err(not_found()));
        };
        std::fs::remove_file(file)?;
        return Ok(Ok(Out::One(json!({ "deleted": true, "previous": previous }))));
    }

    let source = api.text("content").unwrap_or_default();

    if minijinja::Environment::new().add_template("check", &source).is_err() {
        return Ok(Err(invalid("The template has a syntax error.")));
    }
    let key = history_key(&theme.slug, part, &name);

    // The first change also records what was there before it.
    if extras::versions(&key).await?.is_empty()
        && let Some(before) = theme.source(&format!("{name}.html"))
    {
        extras::remember(&key, me.id, &before, false).await?;
    }
    std::fs::write(file, &source)?;
    extras::remember(&key, me.id, &source, false).await?;

    Ok(template_record(api, &theme, &name, part)
        .map(Out::One)
        .ok_or_else(not_found))
}

/// The theme's `styles/*.json` files.
fn variations(theme: &str) -> Vec<Value> {
    let mut files: Vec<_> = std::fs::read_dir(content_dir::themes().join(theme).join("styles"))
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
        .collect();
    files.sort();

    files
        .iter()
        .filter_map(|path| serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok())
        .collect()
}

async fn global_styles(api: &Api, path: &[&str]) -> Answer {
    check!(api.require("edit_posts"));

    let theme = Theme::active().await?;
    let id = match path {
        ["themes", slug] if api.reading() => *slug,
        ["themes", slug, "variations"] if api.reading() && *slug == theme.slug => {
            return Ok(Ok(Out::One(Value::Array(variations(&theme.slug)))));
        }
        [id, "revisions", rest @ ..] if *id == theme.slug => {
            let key = format!("styles_{id}");
            let tail: Vec<&str> = std::iter::once("revisions").chain(rest.iter().copied()).collect();

            return extras::history(api, &key, &tail, "", |version| {
                let styles: Value = serde_json::from_str(&version.content).unwrap_or_default();
                json!({
                    "id": version.id, "parent": theme.slug, "author": version.author,
                    "date": version.date, "modified": version.date, "settings": {}, "styles": styles,
                })
            })
            .await;
        }
        [id] => *id,
        _ => return Ok(Err(no_route())),
    };

    if id != theme.slug {
        return Ok(Err(not_found()));
    }

    let mut saved = layout::load(&theme.slug);

    if !api.reading() {
        let me = check!(api.require("install_code"));
        let Some(styles) = api.params.get("styles") else {
            return Ok(Err(invalid("Send the styles to save.")));
        };
        saved.styles.merge(styles);
        if layout::save(&theme.slug, &saved).is_err() {
            return Ok(Err(invalid(
                "The built-in theme cannot be edited; create a theme first.",
            )));
        }
        extras::remember(
            &format!("styles_{}", theme.slug),
            me.id,
            &saved.styles.to_rest().to_string(),
            false,
        )
        .await?;
    }

    Ok(Ok(Out::One(json!({
        "id": theme.slug,
        "title": { "raw": "Custom Styles", "rendered": "Custom Styles" },
        "settings": {},
        "styles": saved.styles.to_rest(),
        "_links": api.links("global-styles", &theme.slug),
    }))))
}

// Widgets.

const SIDEBARS: [(&str, &str); 3] = [
    ("sidebar-1", "Sidebar"),
    ("sidebar-2", "Second sidebar (three columns)"),
    ("footer-1", "Footer"),
];

fn widget_kinds(api: &Api) -> Vec<(String, String)> {
    widgets::BUILT_IN
        .iter()
        .map(|(id, label)| ((*id).to_owned(), (*label).to_owned()))
        .chain(api.extensions.widget_types())
        .collect()
}

/// A widget's id is its place: `sidebar-1_0`.
async fn widget_record(api: &Api, sidebar: &str, index: usize, widget: &Widget) -> laravel::Result<Value> {
    let id = format!("{sidebar}_{index}");
    let encoded = base64::engine::general_purpose::STANDARD.encode(serde_json::to_string(widget)?);

    Ok(json!({
        "id": id,
        "id_base": widget.kind,
        "sidebar": sidebar,
        "rendered": widgets::body(widget, &api.extensions).await?,
        "rendered_form": "",
        "instance": { "encoded": encoded, "raw": { "title": widget.title, "content": widget.content } },
        "_links": api.links("widgets", &id),
    }))
}

fn instance(api: &Api, kind: String, old: Option<&Widget>) -> Widget {
    let raw = api.params.get("instance").map(|i| i["raw"].clone()).unwrap_or_default();
    let field = |name: &str, old: Option<&String>| {
        raw[name]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| old.cloned().unwrap_or_default())
    };

    Widget {
        kind,
        title: field("title", old.map(|w| &w.title)),
        content: field("content", old.map(|w| &w.content)),
    }
}

async fn widgets_route(api: &Api, path: &[&str]) -> Answer {
    let me = check!(api.require("manage_options"));
    let mut saved = widgets::load().await?;
    let parse = |id: &str| {
        let (sidebar, index) = id.rsplit_once('_')?;
        Some((sidebar.to_owned(), index.parse::<usize>().ok()?))
    };

    if api.reading() {
        return Ok(match path {
            [] => {
                let wanted = api.text("sidebar");
                let mut items = Vec::new();
                for (sidebar, list) in saved.iter().filter(|(s, _)| wanted.as_ref().is_none_or(|w| w == *s)) {
                    for (index, widget) in list.iter().enumerate() {
                        items.push(widget_record(api, sidebar, index, widget).await?);
                    }
                }
                Ok(Out::All(items))
            }
            [id] => match parse(id).and_then(|(s, i)| saved.get(&s)?.get(i).map(|w| (s.clone(), i, w.clone()))) {
                Some((sidebar, index, widget)) => Ok(Out::One(widget_record(api, &sidebar, index, &widget).await?)),
                None => Err(not_found()),
            },
            _ => Err(no_route()),
        });
    }

    let old = match path {
        [] => None,
        [id] => match parse(id).filter(|(s, i)| saved.get(s).is_some_and(|list| *i < list.len())) {
            Some(place) => Some(place),
            None => return Ok(Err(not_found())),
        },
        _ => return Ok(Err(no_route())),
    };

    if api.deleting() {
        let Some((sidebar, index)) = old else {
            return Ok(Err(no_route()));
        };
        let widget = saved.entry(sidebar.clone()).or_default().remove(index);
        let previous = widget_record(api, &sidebar, index, &widget).await?;
        widgets::save(&saved).await?;
        return Ok(Ok(Out::One(json!({ "deleted": true, "previous": previous }))));
    }

    let previous = old.as_ref().map(|(s, i)| saved[s][*i].clone());
    let kind = api
        .text("id_base")
        .or_else(|| previous.as_ref().map(|w| w.kind.clone()))
        .unwrap_or_default();
    let sidebar = api
        .text("sidebar")
        .or_else(|| old.as_ref().map(|(s, _)| s.clone()))
        .unwrap_or_default();

    if !widget_kinds(api).iter().any(|(id, _)| *id == kind) || !SIDEBARS.iter().any(|(id, _)| *id == sidebar) {
        return Ok(Err(invalid("A known id_base and sidebar are required.")));
    }
    if kind == "html" && !me.can("unfiltered_html") {
        return Ok(Err(forbidden()));
    }

    let widget = instance(api, kind, previous.as_ref());
    let creating = old.is_none();
    let index = match old {
        Some((from, index)) if from == sidebar => {
            saved.entry(sidebar.clone()).or_default()[index] = widget.clone();
            index
        }
        other => {
            if let Some((from, index)) = other {
                saved.entry(from).or_default().remove(index);
            }
            let list = saved.entry(sidebar.clone()).or_default();
            list.push(widget.clone());
            list.len() - 1
        }
    };
    widgets::save(&saved).await?;
    let value = widget_record(api, &sidebar, index, &widget).await?;

    Ok(Ok(if creating { Out::Created(value) } else { Out::One(value) }))
}

async fn sidebars(api: &Api, id: Option<&str>) -> Answer {
    check!(api.require("manage_options"));

    let mut saved = widgets::load().await?;

    if let (Some(id), false) = (id, api.reading()) {
        // Reorders, or removes, the widgets already in this area.
        let Some(wanted) = api.list("widgets") else {
            return Ok(Err(invalid("Send the list of widget ids.")));
        };
        let list = saved.get(id).cloned().unwrap_or_default();
        let kept: Vec<Widget> = wanted
            .iter()
            .filter_map(|w| {
                w.rsplit_once('_')
                    .filter(|(s, _)| *s == id)
                    .and_then(|(_, i)| list.get(i.parse::<usize>().ok()?).cloned())
            })
            .collect();
        saved.insert(id.to_owned(), kept);
        widgets::save(&saved).await?;
    }

    let records: Vec<(&str, Value)> = SIDEBARS
        .iter()
        .map(|(sidebar, label)| {
            let ids: Vec<String> = (0..saved.get(*sidebar).map_or(0, Vec::len))
                .map(|i| format!("{sidebar}_{i}"))
                .collect();
            let value = json!({
                "id": sidebar, "name": label, "description": "", "class": "", "status": "active", "widgets": ids,
                "before_widget": "<section class=\"widget\">", "after_widget": "</section>",
                "before_title": "<h3>", "after_title": "</h3>", "_links": api.links("sidebars", sidebar),
            });
            (*sidebar, value)
        })
        .collect();

    Ok(match id {
        None => Ok(Out::All(records.into_iter().map(|(_, v)| v).collect())),
        Some(id) => records
            .into_iter()
            .find(|(s, _)| *s == id)
            .map(|(_, v)| Out::One(v))
            .ok_or_else(not_found),
    })
}

async fn widget_types(api: &Api, path: &[&str]) -> Answer {
    check!(api.require("manage_options"));

    let record = |id: &str, name: &str| json!({ "id": id, "name": name, "description": "", "is_multi": true, "classname": format!("widget-{id}"), "_links": api.links("widget-types", id) });
    let kinds = widget_kinds(api);
    let Some(id) = path.first() else {
        return Ok(Ok(Out::All(kinds.iter().map(|(id, name)| record(id, name)).collect())));
    };
    let Some((id, name)) = kinds.iter().find(|(known, _)| known == id) else {
        return Ok(Err(not_found()));
    };

    Ok(match path.get(1) {
        None => Ok(Out::One(record(id, name))),
        Some(&("render" | "encode")) if api.method == "POST" => {
            let widget = instance(api, id.clone(), None);
            let preview = widgets::body(&widget, &api.extensions).await?;
            Ok(Out::One(
                json!({ "preview": preview, "form": "", "instance": { "raw": { "title": widget.title, "content": widget.content } } }),
            ))
        }
        _ => Err(no_route()),
    })
}

// Block metadata, for the blocks the editor knows.

const BLOCKS: [(&str, &str, &str); 27] = [
    ("paragraph", "Paragraph", "text"),
    ("heading", "Heading", "text"),
    ("list", "List", "text"),
    ("quote", "Quote", "text"),
    ("code", "Code", "text"),
    ("preformatted", "Preformatted", "text"),
    ("verse", "Verse", "text"),
    ("pullquote", "Pullquote", "text"),
    ("table", "Table", "text"),
    ("details", "Details", "text"),
    ("image", "Image", "media"),
    ("gallery", "Gallery", "media"),
    ("video", "Video", "media"),
    ("audio", "Audio", "media"),
    ("file", "File", "media"),
    ("buttons", "Buttons", "design"),
    ("columns", "Columns", "design"),
    ("column", "Column", "design"),
    ("group", "Group", "design"),
    ("separator", "Separator", "design"),
    ("spacer", "Spacer", "design"),
    ("more", "More", "design"),
    ("nextpage", "Page Break", "design"),
    ("embed", "Embed", "embed"),
    ("html", "Custom HTML", "widgets"),
    ("shortcode", "Shortcode", "widgets"),
    ("button", "Button", "design"),
];

fn block_types(api: &Api, path: &[&str]) -> Result<Out, Fail> {
    api.require("edit_posts")?;

    let record = |(name, title, category): &(&str, &str, &str)| {
        let mut value = json!({
            "name": format!("core/{name}"), "title": title, "category": category, "description": "", "api_version": 3,
            "is_dynamic": *name == "shortcode", "attributes": {}, "supports": {}, "keywords": [], "textdomain": "default",
            "icon": null, "parent": null, "ancestor": null, "allowed_blocks": null, "example": null,
            "selectors": {}, "block_hooks": {}, "provides_context": {}, "uses_context": [], "styles": [], "variations": [],
            "_links": api.links("block-types", format!("core/{name}")),
        });
        // The editor here is built in, so blocks bring no scripts or style sheets.
        for key in [
            "editor_script",
            "editor_style",
            "script",
            "style",
            "view_script",
            "view_style",
        ] {
            value[format!("{key}_handles")] = json!([]);
        }
        for key in ["editor_script", "editor_style", "script", "style", "view_script"] {
            value[key] = Value::Null;
        }
        value["view_script_module_ids"] = json!([]);
        value
    };

    match path {
        [] | ["core"] => Ok(Out::All(BLOCKS.iter().map(record).collect())),
        ["core", name] => BLOCKS
            .iter()
            .find(|b| b.0 == *name)
            .map(|b| Out::One(record(b)))
            .ok_or_else(not_found),
        _ => Err(not_found()),
    }
}

/// Renders the blocks WordPress fills in on the server.
async fn render_block(api: &Api, name: &str) -> Answer {
    check!(api.require("edit_posts"));

    let kind = match name {
        "latest-posts" => "recent_posts",
        "latest-comments" => "recent_comments",
        "categories" => "categories",
        "page-list" => "pages",
        "search" => "search",
        "shortcode" => "html",
        _ => return Ok(Err(Fail(404, "block_invalid", "Invalid block."))),
    };
    let attribute = |key: &str| {
        api.params
            .get("attributes")
            .and_then(|a| a[key].as_str())
            .unwrap_or_default()
            .to_owned()
    };
    let content = if kind == "html" {
        format::kses(&attribute("text"))
    } else {
        attribute("count")
    };
    let widget = Widget {
        kind: kind.to_owned(),
        title: String::new(),
        content,
    };

    Ok(Ok(Out::One(
        json!({ "rendered": widgets::body(&widget, &api.extensions).await? }),
    )))
}

pub async fn route(api: &Api, path: &[&str]) -> Answer {
    let name = path.get(1).copied();

    Ok(match path {
        ["types", ..] if path.len() <= 2 && api.reading() => keyed(
            all_types(api)
                .iter()
                .map(|t| (t.name.clone(), describe_type(api, t)))
                .collect(),
            name,
        ),
        ["taxonomies", ..] if path.len() <= 2 && api.reading() => {
            let extra = [
                ("nav_menu", "Navigation Menus", "nav_menu_item"),
                ("wordr_pattern_category", "Pattern Categories", "wordr_block"),
            ]
            .map(|(name, label, kind)| Taxonomy {
                name: name.to_owned(),
                label: label.to_owned(),
                hierarchical: false,
                post_types: vec![kind.to_owned()],
            });
            let all = api.registry.taxonomies.iter().chain(&extra);
            keyed(
                all.map(|t| {
                    let mut value = describe_taxonomy(api, t);
                    if t.name == "nav_menu" {
                        value["rest_base"] = json!("menus");
                    }
                    (t.name.clone(), value)
                })
                .collect(),
                name,
            )
        }
        ["statuses", ..] if path.len() <= 2 && api.reading() => {
            let visible = STATUSES
                .iter()
                .filter(|(_, _, public)| *public || api.can("edit_posts"));
            keyed(
                visible.map(|s| (s.0.to_owned(), describe_status(api, *s))).collect(),
                name,
            )
        }
        ["settings"] => return settings(api).await,
        ["admin-settings"] => return admin_settings(api).await,
        ["sites"] => return sites(api, None).await,
        ["sites", id] => return sites(api, Some(id)).await,
        ["analytics"] if api.reading() => return analytics_report(api).await,
        ["cron"] if !api.reading() => return run_cron(api).await,
        ["themes", slug, "customize"] => return customize(api, slug).await,
        ["search"] if api.reading() => return search(api).await,
        ["themes", slug, "files", rest @ ..] if rest.len() <= 1 => {
            return theme_files(api, slug, rest.first().copied()).await;
        }
        ["themes", slug] if api.deleting() => return delete_theme(api, slug).await,
        ["themes", slug, "update"] if !api.reading() => return update_theme(api, slug).await,
        ["themes", ..] if path.len() <= 2 => return themes_route(api, name).await,
        ["plugins", rest @ ..] if rest.len() <= 3 => return plugins_route(api, rest).await,
        ["templates", rest @ ..] => return templates(api, rest, false).await,
        ["template-parts", rest @ ..] => return templates(api, rest, true).await,
        ["global-styles", rest @ ..] => return global_styles(api, rest).await,
        ["widgets", rest @ ..] => return widgets_route(api, rest).await,
        ["sidebars", ..] if path.len() <= 2 => return sidebars(api, name).await,
        ["widget-types", rest @ ..] => return widget_types(api, rest).await,
        ["block-types", rest @ ..] => block_types(api, rest),
        ["block-renderer", "core", block] => return render_block(api, block).await,
        ["icons", rest @ ..] if api.reading() => editor_data::icons(api, rest),
        ["icon-collections", ..] if path.len() <= 2 && api.reading() => editor_data::icon_collections(api, name),
        ["entity-fields"] if api.reading() => editor_data::entity_fields(api),
        ["entity-actions"] if api.reading() => editor_data::entity_actions(api),
        ["view-config"] if api.reading() => editor_data::view_config(api),
        ["block-directory", "search"] if api.reading() => return editor_data::block_directory(api).await,
        ["pattern-directory", "patterns"] if api.reading() => return extras::pattern_directory(api).await,
        ["font-collections"] if api.reading() => return extras::font_collections(api, None).await,
        ["font-collections", slug] if api.reading() => return extras::font_collections(api, Some(slug)).await,
        // Plugins and themes here register no block patterns.
        ["block-patterns", "patterns" | "categories"] => api.require("edit_posts").map(|_| Out::All(Vec::new())),
        _ => Err(no_route()),
    })
}

/// Installs a theme or plugin from a zip sent as multipart field `file`. It needs `install_code`, and the
/// site's code lock applies to it as it does to the admin.
pub async fn install_package(api: &Api, kind: Kind, sent: Option<UploadedFile>) -> Answer {
    check!(api.require("install_code"));

    let Some(sent) = sent else {
        return Ok(Err(invalid("Send the zip as multipart field `file`.")));
    };
    let file_name = sent.client_name().to_owned();
    let bytes = sent.bytes().await?.to_vec();

    Ok(match packages::install(kind, &bytes, &file_name, None) {
        Ok(slug) => Ok(Out::Created(
            json!({ "kind": kind.name(), "slug": slug, "installed": true }),
        )),
        Err(_) => Err(invalid(
            "The zip is not a valid WordR package for this kind, or it is already installed.",
        )),
    })
}

/// Deletes an inactive theme. The built-in theme cannot be deleted.
async fn delete_theme(api: &Api, slug: &str) -> Answer {
    check!(api.require("install_code"));

    if slug == themes::DEFAULT {
        return Ok(Err(invalid("The built-in theme cannot be deleted.")));
    }
    if !themes::installed().iter().any(|theme| theme.slug == slug) {
        return Ok(Err(not_found()));
    }
    if !packages::delete(Kind::Theme, slug).await? {
        return Ok(Err(invalid("Make another theme active on every site first.")));
    }

    Ok(Ok(Out::One(json!({ "deleted": true, "slug": slug }))))
}

/// Updates an installed theme from its Update URI.
async fn update_theme(api: &Api, slug: &str) -> Answer {
    check!(api.require("install_code"));

    if !themes::installed().iter().any(|theme| theme.slug == slug) {
        return Ok(Err(not_found()));
    }

    update_package(Kind::Theme, slug).await
}

/// Updates an installed plugin from its Update URI. The plugin's slug is the first path segment.
async fn plugin_update(api: &Api, slug: &str) -> Answer {
    check!(api.require("install_code"));

    if api.reading() || !plugins::installed().iter().any(|info| info.slug == slug) {
        return Ok(Err(not_found()));
    }

    update_package(Kind::Plugin, slug).await
}

async fn update_package(kind: Kind, slug: &str) -> Answer {
    Ok(match packages::update(kind, slug).await {
        Ok(Some(version)) => Ok(Out::One(
            json!({ "kind": kind.name(), "slug": slug, "updated": true, "version": version }),
        )),
        Ok(None) => Ok(Out::One(json!({ "kind": kind.name(), "slug": slug, "updated": false }))),
        Err(_) => Err(invalid(
            "The update failed. Check the Update URI and the package it serves.",
        )),
    })
}

/// How an option that only the admin pages set is stored.
#[derive(Clone, Copy)]
enum Stored {
    /// Free text.
    Text,
    /// A whole number.
    Number,
    /// `1` or `0`.
    Flag,
    /// Code that runs on every page. It needs `unfiltered_html`, as the admin's script page does.
    Script,
}

/// The options that the security, SEO, analytics and script pages set. Each is named as its option.
const ADMIN_SETTINGS: [(&str, Stored, &str); 18] = [
    ("security_attempts", Stored::Number, "5"),
    ("security_lockout_minutes", Stored::Number, "15"),
    ("security_password_min", Stored::Number, "8"),
    ("security_xmlrpc", Stored::Flag, "1"),
    ("security_hide_users", Stored::Flag, "0"),
    ("security_lock_files", Stored::Flag, "0"),
    ("security_hsts", Stored::Flag, "0"),
    ("security_block_ai", Stored::Flag, "0"),
    ("security_blocked_bots", Stored::Text, ""),
    ("blog_public", Stored::Flag, "1"),
    ("seo_default_image", Stored::Text, ""),
    ("seo_home_description", Stored::Text, ""),
    ("seo_verification", Stored::Text, ""),
    ("analytics_enabled", Stored::Flag, "1"),
    ("script_ga4", Stored::Script, ""),
    ("script_head", Stored::Script, ""),
    ("script_body", Stored::Script, ""),
    ("script_footer", Stored::Script, ""),
];

/// `1` or `0` for a flag sent as a boolean, `1`, `0`, `true` or `false`.
fn flag_text(value: &Value) -> Option<&'static str> {
    match value {
        Value::Bool(true) => Some("1"),
        Value::Bool(false) => Some("0"),
        Value::String(text) if matches!(text.as_str(), "1" | "true") => Some("1"),
        Value::String(text) if matches!(text.as_str(), "0" | "false") => Some("0"),
        _ => None,
    }
}

/// `GET` reads the security, SEO, analytics and script settings; `PATCH` changes the ones given.
async fn admin_settings(api: &Api) -> Answer {
    check!(api.require("manage_options"));
    let scripts = api.can("unfiltered_html");

    if !api.reading() {
        for (name, stored, _) in ADMIN_SETTINGS {
            let Some(value) = api.params.get(name) else {
                continue;
            };
            if matches!(stored, Stored::Script) && !scripts {
                return Ok(Err(forbidden()));
            }
            let text = match stored {
                Stored::Flag => match flag_text(value) {
                    Some(text) => text.to_owned(),
                    None => return Ok(Err(invalid("That setting is a flag: true or false."))),
                },
                Stored::Number => match value
                    .as_i64()
                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                {
                    Some(number) => number.to_string(),
                    None => return Ok(Err(invalid("That setting is a number."))),
                },
                // An empty string arrives as null, so null is the empty text.
                Stored::Text | Stored::Script => match value {
                    Value::Null => String::new(),
                    _ => match value.as_str() {
                        Some(text) => text.to_owned(),
                        None => return Ok(Err(invalid("That setting is text."))),
                    },
                },
            };
            options::set(name, &text).await?;
        }
    }

    let mut found = Map::new();

    for (name, stored, default) in ADMIN_SETTINGS {
        if matches!(stored, Stored::Script) && !scripts {
            continue;
        }
        let value = options::get_or(name, default).await?;
        let value = match stored {
            Stored::Flag => json!(value == "1"),
            Stored::Number => json!(value.parse::<i64>().unwrap_or(0)),
            Stored::Text | Stored::Script => json!(value),
        };
        found.insert(name.to_owned(), value);
    }

    Ok(Ok(Out::One(Value::Object(found))))
}

/// Customizer choices of a theme. `GET` returns them with the theme's defaults; `PATCH` saves the ones given,
/// and `reset=true` goes back to the defaults.
async fn customize(api: &Api, slug: &str) -> Answer {
    check!(api.require("manage_options"));

    if slug != themes::DEFAULT && !themes::installed().iter().any(|theme| theme.slug == slug) {
        return Ok(Err(not_found()));
    }

    if api.reading() {
        let values = customize::values(slug).await?;
        return Ok(Ok(Out::One(json!(values))));
    }

    let input: std::collections::BTreeMap<String, String> = if api.flag("reset") {
        Default::default()
    } else {
        api.params
            .iter()
            .filter_map(|(key, value)| value.as_str().map(|text| (key.clone(), text.to_owned())))
            .collect()
    };
    customize::save(slug, &input).await?;

    Ok(Ok(Out::One(json!(customize::values(slug).await?))))
}

/// Visits per day and the top pages, referrers and devices over `days` (1 to 365, 30 by default).
async fn analytics_report(api: &Api) -> Answer {
    check!(api.require("manage_options"));

    let days = api
        .params
        .get("days")
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        })
        .unwrap_or(30)
        .clamp(1, 365);
    let daily: Vec<Value> = analytics::daily(days)
        .await?
        .into_iter()
        .map(|(day, views, visitors)| json!({ "day": day, "views": views, "visitors": visitors }))
        .collect();
    let mut top = Map::new();

    for column in ["path", "referrer", "device"] {
        let rows: Vec<Value> = analytics::top(column, days)
            .await?
            .into_iter()
            .map(|(name, views)| json!({ "name": name, "views": views }))
            .collect();
        top.insert(column.to_owned(), json!(rows));
    }

    Ok(Ok(Out::One(json!({
        "enabled": analytics::enabled().await?,
        "days": days,
        "daily": daily,
        "top": top,
    }))))
}

/// Runs the scheduled tasks that are due, as `wordr cron` does, and names them.
async fn run_cron(api: &Api) -> Answer {
    check!(api.require("manage_options"));

    let ran = crate::console::cron_all(true).await?;

    Ok(Ok(Out::One(json!({ "ran": ran }))))
}

/// The network's sites: `GET` lists them, `POST` adds one, `PATCH` renames one, and `DELETE` removes one with `force`.
/// Only a network that is on (`WORDR_MULTISITE`, then `wordr multisite-init`) has sites to manage.
async fn sites(api: &Api, id: Option<&str>) -> Answer {
    check!(api.require("manage_network"));

    if !site::multisite() {
        return Ok(Err(invalid(
            "Multisite is off. Set WORDR_MULTISITE=true and run wordr multisite-init first.",
        )));
    }

    let Some(id) = id else {
        if api.reading() {
            let sites = site::all().await?;
            return Ok(Ok(Out::All(
                sites
                    .iter()
                    .map(|blog| json!({ "id": blog.id, "domain": blog.domain, "path": blog.path }))
                    .collect(),
            )));
        }

        let me = check!(api.require("manage_network"));
        let owner = match api.text("owner") {
            Some(login) => match users::find_by_login(&login).await? {
                Some(user) => user.id,
                None => return Ok(Err(invalid("No user has that login."))),
            },
            None => me.id,
        };
        let domain = api.text("domain").unwrap_or_default();
        let folder = api.text("path").unwrap_or_default();
        let title = api.text("title").unwrap_or_default();

        return Ok(match network::create_site(&domain, &folder, &title, owner).await? {
            Ok(made) => Ok(Out::Created(json!({ "id": made, "domain": domain, "path": folder }))),
            Err(reason) => Err(invalid(reason)),
        });
    };

    let Ok(id) = id.parse::<i64>() else {
        return Ok(Err(not_found()));
    };
    if !site::all().await?.iter().any(|blog| blog.id == id) {
        return Ok(Err(not_found()));
    }

    if api.deleting() {
        if !api.flag("force") {
            return Ok(Err(Fail(
                501,
                "rest_trash_not_supported",
                "Sites are not trashed. Set 'force=true' to delete.",
            )));
        }
        return Ok(match network::delete_site(id).await? {
            Ok(()) => Ok(Out::One(json!({ "deleted": true, "id": id }))),
            Err(reason) => Err(invalid(reason)),
        });
    }

    if api.reading() {
        let Some(blog) = site::all().await?.into_iter().find(|blog| blog.id == id) else {
            return Ok(Err(not_found()));
        };
        return Ok(Ok(Out::One(
            json!({ "id": blog.id, "domain": blog.domain, "path": blog.path }),
        )));
    }

    let domain = api.text("domain").unwrap_or_default();
    let title = api.text("title").unwrap_or_default();
    if domain.trim().is_empty() {
        return Ok(Err(invalid("A domain is required.")));
    }

    Ok(match network::update_site(id, &domain, &title).await? {
        Ok(()) => Ok(Out::One(json!({ "id": id, "domain": domain }))),
        Err(reason) => Err(invalid(reason)),
    })
}
