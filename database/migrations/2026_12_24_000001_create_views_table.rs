use laravel::db::Transaction;

/// Page views for Analytics, one table for every site.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let table = format!("{}views", crate::wordr::site::base_prefix());

    if !tx.schema().has_table(&table).await? {
        tx.schema()
            .create(&table, |t| {
                t.big_increments("id");
                t.big_integer("blog_id");
                t.string("day").length(10);
                t.string("path").length(191);
                t.string("referrer").length(191).default("");
                t.string("device").length(10);
                t.string("visitor").length(16);
                t.index(["blog_id", "day"]);
            })
            .await?;
    }

    Ok(())
}
