//! Site security settings: sign-in lockout, password length, what is exposed,
//! whether code may be changed from the web, and response headers.

use std::net::IpAddr;

use laravel::http::{IntoResponse, Method, Next, StatusCode, middleware};
use laravel::prelude::*;

use super::users::{self, User};
use super::{bots, options};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Settings {
    /// Wrong passwords from one address before an account locks; 0 turns it off.
    pub attempts: i64,
    pub lockout_minutes: i64,
    pub password_min: usize,
    pub xmlrpc: bool,
    pub hide_users: bool,
    pub lock_files: bool,
    pub hsts: bool,
}

async fn number(name: &str, default: i64, min: i64, max: i64) -> laravel::Result<i64> {
    Ok(options::get_or(name, &default.to_string())
        .await?
        .parse()
        .unwrap_or(default)
        .clamp(min, max))
}

async fn flag(name: &str, default: bool) -> laravel::Result<bool> {
    Ok(options::get_or(name, if default { "1" } else { "0" }).await? == "1")
}

pub async fn settings() -> laravel::Result<Settings> {
    Ok(Settings {
        attempts: number("security_attempts", 5, 0, 50).await?,
        lockout_minutes: number("security_lockout_minutes", 15, 1, 1440).await?,
        password_min: password_min().await?,
        xmlrpc: flag("security_xmlrpc", true).await?,
        hide_users: hide_users().await?,
        lock_files: files_locked().await?,
        hsts: flag("security_hsts", false).await?,
    })
}

pub async fn password_min() -> laravel::Result<usize> {
    Ok(number("security_password_min", 8, 8, 64).await? as usize)
}

pub async fn hide_users() -> laravel::Result<bool> {
    flag("security_hide_users", false).await
}

pub async fn files_locked() -> laravel::Result<bool> {
    flag("security_lock_files", false).await
}

/// The account for this name and password, unless it is wrong or locked for
/// this address. Both look the same, so accounts cannot be discovered.
pub async fn sign_in(ip: Option<IpAddr>, login: &str, password: &str) -> laravel::Result<Option<User>> {
    let Some(user) = users::find_by_login(login).await? else {
        return Ok(None);
    };
    let allowed = number("security_attempts", 5, 0, 50).await?;
    let window = number("security_lockout_minutes", 15, 1, 1440).await? * 60;
    let now = laravel::now().timestamp().as_second();
    // Per address, so a stranger cannot lock the owner out from elsewhere.
    let key = format!(
        "_login_fail_{}",
        &users::sha256(&ip.map(|ip| ip.to_string()).unwrap_or_default())[..16]
    );
    let failures = users::meta(user.id, &key)
        .await?
        .and_then(|stored| {
            let (count, at) = stored.split_once(':')?;
            (now - at.parse::<i64>().ok()? < window).then(|| count.parse::<i64>().ok())?
        })
        .unwrap_or(0);

    if allowed > 0 && failures >= allowed {
        return Ok(None);
    }

    if users::check_password(password, &user.pass) {
        users::set_meta(user.id, &key, "0:0").await?;
        return Ok(Some(user));
    }

    if allowed > 0 {
        users::set_meta(user.id, &key, &format!("{}:{now}", failures + 1)).await?;
    }

    Ok(None)
}

/// Screens and calls that change code on the server.
fn changes_files(method: &Method, path: &str) -> bool {
    let admin = path.strip_prefix("/wordr-admin/").is_some_and(|rest| {
        ["theme-editor", "site-editor", "install/", "package/"]
            .iter()
            .any(|start| rest.starts_with(start))
            && !rest.starts_with("site-editor/preview")
    });
    let rest = path.contains("/wordr/v2/plugins") && method == Method::DELETE;
    // Installing, updating and deleting themes and plugins over REST is what the admin does, so the same lock applies.
    let packages = (path.contains("/wordr/v2/themes") || path.contains("/wordr/v2/plugins"))
        && (method == Method::DELETE
            || (method == Method::POST
                && (path.ends_with("/update")
                    || path.ends_with("/wordr/v2/themes")
                    || path.ends_with("/wordr/v2/plugins"))));
    // Theme files and templates are code too, so the REST API writes them only when the web may.
    let code = path.contains("/wordr/v2/themes/") && path.contains("/files")
        || path.contains("/wordr/v2/templates")
        || path.contains("/wordr/v2/template-parts");

    (admin && method == Method::POST) || rest || packages || (code && method != Method::GET)
}

/// Enforces the lock on code changes and XML-RPC, and adds headers.
#[middleware]
pub async fn guard(request: Request, next: Next) -> laravel::Result<Response> {
    let path = request.uri().path().to_owned();

    if path == "/xmlrpc.php" && !flag("security_xmlrpc", true).await? {
        return Ok((StatusCode::FORBIDDEN, "XML-RPC is turned off.").into_response());
    }
    if changes_files(request.method(), &path) && files_locked().await? {
        return Ok((
            StatusCode::FORBIDDEN,
            "Changing code from the web is turned off under Security.",
        )
            .into_response());
    }

    // The sign-in and admin stay open, and robots.txt must be readable to be obeyed.
    let public = !path.starts_with("/wordr-admin") && !path.starts_with("/wordr-login") && path != "/robots.txt";
    let agent = request
        .headers()
        .get("user-agent")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();

    if public && bots::matches(agent, &bots::blocked().await?) {
        return Ok((StatusCode::FORBIDDEN, "This crawler is not allowed.").into_response());
    }

    let hsts = flag("security_hsts", false).await?;
    // Admin addresses carry the URL token, so they send no referrer to other sites.
    let referrer = if path.starts_with("/wordr-admin") {
        "no-referrer"
    } else {
        "strict-origin-when-cross-origin"
    };
    let mut response = next
        .run(request)
        .await
        .with_header("referrer-policy", referrer)
        .with_header("permissions-policy", "camera=(), microphone=(), geolocation=()");

    if hsts {
        response = response.with_header("strict-transport-security", "max-age=31536000");
    }

    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_code_changes_are_locked() {
        assert!(changes_files(&Method::POST, "/wordr-admin/theme-editor"));
        assert!(changes_files(&Method::POST, "/wordr-admin/install/plugin"));
        assert!(changes_files(&Method::DELETE, "/wordr-json/wordr/v2/plugins/a"));
        assert!(changes_files(&Method::POST, "/wordr-json/wordr/v2/themes"));
        assert!(changes_files(&Method::DELETE, "/wordr-json/wordr/v2/themes/a"));
        assert!(changes_files(&Method::POST, "/wordr-json/wordr/v2/themes/a/update"));
        assert!(changes_files(&Method::POST, "/wordr-json/wordr/v2/plugins"));
        assert!(changes_files(
            &Method::POST,
            "/wordr-json/wordr/v2/plugins/a/plugin/update"
        ));
        assert!(!changes_files(&Method::POST, "/wordr-json/wordr/v2/themes/a"));
        assert!(!changes_files(&Method::GET, "/wordr-json/wordr/v2/themes"));
        assert!(!changes_files(&Method::GET, "/wordr-admin/theme-editor"));
        assert!(!changes_files(&Method::POST, "/wordr-admin/site-editor/preview"));
        assert!(!changes_files(&Method::POST, "/wordr-admin/plugins"));
        assert!(changes_files(
            &Method::PUT,
            "/wordr-json/wordr/v2/themes/blog/files/style.css"
        ));
        assert!(changes_files(
            &Method::PATCH,
            "/wordr-json/wordr/v2/templates/blog/single"
        ));
        assert!(!changes_files(
            &Method::GET,
            "/wordr-json/wordr/v2/themes/blog/files/style.css"
        ));
        assert!(!changes_files(
            &Method::PATCH,
            "/wordr-json/wordr/v2/global-styles/blog"
        ));
    }
}
