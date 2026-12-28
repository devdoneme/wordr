//! Post meta, which WordPress shows as "custom fields". Keys starting with `_`
//! are internal and are not editable there.

pub async fn all(post_id: i64) -> laravel::Result<Vec<(String, String)>> {
    crate::wordr::sql("SELECT meta_key, meta_value FROM wordr_postmeta WHERE post_id = ? ORDER BY meta_id")?
        .bind(post_id)
        .select()
        .await?
        .into_iter()
        .map(|row| {
            Ok((
                row.try_get::<Option<String>>("meta_key")?.unwrap_or_default(),
                row.try_get::<Option<String>>("meta_value")?.unwrap_or_default(),
            ))
        })
        .collect()
}

pub async fn get(post_id: i64, key: &str) -> laravel::Result<Option<String>> {
    crate::wordr::sql("SELECT meta_value FROM wordr_postmeta WHERE post_id = ? AND meta_key = ? ORDER BY meta_id")?
        .bind(post_id)
        .bind(key)
        .scalar::<String>()
        .await
}

pub async fn delete(post_id: i64, key: &str) -> laravel::Result<()> {
    crate::wordr::sql("DELETE FROM wordr_postmeta WHERE post_id = ? AND meta_key = ?")?
        .bind(post_id)
        .bind(key)
        .delete()
        .await?;

    Ok(())
}

pub async fn add(post_id: i64, key: &str, value: &str) -> laravel::Result<()> {
    crate::wordr::sql("INSERT INTO wordr_postmeta (post_id, meta_key, meta_value) VALUES (?, ?, ?)")?
        .bind(post_id)
        .bind(key)
        .bind(value)
        .insert()
        .await?;

    Ok(())
}

pub async fn set(post_id: i64, key: &str, value: &str) -> laravel::Result<()> {
    delete(post_id, key).await?;
    add(post_id, key, value).await
}

/// Saves the custom fields form. Keys whose value did not change are not
/// rewritten, so serialized data from an imported site stays byte-exact.
pub async fn save_custom(post_id: i64, fields: &[(String, String)]) -> laravel::Result<()> {
    let normal = |value: &str| value.replace("\r\n", "\n");
    let old: Vec<(String, String)> = all(post_id)
        .await?
        .into_iter()
        .filter(|(key, _)| !key.starts_with('_'))
        .collect();
    let new: Vec<(String, String)> = fields
        .iter()
        .map(|(key, value)| (key.trim().to_owned(), normal(value)))
        .filter(|(key, _)| !key.is_empty() && !key.starts_with('_') && key.len() <= 191)
        .collect();

    let mut keys: Vec<&String> = old.iter().chain(&new).map(|(key, _)| key).collect();
    keys.sort();
    keys.dedup();

    for key in keys {
        let values = |list: &[(String, String)]| {
            list.iter()
                .filter(|(k, _)| k == key)
                .map(|(_, v)| normal(v))
                .collect::<Vec<_>>()
        };
        let wanted = values(&new);

        if values(&old) != wanted {
            delete(post_id, key).await?;

            for value in wanted {
                add(post_id, key, &value).await?;
            }
        }
    }

    Ok(())
}
