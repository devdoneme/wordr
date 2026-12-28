//! Analytics: views and visitors, top pages, sources and devices.

use laravel::prelude::*;
use laravel::view::Html;
use minijinja::{Value, context};

use super::{back, page};
use crate::http::handlers::auth::require;
use crate::wordr::{analytics, options};

#[laravel::query]
pub struct Range {
    days: Option<i64>,
}

pub async fn index(session: Session, Query(query): Query<Range>) -> laravel::Result<Html> {
    let me = require(&session, "manage_options").await?;
    let days = query.days.filter(|days| matches!(days, 7 | 30 | 90)).unwrap_or(30);
    analytics::prune().await?;

    let daily = analytics::daily(days).await?;
    let peak = daily.iter().map(|(_, views, _)| *views).max().unwrap_or(0).max(1);
    let list = async |column: &str| -> laravel::Result<Vec<Value>> {
        Ok(analytics::top(column, days)
            .await?
            .into_iter()
            .map(|(name, views)| context! { name, views })
            .collect())
    };
    let data = context! {
        days,
        enabled => analytics::enabled().await?,
        views => daily.iter().map(|(_, views, _)| views).sum::<i64>(),
        visitors => daily.iter().map(|(_, _, visitors)| visitors).sum::<i64>(),
        today => daily.last().map_or(0, |(_, views, _)| *views),
        bars => daily.iter().map(|(day, views, visitors)| context! { day, views, visitors, height => views * 100 / peak }).collect::<Vec<_>>(),
        pages => list("path").await?,
        sources => list("referrer").await?,
        devices => list("device").await?,
    };

    page("analytics.html", &session, &me, data).await
}

#[laravel::input]
pub struct AnalyticsForm {
    enabled: Option<String>,
}

pub async fn update(session: Session, request: Request) -> laravel::Result<Redirect> {
    require(&session, "manage_options").await?;

    let enabled = request.parse::<AnalyticsForm>()?.enabled.is_some();
    options::set("analytics_enabled", if enabled { "1" } else { "0" }).await?;

    Ok(back(&session, "/wordr-admin/analytics", "Saved."))
}
