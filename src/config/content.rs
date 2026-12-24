use laravel::config::Section;

#[derive(Clone, Section)]
pub struct Content {
    /// Where themes, plugins and uploads live.
    #[env("WORDR_CONTENT_DIR")]
    pub dir: Option<String>,

    /// Database table prefix, `wordr_` when unset.
    #[env("WORDR_TABLE_PREFIX")]
    pub table_prefix: Option<String>,

    /// Serve several sites, chosen by host name. Run `wordr multisite-init` first.
    #[env("WORDR_MULTISITE")]
    pub multisite: Option<String>,

    /// Which site console commands act on.
    #[env("WORDR_SITE")]
    pub site: Option<i64>,

    /// Where the admin screens are served, `wordr-admin` when unset. A path saved
    /// in Settings or with `wordr admin-path` comes first.
    #[env("WORDR_ADMIN_PATH")]
    pub admin_path: Option<String>,

    /// Release manifest that `wordr self-update` reads.
    #[env("WORDR_UPDATE_URL")]
    pub update_url: Option<String>,
}
