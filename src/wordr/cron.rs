//! Scheduled work: emptying old trash, checking for updates and the events that
//! plugins register with `schedule_event`. Page views trigger it, as WordPress's cron
//! does; `wordr cron` and the scheduler do too.

use super::{options, packages, posts};
use crate::plugins::Extensions;
use crate::themes::Theme;

const DAY: i64 = 86_400;

fn seconds() -> i64 {
    laravel::now().timestamp().as_second()
}

/// Whether `name` has not run for `interval` seconds; marks it as run if so.
async fn claim(name: &str, interval: i64) -> laravel::Result<bool> {
    let option = format!("wordr_cron_{name}");
    let last: i64 = options::get_or(&option, "0").await?.parse().unwrap_or(0);

    if seconds() - last < interval {
        return Ok(false);
    }

    options::set(&option, &seconds().to_string()).await?;

    Ok(true)
}

/// Runs whatever is due, at most once a minute when `force` is false.
pub async fn tick(force: bool) -> laravel::Result<Vec<String>> {
    let mut ran = Vec::new();

    if !claim("tick", if force { 0 } else { 60 }).await? {
        return Ok(ran);
    }

    if claim("empty_trash", DAY).await? {
        empty_trash(30).await?;
        ran.push("empty_trash".to_owned());
    }

    if claim("auto_updates", DAY / 2).await? {
        ran.extend(packages::run_auto_updates().await?);
    }

    let extensions = Extensions::load(Theme::active().await?.functions().as_deref()).await?;

    for (name, interval) in extensions.schedules() {
        if claim(&format!("event_{name}"), interval).await? {
            extensions.run_action(&name, None);
            ran.push(name);
        }
    }

    extensions.finish().await?;

    Ok(ran)
}

/// Permanently deletes posts that have been in the trash for `days`.
pub async fn empty_trash(days: i64) -> laravel::Result<()> {
    let limit = (laravel::now() - std::time::Duration::from_secs((days * DAY) as u64))
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string();
    let ids = crate::wordr::sql(
        "SELECT CAST(ID AS SIGNED) FROM wordr_posts WHERE post_status = 'trash' AND post_modified_gmt < ?",
    )?
    .bind(limit)
    .select_as::<i64>()
    .await?;

    for id in ids {
        posts::delete_forever(id).await?;
    }

    Ok(())
}
