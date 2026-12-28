//! Creating the network and its sites.

use crate::wordr::NewId;
use laravel::db;

use super::{options, schema, site, terms, users};

fn connection() -> laravel::Result<db::Connection> {
    db::connection(&laravel::config().database.default)
}

pub fn is_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 200
        && domain
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-'))
}

/// Creates the site list, with the existing site as site 1.
pub async fn init(domain: &str) -> laravel::Result<()> {
    let table = format!("{}blogs", site::base_prefix());
    let connection = connection()?;

    if !connection.schema().has_table(&table).await? {
        connection
            .schema()
            .create(&table, |t| {
                t.big_increments("blog_id");
                t.big_integer("site_id").default(1);
                t.string("domain").length(200).default("");
                t.string("path").length(100).default("/");
                t.string("registered").length(19).default("");
                t.string("last_updated").length(19).default("");
            })
            .await?;
    }

    let count = crate::wordr::sql("SELECT COUNT(*) FROM wordr_blogs")?
        .scalar::<i64>()
        .await?
        .unwrap_or(0);

    if count == 0 {
        let now = super::now();
        crate::wordr::sql(
            "INSERT INTO wordr_blogs (site_id, domain, path, registered, last_updated) VALUES (1, ?, '/', ?, ?)",
        )?
        .bind(domain)
        .bind(&now)
        .bind(&now)
        .insert()
        .await?;
    }

    Ok(())
}

/// First path segments that already mean something on the main site.
const RESERVED: [&str; 11] = [
    "wordr-admin",
    "wordr-content",
    "wordr-json",
    "wordr-login",
    "wordr-logout",
    "feed",
    "category",
    "tag",
    "author",
    "blog",
    "page",
];

/// `name`, `/name` or `/name/` as `/name/`; empty as `/`.
async fn site_path(folder: &str) -> laravel::Result<Result<String, &'static str>> {
    let name = folder.trim().trim_matches('/').to_ascii_lowercase();

    if name.is_empty() {
        return Ok(Ok("/".to_owned()));
    }

    let taken = site::scope(1, super::posts::find_by_slug(&name)).await?.is_some()
        || site::scope(1, super::admin_path::current()).await? == name;

    if !super::content_dir::is_slug(&name) || RESERVED.contains(&name.as_str()) || taken {
        return Ok(Err("That folder name is not available."));
    }

    Ok(Ok(format!("/{name}/")))
}

/// Creates the tables, options and first category of a new site.
pub async fn create_site(
    domain: &str,
    folder: &str,
    title: &str,
    owner: i64,
) -> laravel::Result<Result<i64, &'static str>> {
    let domain = domain.trim().to_ascii_lowercase();

    if !is_domain(&domain) {
        return Ok(Err("Enter a host name such as blog.example.com."));
    }

    let path = match site_path(folder).await? {
        Ok(path) => path,
        Err(reason) => return Ok(Err(reason)),
    };

    if site::all()
        .await?
        .iter()
        .any(|blog| blog.domain == domain && blog.path == path)
    {
        return Ok(Err("That address is already used."));
    }

    // WordPress looks a site up by host and path, inside network 1.
    let now = super::now();
    let id = crate::wordr::sql(
        "INSERT INTO wordr_blogs (site_id, domain, path, registered, last_updated) VALUES (1, ?, ?, ?, ?)",
    )?
    .bind(&domain)
    .bind(&path)
    .bind(&now)
    .bind(&now)
    .new_id()
    .await?;
    let title = if title.trim().is_empty() {
        domain.clone()
    } else {
        title.trim().to_owned()
    };
    let main_home = site::scope(1, options::get_or("home", "")).await?;
    let scheme = main_home
        .split_once("://")
        .map_or("http", |(scheme, _)| scheme)
        .to_owned();

    // Role definitions, which WordPress keeps in each site's options.
    let roles = site::scope(1, options::get_or(&format!("{}user_roles", site::base_prefix()), "")).await?;

    let connection = connection()?;
    schema::create_tables!(&connection, id);

    site::scope(id, async {
        let home = format!("{scheme}://{domain}{}", path.trim_end_matches('/'));

        for (name, value) in [
            ("blogname", title.as_str()),
            ("blogdescription", "Just another WordR site"),
            ("home", home.as_str()),
            ("siteurl", home.as_str()),
            ("posts_per_page", "10"),
        ] {
            options::set(name, value).await?;
        }

        if !roles.is_empty() {
            options::set(&format!("{}user_roles", site::prefix_of(id)), &roles).await?;
        }

        terms::ensure("category", "Uncategorized").await?;
        users::set_role(owner, "administrator").await
    })
    .await?;

    Ok(Ok(id))
}

pub const PLUGINS: &str = "wordr_network_plugins";

/// The plugins active on every site, kept with the main site's options.
pub async fn plugins() -> laravel::Result<Vec<String>> {
    if !site::multisite() {
        return Ok(Vec::new());
    }

    site::scope(1, options::list(PLUGINS)).await
}

pub async fn toggle_plugin(slug: &str, active: bool) -> laravel::Result<()> {
    let mut list = plugins().await?;
    list.retain(|item| item != slug);

    if active {
        list.push(slug.to_owned());
    }

    let value = serde_json::to_string(&list)?;
    site::scope(1, options::set(PLUGINS, &value)).await
}

async fn exists(id: i64) -> laravel::Result<bool> {
    Ok(site::all().await?.iter().any(|blog| blog.id == id))
}

/// Changes a site's host name and title.
pub async fn update_site(id: i64, domain: &str, title: &str) -> laravel::Result<Result<(), &'static str>> {
    let domain = domain.trim().to_ascii_lowercase();

    if !exists(id).await? {
        return Ok(Err("No such site."));
    }
    if !is_domain(&domain) {
        return Ok(Err("Enter a host name such as blog.example.com."));
    }
    let blogs = site::all().await?;
    let path = blogs
        .iter()
        .find(|blog| blog.id == id)
        .map(|blog| blog.path.clone())
        .unwrap_or_else(|| "/".to_owned());

    if blogs
        .iter()
        .any(|blog| blog.id != id && blog.domain == domain && blog.path == path)
    {
        return Ok(Err("That address is already used."));
    }

    crate::wordr::sql("UPDATE wordr_blogs SET domain = ? WHERE blog_id = ?")?
        .bind(&domain)
        .bind(id)
        .update()
        .await?;

    site::scope(id, async {
        let home = options::get_or("home", "").await?;
        let scheme = home.split_once("://").map_or("http", |(scheme, _)| scheme);
        let home = format!("{scheme}://{domain}{}", path.trim_end_matches('/'));
        options::set("home", &home).await?;
        options::set("siteurl", &home).await?;

        if !title.trim().is_empty() {
            options::set("blogname", title.trim()).await?;
        }

        Ok::<_, laravel::Error>(())
    })
    .await?;

    Ok(Ok(()))
}

/// Drops a site's tables, roles and uploads. The main site cannot be deleted.
pub async fn delete_site(id: i64) -> laravel::Result<Result<(), &'static str>> {
    if id <= 1 || !exists(id).await? {
        return Ok(Err("The main site cannot be deleted."));
    }

    let prefix = site::prefix_of(id);

    for table in site::SITE_TABLES {
        // The prefix is validated configuration plus a number.
        connection()?
            .query(db::AssertSqlSafe(format!("DROP TABLE IF EXISTS {prefix}{table}")))
            .update()
            .await?;
    }

    crate::wordr::sql("DELETE FROM wordr_usermeta WHERE meta_key = ?")?
        .bind(format!("{prefix}capabilities"))
        .delete()
        .await?;
    crate::wordr::sql("DELETE FROM wordr_blogs WHERE blog_id = ?")?
        .bind(id)
        .delete()
        .await?;

    let uploads = super::content_dir::uploads().join("sites").join(id.to_string());

    if uploads.is_dir() {
        std::fs::remove_dir_all(uploads)?;
    }

    Ok(Ok(()))
}
