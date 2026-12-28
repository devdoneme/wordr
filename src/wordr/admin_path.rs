//! The address of the admin screens. It is `wordr-admin` unless the site says
//! otherwise, in Settings, with `wordr admin-path` or with `WORDR_ADMIN_PATH`.
//! Routes keep their names; requests and links are translated here.

use laravel::http::{Next, middleware};
use laravel::prelude::*;

use super::{options, site};
use crate::config::Content;

pub const DEFAULT: &str = "wordr-admin";

/// The session key of the URL token. Admin pages answer only with it in their address (`?k=`), so a scan that
/// does not hold a signed-in session cannot reach them. It is new at each sign-in and separate from CSRF.
const URL_TOKEN: &str = "wordr_url_token";

/// A new token: 32 random bytes, in hex.
pub fn fresh_token() -> laravel::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;

    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Gives the session a new token at sign-in.
pub fn renew_token(session: &Session) -> laravel::Result<()> {
    session.put(URL_TOKEN, fresh_token()?);

    Ok(())
}

/// The session's token, made now when the session has none yet.
pub fn token_of(session: &Session) -> laravel::Result<String> {
    match session.get::<String>(URL_TOKEN) {
        Some(token) => Ok(token),
        None => {
            renew_token(session)?;
            Ok(session.get::<String>(URL_TOKEN).unwrap_or_default())
        }
    }
}

/// `path` with `k=token` added to its query, so the admin page answers.
pub fn with_token(path: &str, token: &str) -> String {
    match path.contains('?') {
        true => format!("{path}&k={token}"),
        false => format!("{path}?k={token}"),
    }
}

/// The value of one query parameter, read exactly, so `xk=` does not match `k=`.
pub fn query_value(query: Option<&str>, key: &str) -> Option<String> {
    query?
        .split('&')
        .find_map(|pair| Some(pair.strip_prefix(key)?.strip_prefix('=')?.to_owned()))
}

/// Compares two tokens without stopping at the first different byte.
pub fn same_token(given: &str, expected: &str) -> bool {
    given.len() == expected.len()
        && given
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

const OPTION: &str = "admin_path";

/// First path segments that already mean something.
const TAKEN: [&str; 12] = [
    "wordr-content",
    "wordr-json",
    "wordr-login",
    "wordr-logout",
    "wordr-comments-post",
    "wordr-postpass",
    "feed",
    "category",
    "tag",
    "author",
    "up",
    "xmlrpc",
];

fn well_formed(name: &str) -> bool {
    (3..=40).contains(&name.len())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
        // Numbers would collide with date permalinks.
        && name.chars().any(|c| c.is_ascii_alphabetic())
        && !TAKEN.contains(&name)
}

/// The path in use, without slashes.
pub async fn current() -> laravel::Result<String> {
    let chosen = match options::get(OPTION).await? {
        Some(name) if !name.is_empty() => Some(name),
        _ => laravel::config().section::<Content>().admin_path.clone(),
    };

    Ok(chosen
        .map(|name| name.trim_matches('/').to_owned())
        .filter(|name| well_formed(name))
        .unwrap_or_else(|| DEFAULT.to_owned()))
}

/// Saves a new path. An empty one goes back to the default.
pub async fn set(name: &str) -> laravel::Result<Result<(), &'static str>> {
    let name = name.trim().trim_matches('/').to_ascii_lowercase();

    if !name.is_empty() && name != DEFAULT {
        if !well_formed(&name) {
            return Ok(Err("Use 3 to 40 letters, digits, - or _, not a reserved word."));
        }

        let content = super::posts::find_by_slug(&name).await?.is_some();
        let folder = site::multisite()
            && site::all()
                .await?
                .iter()
                .any(|blog| blog.folder().trim_start_matches('/') == name);

        if content || folder {
            return Ok(Err("A page or a site already uses that address."));
        }
    }

    options::set(OPTION, &name).await?;

    Ok(Ok(()))
}

/// `path` with its `/from` prefix replaced by `/to`, if it has that prefix.
fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = path.strip_prefix('/')?.strip_prefix(from)?;

    (rest.is_empty() || rest.starts_with(['/', '?', '#'])).then(|| format!("/{to}{rest}"))
}

/// Serves the admin at the chosen path and hides the default one.
#[middleware]
pub async fn admin_path(request: Request, next: Next) -> laravel::Result<Response> {
    let custom = current().await?;

    if custom == DEFAULT {
        let changed_here = request.uri().path().starts_with("/wordr-admin/settings");
        let response = next.run(request).await;

        // Saving the settings can move the admin: follow it.
        return if changed_here {
            follow(response, false).await
        } else {
            Ok(response)
        };
    }

    let path = request.uri().path().to_owned();
    let inside = moved(&path, &custom, DEFAULT);
    // An address nothing answers, so the old one looks like any other missing page.
    let hidden = moved(&path, DEFAULT, &custom).map(|_| "/wordr-not-found".to_owned());
    let in_admin = inside.is_some();

    let response = match inside.or(hidden) {
        Some(target) => {
            let mut http = request.into_http();
            let target = match http.uri().query() {
                Some(query) => format!("{target}?{query}"),
                None => target,
            };
            let mut parts = http.uri().clone().into_parts();
            parts.path_and_query = Some(target.parse().map_err(std::io::Error::other)?);
            *http.uri_mut() = laravel::axum::http::Uri::from_parts(parts).map_err(std::io::Error::other)?;

            next.run(Request::from_http(http)).await
        }
        None => next.run(request).await,
    };

    // Only admin pages have their links translated, so a public page can never
    // reveal the path. Redirects, such as the one after signing in, always are.
    follow(response, in_admin).await
}

async fn follow(response: Response, in_html: bool) -> laravel::Result<Response> {
    let custom = current().await?;

    if custom == DEFAULT {
        return Ok(response);
    }

    site::rewrite(response, in_html, |address| moved(address, DEFAULT, &custom)).await
}

/// The admin address `address` with the session's token, when it is an admin address that has none yet.
pub fn token_link(address: &str, token: &str) -> Option<String> {
    let admin = moved(address, DEFAULT, DEFAULT).is_some();
    let tokened = query_value(address.split_once('?').map(|(_, query)| query), "k").is_some();

    (admin && !tokened).then(|| with_token(address, token))
}

#[cfg(test)]
mod tests {
    use super::{moved, well_formed};

    #[test]
    fn only_the_whole_segment_moves() {
        assert_eq!(
            moved("/wordr-admin/edit?x=1", "wordr-admin", "desk").as_deref(),
            Some("/desk/edit?x=1")
        );
        assert_eq!(moved("/wordr-admin", "wordr-admin", "desk").as_deref(), Some("/desk"));
        assert_eq!(moved("/wordr-administrator", "wordr-admin", "desk"), None);
        assert!(well_formed("quan-tri") && !well_formed("2026") && !well_formed("wordr-json") && !well_formed("a/b"));
    }
}
