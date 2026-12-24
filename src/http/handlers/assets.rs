//! Static files from wordr-content. Only listed extensions are served, so plugin
//! scripts, templates and configuration stay private.

use laravel::http::IntoResponse;
use laravel::prelude::*;

use crate::themes;
use crate::wordr::content_dir;

const TYPES: [(&str, &str); 14] = [
    ("css", "text/css; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("ico", "image/x-icon"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("pdf", "application/pdf"),
    ("mp4", "video/mp4"),
    ("mp3", "audio/mpeg"),
];

pub async fn show(Params((kind, path)): Params<(String, String)>) -> laravel::Result<Response> {
    let base = match kind.as_str() {
        "themes" => content_dir::themes(),
        "plugins" => content_dir::plugins(),
        "uploads" => content_dir::uploads(),
        _ => laravel::abort!(404),
    };
    let extension = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    let Some((_, content_type)) = TYPES.iter().find(|(known, _)| *known == extension) else {
        laravel::abort!(404);
    };

    let bytes = match content_dir::resolve(&base, &path) {
        Some(file) => tokio::fs::read(file).await?,
        // The built-in default theme has no files on disk...
        None => match themes::STUB
            .iter()
            .find(|(name, _)| path == format!("{}/{name}", themes::DEFAULT))
        {
            Some((_, source)) if kind == "themes" => source.as_bytes().to_vec(),
            _ => laravel::abort!(404),
        },
    };

    Ok(bytes
        .into_response()
        .with_header("content-type", *content_type)
        .with_header("x-content-type-options", "nosniff")
        .with_header(
            "content-security-policy",
            "script-src 'none'; sandbox allow-same-origin",
        ))
}
