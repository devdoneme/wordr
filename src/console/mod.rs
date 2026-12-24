use std::path::PathBuf;

use laravel::console::{Console, command};
use laravel::schedule::{self, Schedule};

use crate::config::Content;
use crate::plugins;
use crate::themes::{self, Theme};
use crate::wordr::packages::{self, Kind};
use crate::wordr::{admin_path, content_dir, cron, format, network, options, posts, selfupdate, site, terms, users};

/// Create a new theme in wordr-content/themes.
#[command("create-theme")]
pub async fn create_theme(
    /// Theme name, e.g. "My Theme".
    name: String,
    /// Inherit templates from this theme.
    #[arg(long)]
    parent: Option<String>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let slug = format::slugify(&name);
    let dir = content_dir::themes().join(&slug);

    if let Some(parent) = &parent
        && !(content_dir::is_slug(parent) && content_dir::themes().join(parent).is_dir())
    {
        console.error(format!("Parent theme `{parent}` does not exist."));
        return Ok(1);
    }

    // A child theme starts empty so that it inherits every template...
    let files: Vec<(&str, String)> = themes::STUB
        .iter()
        .filter(|(file, _)| parent.is_none() || matches!(*file, "theme.toml" | "style.css" | "functions.rhai"))
        .map(|(file, source)| {
            let mut content = source.replace("__NAME__", &toml_safe(&name));

            if let (Some(parent), "theme.toml") = (&parent, *file) {
                content = content.replace("# parent = \"default\"", &format!("parent = \"{parent}\""));
            }

            (*file, content)
        })
        .collect();

    if !scaffold(&slug, &dir, &files, console)? {
        return Ok(1);
    }

    console.line(format!("Activate it with: wordr theme-activate {slug}"));
    Ok(0)
}

/// Create a new plugin in wordr-content/plugins.
#[command("create-plugin")]
pub async fn create_plugin(
    /// Plugin name, e.g. "Contact Form".
    name: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    let slug = format::slugify(&name);
    let dir = content_dir::plugins().join(&slug);
    let files = [
        ("plugin.rhai", include_str!("../../stubs/plugin/plugin.rhai")),
        ("README.md", include_str!("../../stubs/plugin/README.md")),
    ]
    .map(|(file, source)| {
        (
            file,
            source.replace("__NAME__", &toml_safe(&name)).replace("__SLUG__", &slug),
        )
    });

    if !scaffold(&slug, &dir, &files, console)? {
        return Ok(1);
    }

    console.line(format!("Activate it with: wordr plugin-activate {slug}"));
    Ok(0)
}

/// Keeps a name on one line and inside a quoted TOML string.
fn toml_safe(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | '\\'))
        .collect()
}

fn scaffold(slug: &str, dir: &PathBuf, files: &[(&str, String)], console: &mut Console) -> laravel::Result<bool> {
    if !content_dir::is_slug(slug) {
        console.error("The name needs at least one letter or number.");
        return Ok(false);
    }

    if dir.exists() {
        console.error(format!("{} already exists.", dir.display()));
        return Ok(false);
    }

    std::fs::create_dir_all(dir)?;

    for (file, content) in files {
        std::fs::write(dir.join(file), content)?;
    }

    console.success(format!("Created {}", dir.display()));
    Ok(true)
}

/// Set up a new site: administrator account, options and starter content.
#[command("wordr-install")]
pub async fn wordr_install(
    #[arg(long, default_value = "My WordR Site")] title: String,
    #[arg(long, default_value = "admin")] admin: String,
    #[arg(long, default_value = "admin@example.com")] email: String,
    /// Generated and printed when omitted.
    #[arg(long)]
    password: Option<String>,
    #[arg(long, default_value = "http://127.0.0.1:8000")] url: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    if users::count().await? > 0 {
        console.error("This site is already installed.");
        return Ok(1);
    }

    let generated = password.is_none();
    let password = match password {
        Some(password) => password,
        None => users::random_token()?,
    };
    let author_id = users::create(&admin, &email, &password, "administrator").await?;
    users::set_url(author_id, url.trim_end_matches('/')).await?;

    for (name, value) in [
        ("blogname", title.as_str()),
        ("admin_email", email.as_str()),
        ("blogdescription", "Just another WordR site"),
        ("home", url.trim_end_matches('/')),
        ("siteurl", url.trim_end_matches('/')),
        ("posts_per_page", "10"),
        ("wordr_theme", themes::DEFAULT),
    ] {
        options::set(name, value).await?;
    }

    let uncategorized = terms::ensure("category", "Uncategorized").await?;
    let draft = posts::Draft {
        author_id,
        post_type: "post",
        title: "Hello world!",
        content: "Welcome to WordR. This is your first post. Edit or delete it, then start writing!",
        excerpt: "",
        slug: "hello-world",
        status: "publish",
        comment_status: "open",
        date: None,
    };
    let post_id = posts::insert(&draft).await?;
    terms::sync(post_id, &["category"], &[uncategorized]).await?;
    posts::insert(&posts::Draft {
        post_type: "page",
        title: "Sample Page",
        content: "This is an example page.",
        slug: "sample-page",
        comment_status: "closed",
        ..draft
    })
    .await?;

    console.success(format!("Installed. Log in at {url}/wordr-login as `{admin}`."));

    if generated {
        console.line(format!("Password: {password}"));
    }

    Ok(0)
}

/// Activate a plugin.
#[command("plugin-activate")]
pub async fn plugin_activate(
    slug: String,
    /// On every site of the network.
    #[arg(long)]
    network: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if !plugins::installed().iter().any(|plugin| plugin.slug == slug) {
        console.error(format!("Plugin `{slug}` is not installed."));
        return Ok(1);
    }

    if network {
        network::toggle_plugin(&slug, true).await?;
    } else {
        toggle_plugin(&slug, true).await?;
    }
    console.success(format!("Activated {slug}."));
    Ok(0)
}

/// Deactivate a plugin.
#[command("plugin-deactivate")]
pub async fn plugin_deactivate(slug: String, #[arg(long)] network: bool, console: &mut Console) -> laravel::Result<()> {
    if network {
        network::toggle_plugin(&slug, false).await?;
    } else {
        toggle_plugin(&slug, false).await?;
    }
    console.success(format!("Deactivated {slug}."));
    Ok(())
}

pub async fn toggle_plugin(slug: &str, active: bool) -> laravel::Result<()> {
    let mut list = options::list("wordr_active_plugins").await?;
    list.retain(|item| item != slug);

    if active {
        list.push(slug.to_owned());
    }

    options::set("wordr_active_plugins", &serde_json::to_string(&list)?).await
}

/// Activate a theme.
#[command("theme-activate")]
pub async fn theme_activate(slug: String, console: &mut Console) -> laravel::Result<u8> {
    if !themes::installed().iter().any(|theme| theme.slug == slug) {
        console.error(format!("Theme `{slug}` is not installed."));
        return Ok(1);
    }

    options::set("wordr_theme", &Theme::named(&slug).slug).await?;
    console.success(format!("Activated {slug}."));
    Ok(0)
}

/// Create an application password for the REST API.
#[command("user-app-password")]
pub async fn user_app_password(login: String, console: &mut Console) -> laravel::Result<u8> {
    let Some(user) = users::find_by_login(&login).await? else {
        console.error(format!("User `{login}` does not exist."));
        return Ok(1);
    };

    console.line(users::create_app_password(user.id).await?);
    Ok(0)
}

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.call(run_due_events).every_minute();
}

/// Runs due events on every site.
async fn run_due_events() -> laravel::Result<()> {
    cron_all(false).await.map(drop)
}

async fn cron_all(force: bool) -> laravel::Result<Vec<String>> {
    if !site::multisite() {
        return cron::tick(force).await;
    }

    let mut ran = Vec::new();

    for blog in site::all().await? {
        let events = site::scope(blog.id, cron::tick(force)).await?;
        ran.extend(events.into_iter().map(|event| format!("{}{}: {event}", blog.domain, blog.path)));
    }

    Ok(ran)
}

/// Run whatever scheduled work is due.
#[command("cron")]
pub async fn run_cron(console: &mut Console) -> laravel::Result<()> {
    let ran = cron_all(true).await?;

    console.success(if ran.is_empty() { "Nothing was due.".to_owned() } else { format!("Ran: {}", ran.join(", ")) });
    Ok(())
}

/// Turn this install into a network of sites (set WORDR_MULTISITE=true too).
#[command("multisite-init")]
pub async fn multisite_init(
    /// Host name of the existing site, e.g. example.com.
    domain: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    let domain = domain.to_ascii_lowercase();

    if !network::is_domain(&domain) {
        console.error("Enter a host name such as example.com.");
        return Ok(1);
    }

    network::init(&domain).await?;
    console.success("The network is ready. Set WORDR_MULTISITE=true, then add sites with `wordr site-create`.");
    Ok(0)
}

/// Show where the admin is, or move it; `wordr-admin` puts it back.
#[command("admin-path")]
pub async fn admin_path_command(
    /// The new address, without slashes.
    path: Option<String>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let id = laravel::config().section::<crate::config::Content>().site.unwrap_or(1);

    site::scope(id, async {
        if let Some(path) = path
            && let Err(reason) = admin_path::set(&path).await?
        {
            console.error(reason);
            return Ok(1);
        }

        console.line(format!("{}/{}", options::get_or("home", "").await?, admin_path::current().await?));

        Ok(0)
    })
    .await
}

/// Add a site to the network.
#[command("site-create")]
pub async fn site_create(
    /// Host name, e.g. blog.example.com.
    domain: String,
    #[arg(long, default_value = "")] title: String,
    /// Sub-directory, for a site at host/folder.
    #[arg(long, default_value = "")] path: String,
    /// Login of the site's administrator.
    #[arg(long, default_value = "admin")] owner: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    if !site::multisite() {
        console.error("Set WORDR_MULTISITE=true and run `wordr multisite-init` first.");
        return Ok(1);
    }

    let Some(user) = users::find_by_login(&owner).await? else {
        console.error(format!("User `{owner}` does not exist."));
        return Ok(1);
    };

    match network::create_site(&domain, &path, &title, user.id).await? {
        Ok(id) => {
            console.success(format!("Created site {id}."));
            Ok(0)
        }
        Err(reason) => {
            console.error(reason);
            Ok(1)
        }
    }
}

fn install(kind: Kind, file: &str, console: &mut Console) -> u8 {
    let installed = std::fs::read(file).and_then(|bytes| packages::install(kind, &bytes, file, None));

    match installed {
        Ok(slug) => {
            console.success(format!("Installed {slug}."));
            0
        }
        Err(error) => {
            console.error(format!("Not installed: {error}"));
            1
        }
    }
}

async fn remove(kind: Kind, slug: &str, console: &mut Console) -> laravel::Result<u8> {
    if !packages::delete(kind, slug).await? {
        console.error(format!("`{slug}` is not installed or still active."));
        return Ok(1);
    }

    console.success(format!("Deleted {slug}."));
    Ok(0)
}

async fn upgrade(kind: Kind, slug: &str, console: &mut Console) -> laravel::Result<u8> {
    match packages::update(kind, slug).await {
        Ok(Some(version)) => console.success(format!("Updated {slug} to {version}.")),
        Ok(None) => console.line("Already up to date, or it declares no Update URI."),
        Err(error) => {
            console.error(format!("Update failed: {error}"));
            return Ok(1);
        }
    }

    Ok(0)
}

/// Install a plugin from a zip file.
#[command("plugin-install")]
pub async fn plugin_install(file: String, console: &mut Console) -> laravel::Result<u8> {
    Ok(install(Kind::Plugin, &file, console))
}

/// Install a theme from a zip file.
#[command("theme-install")]
pub async fn theme_install(file: String, console: &mut Console) -> laravel::Result<u8> {
    Ok(install(Kind::Theme, &file, console))
}

/// Delete an inactive plugin.
#[command("plugin-delete")]
pub async fn plugin_delete(slug: String, console: &mut Console) -> laravel::Result<u8> {
    remove(Kind::Plugin, &slug, console).await
}

/// Delete an inactive theme.
#[command("theme-delete")]
pub async fn theme_delete(slug: String, console: &mut Console) -> laravel::Result<u8> {
    remove(Kind::Theme, &slug, console).await
}

/// Update a plugin from its Update URI.
#[command("plugin-update")]
pub async fn plugin_update(slug: String, console: &mut Console) -> laravel::Result<u8> {
    upgrade(Kind::Plugin, &slug, console).await
}

/// Update a theme from its Update URI.
#[command("theme-update")]
pub async fn theme_update(slug: String, console: &mut Console) -> laravel::Result<u8> {
    upgrade(Kind::Theme, &slug, console).await
}

/// Replace this program with the release named at WORDR_UPDATE_URL.
#[command("self-update")]
pub async fn self_update(console: &mut Console) -> laravel::Result<u8> {
    let Some(url) = laravel::config().section::<Content>().update_url.clone() else {
        console.error("Set WORDR_UPDATE_URL to your release manifest.");
        return Ok(1);
    };

    match selfupdate::fetch(&url, env!("CARGO_PKG_VERSION")).await {
        Ok(Some((version, bytes))) => {
            selfupdate::replace(&std::env::current_exe()?, &bytes)?;
            console.success(format!("Updated to {version}. Restart the server."));
            Ok(0)
        }
        Ok(None) => {
            console.line("Already up to date.");
            Ok(0)
        }
        Err(error) => {
            console.error(format!("Update failed: {error}"));
            Ok(1)
        }
    }
}
