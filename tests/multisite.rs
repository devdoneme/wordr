mod common;
use common::at;

use common::*;
use laravel::testing::prelude::*;

fn network() -> Application {
    app::testing::configure().with_env("WORDR_MULTISITE", "true").create()
}

#[laravel::test(app = network)]
async fn each_host_has_its_own_site(app: Application) {
    install(&app).await;
    app.command("multisite-init main.test").await.assert_successful();
    app.command("site-create blog.test --title Second")
        .await
        .assert_successful();
    app.command("site-create blog.test").await.assert_failed();

    app.get("/")
        .header("host", "main.test")
        .await
        .assert_see("Hello world!");
    app.get("/")
        .header("host", "blog.test")
        .await
        .assert_ok()
        .assert_see("Second")
        .assert_dont_see("Hello world!");

    let admin = login(&app, "admin").await;
    app.get(at(&admin, "/wordr-admin/network"))
        .with_cookies_from(&admin)
        .await
        .assert_see("blog.test");
    app.command("cron").await.assert_successful();
}

#[laravel::test(app = network)]
async fn a_wordpress_super_admin_list_wins(app: Application) {
    install(&app).await;
    app.command("multisite-init main.test").await.assert_successful();
    let admin = login(&app, "admin").await;
    app.get(at(&admin, "/wordr-admin/network"))
        .with_cookies_from(&admin)
        .await
        .assert_ok();

    // An imported network names its super admins; a main-site role is not enough.
    for statement in [
        "CREATE TABLE wordr_sitemeta (meta_key TEXT, meta_value TEXT)",
        "INSERT INTO wordr_sitemeta VALUES ('site_admins', 'a:1:{i:0;s:5:\"other\";}')",
    ] {
        app::wordr::sql(statement).unwrap().update().await.unwrap();
    }
    app.get(at(&admin, "/wordr-admin/network"))
        .with_cookies_from(&admin)
        .await
        .assert_forbidden();
    app.get(at(&admin, "/wordr-admin/settings"))
        .with_cookies_from(&admin)
        .await
        .assert_ok();
}

#[laravel::test(app = network)]
async fn sites_are_edited_deleted_and_share_network_plugins(app: Application) {
    let dir = content("plugins/everywhere");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("plugin.rhai"),
        "// Plugin Name: Everywhere\nadd_action(\"wordr_head\", || \"<!-- everywhere -->\");\n",
    )
    .unwrap();
    install(&app).await;
    app.command("multisite-init main.test").await.assert_successful();
    app.command("site-create blog.test --title Second")
        .await
        .assert_successful();
    let admin = login(&app, "admin").await;
    let submit = async |fields: &[(&str, &str)]| {
        app.post(at(&admin, "/wordr-admin/network"))
            .with_cookies_from(&admin)
            .form(fields.to_vec())
            .await
            .assert_redirect();
    };

    app.command("plugin-activate everywhere --network")
        .await
        .assert_successful();
    for host in ["main.test", "blog.test"] {
        app.get("/")
            .header("host", host)
            .await
            .assert_see("<!-- everywhere -->");
    }
    submit(&[("action", "deactivate"), ("slug", "everywhere")]).await;
    app.get("/")
        .header("host", "blog.test")
        .await
        .assert_dont_see("<!-- everywhere -->");

    submit(&[
        ("action", "update"),
        ("id", "2"),
        ("domain", "news.test"),
        ("title", "News"),
    ])
    .await;
    app.get("/").header("host", "news.test").await.assert_see("News");

    submit(&[("action", "delete"), ("id", "2"), ("confirm", "wrong")]).await;
    app.get("/").header("host", "news.test").await.assert_see("News");
    submit(&[("action", "delete"), ("id", "1"), ("confirm", "main.test")]).await;
    submit(&[("action", "delete"), ("id", "2"), ("confirm", "news.test")]).await;
    app.get("/").header("host", "news.test").await.assert_dont_see("News");
    app.get("/")
        .header("host", "main.test")
        .await
        .assert_see("Hello world!");
}

#[laravel::test(app = network)]
async fn a_site_can_live_in_a_sub_directory(app: Application) {
    install(&app).await;
    app.command("multisite-init main.test").await.assert_successful();
    app.command("site-create main.test --path shop --title Shop")
        .await
        .assert_successful();
    app.command("site-create main.test --path shop").await.assert_failed();
    app.command("site-create main.test --path wordr-admin")
        .await
        .assert_failed();
    app.command("site-create main.test --path about")
        .await
        .assert_failed();

    let admin = login(&app, "admin").await;
    let saved = app
        .post(at(&admin, "/shop/wordr-admin/post-new"))
        .header("host", "main.test")
        .with_cookies_from(&admin)
        .form([
            ("post_type", "post"),
            ("title", "Sale"),
            ("content", "Cheap."),
            ("status", "publish"),
        ])
        .await;
    saved.assert_redirect();
    assert!(
        saved
            .header("location")
            .is_some_and(|location| location.starts_with("/shop/wordr-admin/post/")),
        "location: {:?}",
        saved.header("location")
    );

    let front = app.get("/shop").header("host", "main.test").await;
    front.assert_ok();
    assert!(
        front.text().contains("href=\"/shop&#x2f;wordr-content"),
        "{}",
        front.text()
    );
    assert!(front.text().contains("href=\"/shop&#x2f;sale\""), "{}", front.text());
    app.get("/shop/sale")
        .header("host", "main.test")
        .await
        .assert_ok()
        .assert_see("Cheap.");
    app.get("/sale").header("host", "main.test").await.assert_status(404);
    app.get("/shop/wordr-content/themes/default/style.css")
        .header("host", "main.test")
        .await
        .assert_ok();
    app.get("/shop/wordr-admin")
        .header("host", "main.test")
        .await
        .assert_status(302);
    app.get("/")
        .header("host", "main.test")
        .await
        .assert_see("My WordR Site");
    app.get("/shopping")
        .header("host", "main.test")
        .await
        .assert_status(404);
}
