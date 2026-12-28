use crate::wordr::NewId;
use laravel::db;
use serde::Serialize;

use super::format;

#[derive(Debug, Clone, Default, Serialize, db::FromRow)]
pub struct Post {
    pub id: i64,
    pub author_id: i64,
    pub date: String,
    pub date_gmt: String,
    pub title: String,
    pub content: String,
    pub excerpt: String,
    pub status: String,
    pub comment_status: String,
    #[serde(skip)]
    pub password: String,
    pub slug: String,
    pub post_type: String,
    pub modified: String,
    pub author_name: Option<String>,
    pub author_slug: Option<String>,
}

/// Filters for a post listing. Zero and empty values match everything.
pub struct Filter<'a> {
    pub post_type: &'a str,
    /// `public` lists what visitors may see; `any` lists everything except the trash.
    pub status: &'a str,
    pub search: &'a str,
    pub term_taxonomy_id: i64,
    pub author_id: i64,
    pub limit: i64,
    pub offset: i64,
}

impl Default for Filter<'_> {
    fn default() -> Self {
        Self {
            post_type: "post",
            status: "public",
            search: "",
            term_taxonomy_id: 0,
            author_id: 0,
            limit: 10,
            offset: 0,
        }
    }
}

const SELECT: &str = "SELECT CAST(p.ID AS SIGNED) AS id, CAST(p.post_author AS SIGNED) AS author_id, \
    CAST(p.post_date AS CHAR) AS date, CAST(p.post_date_gmt AS CHAR) AS date_gmt, p.post_title AS title, p.post_content AS content, \
    p.post_excerpt AS excerpt, p.post_status AS status, p.comment_status AS comment_status, \
    p.post_password AS password, p.post_name AS slug, p.post_type AS post_type, \
    CAST(p.post_modified AS CHAR) AS modified, u.display_name AS author_name, \
    u.user_nicename AS author_slug FROM wordr_posts p LEFT JOIN wordr_users u ON u.ID = p.post_author";

const CONDITIONS: &str = " WHERE p.post_type = ? \
    AND ((? = 'public' AND (p.post_status = 'publish' OR (p.post_status = 'future' AND p.post_date_gmt <= ?))) \
      OR (? = 'any' AND p.post_status NOT IN ('trash', 'auto-draft', 'inherit')) \
      OR p.post_status = ?) \
    AND (? = '' OR ((p.post_title LIKE ? ESCAPE '!' OR p.post_content LIKE ? ESCAPE '!') AND p.post_password = '')) \
    AND (? = 0 OR EXISTS (SELECT 1 FROM wordr_term_relationships r WHERE r.object_id = p.ID AND r.term_taxonomy_id = ?)) \
    AND (? = 0 OR p.post_author = ?)";

fn bind_conditions<'a>(query: db::Query<'a>, filter: &Filter<'_>, now: &str) -> db::Query<'a> {
    let Filter {
        post_type,
        status,
        search,
        term_taxonomy_id,
        author_id,
        ..
    } = *filter;
    let pattern = format!("%{}%", search.replace('!', "!!").replace('%', "!%").replace('_', "!_"));

    query
        .bind(post_type)
        .bind(status)
        .bind(now)
        .bind(status)
        .bind(status)
        .bind(search)
        .bind(&pattern)
        .bind(&pattern)
        .bind(term_taxonomy_id)
        .bind(term_taxonomy_id)
        .bind(author_id)
        .bind(author_id)
}

pub async fn list(filter: &Filter<'_>) -> laravel::Result<(Vec<Post>, i64)> {
    let now = super::now();
    let query = crate::wordr::sql(format!(
        "{SELECT}{CONDITIONS} ORDER BY p.post_date DESC, p.ID DESC LIMIT ? OFFSET ?"
    ))?;
    let posts = bind_conditions(query, filter, &now)
        .bind(filter.limit)
        .bind(filter.offset)
        .select_as()
        .await?;
    let count = crate::wordr::sql(format!("SELECT COUNT(*) FROM wordr_posts p{CONDITIONS}"))?;
    let total: Option<i64> = bind_conditions(count, filter, &now).scalar().await?;

    Ok((posts, total.unwrap_or(0)))
}

pub async fn find(id: i64) -> laravel::Result<Option<Post>> {
    crate::wordr::sql(format!("{SELECT} WHERE p.ID = ?"))?
        .bind(id)
        .select_one_as()
        .await
}

pub async fn find_by_type(post_type: &str, slug: &str) -> laravel::Result<Option<Post>> {
    crate::wordr::sql(format!(
        "{SELECT} WHERE p.post_name = ? AND p.post_type = ? ORDER BY p.ID"
    ))?
    .bind(slug)
    .bind(post_type)
    .select_one_as()
    .await
}

pub async fn find_by_slug(slug: &str) -> laravel::Result<Option<Post>> {
    crate::wordr::sql(format!(
        "{SELECT} WHERE p.post_name = ? AND p.post_type IN ('post', 'page') ORDER BY p.ID"
    ))?
    .bind(slug)
    .select_one_as()
    .await
}

impl Post {
    pub fn is_public(&self) -> bool {
        self.status == "publish" || (self.status == "future" && self.date_gmt <= super::now())
    }

    pub fn url(&self) -> String {
        if self.slug.is_empty() || !self.is_public() {
            format!("/?p={}", self.id)
        } else if matches!(
            self.post_type.as_str(),
            "post" | "page" | "wordr_block" | "wordr_navigation"
        ) {
            format!("/{}", self.slug)
        } else {
            format!("/{}/{}", self.post_type, self.slug)
        }
    }
}

pub struct Draft<'a> {
    pub author_id: i64,
    pub post_type: &'a str,
    pub title: &'a str,
    pub content: &'a str,
    pub excerpt: &'a str,
    pub slug: &'a str,
    pub status: &'a str,
    pub comment_status: &'a str,
    /// Publication time as (site time, UTC). Now, when `None`.
    pub date: Option<(String, String)>,
}

pub async fn insert(draft: &Draft<'_>) -> laravel::Result<i64> {
    let Draft {
        author_id,
        post_type,
        title,
        content,
        excerpt,
        slug,
        status,
        comment_status,
        ..
    } = *draft;
    let slug = unique_slug(if slug.is_empty() { title } else { slug }, 0).await?;
    let (now, now_gmt) = (super::time::local_now().await?, super::now());
    let (date, date_gmt) = draft.date.clone().unwrap_or_else(|| (now.clone(), now_gmt.clone()));

    crate::wordr::sql(
        "INSERT INTO wordr_posts (post_author, post_date, post_date_gmt, post_content, post_title, post_excerpt, \
         post_status, comment_status, post_name, to_ping, pinged, post_modified, post_modified_gmt, \
         post_content_filtered, post_type) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, '', '', ?, ?, '', ?)",
    )?
    .bind(author_id)
    .bind(date)
    .bind(date_gmt)
    .bind(content)
    .bind(title)
    .bind(excerpt)
    .bind(status)
    .bind(comment_status)
    .bind(slug)
    .bind(now)
    .bind(now_gmt)
    .bind(post_type)
    .new_id()
    .await
}

/// Saves the post, keeping the previous version as a revision.
pub async fn update(id: i64, draft: &Draft<'_>) -> laravel::Result<()> {
    let Draft {
        title,
        content,
        excerpt,
        slug,
        status,
        comment_status,
        ..
    } = *draft;
    let Some(old) = find(id).await? else {
        return Ok(());
    };

    let changed = old.title != title || old.content != content || old.excerpt != excerpt;

    // WordPress records each saved state. The first change also keeps what was
    // there before, so that nothing can be lost.
    if changed && revisions(id).await?.iter().all(|r| r.slug.ends_with("-autosave-v1")) {
        add_revision(&old).await?;
    }

    let slug = unique_slug(if slug.is_empty() { title } else { slug }, id).await?;
    let (now, now_gmt) = (super::time::local_now().await?, super::now());
    // Publishing a draft dates it at the time of publication, as WordPress does.
    let first_published = matches!(old.status.as_str(), "draft" | "pending" | "auto-draft") && status == "publish";
    let (date, date_gmt) = match &draft.date {
        Some(date) => date.clone(),
        None if first_published => (now.clone(), now_gmt.clone()),
        None => (old.date, old.date_gmt),
    };

    crate::wordr::sql(
        "UPDATE wordr_posts SET post_date = ?, post_date_gmt = ?, post_title = ?, post_content = ?, post_excerpt = ?, \
         post_name = ?, post_status = ?, comment_status = ?, post_modified = ?, post_modified_gmt = ? WHERE ID = ?",
    )?
    .bind(date)
    .bind(date_gmt)
    .bind(title)
    .bind(content)
    .bind(excerpt)
    .bind(slug)
    .bind(status)
    .bind(comment_status)
    .bind(now)
    .bind(now_gmt)
    .bind(id)
    .update()
    .await?;

    if changed && let Some(saved) = find(id).await? {
        add_revision(&saved).await?;
    }

    Ok(())
}

const KEPT_REVISIONS: usize = 20;

async fn add_revision(post: &Post) -> laravel::Result<()> {
    crate::wordr::sql(
        "INSERT INTO wordr_posts (post_author, post_date, post_date_gmt, post_content, post_title, post_excerpt, \
         post_status, post_name, to_ping, pinged, post_modified, post_modified_gmt, post_content_filtered, \
         post_parent, post_type) VALUES (?, ?, ?, ?, ?, ?, 'inherit', ?, '', '', ?, ?, '', ?, 'revision')",
    )?
    .bind(post.author_id)
    .bind(&post.modified)
    .bind(super::now())
    .bind(&post.content)
    .bind(&post.title)
    .bind(&post.excerpt)
    .bind(format!("{}-revision-v1", post.id))
    .bind(&post.modified)
    .bind(super::now())
    .bind(post.id)
    .insert()
    .await?;

    for old in revisions(post.id).await?.into_iter().skip(KEPT_REVISIONS) {
        delete_forever(old.id).await?;
    }

    Ok(())
}

/// Newest first.
pub async fn revisions(post_id: i64) -> laravel::Result<Vec<Post>> {
    crate::wordr::sql(format!(
        "{SELECT} WHERE p.post_parent = ? AND p.post_type = 'revision' ORDER BY p.ID DESC"
    ))?
    .bind(post_id)
    .select_as()
    .await
}

pub async fn restore_revision(post_id: i64, revision_id: i64) -> laravel::Result<bool> {
    let Some(post) = find(post_id).await? else {
        return Ok(false);
    };
    let Some(revision) = revisions(post_id).await?.into_iter().find(|r| r.id == revision_id) else {
        return Ok(false);
    };
    let draft = Draft {
        author_id: post.author_id,
        post_type: &post.post_type,
        title: &revision.title,
        content: &revision.content,
        excerpt: &revision.excerpt,
        slug: &post.slug,
        status: &post.status,
        comment_status: &post.comment_status,
        date: None,
    };
    update(post_id, &draft).await?;

    Ok(true)
}

/// Removes a post with its meta, term links, comments and revisions.
pub async fn delete_forever(id: i64) -> laravel::Result<()> {
    for sql in [
        "DELETE FROM wordr_commentmeta WHERE comment_id IN (SELECT comment_ID FROM wordr_comments WHERE comment_post_ID = ?)",
        "DELETE FROM wordr_comments WHERE comment_post_ID = ?",
        "DELETE FROM wordr_term_relationships WHERE object_id = ?",
        "DELETE FROM wordr_posts WHERE post_parent = ? AND post_type = 'revision'",
        "DELETE FROM wordr_postmeta WHERE post_id = ?",
        "DELETE FROM wordr_posts WHERE ID = ?",
    ] {
        crate::wordr::sql(sql)?.bind(id).delete().await?;
    }

    Ok(())
}

pub async fn set_password(id: i64, password: &str) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_posts SET post_password = ? WHERE ID = ?")?
        .bind(password)
        .bind(id)
        .update()
        .await?;

    Ok(())
}

pub async fn set_status(id: i64, status: &str) -> laravel::Result<()> {
    // The modification time is when the trash countdown starts...
    crate::wordr::sql("UPDATE wordr_posts SET post_status = ?, post_modified_gmt = ? WHERE ID = ?")?
        .bind(status)
        .bind(super::now())
        .bind(id)
        .update()
        .await?;

    Ok(())
}

/// Posts and pages share the root URL space, so slugs are unique across both.
async fn unique_slug(text: &str, except: i64) -> laravel::Result<String> {
    const RESERVED: [&str; 8] = [
        "feed",
        "wordr-admin",
        "wordr-login",
        "wordr-logout",
        "wordr-content",
        "wordr-json",
        "category",
        "tag",
    ];

    let mut base = format::slugify(text);

    if base.is_empty() {
        base = "post".to_owned();
    }

    let admin = super::admin_path::current().await?;
    let mut slug = base.clone();
    let mut suffix = 2;

    loop {
        let taken = crate::wordr::sql("SELECT COUNT(*) FROM wordr_posts WHERE post_name = ? AND ID <> ?")?
            .bind(&slug)
            .bind(except)
            .scalar::<i64>()
            .await?
            .unwrap_or(0);

        if taken == 0 && !RESERVED.contains(&slug.as_str()) && slug != admin {
            return Ok(slug);
        }

        slug = format!("{base}-{suffix}");
        suffix += 1;
    }
}

/// The columns of a post that pages rarely need.
#[derive(Debug, Default, db::FromRow)]
pub struct Details {
    pub guid: String,
    pub ping_status: String,
    pub parent: i64,
    pub menu_order: i64,
    pub modified_gmt: String,
}

pub async fn details(id: i64) -> laravel::Result<Details> {
    Ok(crate::wordr::sql(
        "SELECT guid, ping_status, CAST(post_parent AS SIGNED) AS parent, CAST(menu_order AS SIGNED) AS menu_order, \
         CAST(post_modified_gmt AS CHAR) AS modified_gmt FROM wordr_posts WHERE ID = ?",
    )?
    .bind(id)
    .select_one_as()
    .await?
    .unwrap_or_default())
}

pub async fn set_order(id: i64, parent: i64, menu_order: i64) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_posts SET post_parent = ?, menu_order = ? WHERE ID = ?")?
        .bind(parent)
        .bind(menu_order)
        .bind(id)
        .update()
        .await?;

    Ok(())
}

pub async fn set_ping_status(id: i64, status: &str) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_posts SET ping_status = ? WHERE ID = ?")?
        .bind(status)
        .bind(id)
        .update()
        .await?;

    Ok(())
}

pub async fn set_author(id: i64, author: i64) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_posts SET post_author = ? WHERE ID = ?")?
        .bind(author)
        .bind(id)
        .update()
        .await?;

    Ok(())
}

/// Creates or refreshes the one autosave a user keeps for a post.
pub async fn autosave(post_id: i64, author: i64, title: &str, content: &str, excerpt: &str) -> laravel::Result<i64> {
    let name = format!("{post_id}-autosave-v1");
    let (now, now_gmt) = (super::time::local_now().await?, super::now());
    let existing = crate::wordr::sql(
        "SELECT CAST(ID AS SIGNED) FROM wordr_posts WHERE post_name = ? AND post_type = 'revision' AND post_author = ?",
    )?
    .bind(&name)
    .bind(author)
    .scalar::<i64>()
    .await?;

    if let Some(id) = existing {
        crate::wordr::sql(
            "UPDATE wordr_posts SET post_title = ?, post_content = ?, post_excerpt = ?, post_modified = ?, post_modified_gmt = ? WHERE ID = ?",
        )?
        .bind(title)
        .bind(content)
        .bind(excerpt)
        .bind(&now)
        .bind(&now_gmt)
        .bind(id)
        .update()
        .await?;

        return Ok(id);
    }

    crate::wordr::sql(
        "INSERT INTO wordr_posts (post_author, post_date, post_date_gmt, post_content, post_title, post_excerpt, post_status, \
         post_name, to_ping, pinged, post_modified, post_modified_gmt, post_content_filtered, guid, post_type, post_parent) \
         VALUES (?, ?, ?, ?, ?, ?, 'inherit', ?, '', '', ?, ?, '', '', 'revision', ?)",
    )?
    .bind(author)
    .bind(&now)
    .bind(&now_gmt)
    .bind(content)
    .bind(title)
    .bind(excerpt)
    .bind(&name)
    .bind(&now)
    .bind(&now_gmt)
    .bind(post_id)
    .new_id()
    .await
}

/// The filters of a collection request. Empty fields do not filter.
#[derive(Debug, Default)]
pub struct Query {
    pub post_type: String,
    /// A `LIKE` pattern on the file type, for attachments.
    pub mime: Option<String>,
    /// Empty means published.
    pub statuses: Vec<String>,
    pub search: String,
    pub include: Vec<i64>,
    pub exclude: Vec<i64>,
    pub slugs: Vec<String>,
    pub authors: Vec<i64>,
    pub authors_excluded: Vec<i64>,
    pub parents: Vec<i64>,
    /// Entries need one of these term ids, for each taxonomy listed.
    pub terms: Vec<(String, Vec<i64>)>,
    pub terms_excluded: Vec<(String, Vec<i64>)>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub modified_after: Option<String>,
    pub modified_before: Option<String>,
    pub parents_excluded: Vec<i64>,
    pub menu_order: Option<i64>,
    /// Match any of the term groups rather than all of them.
    pub any_taxonomy: bool,
    pub order_by: String,
    pub ascending: bool,
    pub limit: i64,
    pub offset: i64,
}

enum Bound {
    Text(String),
    Number(i64),
}

pub async fn query(wanted: &Query) -> laravel::Result<(Vec<Post>, i64)> {
    let mut clause = " WHERE p.post_type = ?".to_owned();
    let mut bound = vec![Bound::Text(wanted.post_type.clone())];
    // Only placeholders are ever added to the statement.
    let marks = |count: usize| vec!["?"; count].join(", ");

    if wanted.statuses.is_empty() || wanted.statuses == ["publish"] {
        clause.push_str(" AND (p.post_status = 'publish' OR (p.post_status = 'future' AND p.post_date_gmt <= ?))");
        bound.push(Bound::Text(super::now()));
    } else {
        clause.push_str(&format!(" AND p.post_status IN ({})", marks(wanted.statuses.len())));
        bound.extend(wanted.statuses.iter().cloned().map(Bound::Text));
    }

    for (column, values, keep) in [
        ("p.ID", &wanted.include, true),
        ("p.ID", &wanted.exclude, false),
        ("p.post_author", &wanted.authors, true),
        ("p.post_author", &wanted.authors_excluded, false),
        ("p.post_parent", &wanted.parents, true),
        ("p.post_parent", &wanted.parents_excluded, false),
    ] {
        if !values.is_empty() {
            let not = if keep { "" } else { " NOT" };
            clause.push_str(&format!(" AND {column}{not} IN ({})", marks(values.len())));
            bound.extend(values.iter().copied().map(Bound::Number));
        }
    }

    if let Some(mime) = &wanted.mime {
        clause.push_str(" AND p.post_mime_type LIKE ?");
        bound.push(Bound::Text(mime.clone()));
    }
    if !wanted.slugs.is_empty() {
        clause.push_str(&format!(" AND p.post_name IN ({})", marks(wanted.slugs.len())));
        bound.extend(wanted.slugs.iter().cloned().map(Bound::Text));
    }
    if !wanted.search.is_empty() {
        let pattern = format!(
            "%{}%",
            wanted.search.replace('!', "!!").replace('%', "!%").replace('_', "!_")
        );
        clause.push_str(
            " AND (p.post_title LIKE ? ESCAPE '!' OR p.post_content LIKE ? ESCAPE '!') AND p.post_password = ''",
        );
        bound.push(Bound::Text(pattern.clone()));
        bound.push(Bound::Text(pattern));
    }
    for (groups, keep, any) in [
        (&wanted.terms, true, wanted.any_taxonomy),
        (&wanted.terms_excluded, false, false),
    ] {
        let mut conditions = Vec::new();

        for (taxonomy, ids) in groups.iter().filter(|(_, ids)| !ids.is_empty()) {
            let not = if keep { "" } else { "NOT " };
            conditions.push(format!(
                "{not}EXISTS (SELECT 1 FROM wordr_term_relationships r JOIN wordr_term_taxonomy x ON x.term_taxonomy_id = r.term_taxonomy_id \
                 WHERE r.object_id = p.ID AND x.taxonomy = ? AND x.term_id IN ({}))",
                marks(ids.len())
            ));
            bound.push(Bound::Text(taxonomy.clone()));
            bound.extend(ids.iter().copied().map(Bound::Number));
        }
        if !conditions.is_empty() {
            clause.push_str(&format!(
                " AND ({})",
                conditions.join(if any { " OR " } else { " AND " })
            ));
        }
    }
    if let Some(order) = wanted.menu_order {
        clause.push_str(" AND p.menu_order = ?");
        bound.push(Bound::Number(order));
    }
    for (value, column, operator) in [
        (&wanted.after, "p.post_date", ">"),
        (&wanted.before, "p.post_date", "<"),
        (&wanted.modified_after, "p.post_modified", ">"),
        (&wanted.modified_before, "p.post_modified", "<"),
    ] {
        if let Some(value) = value {
            clause.push_str(&format!(" AND {column} {operator} ?"));
            bound.push(Bound::Text(value.clone()));
        }
    }

    let column = match wanted.order_by.as_str() {
        "id" => "p.ID",
        "title" => "p.post_title",
        "slug" => "p.post_name",
        "modified" => "p.post_modified",
        "menu_order" => "p.menu_order",
        "author" => "p.post_author",
        "parent" => "p.post_parent",
        _ => "p.post_date",
    };
    let direction = if wanted.ascending { "ASC" } else { "DESC" };
    let bind = |mut query: db::Query<'static>| {
        for value in &bound {
            query = match value {
                Bound::Text(text) => query.bind(text.clone()),
                Bound::Number(number) => query.bind(*number),
            };
        }
        query
    };

    let select = crate::wordr::sql(format!(
        "{SELECT}{clause} ORDER BY {column} {direction}, p.ID {direction} LIMIT ? OFFSET ?"
    ))?;
    let found = bind(select).bind(wanted.limit).bind(wanted.offset).select_as().await?;
    let total: Option<i64> = bind(crate::wordr::sql(format!(
        "SELECT COUNT(*) FROM wordr_posts p{clause}"
    ))?)
    .scalar()
    .await?;

    Ok((found, total.unwrap_or(0)))
}

/// The permalink: child pages sit under their parents.
pub async fn path(post: &Post) -> laravel::Result<String> {
    let url = post.url();

    if post.post_type != "page" || url.starts_with("/?") {
        return Ok(url);
    }

    let mut slugs = vec![post.slug.clone()];
    let mut parent = details(post.id).await?.parent;

    // Bounded, so that a loop in imported data cannot spin.
    while parent > 0 && slugs.len() < 4 {
        let Some(found) = find(parent).await? else {
            break;
        };
        slugs.insert(0, found.slug);
        parent = details(found.id).await?.parent;
    }

    Ok(format!("/{}", slugs.join("/")))
}
