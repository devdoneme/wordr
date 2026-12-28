//! The `/wordr-json` REST API, following WordPress's paths, parameters and fields.
//! Reads are public where WordPress's are; writes need HTTP Basic
//! authentication with an application password.

mod editor_data;
mod extras;
mod objects;
mod posts;
mod system;

use base64::Engine as _;
use laravel::axum::http::HeaderMap;
use laravel::http::{IntoResponse, Method, StatusCode, UploadedFile};
use laravel::prelude::*;
use serde_json::{Map, Value, json};

use crate::plugins::Extensions;
use crate::themes::Theme;
use crate::wordr::options;
use crate::wordr::packages::Kind;
use crate::wordr::types::Registry;
use crate::wordr::users::{self, User};

/// A WordPress error: status, code and message.
pub struct Fail(pub u16, pub &'static str, pub &'static str);

pub fn no_route() -> Fail {
    Fail(
        404,
        "rest_no_route",
        "No route was found matching the URL and request method.",
    )
}

pub fn not_found() -> Fail {
    Fail(404, "rest_invalid_id", "Invalid ID.")
}

pub fn invalid(message: &'static str) -> Fail {
    Fail(400, "rest_invalid_param", message)
}

pub enum Out {
    One(Value),
    Created(Value),
    /// The whole collection; paging is applied on the way out.
    All(Vec<Value>),
    /// One page already cut out of `total` results.
    Page(Vec<Value>, i64),
}

pub type Answer = laravel::Result<Result<Out, Fail>>;

pub struct Api {
    pub method: String,
    pub user: Option<User>,
    /// The uuid of the application password that signed a Basic request, when it is one of the user's.
    pub signed_by: Option<String>,
    /// What the key that signed the request may do: `read`, `edit` or `full`.
    pub scope: String,
    pub params: Map<String, Value>,
    pub home: String,
    pub extensions: Extensions,
    pub registry: Registry,
}

impl Api {
    async fn new(method: &str, user: Option<User>, params: Map<String, Value>) -> laravel::Result<Self> {
        let extensions = Extensions::load(Theme::active().await?.functions().as_deref()).await?;
        let registry = extensions.registry();

        Ok(Self {
            method: method.to_owned(),
            user,
            signed_by: None,
            scope: "full".to_owned(),
            params,
            home: options::get_or("home", "").await?,
            extensions,
            registry,
        })
    }

    pub fn reading(&self) -> bool {
        matches!(self.method.as_str(), "GET" | "HEAD")
    }

    pub fn deleting(&self) -> bool {
        self.method == "DELETE"
    }

    pub fn text(&self, name: &str) -> Option<String> {
        match self.params.get(name)? {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            Value::Bool(flag) => Some(flag.to_string()),
            // `{ "raw": "..." }`, as block editors send titles and content.
            Value::Object(map) => map.get("raw").and_then(Value::as_str).map(str::to_owned),
            _ => None,
        }
    }

    pub fn number(&self, name: &str) -> Option<i64> {
        self.text(name)?.trim().parse().ok()
    }

    pub fn flag(&self, name: &str) -> bool {
        self.text(name)
            .is_some_and(|value| matches!(value.as_str(), "" | "1" | "true"))
    }

    /// A list given as `name[]=1&name[]=2`, `name=1,2` or a JSON array.
    pub fn list(&self, name: &str) -> Option<Vec<String>> {
        let items = match self.params.get(name)? {
            Value::Array(items) => items.clone(),
            Value::String(text) => text.split(',').map(|item| Value::from(item.trim())).collect(),
            other => vec![other.clone()],
        };

        Some(
            items
                .iter()
                .map(|item| item.as_str().map_or_else(|| item.to_string(), str::to_owned))
                .filter(|item| !item.is_empty())
                .collect(),
        )
    }

    pub fn ids(&self, name: &str) -> Option<Vec<i64>> {
        Some(self.list(name)?.iter().filter_map(|item| item.parse().ok()).collect())
    }

    /// Rejects a value outside `allowed`, as WordPress does for enumerations.
    pub fn one_of(&self, name: &str, allowed: &[&str]) -> Result<(), Fail> {
        match self.list(name) {
            Some(values) if values.iter().any(|value| !allowed.contains(&value.as_str())) => {
                Err(invalid("A parameter has a value that is not allowed here."))
            }
            _ => Ok(()),
        }
    }

    pub fn per_page(&self) -> i64 {
        self.number("per_page").unwrap_or(10).clamp(1, 100)
    }

    pub fn page(&self) -> i64 {
        self.number("page").unwrap_or(1).clamp(1, 1_000_000)
    }

    pub fn offset(&self) -> i64 {
        self.number("offset")
            .map_or_else(|| (self.page() - 1) * self.per_page(), |offset| offset.max(0))
    }

    /// The signed-in account, or the error WordPress gives without one.
    pub fn me(&self) -> Result<&User, Fail> {
        self.user
            .as_ref()
            .ok_or(Fail(401, "rest_not_logged_in", "You are not currently logged in."))
    }

    pub fn require(&self, capability: &str) -> Result<&User, Fail> {
        let user = self.me()?;

        if user.can(capability) {
            Ok(user)
        } else {
            Err(forbidden())
        }
    }

    pub fn can(&self, capability: &str) -> bool {
        self.user.as_ref().is_some_and(|user| user.can(capability))
    }

    /// Whether `context=edit` was asked for by someone who may see raw data.
    pub fn editing(&self) -> bool {
        self.text("context").as_deref() == Some("edit") && self.can("edit_posts")
    }

    pub fn url(&self, path: &str) -> String {
        if path.starts_with('/') && !path.starts_with("//") {
            format!("{}{path}", self.home)
        } else {
            path.to_owned()
        }
    }

    pub fn links(&self, collection: &str, id: impl std::fmt::Display) -> Value {
        let base = format!("{}/wordr-json/wordr/v2/{collection}", self.home);

        json!({ "self": [{ "href": format!("{base}/{id}") }], "collection": [{ "href": base }] })
    }
}

pub fn forbidden() -> Fail {
    Fail(403, "rest_forbidden", "Sorry, you are not allowed to do that.")
}

/// Searching, `include`, `exclude`, `slug` and ordering for collections that are
/// filtered after loading.
pub fn refine(api: &Api, mut items: Vec<Value>, searched: &[&str]) -> Vec<Value> {
    let search = api.text("search").unwrap_or_default().to_lowercase();
    let include = api.ids("include");
    let exclude = api.ids("exclude").unwrap_or_default();
    let slugs = api.list("slug");
    let id = |item: &Value| item["id"].as_i64().unwrap_or(0);

    items.retain(|item| {
        (search.is_empty()
            || searched
                .iter()
                .any(|key| item[*key].as_str().is_some_and(|v| v.to_lowercase().contains(&search))))
            && include.as_ref().is_none_or(|wanted| wanted.contains(&id(item)))
            && !exclude.contains(&id(item))
            && slugs.as_ref().is_none_or(|wanted| {
                item["slug"]
                    .as_str()
                    .is_some_and(|slug| wanted.iter().any(|w| w == slug))
            })
    });

    if let Some(order) = api.text("orderby") {
        match order.as_str() {
            "id" | "registered_date" => items.sort_by_key(id),
            "count" => items.sort_by_key(|item| (item["count"].as_i64().unwrap_or(0), id(item))),
            "name" | "slug" | "title" | "date" | "email" | "url" | "description" => {
                items.sort_by_key(|item| item[&order].as_str().unwrap_or_default().to_lowercase());
            }
            "include" => {
                let wanted = include.clone().unwrap_or_default();
                // Without `include` there is no order to follow, and WordPress returns nothing.
                items.retain(|item| wanted.contains(&id(item)));
                items.sort_by_key(|item| wanted.iter().position(|w| *w == id(item)));
            }
            _ => {}
        }
    }
    if api.text("order").as_deref() == Some("desc") {
        items.reverse();
    }

    items
}

/// `_fields` keeps only the named fields; dotted names keep their top level.
fn only_fields(value: &mut Value, fields: &[String]) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| only_fields(item, fields)),
        Value::Object(map) => map.retain(|key, _| fields.iter().any(|field| field.split('.').next() == Some(key))),
        _ => {}
    }
}

async fn finish(api: &Api, answer: Result<Out, Fail>) -> laravel::Result<Response> {
    let fields = api.list("_fields");
    let embed = api.params.contains_key("_embed");
    let mut headers = Vec::new();

    let (status, mut body) = match answer {
        Err(Fail(status, code, message)) => {
            let body = json!({ "code": code, "message": message, "data": { "status": status } });
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
            return Ok((status, Json(body)).into_response());
        }
        Ok(Out::One(value)) => (StatusCode::OK, value),
        Ok(Out::Created(value)) => (StatusCode::CREATED, value),
        Ok(out @ (Out::All(_) | Out::Page(..))) => {
            let (items, total) = match out {
                Out::Page(items, total) => (items, total),
                Out::All(items) => {
                    let total = items.len() as i64;
                    let cut = items
                        .into_iter()
                        .skip(api.offset() as usize)
                        .take(api.per_page() as usize)
                        .collect();
                    (cut, total)
                }
                _ => unreachable!("matched above"),
            };
            let pages = (total + api.per_page() - 1) / api.per_page();
            headers.push(("x-wordr-total", total.to_string()));
            headers.push(("x-wordr-totalpages", pages.to_string()));
            (StatusCode::OK, Value::Array(items))
        }
    };

    if embed {
        match &mut body {
            Value::Array(items) => {
                for item in items {
                    posts::embed(api, item).await?;
                }
            }
            item => posts::embed(api, item).await?,
        }
    }
    if let Some(mut fields) = fields {
        if embed {
            fields.push("_embedded".to_owned());
        }
        only_fields(&mut body, &fields);
    }

    let mut response = (status, Json(body)).into_response();

    for (name, value) in headers {
        response = response.with_header(name, value);
    }

    Ok(response)
}

/// Decodes `a=1&b[]=2`, the shape of query strings and form bodies.
fn form(text: &str, params: &mut Map<String, Value>) {
    let decode = |part: &str| {
        let bytes = part.replace('+', " ").into_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut index = 0;

        while index < bytes.len() {
            let hex = (bytes[index] == b'%')
                .then(|| bytes.get(index + 1..index + 3))
                .flatten()
                .and_then(|pair| std::str::from_utf8(pair).ok())
                .and_then(|pair| u8::from_str_radix(pair, 16).ok());

            match hex {
                Some(byte) => {
                    out.push(byte);
                    index += 3;
                }
                None => {
                    out.push(bytes[index]);
                    index += 1;
                }
            }
        }

        String::from_utf8_lossy(&out).into_owned()
    };

    for pair in text.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (name, value) = (decode(name), decode(value));

        match name.split_once('[') {
            Some((base, _)) => {
                let entry = params
                    .entry(base.to_owned())
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Value::Array(items) = entry {
                    items.push(value.into());
                }
            }
            None => {
                params.insert(name, value.into());
            }
        }
    }
}

/// The account of an HTTP Basic `Authorization` header with an application password.
/// The login and password of a Basic `Authorization` header.
fn credentials(header: Option<&str>) -> Option<(String, String)> {
    let decoded = header
        .and_then(|value| value.strip_prefix("Basic "))
        .and_then(|value| base64::engine::general_purpose::STANDARD.decode(value).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok())?;
    let (login, password) = decoded.split_once(':')?;

    // WordPress shows application passwords in groups of four...
    Some((login.to_owned(), password.replace(' ', "")))
}

pub async fn basic_user(header: Option<&str>) -> laravel::Result<Option<User>> {
    let Some((login, password)) = credentials(header) else {
        return Ok(None);
    };
    let Some(user) = users::find_by_login(&login).await? else {
        return Ok(None);
    };

    Ok((user.is_member() && users::check_app_password(user.id, &password).await?).then_some(user))
}

/// The application password in a Basic header, when it is one of the named user's passwords.
async fn signing_key(header: Option<&str>) -> laravel::Result<Option<users::AppPassword>> {
    let Some((login, password)) = credentials(header) else {
        return Ok(None);
    };
    let Some(user) = users::find_by_login(&login).await? else {
        return Ok(None);
    };

    users::app_password_entry(user.id, &password).await
}

async fn route(api: &Api, path: &[&str]) -> Answer {
    match path {
        [] | ["wordr", "v2"] => Ok(Ok(Out::One(system::index(api).await?))),
        ["oembed", "1.0", "embed"] => system::oembed(api).await,
        ["wordr", "v2", rest @ ..] => match rest {
            [
                "users"
                | "comments"
                | "media"
                | "categories"
                | "tags"
                | "menus"
                | "wordr_pattern_category"
                | "menu-items"
                | "menu-locations",
                ..,
            ] => objects::route(api, rest).await,
            [taxonomy, ..]
                if api.registry.taxonomy(taxonomy).is_some() && !matches!(*taxonomy, "category" | "post_tag") =>
            {
                objects::route(api, rest).await
            }
            [first, ..] if posts::kind(api, first).is_some() => posts::route(api, rest).await,
            _ => system::route(api, rest).await,
        },
        _ => Ok(Err(no_route())),
    }
}

/// Every `/wordr-json` request except multipart uploads.
pub async fn handle(method: Method, request: Request) -> laravel::Result<Response> {
    let path = request
        .uri()
        .path()
        .trim_start_matches("/wordr-json")
        .trim_matches('/')
        .to_owned();
    let mut params = Map::new();
    form(request.uri().query().unwrap_or_default(), &mut params);

    let kind = request.header("content-type").unwrap_or_default().to_owned();

    if kind.starts_with("application/x-www-form-urlencoded") {
        if let Some(body) = request.content() {
            form(&String::from_utf8_lossy(body.as_ref()), &mut params);
        }
    } else if let Ok(Value::Object(body)) = request.json::<Value>() {
        params.extend(body);
    }

    let user = basic_user(request.header("authorization")).await?;
    let key = signing_key(request.header("authorization")).await?;
    let signed_by = key.as_ref().map(|key| key.uuid.clone());
    let scope = key.as_ref().map_or_else(|| "full".to_owned(), |key| key.scope.clone());
    // Clients behind strict proxies send the real method in a header.
    let method = request
        .header("x-http-method-override")
        .filter(|_| method == Method::POST)
        .map_or_else(|| method.to_string(), str::to_ascii_uppercase);

    let segments: Vec<&str> = path.split('/').filter(|segment| !segment.is_empty()).collect();

    let mut api = Api::new(&method, user, params).await?;
    api.signed_by = signed_by;
    api.scope = scope;

    // A key with a narrower scope than `full` reaches only what its scope allows.
    if !scope_allows(&api.scope, &method, &segments) {
        return finish(&api, Err(scope_refused())).await;
    }

    // Routes that plugins register take their raw input.
    if !matches!(segments.first(), None | Some(&"wordr" | &"oembed")) {
        return plugin(&method, &path, request).await;
    }

    let answer = route(&api, &segments).await?;

    finish(&api, answer).await
}

/// What a key of each scope may reach. `full` is the owner's own access. `read` only reads. `edit` also writes
/// the content: posts, pages, media, comments and categories or tags. Users other than the key's own account,
/// and plugin routes, need `full`.
pub fn scope_allows(scope: &str, method: &str, segments: &[&str]) -> bool {
    if scope == "full" {
        return true;
    }
    if segments.first() != Some(&"wordr") {
        return false;
    }
    // A narrower key may read its own account, but not the other users or the connectors.
    if segments.get(2) == Some(&"users") {
        return segments.len() == 4 && segments.get(3) == Some(&"me") && matches!(method, "GET" | "HEAD" | "OPTIONS");
    }
    if matches!(method, "GET" | "HEAD" | "OPTIONS") {
        return true;
    }

    scope == "edit"
        && matches!(
            segments.get(2),
            Some(&("posts" | "pages" | "media" | "comments" | "categories" | "tags"))
        )
}

fn scope_refused() -> Fail {
    Fail(
        403,
        "rest_forbidden_scope",
        "This key's permission does not allow that. Change its scope in WordR's Connectors page.",
    )
}

/// Routes that plugins register with `register_rest_route`.
async fn plugin(method: &str, path: &str, request: Request) -> laravel::Result<Response> {
    let extensions = Extensions::load(Theme::active().await?.functions().as_deref()).await?;
    let mut input = rhai::Map::new();
    input.insert("method".into(), method.to_owned().into());
    input.insert("path".into(), path.to_owned().into());
    input.insert(
        "body".into(),
        request
            .json::<Value>()
            .ok()
            .and_then(|v| rhai::serde::to_dynamic(v).ok())
            .unwrap_or_default(),
    );

    let Some(output) = extensions.rest_route(method, path, input) else {
        let Fail(status, code, message) = no_route();
        let body = json!({ "code": code, "message": message, "data": { "status": status } });
        return Ok((StatusCode::NOT_FOUND, Json(body)).into_response());
    };

    extensions.finish().await?;

    Ok(Json(output).into_response())
}

#[laravel::input]
#[validate(anyone)]
pub struct MediaUpload {
    file: Option<UploadedFile>,
}

#[laravel::input]
#[validate(anyone)]
pub struct PackageUpload {
    file: Option<UploadedFile>,
}

/// `POST wordr/v2/themes`, as a multipart form holding a theme zip.
pub async fn upload_theme(headers: HeaderMap, Valid(upload): Valid<PackageUpload>) -> laravel::Result<Response> {
    package_upload(headers, Kind::Theme, upload.file).await
}

/// `POST wordr/v2/plugins`, as a multipart form holding a plugin zip.
pub async fn upload_plugin(headers: HeaderMap, Valid(upload): Valid<PackageUpload>) -> laravel::Result<Response> {
    package_upload(headers, Kind::Plugin, upload.file).await
}

async fn package_upload(headers: HeaderMap, kind: Kind, file: Option<UploadedFile>) -> laravel::Result<Response> {
    let user = basic_user(headers.get("authorization").and_then(|value| value.to_str().ok())).await?;
    let api = Api::new("POST", user, Map::new()).await?;
    let answer = system::install_package(&api, kind, file).await?;

    finish(&api, answer).await
}

#[laravel::input]
#[validate(anyone)]
pub struct FontUpload {
    file: Option<UploadedFile>,
    font_face_settings: Option<String>,
}

/// `POST wordr/v2/font-families/{family}/font-faces/upload`, as a multipart form.
pub async fn upload_font_face(
    headers: HeaderMap,
    Params(family): Params<String>,
    Valid(upload): Valid<FontUpload>,
) -> laravel::Result<Response> {
    let user = basic_user(headers.get("authorization").and_then(|value| value.to_str().ok())).await?;
    let api = Api::new("POST", user, Map::new()).await?;
    let family = family.parse::<i64>().unwrap_or(0);
    let answer = extras::upload_font_face(&api, family, upload.file, upload.font_face_settings).await?;

    finish(&api, answer).await
}

/// `POST wordr/v2/media`, as a multipart form.
pub async fn upload(headers: HeaderMap, Valid(upload): Valid<MediaUpload>) -> laravel::Result<Response> {
    let user = basic_user(headers.get("authorization").and_then(|value| value.to_str().ok())).await?;
    let api = Api::new("POST", user, Map::new()).await?;
    let answer = objects::upload(&api, upload.file).await?;

    finish(&api, answer).await
}
