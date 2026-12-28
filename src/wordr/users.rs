use crate::wordr::NewId;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, Mac};
use laravel::db;
use md5::{Digest, Md5};
use serde::Serialize;
use sha2::{Sha256, Sha384};

use super::site;

pub const ROLES: [&str; 5] = ["administrator", "editor", "author", "contributor", "subscriber"];

#[derive(Debug, Clone, Serialize, db::FromRow)]
pub struct User {
    pub id: i64,
    pub login: String,
    #[serde(skip)]
    pub pass: String,
    pub nicename: String,
    pub email: String,
    pub display_name: String,
    pub capabilities: Option<String>,
    #[serde(skip)]
    pub network_capabilities: Option<String>,
}

impl User {
    /// In a network imported from WordPress, its super admins; otherwise the
    /// administrators of the main site.
    pub fn is_super_admin(&self) -> bool {
        self.network_capabilities
            .as_deref()
            .is_some_and(|capabilities| capabilities.contains("\"administrator\";b:1"))
    }

    pub fn is_member(&self) -> bool {
        self.capabilities.is_some() || self.is_super_admin()
    }

    pub fn role(&self) -> &'static str {
        if self.is_super_admin() {
            return "administrator";
        }

        let capabilities = self.capabilities.as_deref().unwrap_or_default();

        ROLES
            .into_iter()
            .find(|role| capabilities.contains(&format!("\"{role}\";b:1")))
            .unwrap_or("subscriber")
    }

    pub fn can(&self, capability: &str) -> bool {
        // Code is shared by every site, so only the network owner may install it...
        if matches!(capability, "install_code" | "manage_network") {
            return self.is_super_admin();
        }
        if capability == "unfiltered_html" && site::multisite() {
            return self.is_super_admin();
        }
        if !self.is_member() {
            return false;
        }

        let granted: &[&str] = match self.role() {
            "administrator" => return true,
            "editor" => &[
                "read",
                "edit_posts",
                "publish_posts",
                "edit_others_posts",
                "moderate_comments",
                "manage_categories",
                "upload_files",
                "unfiltered_html",
            ],
            "author" => &["read", "edit_posts", "publish_posts", "upload_files"],
            "contributor" => &["read", "edit_posts"],
            _ => &["read"],
        };

        granted.contains(&capability)
    }
}

const SELECT: &str = "SELECT CAST(u.ID AS SIGNED) AS id, u.user_login AS login, u.user_pass AS pass, \
    u.user_nicename AS nicename, u.user_email AS email, u.display_name AS display_name, \
    m.meta_value AS capabilities, s.meta_value AS network_capabilities FROM wordr_users u \
    LEFT JOIN wordr_usermeta m ON m.user_id = u.ID AND m.meta_key = ? \
    LEFT JOIN wordr_usermeta s ON s.user_id = u.ID AND s.meta_key = ?";

/// The usermeta key holding a user's role on the current site.
pub fn capabilities_key() -> String {
    format!("{}capabilities", site::prefix_of(site::id()))
}

fn select(rest: &str) -> laravel::Result<db::Query<'static>> {
    Ok(crate::wordr::sql(format!("{SELECT} {rest}"))?
        .bind(capabilities_key())
        .bind(format!("{}capabilities", site::base_prefix())))
}

pub async fn find(id: i64) -> laravel::Result<Option<User>> {
    let user = select("WHERE u.ID = ?")?.bind(id).select_one_as::<User>().await?;

    super_admins(user).await
}

pub async fn find_by_login(login: &str) -> laravel::Result<Option<User>> {
    let user = select("WHERE u.user_login = ? OR u.user_email = ?")?
        .bind(login)
        .bind(login)
        .select_one_as::<User>()
        .await?;

    super_admins(user).await
}

/// Every account on the installation; see [`User::is_member`] for this site's.
pub async fn all() -> laravel::Result<Vec<User>> {
    let users = select("ORDER BY u.user_login")?.select_as::<User>().await?;

    super_admins(users).await
}

/// WordPress lists a network's super admins, serialized, in `sitemeta`.
async fn network_admin_list() -> laravel::Result<Option<String>> {
    if !site::multisite() {
        return Ok(None);
    }

    let table = format!("{}sitemeta", site::base_prefix());

    if !db::connection(&laravel::config().database.default)?
        .schema()
        .has_table(&table)
        .await?
    {
        return Ok(None);
    }

    crate::wordr::sql(format!("SELECT meta_value FROM {table} WHERE meta_key = ?"))?
        .bind("site_admins")
        .scalar::<String>()
        .await
}

/// Lets that list, where there is one, decide who is a super admin.
async fn super_admins<T>(mut users: T) -> laravel::Result<T>
where
    for<'a> &'a mut T: IntoIterator<Item = &'a mut User>,
{
    let Some(list) = network_admin_list().await? else {
        return Ok(users);
    };

    for user in &mut users {
        let listed = list.contains(&format!("s:{}:\"{}\";", user.login.len(), user.login));
        user.network_capabilities = listed.then(|| "a:1:{s:13:\"administrator\";b:1;}".to_owned());
    }

    Ok(users)
}

pub async fn count() -> laravel::Result<i64> {
    Ok(crate::wordr::sql("SELECT COUNT(*) FROM wordr_users")?
        .scalar::<i64>()
        .await?
        .unwrap_or(0))
}

pub async fn create(login: &str, email: &str, password: &str, role: &str) -> laravel::Result<i64> {
    let pass = hash_password(password)?;
    let nicename = super::format::slugify(login);
    let now = super::now();

    let id = crate::wordr::sql("INSERT INTO wordr_users (user_login, user_pass, user_nicename, user_email, user_registered, display_name) VALUES (?, ?, ?, ?, ?, ?)")?.bind(login).bind(&pass).bind(&nicename).bind(email).bind(&now).bind(login)
    .new_id()
    .await?;

    set_role(id, role).await?;
    set_meta(id, "nickname", login).await?;

    Ok(id)
}

pub async fn set_role(user_id: i64, role: &str) -> laravel::Result<()> {
    let role = ROLES.into_iter().find(|known| *known == role).unwrap_or("subscriber");
    let capabilities = format!("a:1:{{s:{}:\"{role}\";b:1;}}", role.len());

    set_meta(user_id, &capabilities_key(), &capabilities).await
}

/// Takes away a user's role on this site without deleting the account.
pub async fn remove_from_site(user_id: i64) -> laravel::Result<()> {
    let key = capabilities_key();
    crate::wordr::sql("DELETE FROM wordr_usermeta WHERE user_id = ? AND meta_key = ?")?
        .bind(user_id)
        .bind(key)
        .delete()
        .await?;

    Ok(())
}

pub async fn set_display_name(user_id: i64, name: &str) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_users SET display_name = ? WHERE ID = ?")?
        .bind(name)
        .bind(user_id)
        .update()
        .await?;

    Ok(())
}

pub async fn set_email(user_id: i64, email: &str) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_users SET user_email = ? WHERE ID = ?")?
        .bind(email)
        .bind(user_id)
        .update()
        .await?;

    Ok(())
}

pub async fn delete(id: i64, reassign_to: i64) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_posts SET post_author = ? WHERE post_author = ?")?
        .bind(reassign_to)
        .bind(id)
        .update()
        .await?;
    crate::wordr::sql("DELETE FROM wordr_usermeta WHERE user_id = ?")?
        .bind(id)
        .delete()
        .await?;
    crate::wordr::sql("DELETE FROM wordr_users WHERE ID = ?")?
        .bind(id)
        .delete()
        .await?;

    Ok(())
}

pub async fn meta(user_id: i64, key: &str) -> laravel::Result<Option<String>> {
    crate::wordr::sql("SELECT meta_value FROM wordr_usermeta WHERE user_id = ? AND meta_key = ?")?
        .bind(user_id)
        .bind(key)
        .scalar::<String>()
        .await
}

pub async fn set_meta(user_id: i64, key: &str, value: &str) -> laravel::Result<()> {
    crate::wordr::sql("DELETE FROM wordr_usermeta WHERE user_id = ? AND meta_key = ?")?
        .bind(user_id)
        .bind(key)
        .delete()
        .await?;
    crate::wordr::sql("INSERT INTO wordr_usermeta (user_id, meta_key, meta_value) VALUES (?, ?, ?)")?
        .bind(user_id)
        .bind(key)
        .bind(value)
        .insert()
        .await?;

    Ok(())
}

pub async fn set_password(user_id: i64, password: &str) -> laravel::Result<()> {
    let pass = hash_password(password)?;
    crate::wordr::sql("UPDATE wordr_users SET user_pass = ?, user_activation_key = '' WHERE ID = ?")?
        .bind(pass)
        .bind(user_id)
        .update()
        .await?;

    Ok(())
}

/// One application password, as listed; the password itself is not stored.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AppPassword {
    pub uuid: String,
    pub name: String,
    pub created: String,
    /// What the key may do over the REST API: `read`, `edit` or `full`. See `rest_api::scope_allows`.
    #[serde(default = "full_scope")]
    pub scope: String,
    /// A disabled key is refused until it is enabled again.
    #[serde(default)]
    pub disabled: bool,
}

fn full_scope() -> String {
    "full".to_owned()
}

const HASHES: &str = "wordr_app_passwords";
const NAMES: &str = "wordr_app_password_info";

/// Creates an application password for the REST API and returns it once.
pub async fn create_app_password(user_id: i64) -> laravel::Result<String> {
    create_named_app_password(user_id, "Command line").await
}

pub async fn create_named_app_password(user_id: i64, name: &str) -> laravel::Result<String> {
    let password = random_token()?;
    let mut hashes = app_password_hashes(user_id).await?;
    hashes.push(sha256(&password));
    set_meta(user_id, HASHES, &serde_json::to_string(&hashes)?).await?;

    let mut names = app_passwords(user_id).await?;
    let hash = sha256(&password);

    if let Some(last) = names.last_mut() {
        last.name = name.to_owned();
        last.created = super::now();
        last.uuid = uuid_of(&hash);
    }
    set_meta(user_id, NAMES, &serde_json::to_string(&names)?).await?;

    Ok(password)
}

/// The public uuid that identifies a password, as `app_passwords` lists it.
pub fn app_password_uuid(password: &str) -> String {
    uuid_of(&sha256(password))
}

/// The entry of `password`, when it is one of the user's passwords, whether or not it is disabled.
pub async fn app_password_entry(user_id: i64, password: &str) -> laravel::Result<Option<AppPassword>> {
    let uuid = app_password_uuid(password);

    Ok(app_passwords(user_id)
        .await?
        .into_iter()
        .find(|entry| entry.uuid == uuid))
}

pub async fn check_app_password(user_id: i64, password: &str) -> laravel::Result<bool> {
    Ok(app_password_entry(user_id, password)
        .await?
        .is_some_and(|entry| !entry.disabled))
}

async fn app_password_hashes(user_id: i64) -> laravel::Result<Vec<String>> {
    Ok(meta(user_id, HASHES)
        .await?
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default())
}

/// A stable public identifier that does not reveal the stored hash.
fn uuid_of(hash: &str) -> String {
    let id = sha256(hash);

    format!(
        "{}-{}-{}-{}-{}",
        &id[..8],
        &id[8..12],
        &id[12..16],
        &id[16..20],
        &id[20..32]
    )
}

/// One entry for each stored password, oldest first.
pub async fn app_passwords(user_id: i64) -> laravel::Result<Vec<AppPassword>> {
    let names: Vec<AppPassword> = meta(user_id, NAMES)
        .await?
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default();

    Ok(app_password_hashes(user_id)
        .await?
        .iter()
        .map(|hash| {
            let uuid = uuid_of(hash);
            names
                .iter()
                .find(|entry| entry.uuid == uuid)
                .cloned()
                .unwrap_or(AppPassword {
                    uuid,
                    name: "Application".to_owned(),
                    created: String::new(),
                    scope: full_scope(),
                    disabled: false,
                })
        })
        .collect())
}

pub async fn rename_app_password(user_id: i64, uuid: &str, name: &str) -> laravel::Result<()> {
    let mut entries = app_passwords(user_id).await?;

    for entry in entries.iter_mut().filter(|entry| entry.uuid == uuid) {
        entry.name = name.to_owned();
    }

    set_meta(user_id, NAMES, &serde_json::to_string(&entries)?).await
}

/// Changes a password's name, scope and whether it is enabled.
pub async fn update_app_password(
    user_id: i64,
    uuid: &str,
    name: &str,
    scope: &str,
    disabled: bool,
) -> laravel::Result<()> {
    let mut entries = app_passwords(user_id).await?;

    for entry in entries.iter_mut().filter(|entry| entry.uuid == uuid) {
        entry.name = name.to_owned();
        entry.scope = scope.to_owned();
        entry.disabled = disabled;
    }

    set_meta(user_id, NAMES, &serde_json::to_string(&entries)?).await
}

/// Replaces a password with a new key that keeps its name and scope. The old key stops working at once.
pub async fn regenerate_app_password(user_id: i64, uuid: &str) -> laravel::Result<Option<String>> {
    let Some(old) = app_passwords(user_id)
        .await?
        .into_iter()
        .find(|entry| entry.uuid == uuid)
    else {
        return Ok(None);
    };

    let password = create_named_app_password(user_id, &old.name).await?;
    update_app_password(
        user_id,
        &app_password_uuid(&password),
        &old.name,
        &old.scope,
        old.disabled,
    )
    .await?;
    revoke_app_passwords(user_id, Some(uuid)).await?;

    Ok(Some(password))
}

/// Revokes one password, or all of them.
pub async fn revoke_app_passwords(user_id: i64, uuid: Option<&str>) -> laravel::Result<()> {
    let mut hashes = app_password_hashes(user_id).await?;
    hashes.retain(|hash| uuid.is_some_and(|uuid| uuid_of(hash) != uuid));

    set_meta(user_id, HASHES, &serde_json::to_string(&hashes)?).await
}

pub fn random_token() -> laravel::Result<String> {
    let mut bytes = [0u8; 18];
    getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;

    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

pub fn sha256(text: &str) -> String {
    sha256_bytes(text.as_bytes())
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Passwords are pre-hashed with HMAC-SHA384 before bcrypt, as WordPress 6.8+
/// does, but under WordR's own key.
fn prehash(password: &str) -> String {
    let mut mac = Hmac::<Sha384>::new_from_slice(b"wordr-sha384").expect("HMAC accepts any key length");
    mac.update(password.trim().as_bytes());

    STANDARD.encode(mac.finalize().into_bytes())
}

pub fn hash_password(password: &str) -> laravel::Result<String> {
    let cost = if cfg!(debug_assertions) { 6 } else { 10 };
    let hash = bcrypt::hash_with_result(prehash(password), cost)
        .map_err(std::io::Error::other)?
        .format_for_version(bcrypt::Version::TwoY);

    Ok(format!("$wordr{hash}"))
}

/// Accepts WordR hashes, plain bcrypt and the legacy phpass `$P$` format.
pub fn check_password(password: &str, hash: &str) -> bool {
    if let Some(inner) = hash.strip_prefix("$wordr") {
        bcrypt::verify(prehash(password), inner).unwrap_or(false)
    } else if hash.starts_with("$2") {
        bcrypt::verify(password, hash).unwrap_or(false)
    } else {
        check_phpass(password, hash)
    }
}

fn check_phpass(password: &str, hash: &str) -> bool {
    const ALPHABET: &[u8] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

    let bytes = hash.as_bytes();

    if bytes.len() != 34 || !(hash.starts_with("$P$") || hash.starts_with("$H$")) {
        return false;
    }

    let Some(log2) = ALPHABET
        .iter()
        .position(|c| *c == bytes[3])
        .filter(|n| (7..=20).contains(n))
    else {
        return false;
    };

    let salt = &bytes[4..12];
    let mut digest = Md5::digest([salt, password.as_bytes()].concat());

    for _ in 0..1u32 << log2 {
        digest = Md5::digest([digest.as_slice(), password.as_bytes()].concat());
    }

    let mut encoded = String::new();

    for chunk in digest.chunks(3) {
        let value = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | u32::from(*b) << (8 * i));

        for i in 0..=chunk.len() {
            encoded.push(ALPHABET[(value >> (6 * i) & 0x3f) as usize] as char);
        }
    }

    encoded.as_bytes() == &bytes[12..]
}

async fn column(id: i64, sql: &str) -> laravel::Result<String> {
    Ok(crate::wordr::sql(sql)?
        .bind(id)
        .scalar::<String>()
        .await?
        .unwrap_or_default())
}

pub async fn url(id: i64) -> laravel::Result<String> {
    column(id, "SELECT user_url FROM wordr_users WHERE ID = ?").await
}

pub async fn registered(id: i64) -> laravel::Result<String> {
    column(id, "SELECT CAST(user_registered AS CHAR) FROM wordr_users WHERE ID = ?").await
}

pub async fn set_url(id: i64, url: &str) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_users SET user_url = ? WHERE ID = ?")?
        .bind(url)
        .bind(id)
        .update()
        .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_and_legacy_hashes_verify() {
        let hash = hash_password("secret").unwrap();

        assert!(hash.starts_with("$wordr$2y$"));
        assert!(check_password("secret", &hash));
        assert!(!check_password("wrong", &hash));
        // Reference vector from the phpass distribution.
        assert!(check_password("test12345", "$P$9IQRaTwmfeRo7ud9Fh4E2PdI0S3r.L0"));
        assert!(!check_password("test12346", "$P$9IQRaTwmfeRo7ud9Fh4E2PdI0S3r.L0"));
    }
}
