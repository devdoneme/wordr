use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page, registry};
use crate::http::handlers::auth::require;
use crate::wordr::{format, terms};

pub async fn index(session: Session) -> laravel::Result<Html> {
    let me = require(&session, "manage_categories").await?;
    let mut groups = Vec::new();

    for taxonomy in registry().await?.taxonomies {
        groups.push(context! {
            name => taxonomy.name,
            label => taxonomy.label,
            terms => Value::from_serialize(terms::all(&taxonomy.name).await?),
        });
    }

    page("terms.html", &session, &me, context! { groups }).await
}

#[laravel::input]
pub struct TermForm {
    name: Option<String>,
    taxonomy: Option<String>,
}

pub async fn store(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "manage_categories").await?;

    let input = request.parse::<TermForm>()?;
    let registry = registry().await?;
    let taxonomy = registry
        .taxonomy(input.taxonomy.as_deref().unwrap_or("category"))
        .or_abort(404)?;
    let name = input.name.unwrap_or_default();

    if format::slugify(&name).is_empty() || name.len() > 200 {
        return Ok(back(&session, "/wordr-admin/terms", "Enter a name."));
    }

    terms::ensure(&taxonomy.name, &name).await?;

    Ok(back(&session, "/wordr-admin/terms", "Added."))
}

pub async fn destroy(Params(id): Params<i64>, session: Session) -> laravel::Result<Redirect> {
    require(&session, "manage_categories").await?;
    terms::delete(id).await?;

    Ok(back(&session, "/wordr-admin/terms", "Deleted."))
}
