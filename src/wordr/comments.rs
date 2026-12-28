use crate::wordr::NewId;
use laravel::db;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, db::FromRow)]
pub struct Comment {
    pub id: i64,
    pub post_id: i64,
    pub author: String,
    #[serde(skip)]
    pub email: String,
    pub date: String,
    pub content: String,
    pub approved: String,
    pub parent: i64,
    pub post_title: Option<String>,
}

const SELECT: &str = "SELECT CAST(c.comment_ID AS SIGNED) AS id, CAST(c.comment_post_ID AS SIGNED) AS post_id, \
    c.comment_author AS author, c.comment_author_email AS email, CAST(c.comment_date AS CHAR) AS date, \
    c.comment_content AS content, c.comment_approved AS approved, \
    CAST(c.comment_parent AS SIGNED) AS parent, p.post_title AS post_title \
    FROM wordr_comments c LEFT JOIN wordr_posts p ON p.ID = c.comment_post_ID";

pub async fn approved_for(post_id: i64) -> laravel::Result<Vec<Comment>> {
    crate::wordr::sql(format!(
        "{SELECT} WHERE c.comment_post_ID = ? AND c.comment_approved = '1' ORDER BY c.comment_date, c.comment_ID"
    ))?
    .bind(post_id)
    .select_as()
    .await
}

pub async fn recent() -> laravel::Result<Vec<Comment>> {
    crate::wordr::sql(format!(
        "{SELECT} WHERE c.comment_approved <> 'trash' ORDER BY c.comment_date DESC, c.comment_ID DESC LIMIT 100"
    ))?
    .select_as()
    .await
}

pub struct NewComment<'a> {
    pub post_id: i64,
    pub user_id: i64,
    pub author: &'a str,
    pub email: &'a str,
    pub content: &'a str,
    pub approved: bool,
}

pub async fn insert(comment: &NewComment<'_>) -> laravel::Result<i64> {
    let NewComment {
        post_id,
        user_id,
        author,
        email,
        content,
        approved,
    } = *comment;
    let approved = if approved { "1" } else { "0" };
    let (now, now_gmt) = (super::time::local_now().await?, super::now());

    let id = crate::wordr::sql(
        "INSERT INTO wordr_comments (comment_post_ID, comment_author, comment_author_email, comment_date, \
         comment_date_gmt, comment_content, comment_approved, user_id) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )?
    .bind(post_id)
    .bind(author)
    .bind(email)
    .bind(&now)
    .bind(&now_gmt)
    .bind(content)
    .bind(approved)
    .bind(user_id)
    .new_id()
    .await?;

    if user_id > 0 {
        let url = super::users::url(user_id).await?;
        crate::wordr::sql("UPDATE wordr_comments SET comment_author_url = ? WHERE comment_ID = ?")?
            .bind(url)
            .bind(id)
            .update()
            .await?;
    }

    recount(post_id).await?;

    Ok(id)
}

pub async fn set_status(id: i64, status: &str) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_comments SET comment_approved = ? WHERE comment_ID = ?")?
        .bind(status)
        .bind(id)
        .update()
        .await?;

    let post_id = crate::wordr::sql("SELECT CAST(comment_post_ID AS SIGNED) FROM wordr_comments WHERE comment_ID = ?")?
        .bind(id)
        .scalar::<i64>()
        .await?
        .unwrap_or_default();

    recount(post_id).await
}

async fn recount(post_id: i64) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_posts SET comment_count = (SELECT COUNT(*) FROM wordr_comments WHERE comment_post_ID = ? AND comment_approved = '1') WHERE ID = ?")?.bind(post_id).bind(post_id)
    .update()
    .await?;

    Ok(())
}

pub async fn find(id: i64) -> laravel::Result<Option<Comment>> {
    crate::wordr::sql(format!("{SELECT} WHERE c.comment_ID = ?"))?
        .bind(id)
        .select_one_as()
        .await
}

pub async fn edit(id: i64, content: &str) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_comments SET comment_content = ? WHERE comment_ID = ?")?
        .bind(content)
        .bind(id)
        .update()
        .await?;

    Ok(())
}

/// Deletes for good; replies move up to the deleted comment's parent.
pub async fn delete(id: i64) -> laravel::Result<()> {
    let Some(comment) = find(id).await? else {
        return Ok(());
    };
    crate::wordr::sql("UPDATE wordr_comments SET comment_parent = ? WHERE comment_parent = ?")?
        .bind(comment.parent)
        .bind(id)
        .update()
        .await?;
    crate::wordr::sql("DELETE FROM wordr_comments WHERE comment_ID = ?")?
        .bind(id)
        .delete()
        .await?;

    recount(comment.post_id).await
}

/// Comments with one status, oldest first.
pub async fn list(status: &str) -> laravel::Result<Vec<Comment>> {
    crate::wordr::sql(format!(
        "{SELECT} WHERE c.comment_approved = ? ORDER BY c.comment_date, c.comment_ID LIMIT 2000"
    ))?
    .bind(status)
    .select_as()
    .await
}

/// The author's account and address, and the UTC date.
pub async fn details(id: i64) -> laravel::Result<(i64, String, String)> {
    let row = crate::wordr::sql(
        "SELECT CAST(user_id AS SIGNED) AS user_id, comment_author_url AS url, CAST(comment_date_gmt AS CHAR) AS date_gmt \
         FROM wordr_comments WHERE comment_ID = ?",
    )?
    .bind(id)
    .select_one()
    .await?;

    match row {
        Some(row) => Ok((row.try_get("user_id")?, row.try_get("url")?, row.try_get("date_gmt")?)),
        None => Ok((0, String::new(), String::new())),
    }
}

pub async fn set_parent(id: i64, parent: i64) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_comments SET comment_parent = ? WHERE comment_ID = ?")?
        .bind(parent)
        .bind(id)
        .update()
        .await?;

    Ok(())
}
