//! The WordPress core tables, created by the migration for the first site and by
//! `wordr site-create` for each further one. Existing tables are left untouched.

/// `$db` is a transaction or a connection; `$site` is the site's id.
macro_rules! create_tables {
    ($db:expr, $site:expr) => {{
        let db = $db;
        let site: i64 = $site;
        // Users are shared, so their tables always carry the base prefix...
        let table = |name: &str| {
            if matches!(name, "users" | "usermeta" | "blogs") {
                format!("{}{name}", $crate::wordr::site::base_prefix())
            } else {
                format!("{}{name}", $crate::wordr::site::prefix_of(site))
            }
        };

        if !db.schema().has_table(&table("users")).await? {
            db.schema()
                .create(&table("users"), |t| {
                    t.big_increments("ID");
                    t.string("user_login").length(60).unique();
                    t.string("user_pass");
                    t.string("user_nicename").length(50);
                    t.string("user_email").length(100);
                    t.string("user_url").length(100).default("");
                    t.date_time("user_registered").precision(0);
                    t.string("user_activation_key").default("");
                    t.integer("user_status").default(0);
                    t.string("display_name").length(250);
                })
                .await?;
        }

        for (name, key, owner) in [
            ("usermeta", "umeta_id", "user_id"),
            ("postmeta", "meta_id", "post_id"),
            ("termmeta", "meta_id", "term_id"),
            ("commentmeta", "meta_id", "comment_id"),
        ] {
            if !db.schema().has_table(&table(name)).await? {
                db.schema()
                    .create(&table(name), |t| {
                        t.big_increments(key);
                        t.big_integer(owner).default(0);
                        t.string("meta_key").length(191).nullable();
                        t.long_text("meta_value").nullable();
                        t.index([owner]);
                    })
                    .await?;
            }
        }

        if !db.schema().has_table(&table("posts")).await? {
            db.schema()
                .create(&table("posts"), |t| {
                    t.big_increments("ID");
                    t.big_integer("post_author").default(0);
                    t.date_time("post_date").precision(0);
                    t.date_time("post_date_gmt").precision(0);
                    t.long_text("post_content");
                    t.text("post_title");
                    t.text("post_excerpt");
                    t.string("post_status").length(20).default("publish");
                    t.string("comment_status").length(20).default("open");
                    t.string("ping_status").length(20).default("open");
                    t.string("post_password").default("");
                    t.string("post_name").length(200).default("");
                    t.text("to_ping");
                    t.text("pinged");
                    t.date_time("post_modified").precision(0);
                    t.date_time("post_modified_gmt").precision(0);
                    t.long_text("post_content_filtered");
                    t.big_integer("post_parent").default(0);
                    t.string("guid").default("");
                    t.integer("menu_order").default(0);
                    t.string("post_type").length(20).default("post");
                    t.string("post_mime_type").length(100).default("");
                    t.big_integer("comment_count").default(0);
                    t.index(["post_name"]);
                    t.index(["post_type", "post_status", "post_date"]);
                })
                .await?;
        }

        if !db.schema().has_table(&table("terms")).await? {
            db.schema()
                .create(&table("terms"), |t| {
                    t.big_increments("term_id");
                    t.string("name").length(200);
                    t.string("slug").length(200);
                    t.big_integer("term_group").default(0);
                    t.index(["slug"]);
                })
                .await?;
        }

        if !db.schema().has_table(&table("term_taxonomy")).await? {
            db.schema()
                .create(&table("term_taxonomy"), |t| {
                    t.big_increments("term_taxonomy_id");
                    t.big_integer("term_id");
                    t.string("taxonomy").length(32);
                    t.long_text("description");
                    t.big_integer("parent").default(0);
                    t.big_integer("count").default(0);
                    t.index(["taxonomy"]);
                })
                .await?;
        }

        if !db.schema().has_table(&table("term_relationships")).await? {
            db.schema()
                .create(&table("term_relationships"), |t| {
                    t.big_integer("object_id");
                    t.big_integer("term_taxonomy_id");
                    t.integer("term_order").default(0);
                    t.primary(["object_id", "term_taxonomy_id"]);
                })
                .await?;
        }

        if !db.schema().has_table(&table("comments")).await? {
            db.schema()
                .create(&table("comments"), |t| {
                    t.big_increments("comment_ID");
                    t.big_integer("comment_post_ID").default(0);
                    t.text("comment_author");
                    t.string("comment_author_email").length(100).default("");
                    t.string("comment_author_url").length(200).default("");
                    t.string("comment_author_IP").length(100).default("");
                    t.date_time("comment_date").precision(0);
                    t.date_time("comment_date_gmt").precision(0);
                    t.text("comment_content");
                    t.integer("comment_karma").default(0);
                    t.string("comment_approved").length(20).default("1");
                    t.string("comment_agent").default("");
                    t.string("comment_type").length(20).default("comment");
                    t.big_integer("comment_parent").default(0);
                    t.big_integer("user_id").default(0);
                    t.index(["comment_post_ID", "comment_approved"]);
                })
                .await?;
        }

        if !db.schema().has_table(&table("options")).await? {
            db.schema()
                .create(&table("options"), |t| {
                    t.big_increments("option_id");
                    t.string("option_name").length(191).unique();
                    t.long_text("option_value");
                    t.string("autoload").length(20).default("yes");
                })
                .await?;
        }
    }};
}

pub(crate) use create_tables;

pub async fn create(tx: &mut laravel::db::Transaction<'_>) -> laravel::Result<()> {
    create_tables!(tx, 1);

    Ok(())
}
