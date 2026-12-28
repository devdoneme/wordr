use crate::wordr::NewId;
use laravel::db;
use serde::Serialize;

use super::format;

#[derive(Debug, Clone, Serialize, db::FromRow)]
pub struct Term {
    pub id: i64,
    pub taxonomy_id: i64,
    pub taxonomy: String,
    pub name: String,
    pub slug: String,
    pub count: i64,
}

impl Term {
    pub fn url(&self) -> String {
        match self.taxonomy.as_str() {
            "post_tag" => format!("/tag/{}", self.slug),
            taxonomy => format!("/{taxonomy}/{}", self.slug),
        }
    }
}

const SELECT: &str = "SELECT CAST(t.term_id AS SIGNED) AS id, CAST(x.term_taxonomy_id AS SIGNED) AS taxonomy_id, \
    x.taxonomy AS taxonomy, t.name AS name, t.slug AS slug, CAST(x.count AS SIGNED) AS count \
    FROM wordr_terms t JOIN wordr_term_taxonomy x ON x.term_id = t.term_id";

pub async fn all(taxonomy: &str) -> laravel::Result<Vec<Term>> {
    crate::wordr::sql(format!("{SELECT} WHERE x.taxonomy = ? ORDER BY t.name"))?
        .bind(taxonomy)
        .select_as()
        .await
}

pub async fn find(taxonomy: &str, slug: &str) -> laravel::Result<Option<Term>> {
    crate::wordr::sql(format!("{SELECT} WHERE x.taxonomy = ? AND t.slug = ?"))?
        .bind(taxonomy)
        .bind(slug)
        .select_one_as()
        .await
}

pub async fn for_post(post_id: i64) -> laravel::Result<Vec<Term>> {
    crate::wordr::sql(format!(
        "{SELECT} JOIN wordr_term_relationships r ON r.term_taxonomy_id = x.term_taxonomy_id WHERE r.object_id = ? ORDER BY t.name"
    ))?
    .bind(post_id)
    .select_as()
    .await
}

/// Returns the term's taxonomy id, creating the term when it is new.
pub async fn ensure(taxonomy: &str, name: &str) -> laravel::Result<i64> {
    let slug = format::slugify(name);

    if let Some(term) = find(taxonomy, &slug).await? {
        return Ok(term.taxonomy_id);
    }

    let term_id = crate::wordr::sql("INSERT INTO wordr_terms (name, slug) VALUES (?, ?)")?
        .bind(name)
        .bind(&slug)
        .new_id()
        .await?;

    crate::wordr::sql("INSERT INTO wordr_term_taxonomy (term_id, taxonomy, description) VALUES (?, ?, '')")?
        .bind(term_id)
        .bind(taxonomy)
        .new_id()
        .await
}

pub async fn delete(taxonomy_id: i64) -> laravel::Result<()> {
    let term_id =
        crate::wordr::sql("SELECT CAST(term_id AS SIGNED) FROM wordr_term_taxonomy WHERE term_taxonomy_id = ?")?
            .bind(taxonomy_id)
            .scalar::<i64>()
            .await?
            .unwrap_or_default();

    crate::wordr::sql("DELETE FROM wordr_term_relationships WHERE term_taxonomy_id = ?")?
        .bind(taxonomy_id)
        .delete()
        .await?;
    crate::wordr::sql("DELETE FROM wordr_term_taxonomy WHERE term_taxonomy_id = ?")?
        .bind(taxonomy_id)
        .delete()
        .await?;
    crate::wordr::sql("DELETE FROM wordr_terms WHERE term_id = ? AND NOT EXISTS (SELECT 1 FROM wordr_term_taxonomy x WHERE x.term_id = ?)")?.bind(term_id).bind(term_id)
    .delete()
    .await?;

    Ok(())
}

/// Replaces the post's terms in `taxonomies`, then refreshes the usage counts.
pub async fn sync(post_id: i64, taxonomies: &[&str], taxonomy_ids: &[i64]) -> laravel::Result<()> {
    for taxonomy in taxonomies {
        crate::wordr::sql(
            "DELETE FROM wordr_term_relationships WHERE object_id = ? AND term_taxonomy_id IN \
             (SELECT term_taxonomy_id FROM wordr_term_taxonomy WHERE taxonomy = ?)",
        )?
        .bind(post_id)
        .bind(*taxonomy)
        .delete()
        .await?;
    }

    let mut unique = taxonomy_ids.to_vec();
    unique.sort_unstable();
    unique.dedup();

    for taxonomy_id in unique {
        crate::wordr::sql("INSERT INTO wordr_term_relationships (object_id, term_taxonomy_id) VALUES (?, ?)")?
            .bind(post_id)
            .bind(taxonomy_id)
            .insert()
            .await?;
    }

    recount().await
}

pub async fn recount() -> laravel::Result<()> {
    crate::wordr::sql(
        "UPDATE wordr_term_taxonomy SET count = (SELECT COUNT(*) FROM wordr_term_relationships r \
         JOIN wordr_posts p ON p.ID = r.object_id \
         WHERE r.term_taxonomy_id = wordr_term_taxonomy.term_taxonomy_id AND p.post_status = 'publish')",
    )?
    .update()
    .await?;

    Ok(())
}

/// A term by its `term_id`, the identifier the APIs use.
pub async fn by_id(taxonomy: &str, id: i64) -> laravel::Result<Option<Term>> {
    crate::wordr::sql(format!("{SELECT} WHERE x.taxonomy = ? AND t.term_id = ?"))?
        .bind(taxonomy)
        .bind(id)
        .select_one_as()
        .await
}

/// Changes the name and, when given, the slug. The address stays unique.
pub async fn rename(term: &Term, name: &str, slug: &str) -> laravel::Result<bool> {
    let slug = if slug.is_empty() {
        term.slug.clone()
    } else {
        format::slugify(slug)
    };

    if name.trim().is_empty()
        || slug.is_empty()
        || find(&term.taxonomy, &slug)
            .await?
            .is_some_and(|other| other.id != term.id)
    {
        return Ok(false);
    }

    crate::wordr::sql("UPDATE wordr_terms SET name = ?, slug = ? WHERE term_id = ?")?
        .bind(name)
        .bind(slug)
        .bind(term.id)
        .update()
        .await?;

    Ok(true)
}

/// The description and parent of a term.
pub async fn details(taxonomy_id: i64) -> laravel::Result<(String, i64)> {
    let row = crate::wordr::sql(
        "SELECT description, CAST(parent AS SIGNED) AS parent FROM wordr_term_taxonomy WHERE term_taxonomy_id = ?",
    )?
    .bind(taxonomy_id)
    .select_one()
    .await?;

    match row {
        Some(row) => Ok((row.try_get("description")?, row.try_get("parent")?)),
        None => Ok((String::new(), 0)),
    }
}

pub async fn set_details(taxonomy_id: i64, description: &str, parent: i64) -> laravel::Result<()> {
    crate::wordr::sql("UPDATE wordr_term_taxonomy SET description = ?, parent = ? WHERE term_taxonomy_id = ?")?
        .bind(description)
        .bind(parent)
        .bind(taxonomy_id)
        .update()
        .await?;

    Ok(())
}

/// The permalink: child categories sit under their parents.
pub async fn path(term: &Term) -> laravel::Result<String> {
    if term.taxonomy != "category" {
        return Ok(term.url());
    }

    let mut slugs = vec![term.slug.clone()];
    let mut parent = details(term.taxonomy_id).await?.1;

    while parent > 0 && slugs.len() < 6 {
        let Some(found) = by_id(&term.taxonomy, parent).await? else {
            break;
        };
        slugs.insert(0, found.slug.clone());
        parent = details(found.taxonomy_id).await?.1;
    }

    Ok(format!("/category/{}", slugs.join("/")))
}
