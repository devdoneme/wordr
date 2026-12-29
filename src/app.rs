use laravel::Application;
use laravel::foundation::ApplicationBuilder;

use crate::routes;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_middleware(|middleware, _| {
            middleware.append(crate::wordr::site::resolve_site);
            // After the site is known: each one chooses its own admin address.
            middleware.append(crate::wordr::admin_path::admin_path);
            // Sees the path after the admin address has been translated.
            middleware.append(crate::wordr::security::guard);
            // Pages get an ETag, so repeat visits can be answered with 304.
            middleware.append(crate::wordr::caching::revalidate);
            middleware.append(crate::wordr::analytics::track);
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .routes(routes::rest::routes)
                .health("/up");
        })
}

pub fn create() -> Application {
    configure().create()
}
