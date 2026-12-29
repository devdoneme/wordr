//! Pages and text assets for browsers: an ETag from the body so repeat visits can get `304 Not Modified`,
//! and gzip for pages whose reader accepts it. Pages always revalidate (`no-cache`), so an
//! edit shows at once. A page that depends on a visitor (a request or response with cookies)
//! is `private`, so shared caches keep it out.

use std::io::Write;

use flate2::{Compression, write::GzEncoder};
use laravel::http::{IntoResponse, Method, Next, StatusCode, middleware};
use laravel::prelude::*;
use sha2::{Digest, Sha256};

/// The largest page the middleware reads to hash; bigger ones pass through unchanged.
const LIMIT: usize = 32 << 20;
/// Smaller pages cost more to compress than they save.
const GZIP_FROM: usize = 1024;

#[middleware]
pub async fn revalidate(request: Request, next: Next) -> laravel::Result<Response> {
    // A HEAD answer has no body to hash, so only GET gets an ETag.
    let cacheable = request.method() == Method::GET;
    let cookied = request.headers().contains_key("cookie");
    let gzip = request
        .headers()
        .get("accept-encoding")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(',').any(|coding| coding.trim().starts_with("gzip")));
    let asked = request
        .headers()
        .get("if-none-match")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    let response = next.run(request).await;

    if !cacheable || response.status() != StatusCode::OK {
        return Ok(response);
    }

    let (mut parts, body) = response.into_http().into_parts();
    // Pages and the theme's text files (CSS, JavaScript) are worth compressing and tagging.
    let text = parts
        .headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            ["text/html", "text/css", "text/javascript", "application/javascript"]
                .iter()
                .any(|kind| value.starts_with(kind))
        });
    // Responses that already say how to cache are left alone.
    if !text || parts.headers.contains_key("cache-control") {
        return Ok(Response::new(laravel::axum::http::Response::from_parts(parts, body)));
    }

    let Ok(bytes) = laravel::axum::body::to_bytes(body, LIMIT).await else {
        return Ok((StatusCode::INTERNAL_SERVER_ERROR, "The page is too large.").into_response());
    };
    let identity = format!("\"{}\"", &hex(&Sha256::digest(&bytes))[..32]);

    // Compressed and plain copies are different representations, so they get different tags.
    let (payload, etag) = if gzip && bytes.len() >= GZIP_FROM {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&bytes)?;
        let packed = encoder.finish()?;
        parts.headers.insert("content-encoding", "gzip".parse().map_err(std::io::Error::other)?);
        (packed, format!("\"{}-gzip\"", &identity[1..identity.len() - 1]))
    } else {
        (bytes.to_vec(), identity)
    };

    // Every page sets a CSRF cookie, so the response's own cookies also make it private.
    let scope = if cookied || parts.headers.contains_key("set-cookie") {
        "private"
    } else {
        "public"
    };

    parts.headers.insert("etag", etag.parse().map_err(std::io::Error::other)?);
    parts.headers.insert(
        "cache-control",
        format!("{scope}, no-cache").parse().map_err(std::io::Error::other)?,
    );
    parts.headers.insert("vary", "accept-encoding".parse().map_err(std::io::Error::other)?);

    if asked.as_deref().is_some_and(|tags| tags.split(',').any(|tag| tag.trim() == etag || tag.trim() == "*")) {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove("content-length");
        parts.headers.remove("content-encoding");
        return Ok(Response::new(laravel::axum::http::Response::from_parts(
            parts,
            laravel::axum::body::Body::empty(),
        )));
    }

    parts.headers.remove("content-length");
    Ok(Response::new(laravel::axum::http::Response::from_parts(
        parts,
        laravel::axum::body::Body::from(payload),
    )))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::hex;

    #[test]
    fn hashes_print_as_lowercase_hex() {
        assert_eq!(hex(&[0x00, 0xab, 0xff]), "00abff");
    }
}
