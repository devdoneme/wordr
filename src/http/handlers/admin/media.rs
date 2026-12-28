use laravel::http::UploadedFile;
use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::wordr::media::{self, Attachment, Rejected};
use crate::wordr::posts;
use crate::wordr::users::User;

pub async fn index(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "upload_files").await?;
    let files = media::recent(200).await?;

    page(
        "media.html",
        &session,
        &me,
        context! { files => Value::from_serialize(files) },
    )
    .await
}

#[laravel::input]
#[validate(anyone)]
pub struct Upload {
    file: Option<UploadedFile>,
}

pub async fn store(session: Session, Valid(upload): Valid<Upload>) -> laravel::Result<Redirect> {
    let me = require(&session, "upload_files").await?;
    let Some(file) = upload.file else {
        return Ok(back(&session, "/wordr-admin/media", "Choose a file."));
    };
    let extension = file.extension().unwrap_or_default().to_owned();
    let stored = media::store(me.id, file.client_name(), &extension, file.bytes().await?.to_vec()).await?;
    let notice = match stored {
        Ok(_) => "Uploaded.",
        Err(Rejected::Type) => "That file type is not allowed.",
        Err(Rejected::Image) => "That image is damaged or too large.",
    };

    Ok(back(&session, "/wordr-admin/media", notice))
}

/// Authors manage their own uploads; editors manage everyone's.
async fn manageable(me: &User, id: i64) -> laravel::Result<Attachment> {
    let file = media::find(id).await?.or_abort(404)?;
    let owner = posts::find(id).await?.map(|post| post.author_id);

    if owner != Some(me.id) && !me.can("edit_others_posts") {
        laravel::abort!(403);
    }

    Ok(file)
}

pub async fn edit(Params(id): Params<i64>, session: Session) -> laravel::Result<Html> {
    let me = require(&session, "upload_files").await?;
    let file = manageable(&me, id).await?;

    page(
        "media-edit.html",
        &session,
        &me,
        context! { file => Value::from_serialize(file) },
    )
    .await
}

#[laravel::input]
pub struct MediaForm {
    action: Option<String>,
    title: Option<String>,
    alt: Option<String>,
}

pub async fn update(Params(id): Params<i64>, session: Session, request: Request) -> laravel::Result<Redirect> {
    let me = require(&session, "upload_files").await?;
    manageable(&me, id).await?;

    let input = request.parse::<MediaForm>()?;
    let path = format!("/wordr-admin/media/{id}");

    Ok(match input.action.as_deref() {
        Some("delete") => {
            media::delete(id).await?;
            back(&session, "/wordr-admin/media", "Deleted.")
        }
        Some("rotate") => {
            let notice = if media::rotate(id).await? {
                "Rotated."
            } else {
                "This file cannot be rotated."
            };
            back(&session, &path, notice)
        }
        _ => {
            media::update(id, &input.title.unwrap_or_default(), &input.alt.unwrap_or_default()).await?;
            back(&session, &path, "Saved.")
        }
    })
}
