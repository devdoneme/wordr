//! Template and style history, font faces, and the wordpress.org directories.

use laravel::http::client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use laravel::http::UploadedFile;

use super::{Answer, Api, Fail, Out, invalid, no_route, not_found};
use crate::wordr::media;
use crate::wordr::posts::{self, Draft, Post, Query};
use crate::wordr::{options, time};

macro_rules! check {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(fail) => return Ok(Err(fail)),
        }
    };
}

/// Earlier versions kept for one template or style sheet.
const KEPT: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version {
    pub id: i64,
    pub author: i64,
    pub date: String,
    pub content: String,
    #[serde(default)]
    pub autosave: bool,
}

pub async fn versions(key: &str) -> laravel::Result<Vec<Version>> {
    let stored = options::get(&format!("wordr_history_{key}")).await?;

    Ok(stored
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default())
}

async fn store(key: &str, list: &[Version]) -> laravel::Result<()> {
    options::set(&format!("wordr_history_{key}"), &serde_json::to_string(list)?).await
}

/// Records a version. A user keeps one autosave per item.
pub async fn remember(key: &str, author: i64, content: &str, autosave: bool) -> laravel::Result<Version> {
    let mut list = versions(key).await?;

    if autosave {
        list.retain(|version| !(version.autosave && version.author == author));
    }

    let version = Version {
        id: list.iter().map(|version| version.id).max().unwrap_or(0) + 1,
        author,
        date: time::local_now().await?.replace(' ', "T"),
        content: content.to_owned(),
        autosave,
    };
    list.push(version.clone());

    let extra = list.len().saturating_sub(KEPT);
    list.drain(..extra);
    store(key, &list).await?;

    Ok(version)
}

/// `revisions[/id]` and `autosaves[/id]` under an item whose history is `key`.
/// `record` shapes one version; `current` is what an autosave starts from.
pub async fn history(api: &Api, key: &str, path: &[&str], current: &str, record: impl Fn(&Version) -> Value) -> Answer {
    let me = check!(api.require("install_code"));
    let autosaves = path[0] == "autosaves";
    let list = versions(key).await?;
    let shown: Vec<&Version> = list
        .iter()
        .rev()
        .filter(|version| version.autosave == autosaves)
        .collect();

    let id = match path.get(1) {
        None if api.reading() => return Ok(Ok(Out::All(shown.iter().map(|v| record(v)).collect()))),
        None if autosaves && api.method == "POST" => {
            let content = api.text("content").unwrap_or_else(|| current.to_owned());
            return Ok(Ok(Out::One(record(&remember(key, me.id, &content, true).await?))));
        }
        None => return Ok(Err(no_route())),
        Some(id) => id.parse::<i64>().unwrap_or(0),
    };
    let Some(found) = shown.into_iter().find(|version| version.id == id) else {
        return Ok(Err(not_found()));
    };

    if api.reading() {
        return Ok(Ok(Out::One(record(found))));
    }
    if !api.deleting() || autosaves {
        return Ok(Err(no_route()));
    }

    let previous = record(found);
    let rest: Vec<Version> = list.iter().filter(|version| version.id != id).cloned().collect();
    store(key, &rest).await?;

    Ok(Ok(Out::One(json!({ "deleted": true, "previous": previous }))))
}

fn font_face(api: &Api, post: &Post, family: i64) -> Value {
    let settings: Value = serde_json::from_str(&post.content).unwrap_or_default();

    json!({
        "id": post.id, "parent": family, "theme_json_version": 3, "font_face_settings": settings,
        "_links": api.links(&format!("font-families/{family}/font-faces"), post.id),
    })
}

/// `font-families/{family}/font-faces[/{id}]`.
pub async fn font_faces(api: &Api, family: i64, id: Option<&str>) -> Answer {
    let me = check!(api.require("manage_options"));

    if posts::find(family)
        .await?
        .is_none_or(|post| post.post_type != "wordr_font_family")
    {
        return Ok(Err(not_found()));
    }

    let (found, _) = posts::query(&Query {
        post_type: "wordr_font_face".to_owned(),
        parents: vec![family],
        limit: 100,
        ..Query::default()
    })
    .await?;

    let Some(id) = id else {
        if api.reading() {
            return Ok(Ok(Out::All(
                found.iter().map(|post| font_face(api, post, family)).collect(),
            )));
        }

        let settings = api.text("font_face_settings").unwrap_or_default();

        if serde_json::from_str::<Value>(&settings).map_or(true, |value| value["fontFamily"].as_str().is_none()) {
            return Ok(Err(invalid("font_face_settings needs a fontFamily.")));
        }

        let made = posts::insert(&Draft {
            author_id: me.id,
            post_type: "wordr_font_face",
            title: "Font face",
            content: &settings,
            excerpt: "",
            slug: "",
            status: "publish",
            comment_status: "closed",
            date: None,
        })
        .await?;
        posts::set_order(made, family, 0).await?;

        return Ok(match posts::find(made).await? {
            Some(post) => Ok(Out::Created(font_face(api, &post, family))),
            None => Err(not_found()),
        });
    };
    let Some(post) = found.iter().find(|post| Some(post.id) == id.parse().ok()) else {
        return Ok(Err(not_found()));
    };

    if api.reading() {
        return Ok(Ok(Out::One(font_face(api, post, family))));
    }
    if !api.deleting() {
        return Ok(Err(no_route()));
    }
    if !api.flag("force") {
        return Ok(Err(Fail(
            501,
            "rest_trash_not_supported",
            "Font faces do not support trashing. Set 'force=true' to delete.",
        )));
    }

    let previous = font_face(api, post, family);
    posts::delete_forever(post.id).await?;

    Ok(Ok(Out::One(json!({ "deleted": true, "previous": previous }))))
}

/// `font-families/{family}/font-faces/upload`, a multipart form with the font as `file` and optional
/// `font_face_settings` JSON. The uploaded file becomes the face's `src`.
pub async fn upload_font_face(api: &Api, family: i64, sent: Option<UploadedFile>, settings: Option<String>) -> Answer {
    let me = check!(api.require("manage_options"));

    let Some(parent) = posts::find(family)
        .await?
        .filter(|post| post.post_type == "wordr_font_family")
    else {
        return Ok(Err(not_found()));
    };
    let Some(sent) = sent else {
        return Ok(Err(invalid("Send the font as multipart field `file`.")));
    };
    // Fonts are not recognised by content, so the name's extension decides the type; store_font checks the signature.
    let file_name = sent.client_name().to_owned();
    let extension = file_name
        .rsplit_once('.')
        .map_or(String::new(), |(_, ext)| ext.to_ascii_lowercase());
    let bytes = sent.bytes().await?.to_vec();

    let url = match media::store_font(family, &file_name, &extension, bytes).await? {
        Ok(url) => url,
        Err(_) => {
            return Ok(Err(invalid(
                "Only WOFF and WOFF2 fonts are accepted, and the file must be one.",
            )));
        }
    };

    let mut face = match settings.as_deref().map(serde_json::from_str::<Value>) {
        None => serde_json::Map::new(),
        Some(Ok(Value::Object(map))) => map,
        Some(_) => return Ok(Err(invalid("font_face_settings must be a JSON object."))),
    };
    let family_name = serde_json::from_str::<Value>(&parent.content)
        .ok()
        .and_then(|value| value["name"].as_str().map(str::to_owned))
        .unwrap_or(parent.title);
    face.entry("fontFamily").or_insert_with(|| json!(family_name));
    face.entry("fontWeight").or_insert_with(|| json!("400"));
    face.entry("fontStyle").or_insert_with(|| json!("normal"));
    face.insert("src".to_owned(), json!(url));

    let made = insert_face(me.id, family, &Value::Object(face).to_string()).await?;

    Ok(match posts::find(made).await? {
        Some(post) => Ok(Out::Created(font_face(api, &post, family))),
        None => Err(not_found()),
    })
}

/// Stores a font face of a family with its settings as JSON.
async fn insert_face(author: i64, family: i64, settings: &str) -> laravel::Result<i64> {
    let made = posts::insert(&Draft {
        author_id: author,
        post_type: "wordr_font_face",
        title: "Font face",
        content: settings,
        excerpt: "",
        slug: "",
        status: "publish",
        comment_status: "closed",
        date: None,
    })
    .await?;
    posts::set_order(made, family, 0).await?;

    Ok(made)
}

const PATTERNS: &str = "https://api.wordpress.org/patterns/1.0/";
/// Fontsource publishes the Google Fonts families and their files.
const FONTS: &str = "https://api.fontsource.org/v1/fonts";
const FONT_FILES: &str = "https://cdn.jsdelivr.net/fontsource/fonts";

/// Fontsource's list in the shape of a font collection.
fn collection_of(list: &Value) -> (Vec<Value>, Vec<Value>) {
    let mut categories = std::collections::BTreeSet::new();
    let families = list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|font| font["type"] == "google")
        .filter_map(|font| {
            let (id, family) = (font["id"].as_str()?, font["family"].as_str()?);
            // These reach an address, so only plain slugs are accepted.
            let subset = font["defSubset"].as_str().unwrap_or("latin");
            let plain = |text: &str| text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');

            if !plain(id) || !plain(subset) {
                return None;
            }

            let category = font["category"].as_str().unwrap_or("other");
            categories.insert(category.to_owned());

            let mut faces = Vec::new();
            for weight in font["weights"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
            {
                for style in font["styles"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|s| plain(s))
                {
                    faces.push(json!({
                        "fontFamily": family, "fontStyle": style, "fontWeight": weight.to_string(),
                        "src": format!("{FONT_FILES}/{id}@latest/{subset}-{weight}-{style}.woff2"),
                    }));
                }
            }

            Some(json!({
                "font_family_settings": { "name": family, "slug": id, "fontFamily": family, "fontFace": faces },
                "categories": [category],
            }))
        })
        .collect();
    let categories = categories
        .into_iter()
        .map(|name| json!({ "name": name, "slug": name }))
        .collect();

    (families, categories)
}

async fn fetch(url: &str) -> Result<Value, Fail> {
    let unavailable = || {
        Fail(
            502,
            "rest_directory_unavailable",
            "The wordpress.org directory could not be reached.",
        )
    };
    let response = client::get(url)
        .await
        .and_then(|response| response.ensure_successful())
        .map_err(|_| unavailable())?;

    response.json::<Value>().map_err(|_| unavailable())
}

/// The directory prefixes its meta keys, so they are matched by ending.
fn meta_field(pattern: &Value, ending: &str) -> Value {
    pattern["meta"]
        .as_object()
        .and_then(|meta| meta.iter().find(|(key, _)| key.ends_with(ending)))
        .map_or(Value::Null, |(_, value)| value.clone())
}

/// Block patterns from wordpress.org, which WordPress proxies the same way.
pub async fn pattern_directory(api: &Api) -> Answer {
    check!(api.require("edit_posts"));

    // Numbers and simple words only reach the outside URL.
    let safe = |name: &str| {
        api.text(name)
            .filter(|v| v.len() <= 60 && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    };
    let mut url = format!("{PATTERNS}?per_page={}&page={}", api.per_page(), api.page());

    for (name, parameter) in [
        ("search", "search"),
        ("category", "pattern-categories"),
        ("keyword", "pattern-keywords"),
    ] {
        if let Some(value) = safe(name) {
            url.push_str(&format!("&{parameter}={value}"));
        }
    }

    let found = check!(fetch(&url).await);
    let items = found
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            json!({
                "id": p["id"], "title": p["title"]["rendered"], "content": p["pattern_content"],
                "categories": p["category_slugs"], "keywords": p["keyword_slugs"],
                "description": meta_field(p, "_description"), "viewport_width": meta_field(p, "_viewport_width"),
            })
        })
        .collect::<Vec<_>>();
    let count = items.len() as i64;

    Ok(Ok(Out::Page(items, count)))
}

pub async fn font_collections(api: &Api, slug: Option<&str>) -> Answer {
    check!(api.require("manage_options"));

    let mut collection = json!({
        "slug": "google-fonts", "name": "Google Fonts",
        "description": "Install from Google Fonts.",
        "_links": api.links("font-collections", "google-fonts"),
    });

    Ok(match slug {
        None => Ok(Out::All(vec![collection])),
        Some("google-fonts") => {
            let data = check!(fetch(FONTS).await);
            let (families, categories) = collection_of(&data);
            collection["font_families"] = families.into();
            collection["categories"] = categories.into();
            Ok(Out::One(collection))
        }
        Some(_) => Err(not_found()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_list_becomes_a_collection() {
        let list = json!([
            { "id": "abel", "family": "Abel", "weights": [400], "styles": ["normal"], "defSubset": "latin", "category": "sans-serif", "type": "google" },
            { "id": "../x", "family": "Bad", "weights": [400], "styles": ["normal"], "type": "google" },
        ]);
        let (families, categories) = collection_of(&list);

        assert_eq!(families.len(), 1);
        assert_eq!(
            families[0]["font_family_settings"]["fontFace"][0]["src"],
            "https://cdn.jsdelivr.net/fontsource/fonts/abel@latest/latin-400-normal.woff2"
        );
        assert_eq!(categories[0]["slug"], "sans-serif");
    }
}
