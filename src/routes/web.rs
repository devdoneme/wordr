use laravel::http::middleware::{LimitUploads, Throttle};
use laravel::prelude::*;

use crate::http::handlers::{admin, assets, auth, front, recovery, seo};

pub fn routes(route: &mut Router) {
    route.get("/", front::home);
    route.get("/feed", front::feed);
    route.get("/sitemap.xml", seo::sitemap);
    route.get("/wordr-og.png", seo::default_image);
    route.get("/robots.txt", seo::robots);
    route.get("/category/{*slug}", front::category);
    route.get("/tag/{slug}", front::tag);
    route.get("/author/{slug}", front::author);
    route
        .post("/wordr-comments-post", front::comment)
        .middleware(Throttle::per_minute(5).bucket("comments"));
    route.get("/wordr-content/{kind}/{*path}", assets::show);

    for path in ["/wordr-login", "/wordr-login.php"] {
        route.get(path, auth::create);
        route
            .post(path, auth::store)
            .middleware(Throttle::per_minute(5).bucket("login"));
    }
    route.post("/wordr-logout", auth::destroy);
    route
        .post("/wordr-postpass", front::unlock)
        .middleware(Throttle::per_minute(10).bucket("postpass"));
    route.get("/wordr-login/lost", recovery::lost);
    route
        .post("/wordr-login/lost", recovery::send)
        .middleware(Throttle::per_minute(3).bucket("lost"));
    route.get("/wordr-login/reset", recovery::form);
    route
        .post("/wordr-login/reset", recovery::reset)
        .middleware(Throttle::per_minute(5).bucket("reset"));

    route
        .prefix("/wordr-admin")
        .middleware(auth::require_login)
        .group(|route| {
            route.get("/", admin::dashboard);
            route.get("/editor.js", admin::editor_script);
            route.get("/site-editor.js", admin::site_editor_script);
            route.get("/edit", admin::posts::index);
            route.get("/post-new", admin::posts::create);
            route.post("/post-new", admin::posts::store);
            route.get("/post/{id}", admin::posts::edit);
            route.post("/post/{id}", admin::posts::update);
            route.post("/post/{id}/status", admin::posts::status);
            route.post("/post/{id}/revisions/{revision}", admin::posts::restore);
            route.get("/terms", admin::terms::index);
            route.post("/terms", admin::terms::store);
            route.post("/terms/{id}/delete", admin::terms::destroy);
            route.get("/comments", admin::comments::index);
            route.post("/comments/{id}", admin::comments::update);
            route.get("/media", admin::media::index);
            route
                .post("/media", admin::media::store)
                .middleware(LimitUploads::megabytes(32));
            route.get("/media/{id}", admin::media::edit);
            route.post("/media/{id}", admin::media::update);
            route.get("/connectors", admin::connectors::index);
            route.post("/connectors", admin::connectors::store);
            route.post("/connectors/{uuid}", admin::connectors::update);
            route.post("/connectors/{uuid}/renew", admin::connectors::renew);
            route.post("/connectors/{uuid}/delete", admin::connectors::destroy);
            route.get("/users", admin::users::index);
            route.post("/users", admin::users::store);
            route.post("/users/password", admin::users::password);
            route.post("/users/{id}/delete", admin::users::destroy);
            route.get("/themes", admin::appearance::themes);
            route.post("/themes", admin::appearance::activate_theme);
            route.get("/plugins", admin::appearance::plugins);
            route.post("/plugins", admin::appearance::toggle_plugin);
            route
                .post("/install/{kind}", admin::appearance::install)
                .middleware(LimitUploads::megabytes(20));
            route.post("/package/{kind}", admin::appearance::manage);
            route.get("/menus", admin::menus::index);
            route.post("/menus", admin::menus::update);
            route.get("/widgets", admin::widgets::index);
            route.post("/widgets", admin::widgets::update);
            route.get("/theme-editor", admin::editor::edit);
            route.post("/theme-editor", admin::editor::update);
            route.get("/analytics", admin::analytics::index);
            route.post("/analytics", admin::analytics::update);
            route.get("/scripts", admin::scripts::edit);
            route.post("/scripts", admin::scripts::update);
            route.get("/security", admin::security::index);
            route.post("/security", admin::security::update);
            route.get("/seo", admin::seo::index);
            route.post("/seo", admin::seo::update);
            route.post("/seo/check", admin::posts::check);
            route.get("/customize", admin::customize::edit);
            route.post("/customize", admin::customize::update);
            route.post("/customize/preview", admin::customize::preview);
            route.get("/site-editor", admin::site_editor::edit);
            route.post("/site-editor", admin::site_editor::update);
            route.post("/site-editor/preview", admin::site_editor::preview);
            route.get("/network", admin::network::index);
            route.post("/network", admin::network::store);
            route.get("/settings", admin::settings::edit);
            route.post("/settings", admin::settings::update);
        });

    // WordPress date permalinks from an imported site...
    route.get("/{year}/{month}/{slug}", front::dated);
    route.get("/{year}/{month}/{day}/{slug}", front::dated_by_day);
    route.get("/{base}/{slug}", front::section);
    route.get("/{slug}", front::singular);
    route.fallback(front::missing);
}
