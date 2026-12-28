//! Uploaded files: attachment posts, thumbnails and WordPress's metadata.

use crate::wordr::NewId;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use serde::Serialize;
use serde_json::{Value, json};

use super::{content_dir, format, meta, php, posts, site};

/// Types identified from file contents. SVG and HTML are excluded: they run scripts.
const ALLOWED: [(&str, &str); 7] = [
    ("jpg", "image/jpeg"),
    ("png", "image/png"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("pdf", "application/pdf"),
    ("mp4", "video/mp4"),
    ("mp3", "audio/mpeg"),
];

const SIZES: [(&str, u32, bool); 3] = [("thumbnail", 150, true), ("medium", 300, false), ("large", 1024, false)];

#[derive(Debug, Clone, Default, Serialize)]
pub struct Attachment {
    pub id: i64,
    pub title: String,
    pub alt: String,
    pub mime: String,
    pub url: String,
    pub thumbnail: String,
    pub medium: String,
    pub large: String,
    pub is_image: bool,
}

fn directory() -> PathBuf {
    match site::id() {
        1 => content_dir::uploads(),
        id => content_dir::uploads().join("sites").join(id.to_string()),
    }
}

fn base_url() -> String {
    match site::id() {
        1 => "/wordr-content/uploads".to_owned(),
        id => format!("/wordr-content/uploads/sites/{id}"),
    }
}

/// Decodes with limits, so a small file cannot expand to fill memory.
fn decode(bytes: &[u8]) -> Option<(DynamicImage, ImageFormat)> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let format = reader.format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(10_000);
    limits.max_image_height = Some(10_000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);

    Some((reader.decode().ok()?, format))
}

fn write_image(image: &DynamicImage, format: ImageFormat, path: &Path) -> Option<()> {
    let image = match format {
        ImageFormat::Jpeg => DynamicImage::ImageRgb8(image.to_rgb8()),
        _ => image.clone(),
    };

    image.save_with_format(path, format).ok()
}

/// Writes the smaller sizes beside `file` and returns WordPress's metadata.
fn make_sizes(dir: &Path, name: &str, relative: &str, image: &DynamicImage, format: ImageFormat) -> Value {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, "jpg"));
    let mut sizes = serde_json::Map::new();

    for (label, edge, crop) in SIZES {
        if image.width() <= edge && image.height() <= edge {
            continue;
        }

        let resized = if crop {
            image.resize_to_fill(edge, edge, FilterType::Triangle)
        } else {
            image.resize(edge, edge, FilterType::Triangle)
        };
        let file = format!("{stem}-{}x{}.{extension}", resized.width(), resized.height());

        if write_image(&resized, format, &dir.join(&file)).is_some() {
            sizes.insert(
                label.to_owned(),
                json!({ "file": file, "width": resized.width(), "height": resized.height() }),
            );
        }
    }

    json!({ "width": image.width(), "height": image.height(), "file": relative, "sizes": sizes })
}

pub enum Rejected {
    Type,
    Image,
}

/// Web font types, with the signature each file must start with, so a script cannot be stored under a font's name.
const FONT_TYPES: [(&str, &[u8]); 2] = [("woff2", b"wOF2"), ("woff", b"wOFF")];

/// Saves a font file for a font family and returns its public URL.
pub async fn store_font(
    family: i64,
    client_name: &str,
    extension: &str,
    bytes: Vec<u8>,
) -> laravel::Result<Result<String, Rejected>> {
    let Some((extension, signature)) = FONT_TYPES.into_iter().find(|(known, _)| *known == extension) else {
        return Ok(Err(Rejected::Type));
    };
    if !bytes.starts_with(signature) {
        return Ok(Err(Rejected::Type));
    }

    let stem = match format::slugify(client_name.rsplit_once('.').map_or(client_name, |(stem, _)| stem)) {
        stem if stem.is_empty() => "font".to_owned(),
        stem => stem,
    };
    let dir = directory().join("fonts").join(family.to_string());
    tokio::fs::create_dir_all(&dir).await?;

    let mut name = format!("{stem}.{extension}");
    let mut suffix = 1;
    while dir.join(&name).exists() {
        name = format!("{stem}-{suffix}.{extension}");
        suffix += 1;
    }
    tokio::fs::write(dir.join(&name), &bytes).await?;

    Ok(Ok(format!("{}/fonts/{family}/{name}", base_url())))
}

/// Saves an upload and creates its attachment post.
pub async fn store(
    author: i64,
    client_name: &str,
    extension: &str,
    bytes: Vec<u8>,
) -> laravel::Result<Result<i64, Rejected>> {
    let extension = if extension == "jpeg" { "jpg" } else { extension };
    let Some((extension, mime)) = ALLOWED.into_iter().find(|(known, _)| *known == extension) else {
        return Ok(Err(Rejected::Type));
    };

    let title = client_name
        .rsplit_once('.')
        .map_or(client_name, |(stem, _)| stem)
        .to_owned();
    let mut stem = format::slugify(&title);

    if stem.is_empty() {
        stem = "file".to_owned();
    }

    let month = laravel::now().strftime("%Y/%m").to_string();
    let dir = directory().join(&month);
    tokio::fs::create_dir_all(&dir).await?;

    let mut name = format!("{stem}.{extension}");
    let mut suffix = 1;

    while dir.join(&name).exists() {
        name = format!("{stem}-{suffix}.{extension}");
        suffix += 1;
    }

    let relative = format!("{month}/{name}");
    let metadata = if mime.starts_with("image/") {
        let (dir, name, relative) = (dir.clone(), name.clone(), relative.clone());
        let processed = tokio::task::spawn_blocking(move || {
            let (image, format) = decode(&bytes)?;
            std::fs::write(dir.join(&name), &bytes).ok()?;

            Some(make_sizes(&dir, &name, &relative, &image, format))
        })
        .await
        .map_err(std::io::Error::other)?;

        match processed {
            Some(metadata) => Some(metadata),
            None => return Ok(Err(Rejected::Image)),
        }
    } else {
        tokio::fs::write(dir.join(&name), &bytes).await?;
        None
    };

    let url = format!("{}/{relative}", base_url());
    let now = super::time::local_now().await?;
    let now_gmt = super::now();
    let id = crate::wordr::sql(
        "INSERT INTO wordr_posts (post_author, post_date, post_date_gmt, post_content, post_title, post_excerpt, post_status, \
         post_name, to_ping, pinged, post_modified, post_modified_gmt, post_content_filtered, guid, post_type, post_mime_type, ping_status) \
         VALUES (?, ?, ?, '', ?, '', 'inherit', ?, '', '', ?, ?, '', ?, 'attachment', ?, 'closed')",
    )?
    .bind(author)
    .bind(&now)
    .bind(&now_gmt)
    .bind(&title)
    .bind(&stem)
    .bind(&now)
    .bind(&now_gmt)
    .bind(&url)
    .bind(mime)
    .new_id()
    .await?;

    meta::set(id, "_wordr_attached_file", &relative).await?;

    if let Some(metadata) = metadata {
        meta::set(id, "_wordr_attachment_metadata", &php::serialize(&metadata)).await?;
    }

    Ok(Ok(id))
}

pub async fn find(id: i64) -> laravel::Result<Option<Attachment>> {
    let Some(row) = crate::wordr::sql(
        "SELECT post_title, post_mime_type, guid FROM wordr_posts WHERE ID = ? AND post_type = 'attachment'",
    )?
    .bind(id)
    .select_one()
    .await?
    else {
        return Ok(None);
    };
    let mime: String = row.try_get("post_mime_type")?;
    let url = match meta::get(id, "_wordr_attached_file").await? {
        Some(file) => format!("{}/{file}", base_url()),
        None => row.try_get("guid")?,
    };
    let metadata = meta::get(id, "_wordr_attachment_metadata")
        .await?
        .and_then(|text| php::unserialize(&text));
    let folder = url.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned();
    let size = |label: &str| {
        metadata
            .as_ref()
            .and_then(|metadata| metadata["sizes"][label]["file"].as_str())
            .map_or_else(|| url.clone(), |file| format!("{folder}/{file}"))
    };

    Ok(Some(Attachment {
        id,
        title: row.try_get("post_title")?,
        alt: meta::get(id, "_wordr_attachment_image_alt").await?.unwrap_or_default(),
        thumbnail: size("thumbnail"),
        medium: size("medium"),
        large: size("large"),
        is_image: mime.starts_with("image/"),
        mime,
        url,
    }))
}

/// The newest uploads.
pub async fn recent(limit: i64) -> laravel::Result<Vec<Attachment>> {
    let ids = crate::wordr::sql(
        "SELECT CAST(ID AS SIGNED) FROM wordr_posts WHERE post_type = 'attachment' ORDER BY ID DESC LIMIT ?",
    )?
    .bind(limit)
    .select_as::<i64>()
    .await?;
    let mut found = Vec::new();

    for id in ids {
        found.extend(find(id).await?);
    }

    Ok(found)
}

pub async fn update(id: i64, title: &str, alt: &str) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_posts SET post_title = ? WHERE ID = ? AND post_type = 'attachment'")?
        .bind(title)
        .bind(id)
        .update()
        .await?;
    meta::set(id, "_wordr_attachment_image_alt", alt).await
}

/// The attachment's original file, only if it lies inside the uploads folder.
async fn file_of(id: i64) -> laravel::Result<Option<(PathBuf, String)>> {
    let Some(relative) = meta::get(id, "_wordr_attached_file").await? else {
        return Ok(None);
    };

    Ok(content_dir::resolve(&directory(), &relative).map(|path| (path, relative)))
}

async fn sizes_of(id: i64) -> laravel::Result<Vec<String>> {
    let metadata = meta::get(id, "_wordr_attachment_metadata")
        .await?
        .and_then(|text| php::unserialize(&text));

    Ok(metadata
        .and_then(|metadata| metadata["sizes"].as_object().cloned())
        .into_iter()
        .flatten()
        .filter_map(|(_, size)| size["file"].as_str().map(str::to_owned))
        .filter(|file| !file.contains(['/', '\\']))
        .collect())
}

/// Rotates an image a quarter turn clockwise and rebuilds its sizes.
pub async fn rotate(id: i64) -> laravel::Result<bool> {
    let Some((path, relative)) = file_of(id).await? else {
        return Ok(false);
    };
    let old = sizes_of(id).await?;
    let processed = tokio::task::spawn_blocking(move || {
        let (image, format) = decode(&std::fs::read(&path).ok()?)?;
        let image = image.rotate90();
        let dir = path.parent()?;
        let name = path.file_name()?.to_str()?;

        write_image(&image, format, &path)?;

        for file in old {
            let _ = std::fs::remove_file(dir.join(file));
        }

        Some(make_sizes(dir, name, &relative, &image, format))
    })
    .await
    .map_err(std::io::Error::other)?;

    let Some(metadata) = processed else {
        return Ok(false);
    };
    meta::set(id, "_wordr_attachment_metadata", &php::serialize(&metadata)).await?;

    Ok(true)
}

pub async fn delete(id: i64) -> laravel::Result<()> {
    if find(id).await?.is_none() {
        return Ok(());
    }

    if let Some((path, _)) = file_of(id).await? {
        for file in sizes_of(id).await? {
            let _ = tokio::fs::remove_file(path.with_file_name(file)).await;
        }

        let _ = tokio::fs::remove_file(path).await;
    }

    crate::wordr::sql("DELETE FROM wordr_postmeta WHERE meta_key = '_thumbnail_id' AND meta_value = ?")?
        .bind(id.to_string())
        .delete()
        .await?;
    posts::delete_forever(id).await
}

pub async fn set_texts(id: i64, caption: &str, description: &str) -> laravel::Result<()> {
    crate::wordr::sql(
        "UPDATE wordr_posts SET post_excerpt = ?, post_content = ? WHERE ID = ? AND post_type = 'attachment'",
    )?
    .bind(caption)
    .bind(description)
    .bind(id)
    .update()
    .await?;

    Ok(())
}

/// Width, height, path and size on disk, as far as they are known.
pub async fn measurements(id: i64) -> laravel::Result<serde_json::Map<String, serde_json::Value>> {
    let mut found = serde_json::Map::new();
    let metadata = meta::get(id, "_wordr_attachment_metadata")
        .await?
        .and_then(|text| php::unserialize(&text));

    for key in ["width", "height"] {
        if let Some(value) = metadata.as_ref().and_then(|data| data.get(key)) {
            found.insert(key.to_owned(), value.clone());
        }
    }
    if let Some(file) = meta::get(id, "_wordr_attached_file").await? {
        if let Some(path) = super::content_dir::resolve(&directory(), &file)
            && let Ok(size) = std::fs::metadata(path)
        {
            found.insert("filesize".to_owned(), size.len().into());
        }
        found.insert("file".to_owned(), file.into());
    }

    Ok(found)
}
