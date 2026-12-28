//! WordPress stores each date twice: in the site's time zone and in UTC.

use laravel::time::tz::TimeZone;

const FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// The current UTC time in the `Y-m-d H:i:s` form WordPress stores.
pub fn now() -> String {
    laravel::now().strftime(FORMAT).to_string()
}

pub fn zone(name: &str) -> TimeZone {
    TimeZone::get(name).unwrap_or(TimeZone::UTC)
}

/// The configured IANA name, or one made from WordPress's older `gmt_offset`.
pub async fn zone_name() -> laravel::Result<String> {
    let name = super::options::get_or("timezone_string", "").await?;

    if !name.is_empty() {
        return Ok(name);
    }

    let offset: i32 = super::options::get_or("gmt_offset", "0").await?.parse().unwrap_or(0);

    // `Etc/GMT` names count westwards, so the sign is inverted...
    Ok(match offset {
        0 => "UTC".to_owned(),
        offset => format!("Etc/GMT{:+}", -offset),
    })
}

pub fn local_in(zone_name: &str) -> String {
    laravel::now()
        .with_time_zone(zone(zone_name))
        .strftime(FORMAT)
        .to_string()
}

pub async fn local_now() -> laravel::Result<String> {
    Ok(local_in(&zone_name().await?))
}

/// Converts a `Y-m-d H:i:s` or `Y-m-dTH:i` local time to UTC, returning both.
pub fn from_local(value: &str, zone_name: &str) -> Option<(String, String)> {
    let local: laravel::time::civil::DateTime = value.trim().replace(' ', "T").parse().ok()?;
    let utc = zone(zone_name)
        .to_zoned_datetime(local)
        .ok()?
        .with_time_zone(TimeZone::UTC);

    Some((local.strftime(FORMAT).to_string(), utc.strftime(FORMAT).to_string()))
}

/// Converts a UTC `Y-m-d H:i:s` time to the site's time zone.
pub fn to_local(utc: &str, zone_name: &str) -> Option<String> {
    let time: laravel::time::civil::DateTime = utc.trim().replace(' ', "T").parse().ok()?;
    let time = TimeZone::UTC
        .to_zoned_datetime(time)
        .ok()?
        .with_time_zone(zone(zone_name));

    Some(time.strftime(FORMAT).to_string())
}
