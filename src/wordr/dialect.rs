//! Queries are written once, in the MySQL and SQLite style. PostgreSQL differs
//! in placeholders, in the case of names, in a few types and in how a new row's
//! id comes back; this rewrites constant SQL for it.

use laravel::db::{Driver, Query};

/// Columns with capitals, which PostgreSQL only finds when quoted.
const QUOTED: [&str; 4] = ["ID", "comment_ID", "comment_post_ID", "comment_author_IP"];

/// The id column of each table whose new ids are read back.
const KEYS: [(&str, &str); 6] = [
    ("users", "\"ID\""),
    ("posts", "\"ID\""),
    ("terms", "term_id"),
    ("term_taxonomy", "term_taxonomy_id"),
    ("comments", "\"comment_ID\""),
    ("blogs", "blog_id"),
];

pub fn driver() -> laravel::Result<Driver> {
    Ok(laravel::db::connection(&laravel::config().database.default)?.driver())
}

pub fn postgres(query: &str) -> String {
    let mut output = String::with_capacity(query.len() + 32);
    let mut placeholder = 0;
    let mut chars = query.chars().peekable();
    let mut previous = String::new();

    while let Some(c) = chars.next() {
        match c {
            // Text and quoted names are copied as they are.
            '\'' | '"' => {
                output.push(c);
                for next in chars.by_ref() {
                    output.push(next);
                    if next == c {
                        break;
                    }
                }
            }
            '?' => {
                placeholder += 1;
                output.push_str(&format!("${placeholder}"));
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut word = c.to_string();
                while let Some(next) = chars.next_if(|next| next.is_ascii_alphanumeric() || *next == '_') {
                    word.push(next);
                }

                match word.as_str() {
                    name if QUOTED.contains(&name) => output.push_str(&format!("\"{name}\"")),
                    "SIGNED" if previous == "AS" => output.push_str("BIGINT"),
                    "CHAR" if previous == "AS" => output.push_str("TEXT"),
                    // MySQL and SQLite ignore case when matching.
                    "LIKE" => output.push_str("ILIKE"),
                    _ => output.push_str(&word),
                }
                previous = word;
            }
            c => output.push(c),
        }
    }

    let inserted = query
        .trim_start()
        .strip_prefix("INSERT INTO ")
        .and_then(|rest| rest.split([' ', '(']).next());

    if let Some(table) = inserted {
        // Longest suffix first: `..._term_taxonomy` also ends in other names.
        if let Some((_, key)) = KEYS.iter().find(|(name, _)| table.ends_with(&format!("_{name}"))) {
            output.push_str(&format!(" RETURNING {key}"));
        }
    }

    output
}

/// The id of the row an `INSERT` creates.
pub trait NewId {
    fn new_id(self) -> impl Future<Output = laravel::Result<i64>> + Send;
}

impl NewId for Query<'static> {
    async fn new_id(self) -> laravel::Result<i64> {
        let id = if driver()? == Driver::Postgres {
            self.use_write_connection().scalar::<i64>().await?
        } else {
            self.insert().await?.last_insert_id()?
        };

        Ok(id.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::postgres;

    #[test]
    fn rewrites_for_postgres() {
        assert_eq!(
            postgres(
                "SELECT CAST(p.ID AS SIGNED) AS id, CAST(d AS CHAR) FROM t WHERE a LIKE ? AND b = '?ID' AND comment_ID = ?"
            ),
            "SELECT CAST(p.\"ID\" AS BIGINT) AS id, CAST(d AS TEXT) FROM t WHERE a ILIKE $1 AND b = '?ID' AND \"comment_ID\" = $2"
        );
        assert!(postgres("INSERT INTO wordr_2_posts (a) VALUES (?)").ends_with("VALUES ($1) RETURNING \"ID\""));
        assert!(postgres("INSERT INTO wordr_term_taxonomy (a) VALUES (?)").ends_with("RETURNING term_taxonomy_id"));
        assert!(!postgres("INSERT INTO wordr_postmeta (a) VALUES (?)").contains("RETURNING"));
    }
}
