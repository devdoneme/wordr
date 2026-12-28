//! The themes and plugins shipped in `wordr-content/` must work as they are.

use std::path::Path;

use laravel::testing::prelude::*;

mod common;
use common::at;

use common::*;

fn copy(folder: &str) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("wordr-content").join(folder);
    let to = content(folder);
    std::fs::create_dir_all(&to).unwrap();

    for file in std::fs::read_dir(from).unwrap().flatten() {
        std::fs::copy(file.path(), to.join(file.file_name())).unwrap();
    }
}

#[laravel::test]
async fn bundled_themes_and_plugins_render(app: Application) {
    install(&app).await;

    for plugin in ["reading-time", "shortcode-kit", "testimonials"] {
        copy(&format!("plugins/{plugin}"));
        app.command(&format!("plugin-activate {plugin}"))
            .await
            .assert_successful();
    }

    let admin = login(&app, "admin").await;
    app.post(at(&admin, "/wordr-admin/post-new"))
        .with_cookies_from(&admin)
        .form([
            ("post_type", "post"),
            ("title", "Kit"),
            ("comment_status", "open"),
            ("status", "publish"),
            ("content", "[callout type=\"tip\"]Heads up[/callout]\n\n[button url=\"javascript:alert(1)\" label=\"Go\"]\n\n[testimonial author=\"Lan\"]Great.[/testimonial]"),
        ])
        .await
        .assert_redirect();

    app.get("/kit")
        .await
        .assert_ok()
        .assert_see("sk-tip")
        .assert_see("min read")
        .assert_see("tm-card")
        .assert_dont_see("javascript:alert");
    app.get("/testimonial").await.assert_ok();

    for (theme, marker) in [
        ("blog", "Continue reading"),
        ("business", "What we do"),
        ("saas", "Simple pricing"),
    ] {
        copy(&format!("themes/{theme}"));
        app.command(&format!("theme-activate {theme}"))
            .await
            .assert_successful();

        app.get("/").await.assert_ok().assert_see(marker).assert_see("Kit");
        app.get("/kit")
            .await
            .assert_ok()
            .assert_see("Heads up")
            .assert_see("Leave a reply");
        // The starter pages are drafts until the owner publishes them.
        app.get("/about").await.assert_status(404);
        app.get("/category/uncategorized").await.assert_ok().assert_see("Kit");
        app.get("/nothing-here").await.assert_status(404);
    }
}

#[laravel::test]
async fn a_theme_can_be_customized(app: Application) {
    install(&app).await;
    copy("themes/saas");
    app.command("theme-activate saas").await.assert_successful();
    let admin = login(&app, "admin").await;
    let choices = [
        ("key[]", "accent"),
        ("value[]", "#ff0000"),
        ("key[]", "hero_title"),
        ("value[]", "Hello <b>there</b>"),
        ("key[]", "hero_text"),
        ("value[]", ""),
        ("key[]", "additional_css"),
        ("value[]", ".pill{display:none}"),
    ];

    app.get(at(&admin, "/wordr-admin/customize"))
        .with_cookies_from(&admin)
        .await
        .assert_ok()
        .assert_see("Hero heading");

    app.post(at(&admin, "/wordr-admin/customize/preview"))
        .with_cookies_from(&admin)
        .form(choices)
        .await
        .assert_ok()
        .assert_see("--accent: #ff0000")
        .assert_see("Hello &lt;b&gt;there");
    app.get("/").await.assert_dont_see("#ff0000");

    app.post(at(&admin, "/wordr-admin/customize"))
        .with_cookies_from(&admin)
        .form(choices)
        .await
        .assert_redirect_to(at(&admin, "/wordr-admin/customize"));
    app.get("/")
        .await
        .assert_see("--accent: #ff0000")
        .assert_see("Hello &lt;b&gt;there")
        .assert_see(".pill{display:none}");

    app.post(at(&admin, "/wordr-admin/customize"))
        .with_cookies_from(&admin)
        .form([("action", "reset")])
        .await
        .assert_redirect();
    app.get("/")
        .await
        .assert_dont_see("#ff0000")
        .assert_dont_see("Hello &lt;b");
    app.get("/wordr-admin/customize")
        .await
        .assert_redirect_to("/wordr-login");
}
