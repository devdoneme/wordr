pub async fn get(name: &str) -> laravel::Result<Option<String>> {
    crate::wordr::sql("SELECT option_value FROM wordr_options WHERE option_name = ?")?
        .bind(name)
        .scalar::<String>()
        .await
}

pub async fn get_or(name: &str, default: &str) -> laravel::Result<String> {
    Ok(get(name).await?.unwrap_or_else(|| default.to_owned()))
}

pub async fn set(name: &str, value: &str) -> laravel::Result<()> {
    if get(name).await?.is_some() {
        crate::wordr::sql("UPDATE wordr_options SET option_value = ? WHERE option_name = ?")?
            .bind(value)
            .bind(name)
            .update()
            .await?;
    } else {
        crate::wordr::sql("INSERT INTO wordr_options (option_name, option_value) VALUES (?, ?)")?
            .bind(name)
            .bind(value)
            .insert()
            .await?;
    }

    Ok(())
}

/// A JSON list of strings stored in one option.
pub async fn list(name: &str) -> laravel::Result<Vec<String>> {
    Ok(get(name)
        .await?
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default())
}

pub async fn delete(name: &str) -> laravel::Result<()> {
    crate::wordr::sql("DELETE FROM wordr_options WHERE option_name = ?")?
        .bind(name)
        .delete()
        .await?;

    Ok(())
}
