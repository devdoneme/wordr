mod common;
use common::at;

use std::io::Write;

use common::*;
use laravel::http::client::{self, Attachment};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

async fn value(sql: &str) -> String {
    app::wordr::sql(sql)
        .unwrap()
        .scalar::<String>()
        .await
        .unwrap()
        .unwrap_or_default()
}

async fn number(sql: &str) -> i64 {
    app::wordr::sql(sql)
        .unwrap()
        .scalar::<i64>()
        .await
        .unwrap()
        .unwrap_or_default()
}

async fn run(sql: &str) {
    app::wordr::sql(sql).unwrap().update().await.unwrap();
}

async fn post(app: &Application, admin: &TestResponse, path: &str, fields: &[(&str, &str)]) {
    app.post(at(admin, path))
        .with_cookies_from(admin)
        .form(fields.to_vec())
        .await
        .assert_redirect();
}

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));

    for (name, content) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }

    writer.finish().unwrap().into_inner()
}

#[laravel::test]
async fn a_password_unlocks_protected_content(app: Application) {
    install(&app).await;
    run("UPDATE wordr_posts SET post_password = 's3cret' WHERE ID = 1").await;

    let wrong = app
        .post("/wordr-postpass")
        .form([("post_id", "1"), ("post_password", "no")])
        .await;
    wrong.assert_redirect();
    app.get("/hello-world")
        .with_cookies_from(&wrong)
        .await
        .assert_dont_see("Welcome to WordR");

    let right = app
        .post("/wordr-postpass")
        .form([("post_id", "1"), ("post_password", "s3cret")])
        .await;
    right.assert_redirect();
    app.get("/hello-world")
        .with_cookies_from(&right)
        .await
        .assert_see("Welcome to WordR");
}

#[laravel::test]
async fn a_lost_password_is_reset_with_a_one_time_link(app: Application) {
    install(&app).await;

    for name in ["admin", "nobody"] {
        app.post("/wordr-login/lost")
            .form([("log", name)])
            .await
            .assert_ok()
            .assert_see("If that account exists");
    }
    assert!(
        value("SELECT user_activation_key FROM wordr_users WHERE ID = 1")
            .await
            .contains(':')
    );

    let now = laravel::now().timestamp().as_second();
    run(&format!(
        "UPDATE wordr_users SET user_activation_key = '{now}:{}' WHERE ID = 1",
        app::wordr::users::sha256("the-key")
    ))
    .await;

    app.get("/wordr-login/reset?login=admin&key=wrong")
        .await
        .assert_see("invalid or has expired");
    app.get("/wordr-login/reset?login=admin&key=the-key")
        .await
        .assert_see("New password");
    app.post("/wordr-login/reset")
        .form([("login", "admin"), ("key", "the-key"), ("pwd", "a-brand-new-password")])
        .await
        .assert_redirect_to("/wordr-login");
    let relogin = app
        .post("/wordr-login")
        .form([("log", "admin"), ("pwd", "a-brand-new-password")])
        .await;
    assert!(
        relogin
            .header("location")
            .unwrap_or_default()
            .starts_with("/wordr-admin?k=")
    );
    app.get("/wordr-login/reset?login=admin&key=the-key")
        .await
        .assert_see("invalid or has expired");
}

#[laravel::test]
async fn edits_keep_revisions_custom_fields_and_schedules(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;

    post(
        &app,
        &admin,
        "/wordr-admin/post/1",
        &[
            ("title", "Changed"),
            ("content", "New body"),
            ("slug", "hello-world"),
            ("status", "publish"),
            ("meta_key[]", "mood"),
            ("meta_value[]", "sunny"),
        ],
    )
    .await;
    assert_eq!(
        value("SELECT meta_value FROM wordr_postmeta WHERE post_id = 1 AND meta_key = 'mood'").await,
        "sunny"
    );

    let revision =
        number("SELECT CAST(MIN(ID) AS SIGNED) FROM wordr_posts WHERE post_type = 'revision' AND post_parent = 1")
            .await;
    assert!(revision > 0);
    app.get(at(&admin, "/wordr-admin/post/1"))
        .with_cookies_from(&admin)
        .await
        .assert_see("Revisions")
        .assert_see("sunny");
    post(&app, &admin, &format!("/wordr-admin/post/1/revisions/{revision}"), &[]).await;
    app.get("/hello-world").await.assert_see("Welcome to WordR");

    post(
        &app,
        &admin,
        "/wordr-admin/post-new",
        &[
            ("title", "Later"),
            ("status", "publish"),
            ("publish_on", "2099-01-01T10:00"),
        ],
    )
    .await;
    assert_eq!(
        value("SELECT post_status FROM wordr_posts WHERE post_name = 'later'").await,
        "future"
    );
    app.get("/later").await.assert_status(404);

    post(
        &app,
        &admin,
        "/wordr-admin/settings",
        &[
            ("blogname", "Site"),
            ("posts_per_page", "10"),
            ("timezone_string", "Asia/Ho_Chi_Minh"),
        ],
    )
    .await;
    post(
        &app,
        &admin,
        "/wordr-admin/post-new",
        &[
            ("title", "Zoned"),
            ("status", "publish"),
            ("publish_on", "2020-01-01T07:00"),
        ],
    )
    .await;
    assert_eq!(
        value("SELECT CAST(post_date_gmt AS CHAR) FROM wordr_posts WHERE post_name = 'zoned'").await,
        "2020-01-01 00:00:00"
    );
}

#[laravel::test]
async fn plugins_add_post_types_taxonomies_and_widgets(app: Application) {
    let dir = content("plugins/library");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("plugin.rhai"),
        r#"// Plugin Name: Library
register_post_type("book", #{ label: "Books", has_archive: true, show_in_rest: true });
register_taxonomy("genre", "book", #{ label: "Genres" });
register_widget("tide", "Tide", |content| "<p>tide:" + content + "</p>");
"#,
    )
    .unwrap();
    install(&app).await;
    app.command("plugin-activate library").await.assert_successful();
    let admin = login(&app, "admin").await;

    post(
        &app,
        &admin,
        "/wordr-admin/post-new",
        &[
            ("post_type", "book"),
            ("title", "Dune"),
            ("content", "Sand."),
            ("status", "publish"),
            ("typed_taxonomies[]", "genre"),
            ("typed[]", "Scifi"),
        ],
    )
    .await;

    app.get("/book/dune").await.assert_ok().assert_see("Sand.");
    app.get("/book").await.assert_ok().assert_see("Dune");
    app.get("/genre/scifi").await.assert_ok().assert_see("Dune");
    app.get("/wordr-json/wordr/v2/book")
        .await
        .assert_ok()
        .assert_see("Dune");
    app.get(at(&admin, "/wordr-admin"))
        .with_cookies_from(&admin)
        .await
        .assert_see("Books");

    post(
        &app,
        &admin,
        "/wordr-admin/widgets",
        &[
            ("sidebar", "sidebar-1"),
            ("action", "add"),
            ("kind", "tide"),
            ("title", "Sea"),
            ("content", "high"),
        ],
    )
    .await;
    app.get("/")
        .await
        .assert_see("<h3>Sea</h3>")
        .assert_see("<p>tide:high</p>");
}

#[laravel::test]
async fn menus_and_media_show_on_the_site(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;

    post(
        &app,
        &admin,
        "/wordr-admin/menus",
        &[("action", "create"), ("name", "Main")],
    )
    .await;
    let menu =
        number("SELECT CAST(term_taxonomy_id AS SIGNED) FROM wordr_term_taxonomy WHERE taxonomy = 'nav_menu'").await;
    let menu = menu.to_string();
    post(
        &app,
        &admin,
        "/wordr-admin/menus",
        &[
            ("action", "add"),
            ("menu", &menu),
            ("target", "custom"),
            ("title", "Docs"),
            ("url", "https://example.com/docs"),
        ],
    )
    .await;
    post(
        &app,
        &admin,
        "/wordr-admin/menus",
        &[
            ("action", "add"),
            ("menu", &menu),
            ("target", "custom"),
            ("title", "Bad"),
            ("url", "javascript:alert(1)"),
        ],
    )
    .await;
    post(
        &app,
        &admin,
        "/wordr-admin/menus",
        &[("action", "locations"), ("menu", &menu), ("primary", &menu)],
    )
    .await;
    app.get("/")
        .await
        .assert_see(">Docs</a>")
        .assert_dont_see("javascript:alert");

    app.post(at(&admin, "/wordr-admin/media"))
        .with_cookies_from(&admin)
        .attach("file", Attachment::fake_image("big.png", 800, 600))
        .await
        .assert_redirect();
    let id = number("SELECT CAST(ID AS SIGNED) FROM wordr_posts WHERE post_type = 'attachment'").await;
    assert!(
        value(&format!(
            "SELECT meta_value FROM wordr_postmeta WHERE post_id = {id} AND meta_key = '_wordr_attachment_metadata'"
        ))
        .await
        .contains("big-150x150.png")
    );

    post(
        &app,
        &admin,
        &format!("/wordr-admin/media/{id}"),
        &[("action", "save"), ("title", "Big"), ("alt", "A big one")],
    )
    .await;
    post(
        &app,
        &admin,
        &format!("/wordr-admin/media/{id}"),
        &[("action", "rotate")],
    )
    .await;
    app.get(at(&admin, &format!("/wordr-admin/media/{id}")))
        .with_cookies_from(&admin)
        .await
        .assert_see("A big one");

    let id = id.to_string();
    post(
        &app,
        &admin,
        "/wordr-admin/post/1",
        &[
            ("title", "Hello world!"),
            ("content", "https://youtu.be/dQw4w9WgXcQ"),
            ("slug", "hello-world"),
            ("status", "publish"),
            ("thumbnail", &id),
        ],
    )
    .await;
    app.get("/hello-world")
        .await
        .assert_see("alt=\"A big one\"")
        .assert_see("youtube-nocookie.com/embed/dQw4w9WgXcQ");

    post(
        &app,
        &admin,
        &format!("/wordr-admin/media/{id}"),
        &[("action", "delete")],
    )
    .await;
    assert_eq!(
        number("SELECT COUNT(*) FROM wordr_posts WHERE post_type = 'attachment'").await,
        0
    );
}

#[laravel::test]
async fn cron_empties_old_trash(app: Application) {
    install(&app).await;
    run("UPDATE wordr_posts SET post_status = 'trash', post_modified_gmt = '2000-01-01 00:00:00' WHERE ID = 1").await;

    app.command("cron").await.assert_successful();

    assert_eq!(number("SELECT COUNT(*) FROM wordr_posts WHERE ID = 1").await, 0);
}

#[laravel::test]
async fn packages_are_installed_updated_and_deleted(app: Application) {
    let _ = std::fs::remove_dir_all(content("plugins/zipped"));
    install(&app).await;
    let admin = login(&app, "admin").await;
    let plugin = |version: &str| {
        format!("// Plugin Name: Zipped\n// Version: {version}\n// Update URI: https://updates.test/zipped.json\n")
    };

    let escape = zip(&[("zipped/plugin.rhai", "x"), ("../outside.txt", "x")]);
    for (bytes, installed) in [(escape, false), (zip(&[("zipped/plugin.rhai", &plugin("1.0"))]), true)] {
        app.post(at(&admin, "/wordr-admin/install/plugin"))
            .with_cookies_from(&admin)
            .attach("package", Attachment::from_data(bytes, "zipped.zip"))
            .await
            .assert_redirect();
        assert_eq!(content("plugins/zipped/plugin.rhai").exists(), installed);
    }

    let next = zip(&[("zipped/plugin.rhai", &plugin("2.0"))]);
    let manifest =
        |sha256: String| json!({ "version": "2.0", "package": "https://updates.test/zipped.zip", "sha256": sha256 });
    let installed = || std::fs::read_to_string(content("plugins/zipped/plugin.rhai")).unwrap();

    let _http = client::fake()
        .with("updates.test/zipped.json", manifest("0".repeat(64)))
        .with("updates.test/zipped.zip", client::response().body(next.clone()));
    post(
        &app,
        &admin,
        "/wordr-admin/package/plugin",
        &[("slug", "zipped"), ("action", "update")],
    )
    .await;
    assert!(installed().contains("1.0"), "a wrong checksum must not install");

    let _http = client::fake()
        .with(
            "updates.test/zipped.json",
            manifest(app::wordr::users::sha256_bytes(&next)),
        )
        .with("updates.test/zipped.zip", client::response().body(next.clone()));
    app.command("plugin-update zipped").await.assert_successful();
    assert!(installed().contains("2.0"));

    app.command("plugin-delete zipped").await.assert_successful();
    assert!(!content("plugins/zipped").exists());
}

#[laravel::test]
async fn xmlrpc_clients_publish_with_an_app_password(app: Application) {
    install(&app).await;
    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let text = |v: &str| format!("<param><value><string>{v}</string></value></param>");
    let call = |method: &str, params: String| {
        format!(
            "<?xml version=\"1.0\"?><methodCall><methodName>{method}</methodName><params>{params}</params></methodCall>"
        )
    };
    let new_post = |password: &str| {
        call(
            "wordr.newPost",
            format!(
                "{}{}{}<param><value><struct>\
                 <member><name>post_title</name><value>Remote</value></member>\
                 <member><name>post_status</name><value>publish</value></member>\
                 </struct></value></param>",
                text("1"),
                text("admin"),
                text(password)
            ),
        )
    };

    app.post("/xmlrpc.php")
        .body(new_post(PASSWORD))
        .await
        .assert_ok()
        .assert_see("faultCode");
    app.post("/xmlrpc.php")
        .body(new_post(&token))
        .await
        .assert_ok()
        .assert_dont_see("faultCode");
    app.get("/remote").await.assert_ok();
    app.post("/xmlrpc.php")
        .body(call(
            "wordr.getPosts",
            format!("{}{}{}", text("1"), text("admin"), text(&token)),
        ))
        .await
        .assert_see("Remote");
    app.post("/xmlrpc.php")
        .body("<!DOCTYPE x [<!ENTITY a \"b\">]><methodCall><methodName>&a;</methodName></methodCall>".to_owned())
        .await
        .assert_see("Parse error");
}

#[laravel::test]
async fn users_change_their_own_password(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;

    post(
        &app,
        &admin,
        "/wordr-admin/users/password",
        &[("current", PASSWORD), ("password", "another-good-one")],
    )
    .await;
    let relogin = app
        .post("/wordr-login")
        .form([("log", "admin"), ("pwd", "another-good-one")])
        .await;
    assert!(
        relogin
            .header("location")
            .unwrap_or_default()
            .starts_with("/wordr-admin?k=")
    );
    app.get(at(&admin, "/wordr-admin/editor.js"))
        .with_cookies_from(&admin)
        .await
        .assert_status(302);
}
