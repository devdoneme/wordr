use laravel::http::middleware::{LimitUploads, Throttle};
use laravel::prelude::*;

use crate::http::handlers::{rest_api, xmlrpc};

/// Stateless: no cookies are read here, so no CSRF token is needed.
pub fn routes(route: &mut Router) {
    route
        .post("/xmlrpc.php", xmlrpc::store)
        .middleware(Throttle::per_minute(120).bucket("xmlrpc"));

    route
        .prefix("/wordr-json")
        .middleware(Throttle::per_minute(1200).bucket("wordr-json"))
        .group(|route| {
            route
                .post("/wordr/v2/media", rest_api::upload)
                .middleware(LimitUploads::megabytes(32));
            route
                .post(
                    "/wordr/v2/font-families/{family}/font-faces/upload",
                    rest_api::upload_font_face,
                )
                .middleware(LimitUploads::megabytes(8));
            route
                .post("/wordr/v2/themes", rest_api::upload_theme)
                .middleware(LimitUploads::megabytes(64));
            route
                .post("/wordr/v2/plugins", rest_api::upload_plugin)
                .middleware(LimitUploads::megabytes(64));
            route.any("/{*path}", rest_api::handle);
        });
    route
        .any("/wordr-json", rest_api::handle)
        .middleware(Throttle::per_minute(1200).bucket("wordr-json"));
}
