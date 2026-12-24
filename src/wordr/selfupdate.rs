//! Replacing the running program with a newer release, from a manifest you host:
//! `{"version": "0.2.0", "package": "https://.../wordr", "sha256": "..."}`.

use std::path::Path;

use laravel::http::client;

use super::packages::{Manifest, is_newer};
use super::users;

fn invalid(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message.to_owned())
}

/// Downloads a newer release, or nothing when `current` is up to date.
pub async fn fetch(url: &str, current: &str) -> laravel::Result<Option<(String, Vec<u8>)>> {
    if !url.starts_with("https://") {
        return Err(invalid("The update address must use https.").into());
    }

    let manifest: Manifest = client::get(url).await?.ensure_successful()?.json()?;

    if !is_newer(&manifest.version, current) {
        return Ok(None);
    }
    if !manifest.package.starts_with("https://") {
        return Err(invalid("The package address must use https.").into());
    }

    let response = client::get(&manifest.package).await?.ensure_successful()?;
    let bytes = response.bytes().to_vec();

    if users::sha256_bytes(&bytes) != manifest.sha256.to_ascii_lowercase() {
        return Err(invalid("The download does not match its checksum.").into());
    }

    Ok(Some((manifest.version, bytes)))
}

/// Puts `bytes` at `program`, keeping the old file as `<program>.old`.
pub fn replace(program: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let staged = program.with_extension("new");
    std::fs::write(&staged, bytes)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
    }

    std::fs::rename(program, program.with_extension("old"))?;
    std::fs::rename(staged, program)
}
