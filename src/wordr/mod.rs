pub mod admin_color;
pub mod admin_path;
pub mod analytics;
pub mod bots;
pub mod comments;
pub mod scripts;
pub mod dialect;
pub mod i18n;
pub mod security;
pub mod seo;
pub mod layout;
pub mod cron;
pub mod customize;
pub mod mail;
pub mod media;
pub mod menus;
pub mod packages;
pub mod widgets;
pub mod meta;
pub mod network;
pub mod oembed;
pub mod selfupdate;
pub mod php;
pub mod schema;
pub mod site;
pub mod time;
pub mod types;
pub mod content_dir;
pub mod format;
pub mod options;
pub mod posts;
pub mod terms;
pub mod users;

/// Every query goes through here so that its table names follow the current
/// site. Write `?` placeholders and bind values; never format input into SQL.
pub fn sql(query: impl AsRef<str>) -> laravel::Result<laravel::db::Query<'static>> {
    let connection = laravel::db::connection(&laravel::config().database.default)?;
    let mut query = site::prefixed(query.as_ref(), &site::base_prefix(), &site::prefix_of(site::id()));

    if connection.driver() == laravel::db::Driver::Postgres {
        query = dialect::postgres(&query);
    }

    Ok(connection.query(laravel::db::AssertSqlSafe(query)))
}

pub use dialect::NewId;
pub use time::now;
