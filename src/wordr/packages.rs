//! Installing, deleting and updating themes and plugins. A package is a zip of
//! one plugin or theme folder. All of this runs code from outside, so only the
//! network owner may reach it, and automatic updates are opt-in per package.

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use laravel::http::client;
use serde::Deserialize;

use super::{content_dir, format, options, site, users};
use crate::{plugins, themes};

const MAX_FILES: usize = 2_000;
const MAX_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plugin,
    Theme,
}

impl Kind {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "plugin" => Some(Self::Plugin),
            "theme" => Some(Self::Theme),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Plugin => "plugin",
            Self::Theme => "theme",
        }
    }

    fn root(self) -> PathBuf {
        match self {
            Self::Plugin => content_dir::plugins(),
            Self::Theme => content_dir::themes(),
        }
    }

    /// A folder is this kind of package when it has one of these files.
    fn markers(self) -> &'static [&'static str] {
        match self {
            Self::Plugin => &["plugin.rhai"],
            Self::Theme => &["theme.toml", "index.html"],
        }
    }
}

fn invalid(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message.to_owned())
}

/// Reads the archive into memory, refusing paths that would leave the folder.
fn unpack(bytes: &[u8]) -> std::io::Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(std::io::Error::other)?;

    if archive.len() > MAX_FILES {
        return Err(invalid("The package has too many files."));
    }

    let mut files = Vec::new();
    let mut total = 0;

    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(std::io::Error::other)?;

        if entry.is_dir() {
            continue;
        }

        let path = entry
            .enclosed_name()
            .ok_or_else(|| invalid("The package has an unsafe path."))?;

        if entry.is_symlink() {
            return Err(invalid("The package contains a link."));
        }
        if path.starts_with("__MACOSX") {
            continue;
        }

        let mut content = Vec::new();
        entry.take(MAX_BYTES - total + 1).read_to_end(&mut content)?;
        total += content.len() as u64;

        if total > MAX_BYTES {
            return Err(invalid("The package is too large."));
        }

        files.push((path, content));
    }

    Ok(files)
}

/// Installs a zip and returns the slug. `expected` pins the slug when updating.
pub fn install(kind: Kind, bytes: &[u8], file_name: &str, expected: Option<&str>) -> std::io::Result<String> {
    let mut files = unpack(bytes)?;
    let top = files
        .first()
        .and_then(|(path, _)| path.components().next())
        .map(|part| PathBuf::from(part.as_os_str()));
    let wrapped = top
        .clone()
        .filter(|top| files.iter().all(|(path, _)| path.starts_with(top) && path != top));
    let slug = match &wrapped {
        Some(folder) => folder.to_string_lossy().into_owned(),
        None => format::slugify(file_name.trim_end_matches(".zip")),
    };

    if let Some(folder) = &wrapped {
        for (path, _) in &mut files {
            *path = path.strip_prefix(folder).map_err(std::io::Error::other)?.to_owned();
        }
    }

    if !content_dir::is_slug(&slug) || expected.is_some_and(|expected| expected != slug) {
        return Err(invalid("The package folder name is not valid."));
    }
    if !files
        .iter()
        .any(|(path, _)| kind.markers().iter().any(|marker| path == Path::new(marker)))
    {
        return Err(invalid("This zip is not the right kind of package."));
    }

    let target = kind.root().join(&slug);

    if expected.is_none() && target.exists() {
        return Err(invalid("It is already installed."));
    }

    // Build beside the target, then swap, so a failure leaves the old version.
    let staging = kind.root().join(format!(".{slug}.new"));
    let backup = kind.root().join(format!(".{slug}.old"));
    let _ = std::fs::remove_dir_all(&staging);
    let _ = std::fs::remove_dir_all(&backup);

    for (path, content) in files {
        let file = staging.join(path);

        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }

        std::fs::write(file, content)?;
    }

    if target.exists() {
        std::fs::rename(&target, &backup)?;
    }
    std::fs::rename(&staging, &target)?;
    let _ = std::fs::remove_dir_all(backup);

    Ok(slug)
}

/// Whether any site is using it.
pub async fn is_active(kind: Kind, slug: &str) -> laravel::Result<bool> {
    if kind == Kind::Plugin && super::network::plugins().await?.iter().any(|name| name == slug) {
        return Ok(true);
    }

    let mut sites = vec![1];

    if site::multisite() {
        sites = site::all().await?.into_iter().map(|blog| blog.id).collect();
    }

    for id in sites {
        let active = site::scope(id, async {
            Ok::<_, laravel::Error>(match kind {
                Kind::Plugin => options::list("wordr_active_plugins")
                    .await?
                    .iter()
                    .any(|name| name == slug),
                Kind::Theme => themes::Theme::active().await?.slug == slug,
            })
        })
        .await?;

        if active {
            return Ok(true);
        }
    }

    Ok(false)
}

pub async fn delete(kind: Kind, slug: &str) -> laravel::Result<bool> {
    if !content_dir::is_slug(slug) || is_active(kind, slug).await? || !kind.root().join(slug).is_dir() {
        return Ok(false);
    }

    std::fs::remove_dir_all(kind.root().join(slug))?;

    Ok(true)
}

/// What a package's "Update URI" must return.
#[derive(Debug, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub package: String,
    pub sha256: String,
}

fn installed_version(kind: Kind, slug: &str) -> Option<(String, String)> {
    match kind {
        Kind::Plugin => plugins::installed()
            .into_iter()
            .find(|plugin| plugin.slug == slug)
            .map(|plugin| (plugin.version, plugin.update_uri)),
        Kind::Theme => themes::installed()
            .into_iter()
            .find(|theme| theme.slug == slug)
            .map(|theme| (theme.version, theme.update_uri)),
    }
}

/// Compares dotted version numbers: 1.10 is newer than 1.9.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let parts = |version: &str| {
        let mut parts: Vec<u64> = version
            .split(['.', '-'])
            .map(|part| part.parse().unwrap_or(0))
            .collect();
        parts.resize(4, 0);
        parts
    };

    parts(candidate) > parts(current)
}

/// The manifest of a newer version, if the package publishes one.
pub async fn available_update(kind: Kind, slug: &str) -> laravel::Result<Option<Manifest>> {
    let Some((version, uri)) = installed_version(kind, slug) else {
        return Ok(None);
    };

    if !uri.starts_with("https://") {
        return Ok(None);
    }

    let response = client::get(uri).await?.ensure_successful()?;
    let manifest: Manifest = response.json()?;

    Ok((is_newer(&manifest.version, &version) && manifest.package.starts_with("https://")).then_some(manifest))
}

/// Downloads and installs a newer version, verifying its checksum.
pub async fn update(kind: Kind, slug: &str) -> laravel::Result<Option<String>> {
    let Some(manifest) = available_update(kind, slug).await? else {
        return Ok(None);
    };
    let response = client::get(&manifest.package).await?.ensure_successful()?;
    let bytes = response.bytes();

    if users::sha256_bytes(bytes) != manifest.sha256.to_ascii_lowercase() {
        return Err(invalid("The downloaded package does not match its checksum.").into());
    }

    install(kind, bytes, slug, Some(slug))?;

    Ok(Some(manifest.version))
}

pub async fn auto_updates() -> laravel::Result<Vec<String>> {
    options::list("wordr_auto_updates").await
}

pub async fn set_auto_update(kind: Kind, slug: &str, enabled: bool) -> laravel::Result<()> {
    let key = format!("{}:{slug}", kind.name());
    let mut list = auto_updates().await?;
    list.retain(|item| *item != key);

    if enabled {
        list.push(key);
    }

    options::set("wordr_auto_updates", &serde_json::to_string(&list)?).await
}

/// Updates the packages that opted in. Only the main site schedules this.
pub async fn run_auto_updates() -> laravel::Result<Vec<String>> {
    let mut updated = Vec::new();

    if site::id() != 1 {
        return Ok(updated);
    }

    for entry in auto_updates().await? {
        let Some((kind, slug)) = entry.split_once(':') else {
            continue;
        };
        let Some(kind) = Kind::parse(kind) else {
            continue;
        };

        match update(kind, slug).await {
            Ok(Some(version)) => updated.push(format!("{slug} {version}")),
            Ok(None) => {}
            Err(error) => tracing::warn!("automatic update of {slug} failed: {error}"),
        }
    }

    Ok(updated)
}
