mod common;

use common::*;
use laravel::http::client::{self, Attachment};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

async fn value(sql: &str) -> String {
    app::wordr::sql(sql).unwrap().scalar::<String>().await.unwrap().unwrap_or_default()
}

async fn number(sql: &str) -> i64 {
    app::wordr::sql(sql).unwrap().scalar::<i64>().await.unwrap().unwrap_or_default()
}

fn basic(login: &str, token: &str) -> String {
    use base64::Engine as _;
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{login}:{token}")))
}

/// Calls an XML-RPC method and returns the response.
async fn rpc(app: &Application, method: &str, params: &[String]) -> TestResponse {
    let params: String = params.iter().map(|p| format!("<param><value>{p}</value></param>")).collect();
    app.post("/xmlrpc.php")
        .body(format!("<methodCall><methodName>{method}</methodName><params>{params}</params></methodCall>"))
        .await
}

fn s(text: &str) -> String {
    format!("<string>{text}</string>")
}

fn members(fields: &[(&str, &str)]) -> String {
    let members: String = fields
        .iter()
        .map(|(name, value)| format!("<member><name>{name}</name><value>{value}</value></member>"))
        .collect();
    format!("<struct>{members}</struct>")
}

#[laravel::test]
async fn xmlrpc_covers_the_usual_client_calls(app: Application) {
    install(&app).await;
    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let auth = |extra: &[String]| {
        let mut params = vec![s("1"), s("admin"), s(&token)];
        params.extend_from_slice(extra);
        params
    };
    let ok = async |method: &str, params: Vec<String>| {
        rpc(&app, method, &params).await.assert_ok().assert_dont_see("faultCode");
    };

    for method in [
        "wordr.getUsersBlogs", "wordr.getPosts", "wordr.getPages", "wordr.getPageList", "wordr.getCategories", "wordr.getTags",
        "wordr.getTaxonomies", "wordr.getPostTypes", "wordr.getPostStatusList", "wordr.getPageStatusList", "wordr.getPostFormats",
        "wordr.getComments", "wordr.getCommentStatusList", "wordr.getOptions", "wordr.getUsers", "wordr.getProfile",
        "wordr.getAuthors", "wordr.getMediaLibrary", "metaWeblog.getRecentPosts", "metaWeblog.getCategories",
    ] {
        let params = if method == "wordr.getUsersBlogs" { vec![s("admin"), s(&token)] } else { auth(&[]) };
        ok(method, params).await;
    }

    ok("wordr.newCategory", auth(&[members(&[("name", "News")])])).await;
    ok("wordr.newTerm", auth(&[members(&[("taxonomy", "post_tag"), ("name", "Fresh")])])).await;
    ok("wordr.newPage", auth(&[members(&[("title", "Remote page"), ("page_status", "publish")])])).await;
    app.get("/remote-page").await.assert_ok();
    ok("metaWeblog.newPost", auth(&[members(&[("title", "Blogged"), ("description", "Hi")]), "<boolean>1</boolean>".into()])).await;
    app.get("/blogged").await.assert_ok().assert_see("Uncategorized");

    let id = number("SELECT CAST(ID AS SIGNED) FROM wordr_posts WHERE post_name = 'blogged'").await.to_string();
    ok("metaWeblog.editPost", vec![s(&id), s("admin"), s(&token), members(&[("title", "Edited")]), "<boolean>1</boolean>".into()]).await;
    rpc(&app, "metaWeblog.getPost", &[s(&id), s("admin"), s(&token)]).await.assert_see("Edited");
    ok("mt.getPostCategories", vec![s(&id), s("admin"), s(&token)]).await;
    ok("wordr.getPost", auth(&[s(&id)])).await;

    ok("wordr.newComment", auth(&[s("1"), members(&[("content", "From a client")])])).await;
    app.get("/hello-world").await.assert_see("From a client");
    ok("wordr.editComment", auth(&[s("1"), members(&[("status", "hold")])])).await;
    app.get("/hello-world").await.assert_dont_see("From a client");
    ok("wordr.deleteComment", auth(&[s("1")])).await;

    let bits = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    ok("wordr.uploadFile", auth(&[members(&[("name", "dot.png"), ("bits", &format!("<base64>{bits}</base64>"))])])).await;
    assert_eq!(number("SELECT COUNT(*) FROM wordr_posts WHERE post_type = 'attachment'").await, 1);

    rpc(&app, "system.listMethods", &[]).await.assert_see("wordr.uploadFile").assert_dont_see("pingback");
    let call = members(&[("methodName", "demo.sayHello"), ("params", "<array><data></data></array>")]);
    rpc(&app, "system.multicall", &[format!("<array><data><value>{call}</value></data></array>")])
        .await
        .assert_see("Hello!");

    // A contributor gets no further than their own role allows.
    let admin = login(&app, "admin").await;
    add_user(&app, &admin, "carol", "contributor").await;
    let carol = app::wordr::users::find_by_login("carol").await.unwrap().unwrap();
    let token = app::wordr::users::create_app_password(carol.id).await.unwrap();
    for (method, extra) in [
        ("wordr.getUsers", vec![]),
        ("wordr.getComments", vec![]),
        ("wordr.newCategory", vec![members(&[("name", "No")])]),
        ("wordr.getPost", vec![s("1")]),
        ("wordr.newPost", vec![members(&[("post_title", "No"), ("post_status", "publish")])]),
    ] {
        let mut params = vec![s("1"), s("carol"), s(&token)];
        params.extend(extra);
        rpc(&app, method, &params).await.assert_see("faultCode");
    }
}

#[laravel::test]
async fn rest_manages_terms_comments_media_users_and_settings(app: Application) {
    install(&app).await;
    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let admin = basic("admin", &token);

    app.post("/wordr-json/wordr/v2/categories").json(json!({ "name": "No" })).await.assert_status(401);
    app.post("/wordr-json/wordr/v2/categories")
        .header("authorization", &admin)
        .json(json!({ "name": "News" }))
        .await
        .assert_created();
    let news = number("SELECT CAST(term_id AS SIGNED) FROM wordr_terms WHERE slug = 'news'").await;
    app.post(format!("/wordr-json/wordr/v2/categories/{news}"))
        .header("authorization", &admin)
        .json(json!({ "name": "Daily News" }))
        .await
        .assert_ok()
        .assert_see("Daily News");

    app.post("/wordr-json/wordr/v2/posts")
        .header("authorization", &admin)
        .json(json!({ "title": "Filed", "status": "publish", "categories": [news] }))
        .await
        .assert_created();
    app.get("/category/news").await.assert_see("Filed");

    app.post("/wordr-json/wordr/v2/comments")
        .header("authorization", &admin)
        .json(json!({ "post": 1, "content": "Via API" }))
        .await
        .assert_created();
    app.get("/wordr-json/wordr/v2/comments/1").await.assert_ok().assert_see("Via API");
    app.delete("/wordr-json/wordr/v2/comments/1").header("authorization", &admin).await.assert_ok();

    app.post("/wordr-json/wordr/v2/media")
        .header("authorization", &admin)
        .attach("file", Attachment::fake_image("api.png", 4, 4))
        .await
        .assert_created();
    app.get("/wordr-json/wordr/v2/media").await.assert_status(401);

    app.post("/wordr-json/wordr/v2/users")
        .header("authorization", &admin)
        .json(json!({ "username": "dan", "email": "dan@example.com", "password": PASSWORD, "roles": ["author"] }))
        .await
        .assert_created();
    let dan = app::wordr::users::find_by_login("dan").await.unwrap().unwrap();
    let dan_token = app::wordr::users::create_app_password(dan.id).await.unwrap();
    let as_dan = basic("dan", &dan_token);

    app.get("/wordr-json/wordr/v2/users/me?context=edit").header("authorization", &as_dan).await.assert_see("dan@example.com");
    app.get("/wordr-json/wordr/v2/users/1").header("authorization", &as_dan).await.assert_dont_see("admin@example.com");
    app.get("/wordr-json/wordr/v2/settings").header("authorization", &as_dan).await.assert_forbidden();
    app.post(format!("/wordr-json/wordr/v2/users/{}", dan.id))
        .header("authorization", &as_dan)
        .json(json!({ "roles": ["administrator"] }))
        .await
        .assert_forbidden();
    app.post("/wordr-json/wordr/v2/users/1")
        .header("authorization", &as_dan)
        .json(json!({ "password": "taken-over-1" }))
        .await
        .assert_forbidden();

    app.post("/wordr-json/wordr/v2/settings")
        .header("authorization", &admin)
        .json(json!({ "title": "Renamed" }))
        .await
        .assert_ok()
        .assert_see("Renamed");

    for path in ["types", "types/post", "taxonomies", "taxonomies/category", "statuses", "search?search=welcome"] {
        app.get(format!("/wordr-json/wordr/v2/{path}")).await.assert_ok();
    }
    app.get("/wordr-json/wordr/v2/posts/1/revisions").header("authorization", &admin).await.assert_ok();
    app.get("/wordr-json/oembed/1.0/embed?url=%2Fhello-world").await.assert_ok().assert_see("blockquote");
}

#[laravel::test]
async fn known_providers_are_embedded_in_a_sandbox(app: Application) {
    install(&app).await;
    app::wordr::sql(
        "UPDATE wordr_posts SET post_content = 'https://soundcloud.com/a/b\n\nhttps://x.com/a/status/1\n\nhttps://unknown.example/v' \
         WHERE ID = 1",
    )
    .unwrap()
    .update()
    .await
    .unwrap();

    let _http = client::fake()
        .with("*soundcloud.com/oembed*", json!({ "type": "rich", "html": "<iframe src=\"https://w.soundcloud.com/player\"></iframe>" }))
        .with("*publish.twitter.com*", json!({ "type": "rich", "html": "<blockquote>hi</blockquote><script>boom()</script>" }));

    app.get("/hello-world")
        .await
        .assert_see("src=\"https://w.soundcloud.com/player\"")
        .assert_see("sandbox=\"allow-scripts allow-popups\"")
        .assert_see("https://unknown.example/v");
    assert!(!app.get("/hello-world").await.text().contains("<script>boom()"), "provider scripts must stay inside the frame");
    assert!(value("SELECT meta_value FROM wordr_postmeta WHERE meta_key LIKE '_oembed_%'").await.contains("at"));

    // The second view is answered from the cache.
    let _http = client::fake().with("*", 500);
    app.get("/hello-world").await.assert_see("w.soundcloud.com/player");
}

#[laravel::test]
async fn wordpress_widgets_and_menu_locations_are_read(app: Application) {
    install(&app).await;
    for (name, value) in [
        ("sidebars_widgets", r#"a:2:{s:22:"wordr_inactive_widgets";a:0:{}s:9:"sidebar-1";a:2:{i:0;s:6:"text-2";i:1;s:7:"block-3";}}"#),
        ("widget_block", r#"a:1:{i:3;a:1:{s:7:"content";s:47:"<h2>Lately</h2><!-- wordr:latest-posts /--> end";}}"#),
        ("widget_text", r#"a:1:{i:2;a:2:{s:5:"title";s:5:"Hello";s:4:"text";s:12:"From WordRxx";}}"#),
    ] {
        app::wordr::options::set(name, value).await.unwrap();
    }

    app.get("/").await.assert_see("<h3>Hello</h3>").assert_see("From WordRxx").assert_see("<h3>Lately</h3>");

    let menu = app::wordr::terms::ensure("nav_menu", "Old").await.unwrap();
    let term = number(&format!("SELECT CAST(term_id AS SIGNED) FROM wordr_term_taxonomy WHERE term_taxonomy_id = {menu}")).await;
    app::wordr::options::set("stylesheet", "old").await.unwrap();
    app::wordr::options::set("theme_mods_old", &format!("a:1:{{s:18:\"nav_menu_locations\";a:1:{{s:6:\"header\";i:{term};}}}}"))
        .await
        .unwrap();

    assert_eq!(app::wordr::menus::assigned("primary").await.unwrap(), menu);
}

#[laravel::test]
async fn theme_files_are_edited_safely(app: Application) {
    let _ = std::fs::remove_dir_all(content("themes/edited"));
    install(&app).await;
    app.command("create-theme Edited").await.assert_successful();
    let admin = login(&app, "admin").await;
    let save = async |file: &str, source: &str| {
        app.post("/wordr-admin/theme-editor")
            .with_cookies_from(&admin)
            .form([("theme", "edited"), ("file", file), ("source", source)])
            .await
            .assert_redirect();
    };

    app.get("/wordr-admin/theme-editor?theme=edited&file=style.css").with_cookies_from(&admin).await.assert_ok().assert_see("--accent");
    save("single.html", "EDITED {{ post.title }}").await;
    save("single.html", "{% broken").await;
    save("../../escape.html", "x").await;
    save("functions.rhai", "x").await;

    assert_eq!(std::fs::read_to_string(content("themes/edited/single.html")).unwrap(), "EDITED {{ post.title }}");
    assert!(!content("escape.html").exists());
    assert_ne!(std::fs::read_to_string(content("themes/edited/functions.rhai")).unwrap(), "x");
}

#[laravel::test]
async fn a_release_is_fetched_only_when_newer_and_intact(app: Application) {
    let _app = app;
    let program = b"new program".to_vec();
    let manifest = |version: &str, sha256: String| json!({ "version": version, "package": "https://u.test/bin", "sha256": sha256 });
    let good = app::wordr::users::sha256_bytes(&program);
    let url = "https://u.test/release.json";

    let _http = client::fake()
        .with("u.test/release.json", manifest("9.0.0", good.clone()))
        .with("u.test/bin", client::response().body(program.clone()));
    let (version, bytes) = app::wordr::selfupdate::fetch(url, "0.1.0").await.unwrap().unwrap();
    assert_eq!(version, "9.0.0");
    assert!(app::wordr::selfupdate::fetch(url, "9.0.0").await.unwrap().is_none());
    assert!(app::wordr::selfupdate::fetch("http://u.test/release.json", "0.1.0").await.is_err());

    let _http = client::fake()
        .with("u.test/release.json", manifest("9.0.0", "0".repeat(64)))
        .with("u.test/bin", client::response().body(program));
    assert!(app::wordr::selfupdate::fetch(url, "0.1.0").await.is_err());

    let target = content("self-update/wordr");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "old").unwrap();
    app::wordr::selfupdate::replace(&target, &bytes).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new program");
}
