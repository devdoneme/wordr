use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::wordr::comments;

pub async fn index(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "moderate_comments").await?;
    let data = context! { comments => Value::from_serialize(comments::recent().await?) };

    page("comments.html", &session, &me, data).await
}

#[laravel::input]
pub struct CommentForm {
    action: Option<String>,
}

pub async fn update(Params(id): Params<i64>, session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "moderate_comments").await?;

    let status = match request.parse::<CommentForm>()?.action.as_deref() {
        Some("approve") => "1",
        Some("spam") => "spam",
        Some("trash") => "trash",
        _ => "0",
    };
    comments::set_status(id, status).await?;

    Ok(back(&session, "/wordr-admin/comments", "Updated."))
}
