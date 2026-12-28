mod common;
use common::at;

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

fn basic(login: &str, token: &str) -> String {
    use base64::Engine as _;
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{login}:{token}"))
    )
}

/// Calls an XML-RPC method and returns the response.
async fn rpc(app: &Application, method: &str, params: &[String]) -> TestResponse {
    let params: String = params
        .iter()
        .map(|p| format!("<param><value>{p}</value></param>"))
        .collect();
    app.post("/xmlrpc.php")
        .body(format!(
            "<methodCall><methodName>{method}</methodName><params>{params}</params></methodCall>"
        ))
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
        rpc(&app, method, &params)
            .await
            .assert_ok()
            .assert_dont_see("faultCode");
    };

    for method in [
        "wordr.getUsersBlogs",
        "wordr.getPosts",
        "wordr.getPages",
        "wordr.getPageList",
        "wordr.getCategories",
        "wordr.getTags",
        "wordr.getTaxonomies",
        "wordr.getPostTypes",
        "wordr.getPostStatusList",
        "wordr.getPageStatusList",
        "wordr.getPostFormats",
        "wordr.getComments",
        "wordr.getCommentStatusList",
        "wordr.getOptions",
        "wordr.getUsers",
        "wordr.getProfile",
        "wordr.getAuthors",
        "wordr.getMediaLibrary",
        "metaWeblog.getRecentPosts",
        "metaWeblog.getCategories",
    ] {
        let params = if method == "wordr.getUsersBlogs" {
            vec![s("admin"), s(&token)]
        } else {
            auth(&[])
        };
        ok(method, params).await;
    }

    ok("wordr.newCategory", auth(&[members(&[("name", "News")])])).await;
    ok(
        "wordr.newTerm",
        auth(&[members(&[("taxonomy", "post_tag"), ("name", "Fresh")])]),
    )
    .await;
    ok(
        "wordr.newPage",
        auth(&[members(&[("title", "Remote page"), ("page_status", "publish")])]),
    )
    .await;
    app.get("/remote-page").await.assert_ok();
    ok(
        "metaWeblog.newPost",
        auth(&[
            members(&[("title", "Blogged"), ("description", "Hi")]),
            "<boolean>1</boolean>".into(),
        ]),
    )
    .await;
    app.get("/blogged").await.assert_ok().assert_see("Uncategorized");

    let id = number("SELECT CAST(ID AS SIGNED) FROM wordr_posts WHERE post_name = 'blogged'")
        .await
        .to_string();
    ok(
        "metaWeblog.editPost",
        vec![
            s(&id),
            s("admin"),
            s(&token),
            members(&[("title", "Edited")]),
            "<boolean>1</boolean>".into(),
        ],
    )
    .await;
    rpc(&app, "metaWeblog.getPost", &[s(&id), s("admin"), s(&token)])
        .await
        .assert_see("Edited");
    ok("mt.getPostCategories", vec![s(&id), s("admin"), s(&token)]).await;
    ok("wordr.getPost", auth(&[s(&id)])).await;

    ok(
        "wordr.newComment",
        auth(&[s("1"), members(&[("content", "From a client")])]),
    )
    .await;
    app.get("/hello-world").await.assert_see("From a client");
    ok("wordr.editComment", auth(&[s("1"), members(&[("status", "hold")])])).await;
    app.get("/hello-world").await.assert_dont_see("From a client");
    ok("wordr.deleteComment", auth(&[s("1")])).await;

    let bits = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    ok(
        "wordr.uploadFile",
        auth(&[members(&[
            ("name", "dot.png"),
            ("bits", &format!("<base64>{bits}</base64>")),
        ])]),
    )
    .await;
    assert_eq!(
        number("SELECT COUNT(*) FROM wordr_posts WHERE post_type = 'attachment'").await,
        1
    );

    rpc(&app, "system.listMethods", &[])
        .await
        .assert_see("wordr.uploadFile")
        .assert_dont_see("pingback");
    let call = members(&[
        ("methodName", "demo.sayHello"),
        ("params", "<array><data></data></array>"),
    ]);
    rpc(
        &app,
        "system.multicall",
        &[format!("<array><data><value>{call}</value></data></array>")],
    )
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
        (
            "wordr.newPost",
            vec![members(&[("post_title", "No"), ("post_status", "publish")])],
        ),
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

    app.post("/wordr-json/wordr/v2/categories")
        .json(json!({ "name": "No" }))
        .await
        .assert_status(401);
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
    app.get("/wordr-json/wordr/v2/comments/1")
        .await
        .assert_ok()
        .assert_see("Via API");
    app.delete("/wordr-json/wordr/v2/comments/1")
        .header("authorization", &admin)
        .await
        .assert_ok();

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

    app.get("/wordr-json/wordr/v2/users/me?context=edit")
        .header("authorization", &as_dan)
        .await
        .assert_see("dan@example.com");
    app.get("/wordr-json/wordr/v2/users/1")
        .header("authorization", &as_dan)
        .await
        .assert_dont_see("admin@example.com");
    app.get("/wordr-json/wordr/v2/settings")
        .header("authorization", &as_dan)
        .await
        .assert_forbidden();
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

    for path in [
        "types",
        "types/post",
        "taxonomies",
        "taxonomies/category",
        "statuses",
        "search?search=welcome",
    ] {
        app.get(format!("/wordr-json/wordr/v2/{path}")).await.assert_ok();
    }
    app.get("/wordr-json/wordr/v2/posts/1/revisions")
        .header("authorization", &admin)
        .await
        .assert_ok();
    app.get("/wordr-json/oembed/1.0/embed?url=%2Fhello-world")
        .await
        .assert_ok()
        .assert_see("blockquote");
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
        .with(
            "*soundcloud.com/oembed*",
            json!({ "type": "rich", "html": "<iframe src=\"https://w.soundcloud.com/player\"></iframe>" }),
        )
        .with(
            "*publish.twitter.com*",
            json!({ "type": "rich", "html": "<blockquote>hi</blockquote><script>boom()</script>" }),
        );

    app.get("/hello-world")
        .await
        .assert_see("src=\"https://w.soundcloud.com/player\"")
        .assert_see("sandbox=\"allow-scripts allow-popups\"")
        .assert_see("https://unknown.example/v");
    assert!(
        !app.get("/hello-world").await.text().contains("<script>boom()"),
        "provider scripts must stay inside the frame"
    );
    assert!(
        value("SELECT meta_value FROM wordr_postmeta WHERE meta_key LIKE '_oembed_%'")
            .await
            .contains("at")
    );

    // The second view is answered from the cache.
    let _http = client::fake().with("*", 500);
    app.get("/hello-world").await.assert_see("w.soundcloud.com/player");
}

#[laravel::test]
async fn wordpress_widgets_and_menu_locations_are_read(app: Application) {
    install(&app).await;
    for (name, value) in [
        (
            "sidebars_widgets",
            r#"a:2:{s:22:"wordr_inactive_widgets";a:0:{}s:9:"sidebar-1";a:2:{i:0;s:6:"text-2";i:1;s:7:"block-3";}}"#,
        ),
        (
            "widget_block",
            r#"a:1:{i:3;a:1:{s:7:"content";s:47:"<h2>Lately</h2><!-- wordr:latest-posts /--> end";}}"#,
        ),
        (
            "widget_text",
            r#"a:1:{i:2;a:2:{s:5:"title";s:5:"Hello";s:4:"text";s:12:"From WordRxx";}}"#,
        ),
    ] {
        app::wordr::options::set(name, value).await.unwrap();
    }

    app.get("/")
        .await
        .assert_see("<h3>Hello</h3>")
        .assert_see("From WordRxx")
        .assert_see("<h3>Lately</h3>");

    let menu = app::wordr::terms::ensure("nav_menu", "Old").await.unwrap();
    let term = number(&format!(
        "SELECT CAST(term_id AS SIGNED) FROM wordr_term_taxonomy WHERE term_taxonomy_id = {menu}"
    ))
    .await;
    // An imported site has no menu locations of its own; the installer's starter menus would win.
    app::wordr::options::delete("wordr_menu_primary").await.unwrap();
    app::wordr::options::set("stylesheet", "old").await.unwrap();
    app::wordr::options::set(
        "theme_mods_old",
        &format!("a:1:{{s:18:\"nav_menu_locations\";a:1:{{s:6:\"header\";i:{term};}}}}"),
    )
    .await
    .unwrap();

    assert_eq!(app::wordr::menus::assigned("primary").await.unwrap(), menu);
}

#[laravel::test]
async fn rest_switches_the_active_theme(app: Application) {
    let _ = std::fs::remove_dir_all(content("themes/switched"));
    install(&app).await;
    app.command("create-theme Switched").await.assert_successful();
    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let admin = basic("admin", &token);
    let active = "SELECT option_value FROM wordr_options WHERE option_name = 'wordr_theme'";

    app.patch("/wordr-json/wordr/v2/themes/switched")
        .json(json!({ "status": "active" }))
        .await
        .assert_status(401);
    app.patch("/wordr-json/wordr/v2/themes/switched")
        .header("authorization", &admin)
        .json(json!({ "status": "inactive" }))
        .await
        .assert_status(400);
    app.patch("/wordr-json/wordr/v2/themes/missing")
        .header("authorization", &admin)
        .json(json!({ "status": "active" }))
        .await
        .assert_not_found();
    app.patch("/wordr-json/wordr/v2/themes/switched")
        .header("authorization", &admin)
        .json(json!({ "status": "active" }))
        .await
        .assert_ok()
        .assert_see("\"status\":\"active\"");

    assert_eq!(value(active).await, "switched");
}

#[laravel::test]
async fn rest_edits_theme_files_only_when_code_changes_are_allowed(app: Application) {
    let _ = std::fs::remove_dir_all(content("themes/restedit"));
    install(&app).await;
    app.command("create-theme RestEdit").await.assert_successful();
    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let admin = basic("admin", &token);
    let url = "/wordr-json/wordr/v2/themes/restedit/files/style.css";

    app.get(url).await.assert_status(401);
    app.get(url)
        .header("authorization", &admin)
        .await
        .assert_ok()
        .assert_see("--accent");
    app.get("/wordr-json/wordr/v2/themes/restedit/files")
        .header("authorization", &admin)
        .await
        .assert_ok()
        .assert_see("single.html");
    app.get("/wordr-json/wordr/v2/themes/restedit/files/functions.rhai")
        .header("authorization", &admin)
        .await
        .assert_not_found();

    app.put(url)
        .json(json!({ "content": "body{}" }))
        .await
        .assert_status(401);
    app.put("/wordr-json/wordr/v2/themes/restedit/files/single.html")
        .header("authorization", &admin)
        .json(json!({ "content": "{% broken" }))
        .await
        .assert_status(400);
    app.put("/wordr-json/wordr/v2/themes/restedit/files/single.html")
        .header("authorization", &admin)
        .json(json!({ "content": "REST {{ post.title }}" }))
        .await
        .assert_ok();
    assert_eq!(
        std::fs::read_to_string(content("themes/restedit/single.html")).unwrap(),
        "REST {{ post.title }}"
    );

    app::wordr::options::set("security_lock_files", "1").await.unwrap();
    app.put(url)
        .header("authorization", &admin)
        .json(json!({ "content": "locked" }))
        .await
        .assert_status(403);
    app::wordr::options::set("security_lock_files", "0").await.unwrap();

    let _ = std::fs::remove_dir_all(content("themes/restedit"));
}

#[laravel::test]
async fn theme_files_are_edited_safely(app: Application) {
    let _ = std::fs::remove_dir_all(content("themes/edited"));
    install(&app).await;
    app.command("create-theme Edited").await.assert_successful();
    let admin = login(&app, "admin").await;
    let save = async |file: &str, source: &str| {
        app.post(at(&admin, "/wordr-admin/theme-editor"))
            .with_cookies_from(&admin)
            .form([("theme", "edited"), ("file", file), ("source", source)])
            .await
            .assert_redirect();
    };

    app.get(at(&admin, "/wordr-admin/theme-editor?theme=edited&file=style.css"))
        .with_cookies_from(&admin)
        .await
        .assert_ok()
        .assert_see("--accent");
    save("single.html", "EDITED {{ post.title }}").await;
    save("single.html", "{% broken").await;
    save("../../escape.html", "x").await;
    save("functions.rhai", "x").await;

    assert_eq!(
        std::fs::read_to_string(content("themes/edited/single.html")).unwrap(),
        "EDITED {{ post.title }}"
    );
    assert!(!content("escape.html").exists());
    assert_ne!(
        std::fs::read_to_string(content("themes/edited/functions.rhai")).unwrap(),
        "x"
    );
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
    assert!(
        app::wordr::selfupdate::fetch("http://u.test/release.json", "0.1.0")
            .await
            .is_err()
    );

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

fn package(files: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));

    for (name, content) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, content.as_bytes()).unwrap();
    }

    writer.finish().unwrap().into_inner()
}

#[laravel::test]
async fn rest_installs_updates_and_deletes_themes_and_plugins(app: Application) {
    let _ = std::fs::remove_dir_all(content("themes/restpack"));
    let _ = std::fs::remove_dir_all(content("plugins/restplug"));
    install(&app).await;
    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let admin = basic("admin", &token);
    let theme = || {
        package(&[
            ("restpack/theme.toml", "name = \"Rest Pack\"\n"),
            ("restpack/index.html", "<p>{{ post.title }}</p>"),
        ])
    };
    let plugin = || package(&[("restplug/plugin.rhai", "// rest plugin\n")]);

    app.post("/wordr-json/wordr/v2/themes")
        .attach("file", Attachment::from_data(theme(), "restpack.zip"))
        .await
        .assert_status(401);
    app.post("/wordr-json/wordr/v2/themes")
        .header("authorization", &admin)
        .attach("file", Attachment::from_data(theme(), "restpack.zip"))
        .await
        .assert_status(201);
    assert!(content("themes/restpack/theme.toml").is_file());
    app.post("/wordr-json/wordr/v2/themes")
        .header("authorization", &admin)
        .attach("file", Attachment::from_data(theme(), "restpack.zip"))
        .await
        .assert_status(400);

    app::wordr::options::set("security_lock_files", "1").await.unwrap();
    app.post("/wordr-json/wordr/v2/themes")
        .header("authorization", &admin)
        .attach("file", Attachment::from_data(theme(), "other.zip"))
        .await
        .assert_status(403)
        .assert_see("Changing code from the web is turned off");
    app.delete("/wordr-json/wordr/v2/themes/restpack")
        .header("authorization", &admin)
        .await
        .assert_status(403);
    app::wordr::options::set("security_lock_files", "0").await.unwrap();

    app.post("/wordr-json/wordr/v2/themes/restpack/update")
        .header("authorization", &admin)
        .await
        .assert_ok()
        .assert_see("updated");
    app.delete("/wordr-json/wordr/v2/themes/restpack")
        .header("authorization", &admin)
        .await
        .assert_ok();
    assert!(!content("themes/restpack").exists());
    app.delete("/wordr-json/wordr/v2/themes/default")
        .header("authorization", &admin)
        .await
        .assert_status(400);

    app.post("/wordr-json/wordr/v2/plugins")
        .header("authorization", &admin)
        .attach("file", Attachment::from_data(plugin(), "restplug.zip"))
        .await
        .assert_status(201);
    assert!(content("plugins/restplug/plugin.rhai").is_file());
    app.post("/wordr-json/wordr/v2/plugins/restplug/plugin/update")
        .header("authorization", &admin)
        .await
        .assert_ok()
        .assert_see("updated");
    app.delete("/wordr-json/wordr/v2/plugins/restplug/plugin")
        .header("authorization", &admin)
        .await
        .assert_ok();
    assert!(!content("plugins/restplug").exists());

    let _ = std::fs::remove_dir_all(content("themes/restpack"));
    let _ = std::fs::remove_dir_all(content("plugins/restplug"));
}

#[laravel::test]
async fn rest_uploads_a_font_file_as_a_font_face(app: Application) {
    install(&app).await;
    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let admin = basic("admin", &token);
    let woff2 = || [b"wOF2".as_slice(), &[0u8; 32]].concat();

    let family = app
        .post("/wordr-json/wordr/v2/font-families")
        .header("authorization", &admin)
        .json(json!({ "font_family_settings": json!({ "name": "Upload Test", "slug": "upload-test", "fontFamily": "Upload Test" }).to_string() }))
        .await;
    family.assert_status(201);
    let family_id = family.json()["id"].as_i64().unwrap();
    let url = format!("/wordr-json/wordr/v2/font-families/{family_id}/font-faces/upload");

    app.post(&url)
        .attach("file", Attachment::from_data(woff2(), "Abel.woff2"))
        .await
        .assert_status(401);
    app.post(&url)
        .header("authorization", &admin)
        .attach(
            "file",
            Attachment::from_data(b"<script>x</script>".to_vec(), "Abel.woff2"),
        )
        .await
        .assert_status(400);
    app.post(&url)
        .header("authorization", &admin)
        .attach("file", Attachment::from_data(woff2(), "Abel.png"))
        .await
        .assert_status(400);

    let made = app
        .post(&url)
        .header("authorization", &admin)
        .attach("file", Attachment::from_data(woff2(), "Abel.woff2"))
        .await;
    made.assert_status(201);
    let face = made.json();
    let src = face["font_face_settings"]["src"].as_str().unwrap().to_owned();
    assert!(src.starts_with("/wordr-content/uploads/fonts/"), "{src}");
    assert_eq!(face["font_face_settings"]["fontFamily"], "Upload Test");
    assert!(content(&format!("uploads/fonts/{family_id}/Abel.woff2")).is_file());

    app.get(format!("/wordr-json/wordr/v2/font-families/{family_id}/font-faces"))
        .header("authorization", &admin)
        .await
        .assert_ok()
        .assert_see(&src);

    let face_id = face["id"].as_i64().unwrap();
    app.delete(format!(
        "/wordr-json/wordr/v2/font-families/{family_id}/font-faces/{face_id}?force=true"
    ))
    .header("authorization", &admin)
    .await
    .assert_ok();
    app.delete(format!("/wordr-json/wordr/v2/font-families/{family_id}?force=true"))
        .header("authorization", &admin)
        .await
        .assert_ok();
    let _ = std::fs::remove_dir_all(content(&format!("uploads/fonts/{family_id}")));
}

#[laravel::test]
async fn introspect_names_the_password_that_signed_the_request(app: Application) {
    install(&app).await;
    let first = app::wordr::users::create_named_app_password(1, "First key")
        .await
        .unwrap();
    let second = app::wordr::users::create_named_app_password(1, "Second key")
        .await
        .unwrap();
    let url = "/wordr-json/wordr/v2/users/me/application-passwords/introspect";

    app.get(url)
        .header("authorization", basic("admin", &second))
        .await
        .assert_ok()
        .assert_see("Second key");
    app.get(url)
        .header("authorization", basic("admin", &first))
        .await
        .assert_ok()
        .assert_see("First key");
    app.get(url).await.assert_status(401);
}

#[laravel::test]
async fn rest_reads_and_changes_admin_settings_customizer_analytics_and_cron(app: Application) {
    install(&app).await;
    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let admin = basic("admin", &token);
    let settings = "/wordr-json/wordr/v2/admin-settings";

    app.get(settings).await.assert_status(401);
    app.get(settings)
        .header("authorization", &admin)
        .await
        .assert_ok()
        .assert_see("security_xmlrpc")
        .assert_see("script_footer");

    app.patch(settings)
        .header("authorization", &admin)
        .json(json!({ "seo_home_description": "Hello REST" }))
        .await
        .assert_ok();
    app.get(settings)
        .header("authorization", &admin)
        .await
        .assert_see("Hello REST");
    app.patch(settings)
        .header("authorization", &admin)
        .json(json!({ "security_attempts": "many" }))
        .await
        .assert_status(400);
    app.patch(settings)
        .header("authorization", &admin)
        .json(json!({ "security_lock_files": true }))
        .await
        .assert_ok();
    app.patch(settings)
        .header("authorization", &admin)
        .json(json!({ "security_lock_files": false, "seo_home_description": "" }))
        .await
        .assert_ok();
    assert_eq!(
        app::wordr::options::get_or("security_lock_files", "0").await.unwrap(),
        "0"
    );

    app.get("/wordr-json/wordr/v2/themes/default/customize")
        .header("authorization", &admin)
        .await
        .assert_ok();
    app.post("/wordr-json/wordr/v2/themes/default/customize")
        .header("authorization", &admin)
        .json(json!({ "reset": true }))
        .await
        .assert_ok();
    app.get("/wordr-json/wordr/v2/themes/nope/customize")
        .header("authorization", &admin)
        .await
        .assert_not_found();

    app.get("/wordr-json/wordr/v2/analytics?days=7")
        .header("authorization", &admin)
        .await
        .assert_ok()
        .assert_see("\"daily\"")
        .assert_see("referrer");
    app.get("/wordr-json/wordr/v2/analytics").await.assert_status(401);

    app.post("/wordr-json/wordr/v2/cron")
        .header("authorization", &admin)
        .await
        .assert_ok()
        .assert_see("ran");
}

#[laravel::test]
async fn rest_refuses_network_sites_while_multisite_is_off(app: Application) {
    install(&app).await;
    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let admin = basic("admin", &token);
    let sites = "/wordr-json/wordr/v2/sites";

    app.get(sites).await.assert_status(401);
    app.get(sites)
        .header("authorization", &admin)
        .await
        .assert_status(400)
        .assert_see("Multisite is off");
    app.post(sites)
        .header("authorization", &admin)
        .json(json!({ "domain": "blog.example.com" }))
        .await
        .assert_status(400);
}

#[laravel::test]
async fn connector_keys_are_scoped_disabled_and_renewed(app: Application) {
    install(&app).await;
    let owner = app::wordr::users::find_by_login("admin").await.unwrap().unwrap();
    let key = app::wordr::users::create_named_app_password(owner.id, "Analytics")
        .await
        .unwrap();
    let uuid = app::wordr::users::app_password_uuid(&key);
    app::wordr::users::update_app_password(owner.id, &uuid, "Analytics", "read", false)
        .await
        .unwrap();
    let reader = basic("admin", &key);
    let posts = "/wordr-json/wordr/v2/posts";
    let settings = "/wordr-json/wordr/v2/settings";

    // Read only: reads work, writes are refused, even to posts.
    app.get(posts).header("authorization", &reader).await.assert_ok();
    app.post(posts)
        .header("authorization", &reader)
        .json(json!({ "title": "Nope", "status": "publish" }))
        .await
        .assert_status(403)
        .assert_see("rest_forbidden_scope");

    // Edit content: posts can be written, settings cannot.
    app::wordr::users::update_app_password(owner.id, &uuid, "Analytics", "edit", false)
        .await
        .unwrap();
    app.post(posts)
        .header("authorization", &reader)
        .json(json!({ "title": "Filed by a connector", "status": "publish" }))
        .await
        .assert_successful();
    app.patch(settings)
        .header("authorization", &reader)
        .json(json!({ "title": "Changed" }))
        .await
        .assert_status(403)
        .assert_see("rest_forbidden_scope");

    // Disabled: refused like a wrong key, until enabled again.
    app::wordr::users::update_app_password(owner.id, &uuid, "Analytics", "edit", true)
        .await
        .unwrap();
    // Posts are public to read, so the check uses an endpoint that needs a signed-in administrator.
    let private = "/wordr-json/wordr/v2/admin-settings";
    app.get(private)
        .header("authorization", &reader)
        .await
        .assert_status(401);
    app::wordr::users::update_app_password(owner.id, &uuid, "Analytics", "edit", false)
        .await
        .unwrap();
    app.get(private).header("authorization", &reader).await.assert_ok();

    // Renewed: the old key stops at once, and the new one keeps the name and scope.
    let fresh = app::wordr::users::regenerate_app_password(owner.id, &uuid)
        .await
        .unwrap()
        .unwrap();
    app.get(private)
        .header("authorization", &reader)
        .await
        .assert_status(401);
    let renewed = basic("admin", &fresh);
    app.get(private).header("authorization", &renewed).await.assert_ok();
    app.post(posts)
        .header("authorization", &renewed)
        .json(json!({ "title": "Still editing", "status": "publish" }))
        .await
        .assert_successful();
    let kept = app::wordr::users::app_passwords(owner.id)
        .await
        .unwrap()
        .into_iter()
        .find(|entry| entry.name == "Analytics")
        .unwrap();
    assert_eq!(kept.scope, "edit");
    assert!(!kept.disabled);
}

#[laravel::test]
async fn the_connectors_page_shows_a_new_key_once_and_the_key_connects(app: Application) {
    install(&app).await;
    let login = app
        .post("/wordr-login")
        .form([("log", "admin"), ("pwd", PASSWORD)])
        .await;
    login.assert_redirect_to(at(&login, "/wordr-admin"));
    let page_at = at(&login, "/wordr-admin/connectors");
    let page = page_at.as_str();

    app.get(page)
        .with_cookies_from(&login)
        .await
        .assert_ok()
        .assert_see("Connectors")
        .assert_see("No connectors yet.");

    app.post(page)
        .with_cookies_from(&login)
        .form([("name", "Magento Analytics"), ("scope", "edit")])
        .await
        .assert_redirect_to(page);
    let shown = app.get(page).with_cookies_from(&login).await;
    shown
        .assert_ok()
        .assert_see("Your new key")
        .assert_see("Magento Analytics")
        .assert_see("Edit content");

    // The key appears in one <code> element; read it from the page.
    let html = shown.text();
    let start = html.find("<code class=\"wide\">").expect("the new key is shown") + "<code class=\"wide\">".len();
    let key: String = html[start..]
        .chars()
        .take_while(|character| *character != '<')
        .collect();
    assert!(!key.is_empty());

    // Shown once: a later visit does not show it again.
    app.get(page)
        .with_cookies_from(&login)
        .await
        .assert_dont_see("Your new key");

    // The key connects over REST, within its scope.
    let connected = basic("admin", &key);
    app.get("/wordr-json/wordr/v2/admin-settings")
        .header("authorization", &connected)
        .await
        .assert_ok();
    app.post("/wordr-json/wordr/v2/posts")
        .header("authorization", &connected)
        .json(json!({ "title": "From the page", "status": "publish" }))
        .await
        .assert_successful();
    app.patch("/wordr-json/wordr/v2/settings")
        .header("authorization", &connected)
        .json(json!({ "title": "Nope" }))
        .await
        .assert_status(403);
}

#[laravel::test]
async fn connectors_are_managed_over_rest_by_a_full_key(app: Application) {
    install(&app).await;
    let owner = app::wordr::users::find_by_login("admin").await.unwrap().unwrap();
    let full = basic(
        "admin",
        &app::wordr::users::create_named_app_password(owner.id, "Owner")
            .await
            .unwrap(),
    );
    let passwords = "/wordr-json/wordr/v2/users/me/application-passwords";

    let made = app
        .post(passwords)
        .header("authorization", &full)
        .json(json!({ "name": "Reports", "scope": "read" }))
        .await;
    made.assert_created().assert_see("\"scope\":\"read\"");
    let uuid = app::wordr::users::app_passwords(owner.id)
        .await
        .unwrap()
        .into_iter()
        .find(|entry| entry.name == "Reports")
        .unwrap()
        .uuid;

    app.post(passwords)
        .header("authorization", &full)
        .json(json!({ "name": "Bad", "scope": "root" }))
        .await
        .assert_status(400);

    // The read key can read but not manage connectors.
    let reports = app::wordr::users::regenerate_app_password(owner.id, &uuid)
        .await
        .unwrap()
        .unwrap();
    let uuid = app::wordr::users::app_password_uuid(&reports);
    app.get(format!("{passwords}/{uuid}"))
        .header("authorization", basic("admin", &reports))
        .await
        .assert_status(403);
    app.get("/wordr-json/wordr/v2/users/me")
        .header("authorization", basic("admin", &reports))
        .await
        .assert_ok()
        .assert_see("\"connector\"");

    // Disabling and renewing through REST.
    app.patch(format!("{passwords}/{uuid}"))
        .header("authorization", &full)
        .json(json!({ "enabled": false }))
        .await
        .assert_ok()
        .assert_see("\"enabled\":false");
    app.get("/wordr-json/wordr/v2/admin-settings")
        .header("authorization", basic("admin", &reports))
        .await
        .assert_status(401);

    let renewed = app
        .post(format!("{passwords}/{uuid}"))
        .header("authorization", &full)
        .json(json!({ "renew": true }))
        .await;
    renewed.assert_ok().assert_see("\"password\"");

    // The owner's own record names the connector that signed the request.
    app.get("/wordr-json/wordr/v2/users/me")
        .header("authorization", &full)
        .await
        .assert_ok()
        .assert_see("\"name\":\"Owner\"")
        .assert_see("\"scope\":\"full\"");
}
