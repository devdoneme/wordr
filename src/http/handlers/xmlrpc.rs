//! The `/xmlrpc.php` endpoint used by older blogging clients. It takes an
//! application password, never the login password, and reads no cookies.

use std::collections::BTreeMap;

use base64::Engine as _;
use laravel::http::IntoResponse;
use laravel::prelude::*;
use roxmltree::Node;

use crate::wordr::comments::{self, Comment};
use crate::wordr::media::{self, Attachment};
use crate::wordr::posts::{self, Draft, Filter, Post};
use crate::wordr::terms::{self, Term};
use crate::wordr::types::{PostType, Registry, Taxonomy};
use crate::wordr::users::{self, User};
use crate::wordr::{format, options};

#[derive(Debug, Clone)]
pub enum Value {
    Text(String),
    Int(i64),
    Bool(bool),
    Array(Vec<Value>),
    Struct(BTreeMap<String, Value>),
}

impl Value {
    fn text(&self) -> String {
        match self {
            Value::Text(text) => text.clone(),
            Value::Int(number) => number.to_string(),
            Value::Bool(flag) => u8::from(*flag).to_string(),
            _ => String::new(),
        }
    }

    fn int(&self) -> i64 {
        self.text().trim().parse().unwrap_or(0)
    }

    fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Struct(map) => map.get(name),
            _ => None,
        }
    }

    fn write(&self, xml: &mut String) {
        xml.push_str("<value>");

        match self {
            Value::Text(text) => xml.push_str(&format!("<string>{}</string>", format::escape(text))),
            Value::Int(number) => xml.push_str(&format!("<int>{number}</int>")),
            Value::Bool(flag) => xml.push_str(&format!("<boolean>{}</boolean>", u8::from(*flag))),
            Value::Array(items) => {
                xml.push_str("<array><data>");
                items.iter().for_each(|item| item.write(xml));
                xml.push_str("</data></array>");
            }
            Value::Struct(map) => {
                xml.push_str("<struct>");
                for (name, value) in map {
                    xml.push_str(&format!("<member><name>{}</name>", format::escape(name)));
                    value.write(xml);
                    xml.push_str("</member>");
                }
                xml.push_str("</struct>");
            }
        }

        xml.push_str("</value>");
    }
}

fn record<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Struct(
        fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    )
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|child| child.has_tag_name(name))
}

fn read(node: Node<'_, '_>, depth: u8) -> Value {
    if depth > 8 {
        return Value::Text(String::new());
    }

    let Some(kind) = node.children().find(Node::is_element) else {
        return Value::Text(node.text().unwrap_or_default().to_owned());
    };
    let text = || kind.text().unwrap_or_default().to_owned();

    match kind.tag_name().name() {
        "int" | "i4" | "i8" => Value::Int(text().trim().parse().unwrap_or(0)),
        "boolean" => Value::Bool(text().trim() == "1"),
        "array" => Value::Array(
            child(kind, "data")
                .into_iter()
                .flat_map(|data| data.children().filter(|c| c.has_tag_name("value")))
                .map(|value| read(value, depth + 1))
                .collect(),
        ),
        "struct" => Value::Struct(
            kind.children()
                .filter(|c| c.has_tag_name("member"))
                .filter_map(|member| {
                    let name = child(member, "name")?.text()?.to_owned();
                    Some((name, read(child(member, "value")?, depth + 1)))
                })
                .collect(),
        ),
        _ => Value::Text(text()),
    }
}

/// The method name and parameters. DTDs are rejected, so no entity tricks.
fn parse(body: &str) -> Option<(String, Vec<Value>)> {
    let document = roxmltree::Document::parse(body).ok()?;
    let call = document.root_element();
    let method = child(call, "methodName")?.text()?.trim().to_owned();
    let params = child(call, "params")
        .into_iter()
        .flat_map(|params| params.children().filter(|c| c.has_tag_name("param")))
        .filter_map(|param| child(param, "value").map(|value| read(value, 0)))
        .collect();

    Some((method, params))
}

struct Fault(i64, &'static str);

fn respond(result: Result<Value, Fault>) -> Response {
    let mut xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><methodResponse>".to_owned();

    match result {
        Ok(value) => {
            xml.push_str("<params><param>");
            value.write(&mut xml);
            xml.push_str("</param></params>");
        }
        Err(Fault(code, message)) => {
            xml.push_str("<fault>");
            record([
                ("faultCode", Value::Int(code)),
                ("faultString", Value::Text(message.to_owned())),
            ])
            .write(&mut xml);
            xml.push_str("</fault>");
        }
    }

    xml.push_str("</methodResponse>");
    xml.into_response()
        .with_header("content-type", "text/xml; charset=utf-8")
}

/// Every method but pingback, which lets strangers make a site send requests.
const METHODS: &[&str] = &[
    "system.listMethods",
    "system.getCapabilities",
    "system.multicall",
    "demo.sayHello",
    "demo.addTwoNumbers",
    "wordr.getUsersBlogs",
    "wordr.getPosts",
    "wordr.getPost",
    "wordr.newPost",
    "wordr.editPost",
    "wordr.deletePost",
    "wordr.getPages",
    "wordr.getPage",
    "wordr.getPageList",
    "wordr.newPage",
    "wordr.editPage",
    "wordr.deletePage",
    "wordr.getCategories",
    "wordr.getTags",
    "wordr.newCategory",
    "wordr.deleteCategory",
    "wordr.suggestCategories",
    "wordr.getTaxonomies",
    "wordr.getTaxonomy",
    "wordr.getTerms",
    "wordr.getTerm",
    "wordr.newTerm",
    "wordr.editTerm",
    "wordr.deleteTerm",
    "wordr.getPostTypes",
    "wordr.getPostType",
    "wordr.getPostFormats",
    "wordr.getPostStatusList",
    "wordr.getPageStatusList",
    "wordr.getComments",
    "wordr.getComment",
    "wordr.newComment",
    "wordr.editComment",
    "wordr.deleteComment",
    "wordr.getCommentCount",
    "wordr.getCommentStatusList",
    "wordr.getOptions",
    "wordr.setOptions",
    "wordr.getUsers",
    "wordr.getUser",
    "wordr.getProfile",
    "wordr.editProfile",
    "wordr.getAuthors",
    "wordr.getMediaLibrary",
    "wordr.getMediaItem",
    "wordr.uploadFile",
    "metaWeblog.getRecentPosts",
    "metaWeblog.newPost",
    "metaWeblog.getPost",
    "metaWeblog.editPost",
    "metaWeblog.getCategories",
    "metaWeblog.newMediaObject",
    "metaWeblog.deletePost",
    "metaWeblog.getUsersBlogs",
    "blogger.getUsersBlogs",
    "blogger.getUserInfo",
    "blogger.deletePost",
    "mt.getCategoryList",
    "mt.getPostCategories",
    "mt.setPostCategories",
    "mt.publishPost",
    "mt.getRecentPostTitles",
    "mt.supportedMethods",
];

async fn login(name: Option<&Value>, password: Option<&Value>) -> laravel::Result<Option<User>> {
    let (Some(name), Some(password)) = (name, password) else {
        return Ok(None);
    };
    let Some(user) = users::find_by_login(&name.text()).await? else {
        return Ok(None);
    };
    let password = password.text().replace(' ', "");

    Ok((user.is_member() && users::check_app_password(user.id, &password).await?).then_some(user))
}

fn denied() -> Fault {
    Fault(401, "Sorry, you are not allowed to do that.")
}

fn missing() -> Fault {
    Fault(404, "Not found.")
}

fn may_edit(user: &User, post: &Post) -> bool {
    if post.post_type == "page" || post.author_id != user.id {
        user.can("edit_others_posts")
    } else {
        user.can("publish_posts") || (user.can("edit_posts") && !post.is_public())
    }
}

fn text(value: impl ToString) -> Value {
    Value::Text(value.to_string())
}

fn post_record(post: &Post) -> Value {
    record([
        ("post_id", text(post.id)),
        ("postid", text(post.id)),
        ("page_id", Value::Int(post.id)),
        ("post_title", text(&post.title)),
        ("title", text(&post.title)),
        ("post_content", text(&post.content)),
        ("description", text(&post.content)),
        ("post_excerpt", text(&post.excerpt)),
        ("mt_excerpt", text(&post.excerpt)),
        ("post_status", text(&post.status)),
        ("post_type", text(&post.post_type)),
        ("post_name", text(&post.slug)),
        ("wordr_slug", text(&post.slug)),
        ("post_date", text(&post.date)),
        ("dateCreated", text(&post.date)),
        ("post_author", text(post.author_id)),
        ("comment_status", text(&post.comment_status)),
        ("link", text(post.url())),
    ])
}

fn term_record(term: &Term) -> Value {
    record([
        ("term_id", text(term.id)),
        ("categoryId", text(term.id)),
        ("tag_id", text(term.id)),
        ("name", text(&term.name)),
        ("categoryName", text(&term.name)),
        ("slug", text(&term.slug)),
        ("taxonomy", text(&term.taxonomy)),
        ("count", Value::Int(term.count)),
        ("html_url", text(term.url())),
    ])
}

fn comment_record(comment: &Comment) -> Value {
    record([
        ("comment_id", text(comment.id)),
        ("post_id", text(comment.post_id)),
        ("parent", text(comment.parent)),
        ("author", text(&comment.author)),
        ("author_email", text(&comment.email)),
        ("content", text(&comment.content)),
        (
            "status",
            text(match comment.approved.as_str() {
                "1" => "approve",
                "0" => "hold",
                other => other,
            }),
        ),
        ("date_created_gmt", text(&comment.date)),
    ])
}

fn user_record(user: &User) -> Value {
    record([
        ("user_id", text(user.id)),
        ("username", text(&user.login)),
        ("display_name", text(&user.display_name)),
        ("nickname", text(&user.display_name)),
        ("email", text(&user.email)),
        ("roles", Value::Array(vec![text(user.role())])),
    ])
}

fn media_record(file: &Attachment) -> Value {
    record([
        ("attachment_id", text(file.id)),
        ("id", text(file.id)),
        ("title", text(&file.title)),
        ("link", text(&file.url)),
        ("url", text(&file.url)),
        ("thumbnail", text(&file.thumbnail)),
        ("type", text(&file.mime)),
    ])
}

struct Call<'a> {
    user: User,
    method: &'a str,
    /// The parameters after the user name and password.
    rest: &'a [Value],
    registry: Registry,
}

impl Call<'_> {
    fn number(&self, index: usize) -> i64 {
        self.rest.get(index).map(Value::int).unwrap_or(0)
    }

    fn string(&self, index: usize) -> String {
        self.rest.get(index).map(Value::text).unwrap_or_default()
    }

    fn option(&self, index: usize, name: &str) -> String {
        self.rest
            .get(index)
            .and_then(|v| v.field(name))
            .map(Value::text)
            .unwrap_or_default()
    }

    async fn post(&self, id: i64) -> laravel::Result<Option<Post>> {
        Ok(posts::find(id)
            .await?
            .filter(|post| self.registry.post_type(&post.post_type).is_some() && may_edit(&self.user, post)))
    }

    /// Creates a post, or updates `existing`, from a content struct.
    async fn save(
        &self,
        existing: Option<Post>,
        content: &Value,
        forced_type: Option<&str>,
        publish: Option<bool>,
    ) -> laravel::Result<Result<i64, Fault>> {
        let user = &self.user;
        let field = |a: &str, b: &str| content.field(a).or_else(|| content.field(b)).map(Value::text);
        let old = existing.clone().unwrap_or(Post {
            status: "draft".to_owned(),
            comment_status: "open".to_owned(),
            post_type: "post".to_owned(),
            ..Post::default()
        });
        let post_type = match (&existing, forced_type) {
            (Some(post), _) => post.post_type.clone(),
            (None, Some(forced)) => forced.to_owned(),
            (None, None) => field("post_type", "post_type").unwrap_or(old.post_type),
        };
        let status = match publish {
            Some(true) => "publish".to_owned(),
            _ => field("post_status", "page_status").unwrap_or(old.status),
        };
        let allowed = user.can("edit_posts")
            && self.registry.post_type(&post_type).is_some()
            && (post_type != "page" || user.can("edit_others_posts"))
            && ["publish", "draft", "pending", "private", "future"].contains(&status.as_str())
            && (!matches!(status.as_str(), "publish" | "private" | "future") || user.can("publish_posts"));

        if !allowed {
            return Ok(Err(denied()));
        }

        let title = field("post_title", "title").unwrap_or(old.title);
        let mut body = field("post_content", "description").unwrap_or(old.content);
        let mut excerpt = field("post_excerpt", "mt_excerpt").unwrap_or(old.excerpt);

        if !user.can("unfiltered_html") {
            body = format::kses(&body);
            excerpt = format::kses(&excerpt);
        }

        let slug = field("post_name", "wordr_slug").unwrap_or(old.slug);
        let draft = Draft {
            author_id: existing.as_ref().map_or(user.id, |post| post.author_id),
            post_type: &post_type,
            title: &title,
            content: &body,
            excerpt: &excerpt,
            slug: &slug,
            status: &status,
            comment_status: &old.comment_status,
            date: None,
        };
        let id = match &existing {
            Some(post) => {
                posts::update(post.id, &draft).await?;
                post.id
            }
            None => posts::insert(&draft).await?,
        };

        // Category names, as metaWeblog sends them.
        if post_type == "post" {
            let names: Vec<String> = match content.field("categories") {
                Some(Value::Array(items)) => items.iter().map(Value::text).collect(),
                _ => Vec::new(),
            };
            let mut ids = Vec::new();

            for name in names {
                if let Some(term) = terms::find("category", &format::slugify(&name)).await? {
                    ids.push(term.taxonomy_id);
                }
            }

            if !ids.is_empty() {
                terms::sync(id, &["category"], &ids).await?;
            } else if existing.is_none() {
                let fallback = terms::ensure("category", "Uncategorized").await?;
                terms::sync(id, &["category"], &[fallback]).await?;
            }
        }

        terms::recount().await?;

        Ok(Ok(id))
    }

    async fn list(&self, post_type: &str, limit: i64) -> laravel::Result<Vec<Post>> {
        let (found, _) = posts::list(&Filter {
            post_type,
            status: "any",
            author_id: if self.user.can("edit_others_posts") {
                0
            } else {
                self.user.id
            },
            limit: if limit > 0 { limit.min(100) } else { 10 },
            ..Filter::default()
        })
        .await?;

        Ok(found)
    }

    async fn upload(&self, data: &Value) -> laravel::Result<Result<Value, Fault>> {
        if !self.user.can("upload_files") {
            return Ok(Err(denied()));
        }

        let name = data.field("name").map(Value::text).unwrap_or_default();
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let encoded: String = data
            .field("bits")
            .map(Value::text)
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded) else {
            return Ok(Err(Fault(400, "The file is not valid base64.")));
        };
        let extension = name
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .unwrap_or_default();

        Ok(match media::store(self.user.id, name, &extension, bytes).await? {
            Ok(id) => Ok(media_record(&media::find(id).await?.or_abort(404)?)),
            Err(_) => Err(Fault(415, "That file is not allowed.")),
        })
    }

    async fn term(&self, taxonomy: &str, id: i64) -> laravel::Result<Option<Term>> {
        match self.registry.taxonomy(taxonomy) {
            Some(_) => terms::by_id(taxonomy, id).await,
            None => Ok(None),
        }
    }

    async fn run(&self) -> laravel::Result<Result<Value, Fault>> {
        let user = &self.user;
        let editor = user.can("edit_posts");
        let manager = user.can("manage_categories");
        let moderator = user.can("moderate_comments");
        let first = self.rest.first();

        Ok(match self.method {
            "wordr.getUsersBlogs" | "blogger.getUsersBlogs" | "metaWeblog.getUsersBlogs" => {
                let home = options::get_or("home", "").await?;
                Ok(Value::Array(vec![record([
                    ("blogid", text(crate::wordr::site::id())),
                    ("blogName", Value::Text(options::get_or("blogname", "WordR").await?)),
                    ("url", Value::Text(format!("{home}/"))),
                    ("xmlrpc", Value::Text(format!("{home}/xmlrpc.php"))),
                    ("isAdmin", Value::Bool(user.can("manage_options"))),
                ])]))
            }

            // Posts and pages.
            "wordr.getPosts" | "metaWeblog.getRecentPosts" | "mt.getRecentPostTitles" | "wordr.getPages" if editor => {
                let post_type = if self.method == "wordr.getPages" {
                    "page".to_owned()
                } else {
                    self.option(0, "post_type")
                };
                let post_type = if post_type.is_empty() { "post" } else { &post_type };
                let limit = self.option(0, "number").parse().unwrap_or_else(|_| self.number(0));

                if self.registry.post_type(post_type).is_none() {
                    return Ok(Err(missing()));
                }

                Ok(Value::Array(
                    self.list(post_type, limit).await?.iter().map(post_record).collect(),
                ))
            }
            "wordr.getPageList" if editor => Ok(Value::Array(
                self.list("page", 100).await?.iter().map(post_record).collect(),
            )),
            "wordr.getPost" | "wordr.getPage" | "metaWeblog.getPost" => match self.post(self.number(0)).await? {
                Some(post) => Ok(post_record(&post)),
                None => Err(missing()),
            },
            "wordr.newPost" | "wordr.newPage" | "metaWeblog.newPost" => match first {
                Some(content) => {
                    let forced = (self.method == "wordr.newPage").then_some("page");
                    let publish = self.rest.get(1).map(|v| v.int() == 1);
                    self.save(None, content, forced, publish).await?.map(text)
                }
                None => Err(Fault(400, "Missing content.")),
            },
            "wordr.editPost" | "wordr.editPage" | "metaWeblog.editPost" => {
                match (self.post(self.number(0)).await?, self.rest.get(1)) {
                    (Some(post), Some(content)) => {
                        let publish = self.rest.get(2).map(|v| v.int() == 1);
                        self.save(Some(post), content, None, publish)
                            .await?
                            .map(|_| Value::Bool(true))
                    }
                    _ => Err(missing()),
                }
            }
            "wordr.deletePost" | "wordr.deletePage" | "metaWeblog.deletePost" | "blogger.deletePost" => {
                match self.post(self.number(0)).await? {
                    Some(post) => {
                        posts::set_status(post.id, "trash").await?;
                        terms::recount().await?;
                        Ok(Value::Bool(true))
                    }
                    None => Err(missing()),
                }
            }
            "mt.publishPost" => match self.post(self.number(0)).await? {
                Some(post) if user.can("publish_posts") => {
                    posts::set_status(post.id, "publish").await?;
                    terms::recount().await?;
                    Ok(Value::Bool(true))
                }
                _ => Err(missing()),
            },

            // Categories, tags and other taxonomies.
            "wordr.getCategories" | "metaWeblog.getCategories" | "mt.getCategoryList" if editor => Ok(Value::Array(
                terms::all("category").await?.iter().map(term_record).collect(),
            )),
            "wordr.getTags" if editor => Ok(Value::Array(
                terms::all("post_tag").await?.iter().map(term_record).collect(),
            )),
            "wordr.suggestCategories" if editor => {
                let wanted = self.string(0).to_lowercase();
                let found = terms::all("category").await?;
                Ok(Value::Array(
                    found
                        .iter()
                        .filter(|t| t.name.to_lowercase().starts_with(&wanted))
                        .map(term_record)
                        .collect(),
                ))
            }
            "wordr.newCategory" | "wordr.newTerm" if manager => {
                let taxonomy = match self.method {
                    "wordr.newCategory" => "category".to_owned(),
                    _ => self.option(0, "taxonomy"),
                };
                let name = self.option(0, "name");

                if self.registry.taxonomy(&taxonomy).is_none() || format::slugify(&name).is_empty() {
                    return Ok(Err(Fault(400, "A known taxonomy and a name are required.")));
                }

                let taxonomy_id = terms::ensure(&taxonomy, &name).await?;
                let id = terms::all(&taxonomy)
                    .await?
                    .into_iter()
                    .find(|t| t.taxonomy_id == taxonomy_id)
                    .map(|t| t.id);
                Ok(text(id.unwrap_or_default()))
            }
            "wordr.deleteCategory" | "wordr.deleteTerm" if manager => {
                let (taxonomy, id) = match self.method {
                    "wordr.deleteCategory" => ("category".to_owned(), self.number(0)),
                    _ => (self.string(0), self.number(1)),
                };
                match self.term(&taxonomy, id).await? {
                    Some(term) => {
                        terms::delete(term.taxonomy_id).await?;
                        Ok(Value::Bool(true))
                    }
                    None => Err(missing()),
                }
            }
            "wordr.editTerm" if manager => match self.term(&self.option(1, "taxonomy"), self.number(0)).await? {
                Some(term) => {
                    let name = self.option(1, "name");
                    let name = if name.is_empty() { term.name.clone() } else { name };
                    Ok(Value::Bool(terms::rename(&term, &name, &self.option(1, "slug")).await?))
                }
                None => Err(missing()),
            },
            "wordr.getTerms" if editor => {
                let taxonomy = self.string(0);
                match self.registry.taxonomy(&taxonomy) {
                    Some(_) => Ok(Value::Array(
                        terms::all(&taxonomy).await?.iter().map(term_record).collect(),
                    )),
                    None => Err(missing()),
                }
            }
            "wordr.getTerm" if editor => match self.term(&self.string(0), self.number(1)).await? {
                Some(term) => Ok(term_record(&term)),
                None => Err(missing()),
            },
            "wordr.getTaxonomies" | "wordr.getTaxonomy" if editor => {
                let describe = |t: &Taxonomy| {
                    record([
                        ("name", text(&t.name)),
                        ("label", text(&t.label)),
                        ("hierarchical", Value::Bool(t.hierarchical)),
                    ])
                };
                match self.method {
                    "wordr.getTaxonomies" => Ok(Value::Array(self.registry.taxonomies.iter().map(describe).collect())),
                    _ => self
                        .registry
                        .taxonomy(&self.string(0))
                        .map(describe)
                        .ok_or_else(missing),
                }
            }
            "mt.getPostCategories" => match self.post(self.number(0)).await? {
                Some(post) => {
                    let found = terms::for_post(post.id).await?;
                    Ok(Value::Array(
                        found
                            .iter()
                            .filter(|t| t.taxonomy == "category")
                            .map(term_record)
                            .collect(),
                    ))
                }
                None => Err(missing()),
            },
            "mt.setPostCategories" => match self.post(self.number(0)).await? {
                Some(post) => {
                    let wanted: Vec<i64> = match self.rest.get(1) {
                        Some(Value::Array(items)) => items
                            .iter()
                            .filter_map(|v| v.field("categoryId").map(Value::int))
                            .collect(),
                        _ => Vec::new(),
                    };
                    let ids: Vec<i64> = terms::all("category")
                        .await?
                        .iter()
                        .filter(|t| wanted.contains(&t.id))
                        .map(|t| t.taxonomy_id)
                        .collect();
                    terms::sync(post.id, &["category"], &ids).await?;
                    Ok(Value::Bool(true))
                }
                None => Err(missing()),
            },

            // Types and statuses.
            "wordr.getPostTypes" | "wordr.getPostType" if editor => {
                let describe = |t: &PostType| {
                    record([
                        ("name", text(&t.name)),
                        ("label", text(&t.label)),
                        ("public", Value::Bool(t.public)),
                    ])
                };
                match self.method {
                    "wordr.getPostTypes" => Ok(Value::Struct(
                        self.registry
                            .post_types
                            .iter()
                            .map(|t| (t.name.clone(), describe(t)))
                            .collect(),
                    )),
                    _ => self
                        .registry
                        .post_type(&self.string(0))
                        .map(describe)
                        .ok_or_else(missing),
                }
            }
            "wordr.getPostFormats" if editor => Ok(Value::Struct(BTreeMap::from([(
                "standard".to_owned(),
                text("Standard"),
            )]))),
            "wordr.getPostStatusList" | "wordr.getPageStatusList" if editor => Ok(record([
                ("draft", text("Draft")),
                ("pending", text("Pending Review")),
                ("private", text("Private")),
                ("publish", text("Published")),
            ])),

            // Comments.
            "wordr.getComments" if moderator => {
                let post = self.option(0, "post_id").parse::<i64>().unwrap_or(0);
                let found = comments::recent().await?;
                Ok(Value::Array(
                    found
                        .iter()
                        .filter(|c| post == 0 || c.post_id == post)
                        .map(comment_record)
                        .collect(),
                ))
            }
            "wordr.getComment" if moderator => match comments::find(self.number(0)).await? {
                Some(comment) => Ok(comment_record(&comment)),
                None => Err(missing()),
            },
            "wordr.getCommentCount" if moderator => {
                let id = self.number(0);
                let found: Vec<Comment> = comments::recent()
                    .await?
                    .into_iter()
                    .filter(|c| c.post_id == id)
                    .collect();
                let count = |status: &str| Value::Int(found.iter().filter(|c| c.approved == status).count() as i64);
                Ok(record([
                    ("approved", count("1")),
                    ("awaiting_moderation", count("0")),
                    ("spam", count("spam")),
                    ("total_comments", Value::Int(found.len() as i64)),
                ]))
            }
            "wordr.getCommentStatusList" if moderator => Ok(record([
                ("hold", text("Unapproved")),
                ("approve", text("Approved")),
                ("spam", text("Spam")),
            ])),
            "wordr.newComment" => {
                let post = posts::find(self.number(0))
                    .await?
                    .filter(|p| p.is_public() && p.comment_status == "open");
                let content = self.option(1, "content");
                match post {
                    Some(post) if !content.trim().is_empty() => {
                        let id = comments::insert(&comments::NewComment {
                            post_id: post.id,
                            user_id: user.id,
                            author: &user.display_name,
                            email: &user.email,
                            content: &format::kses(&content),
                            approved: true,
                        })
                        .await?;
                        Ok(text(id))
                    }
                    _ => Err(missing()),
                }
            }
            "wordr.editComment" if moderator => match comments::find(self.number(0)).await? {
                Some(comment) => {
                    let content = self.option(1, "content");
                    if !content.is_empty() {
                        comments::edit(comment.id, &format::kses(&content)).await?;
                    }
                    let status = match self.option(1, "status").as_str() {
                        "approve" => Some("1"),
                        "hold" => Some("0"),
                        "spam" => Some("spam"),
                        _ => None,
                    };
                    if let Some(status) = status {
                        comments::set_status(comment.id, status).await?;
                    }
                    Ok(Value::Bool(true))
                }
                None => Err(missing()),
            },
            "wordr.deleteComment" if moderator => {
                comments::delete(self.number(0)).await?;
                Ok(Value::Bool(true))
            }

            // Options and users.
            "wordr.getOptions" | "wordr.setOptions" if user.can("manage_options") => {
                const EDITABLE: [(&str, &str); 2] = [("blog_title", "blogname"), ("blog_tagline", "blogdescription")];
                let mut answer = BTreeMap::new();

                for (name, option) in EDITABLE {
                    if self.method == "wordr.setOptions" {
                        let value = self.option(0, name);
                        if !value.is_empty() {
                            options::set(option, &value).await?;
                        }
                    }
                    answer.insert(
                        name.to_owned(),
                        record([("value", Value::Text(options::get_or(option, "").await?))]),
                    );
                }

                Ok(Value::Struct(answer))
            }
            "wordr.getProfile" | "blogger.getUserInfo" => Ok(user_record(user)),
            "wordr.editProfile" => {
                let name = self.option(0, "display_name");
                if !name.trim().is_empty() {
                    users::set_display_name(user.id, name.trim()).await?;
                }
                Ok(Value::Bool(true))
            }
            "wordr.getUsers" if user.can("manage_options") => Ok(Value::Array(
                users::all()
                    .await?
                    .iter()
                    .filter(|u| u.is_member())
                    .map(user_record)
                    .collect(),
            )),
            "wordr.getUser" if user.can("manage_options") || self.number(0) == user.id => {
                match users::find(self.number(0)).await?.filter(User::is_member) {
                    Some(found) => Ok(user_record(&found)),
                    None => Err(missing()),
                }
            }
            "wordr.getAuthors" if editor => Ok(Value::Array(
                users::all()
                    .await?
                    .iter()
                    .filter(|u| u.is_member() && u.can("edit_posts"))
                    .map(|u| {
                        record([
                            ("user_id", text(u.id)),
                            ("user_login", text(&u.login)),
                            ("display_name", text(&u.display_name)),
                        ])
                    })
                    .collect(),
            )),

            // Media.
            "wordr.getMediaLibrary" if user.can("upload_files") => Ok(Value::Array(
                media::recent(100).await?.iter().map(media_record).collect(),
            )),
            "wordr.getMediaItem" if user.can("upload_files") => match media::find(self.number(0)).await? {
                Some(file) => Ok(media_record(&file)),
                None => Err(missing()),
            },
            "wordr.uploadFile" | "metaWeblog.newMediaObject" => match first {
                Some(data) => self.upload(data).await?,
                None => Err(Fault(400, "Missing file.")),
            },

            _ => Err(denied()),
        })
    }
}

/// Answers one method call, including the ones inside `system.multicall`.
async fn dispatch(method: &str, params: &[Value]) -> laravel::Result<Result<Value, Fault>> {
    let list = || Value::Array(METHODS.iter().map(text).collect());

    match method {
        "system.listMethods" | "mt.supportedMethods" => return Ok(Ok(list())),
        "system.getCapabilities" => {
            return Ok(Ok(record([(
                "system.multicall",
                record([("specVersion", Value::Int(1))]),
            )])));
        }
        "demo.sayHello" => return Ok(Ok(text("Hello!"))),
        "demo.addTwoNumbers" => {
            let sum = params.iter().take(2).map(Value::int).fold(0i64, i64::saturating_add);
            return Ok(Ok(Value::Int(sum)));
        }
        _ if !METHODS.contains(&method) => return Ok(Err(Fault(-32601, "Requested method does not exist."))),
        _ => {}
    }

    // Where the user name sits differs between the APIs, and so does the
    // position of the post id when it comes before the credentials.
    let (at, id_at) = match method {
        "wordr.getUsersBlogs" => (0, None),
        "mt.getPostCategories"
        | "mt.setPostCategories"
        | "mt.publishPost"
        | "metaWeblog.getPost"
        | "metaWeblog.editPost" => (1, Some(0)),
        "blogger.deletePost" | "metaWeblog.deletePost" => (2, Some(1)),
        "wordr.getPage" | "wordr.editPage" => (2, Some(1)),
        _ => (1, None),
    };
    let Some(user) = login(params.get(at), params.get(at + 1)).await? else {
        return Ok(Err(Fault(403, "Incorrect username or password.")));
    };

    let mut rest: Vec<Value> = params.get(at + 2..).unwrap_or_default().to_vec();

    if let Some(id_at) = id_at {
        rest.insert(0, params.get(id_at).cloned().unwrap_or(Value::Int(0)));
    }

    let registry = super::admin::registry().await?;

    Call {
        user,
        method,
        rest: &rest,
        registry,
    }
    .run()
    .await
}

async fn multicall(calls: &[Value]) -> laravel::Result<Value> {
    let mut answers = Vec::new();

    // A bound keeps one request from making unlimited password guesses.
    for call in calls.iter().take(10) {
        let method = call.field("methodName").map(Value::text).unwrap_or_default();
        let params = match call.field("params") {
            Some(Value::Array(items)) => items.clone(),
            _ => Vec::new(),
        };
        let answer = if method == "system.multicall" {
            Err(Fault(-32600, "Recursive call."))
        } else {
            dispatch(&method, &params).await?
        };

        answers.push(match answer {
            Ok(value) => Value::Array(vec![value]),
            Err(Fault(code, message)) => record([("faultCode", Value::Int(code)), ("faultString", text(message))]),
        });
    }

    Ok(Value::Array(answers))
}

pub async fn store(request: Request) -> laravel::Result<Response> {
    let call = request
        .content()
        .filter(|body| body.len() <= 1 << 23)
        .and_then(|body| std::str::from_utf8(body).ok().and_then(parse));
    let Some((method, params)) = call else {
        return Ok(respond(Err(Fault(-32700, "Parse error. Not well formed."))));
    };

    let answer = match (method.as_str(), params.first()) {
        ("system.multicall", Some(Value::Array(calls))) => Ok(multicall(calls).await?),
        _ => dispatch(&method, &params).await?,
    };

    Ok(respond(answer))
}
