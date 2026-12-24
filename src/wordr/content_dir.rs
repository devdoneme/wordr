use std::path::{Path, PathBuf};

use crate::config::Content;

/// The `wordr-content` directory holding themes, plugins and uploads.
pub fn root() -> PathBuf {
    laravel::config()
        .section::<Content>()
        .dir
        .clone()
        .map_or_else(|| PathBuf::from("wordr-content"), PathBuf::from)
}

pub fn themes() -> PathBuf {
    root().join("themes")
}

pub fn plugins() -> PathBuf {
    root().join("plugins")
}

pub fn uploads() -> PathBuf {
    root().join("uploads")
}

/// A directory name that cannot escape its parent.
pub fn is_slug(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

/// Resolves `relative` below `base`, rejecting traversal and symlinks that leave it.
pub fn resolve(base: &Path, relative: &str) -> Option<PathBuf> {
    let base = base.canonicalize().ok()?;
    let file = base.join(relative).canonicalize().ok()?;

    (file.starts_with(&base) && file.is_file()).then_some(file)
}
