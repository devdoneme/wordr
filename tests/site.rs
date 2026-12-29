use laravel::http::client::Attachment;
use laravel::testing::prelude::*;

mod common;
use common::at;

use common::*;

/// The id of the post with this title. Starter pages and menu items take ids too.
async fn id_of(title: &str) -> i64 {
    app::wordr::sql("SELECT CAST(ID AS SIGNED) FROM wordr_posts WHERE post_title = ?")
        .unwrap()
        .bind(title)
        .scalar::<i64>()
        .await
        .unwrap()
        .unwrap_or_default()
}

#[laravel::test]
async fn a_fresh_site_has_the_usual_pages_in_its_menus(app: Application) {
    install(&app).await;

    // The starter pages are drafts, so visitors do not see them and the menus stay empty.
    app.get("/about").await.assert_status(404);
    let html = app.get("/").await.assert_ok().text();
    assert!(!html.contains(">About</a>"), "a draft must not be in the menus");

    // The owner publishes them from the admin once reviewed.
    let admin = login(&app, "admin").await;
    for (title, text) in [
        ("About", "Tell your visitors who you are"),
        ("Contact", "Questions, feedback or partnership ideas?"),
        ("FAQ", "How do I get started?"),
        ("Privacy Policy", "What information we collect"),
        ("Terms of Service", "Using this site"),
    ] {
        let id = id_of(title).await;
        app.post(at(&admin, &format!("/wordr-admin/post/{id}")))
            .with_cookies_from(&admin)
            .form([
                ("post_type", "page"),
                ("title", title),
                ("content", text),
                ("status", "publish"),
            ])
            .await
            .assert_redirect();
        let slug = title.to_lowercase().replace(' ', "-");
        app.get(format!("/{slug}")).await.assert_ok().assert_see(text);
    }

    // Every theme prints the header menu and the footer menu, so the pages show up in each.
    let html = app.get("/").await.assert_ok().text();
    for title in ["About", "Contact", "FAQ", "Privacy Policy", "Terms of Service"] {
        assert!(html.contains(&format!(">{title}</a>")), "{title} is missing from the menus");
    }
    assert!(
        html.matches(">Privacy Policy</a>").count() >= 2,
        "the privacy policy is in the header and the footer"
    );
}

#[laravel::test]
async fn a_fresh_site_serves_posts_pages_and_feed(app: Application) {
    install(&app).await;

    app.get("/")
        .await
        .assert_ok()
        .assert_see("Hello world!");
    app.get("/hello-world")
        .await
        .assert_ok()
        .assert_see("Welcome to WordR")
        .assert_see("Uncategorized");
    app.get("/about").await.assert_status(404);
    app.get("/?p=1").await.assert_ok().assert_see("Welcome to WordR");
    app.get("/category/uncategorized")
        .await
        .assert_ok()
        .assert_see("Hello world!");
    app.get("/author/admin").await.assert_ok().assert_see("Hello world!");
    app.get("/?s=welcome").await.assert_ok().assert_see("Hello world!");
    app.get("/?s=zzz-nothing")
        .await
        .assert_ok()
        .assert_see("Nothing found.");
    app.get("/feed")
        .await
        .assert_ok()
        .assert_see("<title>Hello world!</title>");
    app.get("/wordr-content/themes/default/style.css").await.assert_ok();
    app.get("/2026/12/24/hello-world").await.assert_status(301);
    app.get("/missing")
        .await
        .assert_status(404)
        .assert_see("Page not found");
}

#[laravel::test]
async fn the_admin_requires_a_login_and_a_capability(app: Application) {
    install(&app).await;

    app.get("/wordr-admin").await.assert_redirect_to("/wordr-login");
    app.post("/wordr-login")
        .form([("log", "admin"), ("pwd", "wrong")])
        .await
        .assert_ok()
        .assert_see("wrong password");

    let admin = login(&app, "admin").await;

    for path in [
        &at(&admin, "/wordr-admin"),
        &at(&admin, "/wordr-admin/edit"),
        &at(&admin, "/wordr-admin/edit?post_type=page"),
        &at(&admin, "/wordr-admin/post-new"),
        &at(&admin, "/wordr-admin/post/1"),
        &at(&admin, "/wordr-admin/terms"),
        &at(&admin, "/wordr-admin/comments"),
        &at(&admin, "/wordr-admin/media"),
        &at(&admin, "/wordr-admin/users"),
        &at(&admin, "/wordr-admin/themes"),
        &at(&admin, "/wordr-admin/plugins"),
        &at(&admin, "/wordr-admin/settings"),
    ] {
        app.get(path).with_cookies_from(&admin).await.assert_ok();
    }

    add_user(&app, &admin, "carol", "contributor").await;
    let carol = login(&app, "carol").await;

    app.get(at(&carol, "/wordr-admin/settings"))
        .with_cookies_from(&carol)
        .await
        .assert_forbidden();
    app.get(at(&carol, "/wordr-admin/post/1"))
        .with_cookies_from(&carol)
        .await
        .assert_forbidden();

    // A contributor cannot publish, and their scripts are removed.
    app.post(at(&carol, "/wordr-admin/post-new"))
        .with_cookies_from(&carol)
        .form([
            ("post_type", "post"),
            ("title", "Mine"),
            ("content", "<script>alert(1)</script>Body"),
            ("status", "publish"),
        ])
        .await
        .assert_redirect();
    app.get("/mine").await.assert_status(404);
    app.get(format!("/?p={}", id_of("Mine").await))
        .with_cookies_from(&carol)
        .await
        .assert_ok()
        .assert_see("Body")
        .assert_dont_see("alert(1)");
}

#[laravel::test]
async fn posts_are_written_and_trashed_from_the_admin(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;

    app.post(at(&admin, "/wordr-admin/post-new"))
        .with_cookies_from(&admin)
        .form([
            ("post_type", "post"),
            ("title", "Xin chào Việt Nam"),
            ("content", "First paragraph.\n\nSecond paragraph."),
            ("status", "publish"),
            ("terms[]", "1"),
            ("typed_taxonomies[]", "post_tag"),
            ("typed[]", "rust, cms"),
        ])
        .await
        .assert_redirect();

    app.get("/xin-chao-viet-nam")
        .await
        .assert_ok()
        .assert_see("<p>First paragraph.</p>")
        .assert_see("#rust");
    app.get("/tag/cms").await.assert_ok().assert_see("Xin chào");

    let id = id_of("Xin chào Việt Nam").await;
    app.post(at(&admin, &format!("/wordr-admin/post/{id}/status")))
        .with_cookies_from(&admin)
        .form([("status", "trash")])
        .await
        .assert_redirect();
    app.get("/xin-chao-viet-nam").await.assert_status(404);
}

#[laravel::test]
async fn comments_wait_for_moderation(app: Application) {
    install(&app).await;

    app.post("/wordr-comments-post")
        .form([
            ("comment_post_id", "1"),
            ("author", "Guest"),
            ("email", "g@example.com"),
            ("content", "Nice <script>x()</script> post"),
        ])
        .await
        .assert_redirect();
    app.get("/hello-world").await.assert_dont_see("Nice");

    let admin = login(&app, "admin").await;
    app.post(at(&admin, "/wordr-admin/comments/1"))
        .with_cookies_from(&admin)
        .form([("action", "approve")])
        .await
        .assert_redirect();

    app.get("/hello-world").await.assert_see("Nice").assert_dont_see("x()");
}

#[laravel::test]
async fn password_protected_content_stays_hidden(app: Application) {
    install(&app).await;
    app::wordr::sql("UPDATE wordr_posts SET post_password = 's3cret' WHERE ID = 1")
        .unwrap()
        .update()
        .await
        .unwrap();

    app.get("/hello-world")
        .await
        .assert_ok()
        .assert_see("password protected")
        .assert_dont_see("Welcome to WordR");
    app.get("/feed").await.assert_dont_see("Welcome to WordR");
    app.get("/wordr-json/wordr/v2/posts/1")
        .await
        .assert_ok()
        .assert_dont_see("Welcome to WordR");
}

#[laravel::test]
async fn the_rest_api_reads_publicly_and_writes_with_an_app_password(app: Application) {
    install(&app).await;

    app.get("/wordr-json/wordr/v2/posts")
        .await
        .assert_ok()
        .assert_see("hello-world");
    app.get("/wordr-json/wordr/v2/pages")
        .await
        .assert_ok()
        .assert_dont_see("about");
    app.get("/wordr-json/wordr/v2/users")
        .await
        .assert_ok()
        .assert_dont_see("admin@example.com");
    app.post("/wordr-json/wordr/v2/posts")
        .json(json!({ "title": "Nope" }))
        .await
        .assert_status(401);

    // The login password is not accepted by the API.
    let login_password = format!("Basic {}", base64(&format!("admin:{PASSWORD}")));
    app.post("/wordr-json/wordr/v2/posts")
        .header("authorization", &login_password)
        .json(json!({ "title": "Nope" }))
        .await
        .assert_status(401);

    let token = app::wordr::users::create_app_password(1).await.unwrap();
    let authorization = format!("Basic {}", base64(&format!("admin:{token}")));

    app.post("/wordr-json/wordr/v2/posts")
        .header("authorization", &authorization)
        .json(json!({ "title": "From API", "content": "Hi", "status": "publish" }))
        .await
        .assert_created();
    app.get("/from-api").await.assert_ok();
}

#[laravel::test]
async fn a_created_plugin_extends_the_site(app: Application) {
    let _ = std::fs::remove_dir_all(content("plugins/greeter"));
    install(&app).await;

    app.command("create-plugin Greeter").await.assert_successful();
    app.command("create-plugin Greeter").await.assert_failed();
    app.command("plugin-activate greeter").await.assert_successful();

    let admin = login(&app, "admin").await;
    app.post(at(&admin, "/wordr-admin/post-new"))
        .with_cookies_from(&admin)
        .form([
            ("post_type", "post"),
            ("title", "Hi"),
            ("content", "[greeter name=\"Sinh\"]"),
            ("status", "publish"),
        ])
        .await
        .assert_redirect();

    app.get("/hi")
        .await
        .assert_see("Hello, Sinh!")
        .assert_see("<!-- greeter -->");
    app.get("/wordr-json/greeter/v1/hello")
        .await
        .assert_ok()
        .assert_see("Hello from greeter");
    app.get("/wordr-content/plugins/greeter/plugin.rhai")
        .await
        .assert_status(404);
    app.get("/wordr-content/plugins/../../../.env").await.assert_status(404);

    app.command("plugin-deactivate greeter").await.assert_successful();
    app.get("/hi").await.assert_dont_see("Hello, Sinh!");
}

#[laravel::test]
async fn a_created_theme_and_its_child_change_the_design(app: Application) {
    let _ = std::fs::remove_dir_all(content("themes/ocean"));
    let _ = std::fs::remove_dir_all(content("themes/reef"));
    install(&app).await;

    app.command("create-theme Ocean").await.assert_successful();
    std::fs::write(
        content("themes/ocean/single.html"),
        "OCEAN {{ post.title }} {{ do_action(\"sidebar\") }}",
    )
    .unwrap();
    std::fs::write(
        content("themes/ocean/functions.rhai"),
        r#"add_action("sidebar", || "<aside>tide</aside>");"#,
    )
    .unwrap();
    app.command("theme-activate ocean").await.assert_successful();

    app.get("/hello-world")
        .await
        .assert_see("OCEAN Hello world!")
        .assert_see("<aside>tide</aside>");

    app.command("create-theme Reef --parent ocean")
        .await
        .assert_successful();
    app.command("theme-activate reef").await.assert_successful();

    app.get("/hello-world").await.assert_see("OCEAN Hello world!");
    app.get("/wordr-content/themes/reef/theme.toml")
        .await
        .assert_status(404);
}

#[laravel::test]
async fn uploads_are_checked_by_content(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;

    app.post(at(&admin, "/wordr-admin/media"))
        .with_cookies_from(&admin)
        .attach("file", Attachment::from_data("<script>1</script>", "evil.png"))
        .await
        .assert_redirect();
    app.post(at(&admin, "/wordr-admin/media"))
        .with_cookies_from(&admin)
        .attach("file", Attachment::fake_image("Ảnh bìa.png", 4, 4))
        .await
        .assert_redirect();

    app.get(at(&admin, "/wordr-admin/media"))
        .with_cookies_from(&admin)
        .await
        .assert_see("anh-bia")
        .assert_dont_see("evil");
}

#[laravel::test]
async fn addresses_use_the_wordr_prefix(app: Application) {
    std::fs::create_dir_all(content("uploads/2020/01")).unwrap();
    std::fs::write(content("uploads/2020/01/old.png"), b"png").unwrap();
    install(&app).await;

    app.get("/wordr-login").await.assert_ok();
    app.get("/wordr-json/wordr/v2/posts").await.assert_ok();
    app.get("/wordr-content/uploads/2020/01/old.png").await.assert_ok();
}

#[laravel::test]
async fn the_admin_address_can_be_changed(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;
    let save = |address: &'static str| {
        [
            ("blogname", "WordR"),
            ("posts_per_page", "10"),
            ("timezone_string", "UTC"),
            ("admin_path", address),
        ]
    };

    app.post(at(&admin, "/wordr-admin/settings"))
        .with_cookies_from(&admin)
        .form(save("wordr-json"))
        .await
        .assert_redirect_to(at(&admin, "/wordr-admin/settings"));

    app.post(at(&admin, "/wordr-admin/settings"))
        .with_cookies_from(&admin)
        .form(save("quan-tri"))
        .await
        .assert_redirect_to(at(&admin, "/quan-tri/settings"));

    app.get(at(&admin, "/quan-tri/settings"))
        .with_cookies_from(&admin)
        .await
        .assert_ok()
        .assert_see("/quan-tri/settings")
        .assert_dont_see("wordr-admin");
    app.get("/wordr-admin").await.assert_status(404);
    app.get(at(&admin, "/wordr-admin/settings"))
        .with_cookies_from(&admin)
        .await
        .assert_status(404);
    app.get("/").await.assert_dont_see("quan-tri");
    let relogin = app
        .post("/wordr-login")
        .form([("log", "admin"), ("pwd", PASSWORD)])
        .await;
    assert!(
        relogin
            .header("location")
            .unwrap_or_default()
            .starts_with("/quan-tri?k=")
    );

    app.command("admin-path wordr-admin").await.assert_successful();
    app.get(at(&admin, "/wordr-admin/settings"))
        .with_cookies_from(&admin)
        .await
        .assert_ok();
    app.get("/quan-tri").await.assert_status(404);
}

#[laravel::test]
async fn the_admin_colours_can_be_chosen(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;
    let save = async |scheme: &str, side: &str| {
        app.post(at(&admin, "/wordr-admin/settings"))
            .with_cookies_from(&admin)
            .form([
                ("blogname", "WordR"),
                ("color_scheme", scheme),
                ("side_color", side),
                ("accent_color", "#aa0000"),
            ])
            .await
            .assert_redirect_to(at(&admin, "/wordr-admin/settings"));
    };
    let screen = async || {
        app.get(at(&admin, "/wordr-admin"))
            .with_cookies_from(&admin)
            .await
            .text()
            .to_string()
    };

    save("midnight", "#000000").await;
    assert!(screen().await.contains("--side: #25282b"));

    save("custom", "#123456").await;
    assert!(screen().await.contains("--side: #123456"));

    // Anything that is not a colour is refused.
    save("custom", "red}body{display:none").await;
    let page = screen().await;
    assert!(page.contains("--side: #123456") && !page.contains("display:none}"));

    save("default", "#000000").await;
    assert!(!screen().await.contains("--side: #123456"));
}

#[laravel::test]
async fn security_settings_are_enforced(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;
    let save = async |extra: &[(&str, &str)]| {
        let mut form = vec![("attempts", "2"), ("lockout_minutes", "15"), ("password_min", "12")];
        form.extend_from_slice(extra);
        app.post(at(&admin, "/wordr-admin/security"))
            .with_cookies_from(&admin)
            .form(form)
            .await
            .assert_redirect_to(at(&admin, "/wordr-admin/security"));
    };

    app.get(at(&admin, "/wordr-admin/security"))
        .with_cookies_from(&admin)
        .await
        .assert_ok()
        .assert_see("Health check");
    app.get("/author/admin").await.assert_ok();

    save(&[("hide_users", "1"), ("lock_files", "1"), ("hsts", "1")]).await;
    app.get("/author/admin").await.assert_status(404);
    app.get("/wordr-json/wordr/v2/users").await.assert_status(401);
    app.post("/xmlrpc.php").await.assert_status(403);
    app.post(at(&admin, "/wordr-admin/theme-editor"))
        .with_cookies_from(&admin)
        .await
        .assert_status(403);
    assert!(app.get("/").await.header("strict-transport-security").is_some());

    // Two wrong passwords lock the account, then the right one is refused too.
    let attempt = async |password: &str| {
        app.post("/wordr-login")
            .form([("log", "admin"), ("pwd", password)])
            .await
    };
    attempt("wrong").await.assert_see("wrong password");
    attempt("wrong").await.assert_see("wrong password");
    attempt(PASSWORD).await.assert_see("wrong password");

    save(&[]).await;
    app.get("/author/admin").await.assert_ok();
    assert!(app.get("/").await.header("strict-transport-security").is_none());
}

#[laravel::test]
async fn entries_carry_search_engine_tags(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;
    let entry = [
        ("post_type", "post"),
        ("title", "Fast pages"),
        ("status", "publish"),
        ("content", "Fast pages matter. <a href=\"/sample-page\">More</a>"),
        ("seo_present", "1"),
        ("seo_title", "Fast pages for busy teams"),
        ("seo_description", "Why \"fast\" pages </script> matter"),
        ("seo_keyword", "fast pages"),
    ];

    app.post(at(&admin, "/wordr-admin/post-new"))
        .with_cookies_from(&admin)
        .form(entry)
        .await
        .assert_redirect();
    app.get("/fast-pages")
        .await
        .assert_see("<title>Fast pages for busy teams")
        .assert_see("content=\"Why &quot;fast&quot; pages &lt;/script&gt; matter\"")
        .assert_see("rel=\"canonical\"")
        .assert_see("application/ld+json")
        .assert_dont_see("noindex");

    app.post(at(&admin, "/wordr-admin/seo/check"))
        .with_cookies_from(&admin)
        .form(entry)
        .await
        .assert_ok()
        .assert_see("Keyword is in the title.");
    app.get(at(&admin, "/wordr-admin/seo"))
        .with_cookies_from(&admin)
        .await
        .assert_ok()
        .assert_see("Fast pages");
    app.get("/sitemap.xml")
        .await
        .assert_ok()
        .assert_see("/fast-pages</loc>");
    app.get("/robots.txt")
        .await
        .assert_see("Sitemap:")
        .assert_dont_see("wordr-admin");

    // Turning indexing off hides everything.
    app.post(at(&admin, "/wordr-admin/seo"))
        .with_cookies_from(&admin)
        .form([("description", "x")])
        .await
        .assert_redirect();
    app.get("/fast-pages").await.assert_see("noindex");
    app.get("/sitemap.xml").await.assert_status(404);
    app.get("/robots.txt").await.assert_see("Disallow: /");
}

#[laravel::test]
async fn visits_are_counted_without_bots_or_editors(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;
    let browser = "Mozilla/5.0 (iPhone) Mobile Safari";

    app.get("/hello-world")
        .header("user-agent", browser)
        .header("referer", "https://news.example/x")
        .await
        .assert_ok();
    app.get("/").header("user-agent", browser).await.assert_ok();
    // None of these count.
    app.get("/").header("user-agent", "Googlebot").await.assert_ok();
    app.get("/")
        .header("user-agent", browser)
        .header("dnt", "1")
        .await
        .assert_ok();
    app.get("/")
        .header("user-agent", browser)
        .with_cookies_from(&admin)
        .await
        .assert_ok();
    app.get("/nothing-here")
        .header("user-agent", browser)
        .await
        .assert_status(404);

    assert_eq!(
        app::wordr::analytics::daily(7)
            .await
            .unwrap()
            .last()
            .map(|day| (day.1, day.2)),
        Some((2, 1))
    );
    app.get(at(&admin, "/wordr-admin/analytics?days=7"))
        .with_cookies_from(&admin)
        .await
        .assert_ok()
        .assert_see("news.example")
        .assert_see("mobile")
        .assert_see("hello-world");
}

#[laravel::test]
async fn scripts_are_added_and_crawlers_blocked(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;

    app.post(at(&admin, "/wordr-admin/scripts"))
        .with_cookies_from(&admin)
        .form([
            ("ga4", "g-abc123"),
            ("head", "<meta name=\"x\">"),
            ("body", "<!--top-->"),
            ("footer", "<!--end-->"),
        ])
        .await
        .assert_redirect_to(at(&admin, "/wordr-admin/scripts"));
    app.get("/")
        .await
        .assert_see("gtag('config','G-ABC123')")
        .assert_see("<meta name=\"x\">")
        .assert_see("<!--top-->")
        .assert_see("<!--end-->");
    app.get("/wordr-admin/scripts").await.assert_redirect_to("/wordr-login");

    app.post(at(&admin, "/wordr-admin/security"))
        .with_cookies_from(&admin)
        .form([("block_ai", "1"), ("blocked_bots", "AhrefsBot\nmozilla")])
        .await
        .assert_redirect();
    app.get("/")
        .header("user-agent", "Mozilla/5.0 (compatible; GPTBot/1.0)")
        .await
        .assert_status(403);
    app.get("/")
        .header("user-agent", "AhrefsBot/7.0")
        .await
        .assert_status(403);
    app.get("/")
        .header("user-agent", "Mozilla/5.0 Safari")
        .await
        .assert_ok();
    app.get("/robots.txt")
        .header("user-agent", "GPTBot")
        .await
        .assert_ok()
        .assert_see("User-agent: GPTBot");
    app.get("/wordr-login").header("user-agent", "GPTBot").await.assert_ok();
}

#[laravel::test]
async fn the_site_and_admin_speak_vietnamese(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;

    app.post(at(&admin, "/wordr-admin/settings"))
        .with_cookies_from(&admin)
        .form([("blogname", "Posts"), ("language", "vi")])
        .await
        .assert_redirect();

    app.get(at(&admin, "/wordr-admin"))
        .with_cookies_from(&admin)
        .await
        .assert_see("<html lang=\"vi\">")
        .assert_see("Bảng điều khiển")
        .assert_see("Đăng xuất");
    app.get("/wordr-login").await.assert_see("Quên mật khẩu?");
    // What people write stays as written, even when the catalogue has the word.
    app.get("/")
        .await
        .assert_see("lang=\"vi\"")
        .assert_see("Posts")
        .assert_see("Chạy bằng WordR");
}

#[laravel::test]
async fn the_admin_pages_need_the_url_token(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;

    // Without the token, a signed-in admin is sent to the same page with it; a wrong one gets a 404.
    app.get("/wordr-admin")
        .with_cookies_from(&admin)
        .await
        .assert_redirect_to(at(&admin, "/wordr-admin"));
    app.get("/wordr-admin?k=not-the-token")
        .with_cookies_from(&admin)
        .await
        .assert_status(404);

    // The page's own links carry the token, and the page does not hand it to other sites.
    let page = app.get(at(&admin, "/wordr-admin")).with_cookies_from(&admin).await;
    page.assert_ok().assert_see("?k=");
    assert_eq!(page.header("referrer-policy"), Some("no-referrer"));

    // Signed out, the token opens nothing; public pages carry no token.
    app.get(at(&admin, "/wordr-admin"))
        .await
        .assert_redirect_to("/wordr-login");
    app.get("/").await.assert_ok().assert_dont_see("?k=");
}

#[laravel::test]
async fn pages_carry_structured_data_and_revalidate(app: Application) {
    install(&app).await;

    app.get("/")
        .await
        .assert_ok()
        .assert_see("\"@type\":\"WebSite\"")
        .assert_see("\"@type\":\"Organization\"")
        .assert_see("\"urlTemplate\"")
        .assert_see("hreflang=\"en\"");
    app.get("/hello-world")
        .await
        .assert_ok()
        .assert_see("\"@type\":\"BreadcrumbList\"")
        .assert_see("\"@type\":\"Article\"")
        .assert_see("hreflang=\"x-default\"");

    // A post's comment form carries a token for each visit, so only pages without one match again.
    let first = app.get("/").await;
    let etag = first.header("etag").unwrap_or_default().to_owned();
    assert!(!etag.is_empty(), "pages carry an ETag");
    assert!(
        first.header("cache-control").unwrap_or_default().contains("no-cache"),
        "pages revalidate"
    );
    app.get("/")
        .header("if-none-match", &etag)
        .await
        .assert_status(304);
    app.get("/")
        .header("if-none-match", "\"stale\"")
        .await
        .assert_ok();
}

#[laravel::test]
async fn a_post_can_carry_a_price_and_its_translations(app: Application) {
    install(&app).await;
    let admin = login(&app, "admin").await;

    app.post(at(&admin, "/wordr-admin/post/1"))
        .with_cookies_from(&admin)
        .form([
            ("post_type", "post"),
            ("title", "Hello world!"),
            ("content", "Welcome to WordR. This is your first post."),
            ("status", "publish"),
            ("seo_present", "1"),
            ("seo_price", "19.90"),
            ("seo_currency", "USD"),
            ("seo_translations", "vi https://example.com/vi/hello\nxx javascript:alert(1)"),
        ])
        .await
        .assert_redirect();

    app.get("/hello-world")
        .await
        .assert_ok()
        .assert_see("\"@type\":\"Product\"")
        .assert_see("\"priceCurrency\":\"USD\"")
        .assert_see("hreflang=\"vi\" href=\"https://example.com/vi/hello\"")
        .assert_dont_see("javascript:alert");
}

#[laravel::test]
async fn pages_are_gzipped_for_readers_that_accept_it(app: Application) {
    install(&app).await;

    let plain = app.get("/").await;
    assert_eq!(plain.header("content-encoding"), None);
    let plain_tag = plain.header("etag").unwrap_or_default().to_owned();

    let zipped = app.get("/").header("accept-encoding", "gzip, br").await;
    zipped.assert_ok();
    assert_eq!(zipped.header("content-encoding"), Some("gzip"));
    assert_eq!(zipped.header("vary"), Some("accept-encoding"));
    let zipped_tag = zipped.header("etag").unwrap_or_default().to_owned();
    assert_ne!(plain_tag, zipped_tag, "the two representations need their own tags");

    app.get("/")
        .header("accept-encoding", "gzip")
        .header("if-none-match", &zipped_tag)
        .await
        .assert_status(304);

    // The theme's stylesheet is compressed too.
    let css = app.get("/wordr-content/themes/default/style.css").header("accept-encoding", "gzip").await;
    css.assert_ok();
    assert_eq!(css.header("content-encoding"), Some("gzip"));
}
